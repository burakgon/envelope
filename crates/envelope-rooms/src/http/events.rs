//! `/api/events`: what happens in the mailbox, as it happens (server-sent
//! events), and `/api/presence`: which windows the person looks at.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::response::Response;
use bytes::{Bytes, BytesMut};
use envelope_cloud::Error;
use futures::stream;
use http::header::ACCEPT_LANGUAGE;
use http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::answer::{self, With};
use super::{Asked, Caller, Refused, body};
use crate::events::{self, Next};
use crate::limits::SMALL_BODY;
use crate::room::Use;
use crate::rooms::Inner;

/// How long the directory may take to say whether a session goes on.
const ASKED: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
pub(super) struct Listen {
    tz: Option<String>,
    /// For clients that kept the last id themselves.
    last: Option<String>,
}

/// One connected device.
struct Stream {
    inner: Arc<Inner>,
    room: Use,
    id: Uuid,
    end: CancellationToken,
    news: watch::Receiver<u64>,
    /// Up to where it has been told.
    at: u64,
    /// What to say before anything else.
    first: Option<Bytes>,
    /// The next comment, and look at the session.
    beat: Instant,
    /// Whether to look at the session before it is told anything: not when
    /// nobody could tell since the last comment.
    look: bool,
    user: Uuid,
    headers: HeaderMap,
    over: bool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.room.left(self.id);
    }
}

/// The languages a device is set to, as it says with every request.
fn languages(headers: &HeaderMap) -> Vec<String> {
    let said = headers
        .get(ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    said.split(',')
        .filter_map(|one| Some(one.split(';').next()?.trim()))
        .filter(|tag| (2..=35).contains(&tag.len()))
        .filter(|tag| tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .take(8)
        .map(str::to_owned)
        .collect()
}

/// `GET /api/events`
pub(super) async fn listen(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    Asked(ask): Asked<Listen>,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    let listening = caller.person.limits.listening()?;
    let room = inner.enter(caller.who.user).await?;
    if let Some(tz) = &ask.tz {
        // Browsers know zones by names of their own at times: then it stays
        // as it was.
        match tz.parse() {
            // Every event of the calendar moves then.
            Ok(tz) if room.engine.time_zone() != tz => {
                let engine = room.engine.clone();
                let set = move || Ok(engine.set_time_zone(tz)?);
                caller.person.limits.on_a_thread(set).await?;
            }
            Ok(_) => {}
            Err(_) => tracing::debug!("a time zone that is not known"),
        }
    }

    let languages = languages(&headers);
    if !languages.is_empty() && room.engine.languages() != languages {
        let engine = room.engine.clone();
        let set = move || Ok(engine.set_languages(languages)?);
        caller.person.limits.on_a_thread(set).await?;
    }

    let last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .or(ask.last.as_deref())
        .filter(|id| !id.is_empty());
    let hub = &room.hub;
    // Listening starts before the place is taken, so nothing falls between.
    let news = hub.news();
    let resumed = last.and_then(|id| hub.resume(id));
    let at = resumed.unwrap_or_else(|| hub.now());
    let (id, end) = room.listen(caller.who.id());
    let hello = json!({
        "epoch": hub.epoch(),
        "seq": at,
        "version": inner.config.version,
        "stream": id,
        "resumed": resumed.is_some(),
    });
    let mut first = BytesMut::from(&*events::write(
        hub.epoch(),
        at,
        "hello",
        &hello.to_string(),
    ));
    if last.is_some() && resumed.is_none() {
        first.extend_from_slice(&events::write(hub.epoch(), at, "reset", "{}"));
    }
    let with = With {
        held: listening,
        stalls: inner.timing.stalls,
    };
    let stream = Stream {
        beat: Instant::now() + inner.timing.heartbeat,
        look: true,
        user: caller.who.user,
        // Only what says who it is: the rest need not wait here for hours.
        headers: headers
            .iter()
            .filter(|(name, _)| matches!(name.as_str(), "cookie" | "authorization"))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        inner,
        room,
        id,
        end,
        news,
        at,
        first: Some(first.freeze()),
        over: false,
    };
    Ok(answer::streamed(
        "text/event-stream",
        stream::unfold(stream, |mut stream| async move {
            let piece = stream.next().await?;
            Some((piece, stream))
        }),
        with,
    ))
}

impl Stream {
    /// What to send next; `None` ends the stream, and the device comes back.
    async fn next(&mut self) -> Option<Bytes> {
        if self.over {
            return None;
        }
        self.room.heard(self.id);
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        loop {
            let quiet = Instant::now() >= self.beat;
            if quiet {
                self.beat = Instant::now() + self.inner.timing.heartbeat;
                self.look = true;
            }
            if self.end.is_cancelled() {
                return None;
            }
            self.news.borrow_and_update();
            let next = self.room.hub.read(self.at);
            // Somebody may have ended the session from another device just now:
            // then it hears nothing of what is new, and no more after that.
            let look = quiet || matches!(next, Next::Events(..));
            if look && self.signed_out().await {
                self.over = true;
                let epoch = self.room.hub.epoch();
                return Some(events::write(epoch, self.at, "bye", "{}"));
            }
            match next {
                Next::Events(at, piece) => {
                    self.at = at;
                    return Some(piece);
                }
                // It was too slow. It comes back, and starts over.
                Next::Gone => return None,
                Next::Nothing if quiet => return Some(Bytes::from_static(b":\n\n")),
                Next::Nothing => {}
            }
            tokio::select! {
                () = self.end.cancelled() => return None,
                () = tokio::time::sleep_until(self.beat) => {}
                news = self.news.changed() => news.ok()?,
            }
        }
    }

    /// Whether the session has ended, or the token of an app: that one comes
    /// back with a new one. The directory remembers who it has seen lately, so
    /// this may be asked often. When nobody can tell, it goes on, and what
    /// happens in the mailbox waits for that once, not every time.
    async fn signed_out(&mut self) -> bool {
        if !self.look {
            return false;
        }
        let who = timeout(ASKED, self.inner.directory.who(&self.headers)).await;
        self.look = matches!(who, Ok(Ok(_)));
        match who {
            Ok(Ok(Some(who))) => who.user != self.user || !who.is_person(),
            Ok(Ok(None)) => true,
            Ok(Err(e)) => {
                tracing::debug!(error = ?e, "cannot tell whether a session goes on");
                false
            }
            Err(_) => {
                tracing::debug!("the directory does not say whether a session goes on");
                false
            }
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Presence {
    focused: bool,
    stream: Uuid,
}

/// `POST /api/presence`
pub(super) async fn presence(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    body: Body,
) -> Result<StatusCode, Refused> {
    let presence: Presence = body::json(&inner, &caller.person, body, SMALL_BODY).await?;
    let there = inner
        .if_open(caller.who.user)
        .is_some_and(|room| room.focus(presence.stream, presence.focused));
    if there {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("This stream has ended.".into()).into())
    }
}
