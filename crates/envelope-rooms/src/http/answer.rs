//! How answers go out. Cloudflare gives a connection up after a hundred
//! seconds of silence, so while something runs, a space goes out now and then:
//! JSON may begin with any number of them. And whoever asks and never reads
//! must not fill the memory that everybody's mailboxes share.

use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::body::Body;
use axum::response::Response;
use bytes::{Bytes, BytesMut};
use envelope_cloud::Error;
pub(crate) use envelope_cloud::files::{With, body};
use futures::{Stream, StreamExt, stream};
use http::{HeaderValue, header};
use serde::Serialize;
use tokio::time::{Instant, Sleep};

use super::Refused;
use crate::limits::Kept;

pub(crate) const JSON: &str = "application/json";
pub(crate) const LINES: &str = "application/x-ndjson";
/// A connection gets so much of an answer at once.
const PIECE: usize = 64 * 1024;

/// An answer in memory: JSON that a command gave, and a little around it.
#[derive(Default)]
pub(crate) struct Written {
    head: Bytes,
    json: Bytes,
    tail: Bytes,
    /// Its room among the person's answers, taken for as long as it is there.
    _room: Option<Kept>,
}

impl From<Vec<u8>> for Written {
    fn from(json: Vec<u8>) -> Written {
        Written {
            json: json.into(),
            ..Written::default()
        }
    }
}

impl Written {
    pub fn new(head: String, json: Bytes, tail: String) -> Written {
        Written {
            head: head.into(),
            json,
            tail: tail.into(),
            _room: None,
        }
    }

    pub fn size(&self) -> usize {
        self.head.len() + self.json.len() + self.tail.len()
    }

    pub fn in_room(self, room: Kept) -> Written {
        Written {
            _room: Some(room),
            ..self
        }
    }

    /// The next piece of it. A copy: one that waits in a connection must not
    /// keep all of a large answer there.
    fn next(&mut self) -> Option<Bytes> {
        let mut piece = BytesMut::with_capacity(self.size().min(PIECE));
        for part in [&mut self.head, &mut self.json, &mut self.tail] {
            let n = part.len().min(PIECE - piece.len());
            piece.extend_from_slice(&part.split_to(n));
        }
        (!piece.is_empty()).then(|| piece.freeze())
    }
}

/// The pieces of these answers, one after the other.
pub(crate) fn pieces(
    answers: impl Stream<Item = Written> + Send,
) -> impl Stream<Item = Bytes> + Send {
    answers.flat_map(|mut written| stream::iter(std::iter::from_fn(move || written.next())))
}

fn headers(response: &mut Response, kind: &'static str, cache: &'static str) {
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
}

/// A whole answer, with its length.
pub(crate) fn whole<T: Send + 'static>(
    kind: &'static str,
    mut written: Written,
    with: With<T>,
) -> Response {
    let size = written.size();
    let body = if size <= PIECE {
        // It is in the connection as soon as it is asked for.
        Body::from(written.next().unwrap_or_default())
    } else {
        let pieces = pieces(stream::once(std::future::ready(written)));
        body(pieces.map(Ok), with)
    };
    let mut response = Response::new(body);
    headers(&mut response, kind, "no-store");
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    response
}

pub(crate) fn json<T: Send + 'static>(
    value: &impl Serialize,
    with: With<T>,
) -> Result<Response, Refused> {
    let json = serde_json::to_vec(value).map_err(Error::internal)?;
    Ok(whole(JSON, json.into(), with))
}

/// An answer that is sent as it comes. Nobody on the way may keep it to
/// compress it or to send more of it at once.
pub(crate) fn streamed<T: Send + 'static>(
    kind: &'static str,
    pieces: impl Stream<Item = Bytes> + Send + 'static,
    with: With<T>,
) -> Response {
    let mut response = Response::new(body(pieces.map(Ok), with));
    headers(&mut response, kind, "no-store, no-transform");
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

/// `pieces` with `sign` in between whenever nothing came for `every`.
pub(crate) fn alive<S>(pieces: S, sign: &'static [u8], every: Duration) -> Alive<S> {
    Alive {
        pieces,
        sign,
        every,
        timer: Box::pin(tokio::time::sleep(every)),
    }
}

pub(crate) struct Alive<S> {
    pieces: S,
    sign: &'static [u8],
    every: Duration,
    timer: Pin<Box<Sleep>>,
}

impl<S: Stream<Item = Bytes> + Unpin> Stream for Alive<S> {
    type Item = Bytes;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Bytes>> {
        let next = match self.pieces.poll_next_unpin(cx) {
            Poll::Ready(piece) => piece,
            Poll::Pending => {
                ready!(self.timer.as_mut().poll(cx));
                Some(Bytes::from_static(self.sign))
            }
        };
        let until = Instant::now() + self.every;
        self.timer.as_mut().reset(until);
        Poll::Ready(next)
    }
}
