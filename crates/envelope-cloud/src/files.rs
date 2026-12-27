//! Files on their way to and from people: to a browser from envelope-rooms, to
//! an agent's computer from envelope-mcp. What is in them was written by
//! strangers, and whoever asks and never reads, or begins to send and stops,
//! must not hold on to what everybody shares.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::body::Body;
use bytes::Bytes;
use futures::{Stream, StreamExt};
use parking_lot::Mutex;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, timeout};
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

/// The type of a file that a browser may only save.
pub const UNKNOWN: &str = "application/octet-stream";
/// What such an answer may do as a page: nothing.
pub const NOTHING_AT_ALL: &str = "sandbox; default-src 'none'";

/// RFC 8187: what may stand for itself in `filename*`.
const VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

/// `Content-Disposition` (RFC 6266), the name in ASCII for old clients and as
/// it is for all others.
pub fn disposition(download: bool, name: &str) -> String {
    let name = envelope_model::file_name(name);
    let kind = if download { "attachment" } else { "inline" };
    let ascii: String = name
        .chars()
        .map(|c| match c {
            // A percent sign is taken for an encoding by some.
            '"' | '\\' | '%' => '_',
            ' '..='~' => c,
            _ => '_',
        })
        .collect();
    let mut out = format!("{kind}; filename=\"{ascii}\"");
    if ascii != name {
        out.push_str("; filename*=UTF-8''");
        out.push_str(&utf8_percent_encode(&name, VALUE).to_string());
    }
    out
}

/// What goes with an answer until its connection is done with it (that has
/// buffers of its own), and for how long nobody may take anything of it.
pub struct With<T> {
    pub held: T,
    pub stalls: Duration,
}

/// What is still to be sent, with all that it holds.
struct Going<S> {
    /// None once it is over, or nobody took it.
    pieces: Option<Pin<Box<S>>>,
    /// Since when we wait for the client to take the next piece. Without it, it
    /// is we who are slow.
    waits: Option<Instant>,
    stalled: bool,
}

/// A body of these pieces. When the client takes nothing for too long they are
/// dropped, and the connection breaks off should it ever ask for more.
pub fn body<S, T>(pieces: S, with: With<T>) -> Body
where
    S: Stream<Item = std::io::Result<Bytes>> + Send + 'static,
    T: Send + 'static,
{
    let With { held, stalls } = with;
    let going = Arc::new(Mutex::new(Going {
        pieces: Some(Box::pin(pieces)),
        waits: Some(Instant::now()),
        stalled: false,
    }));
    let watch = AbortOnDropHandle::new(tokio::spawn(watch(Arc::downgrade(&going), stalls)));
    // Both go with the closure.
    let _until_done = (watch, held);
    Body::from_stream(Pieces { going, _until_done })
}

struct Pieces<S, T> {
    going: Arc<Mutex<Going<S>>>,
    _until_done: T,
}

impl<S: Stream<Item = std::io::Result<Bytes>>, T> Stream for Pieces<S, T> {
    type Item = std::io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut going = self.going.lock();
        going.waits = None;
        let Some(pieces) = &mut going.pieces else {
            let stalled = std::mem::take(&mut going.stalled);
            return Poll::Ready(
                stalled.then(|| Err(std::io::Error::other("nobody took the answer"))),
            );
        };
        let next = ready!(pieces.as_mut().poll_next(cx));
        match next {
            Some(_) => going.waits = Some(Instant::now()),
            None => going.pieces = None,
        }
        Poll::Ready(next)
    }
}

async fn watch<S>(going: Weak<Mutex<Going<S>>>, stalls: Duration) {
    let mut wait = stalls;
    loop {
        tokio::time::sleep(wait).await;
        let Some(going) = going.upgrade() else {
            return;
        };
        let mut going = going.lock();
        let since = going.waits.map_or(Duration::ZERO, |at| at.elapsed());
        if since >= stalls {
            going.stalled = going.pieces.is_some();
            // It may hold much, or a lock of its own.
            let pieces = going.pieces.take();
            drop(going);
            drop(pieces);
            return;
        }
        wait = stalls - since;
    }
}

/// A file that has come in, under a name of its own. It is deleted again
/// unless it is kept.
pub struct Arrived {
    path: Option<PathBuf>,
    pub size: u64,
}

impl Arrived {
    /// Gives it its place.
    pub fn keep(mut self, at: &Path) -> std::io::Result<()> {
        if let Some(path) = &self.path {
            std::fs::rename(path, at)?;
        }
        self.path = None;
        Ok(())
    }
}

impl Drop for Arrived {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Why a file did not come in.
#[derive(Debug)]
pub enum NotArrived {
    /// It stopped before its end.
    BrokeOff,
    TooLarge,
    Disk(std::io::Error),
}

/// Writes a body to a new file in `dir`, which is there: at most `most` bytes
/// of it, and none any more once nothing came for as long as `stalls`.
pub async fn arrive(
    body: Body,
    dir: &Path,
    most: u64,
    stalls: Duration,
) -> Result<Arrived, NotArrived> {
    let path = dir.join(format!("{}.part", Uuid::new_v4().simple()));
    let mut arrived = Arrived {
        path: Some(path.clone()),
        size: 0,
    };
    let mut file = tokio::fs::File::create(&path)
        .await
        .map_err(NotArrived::Disk)?;
    let mut pieces = body.into_data_stream();
    while let Some(piece) = timeout(stalls, pieces.next())
        .await
        .map_err(|_| NotArrived::BrokeOff)?
    {
        let piece = piece.map_err(|_| NotArrived::BrokeOff)?;
        arrived.size += piece.len() as u64;
        if arrived.size > most {
            return Err(NotArrived::TooLarge);
        }
        file.write_all(&piece).await.map_err(NotArrived::Disk)?;
    }
    file.flush().await.map_err(NotArrived::Disk)?;
    Ok(arrived)
}
