//! What happens in the mailbox, as it happens: `/api/events`, one stream for
//! the whole app, also while no window is open.
//!
//! The server numbers what it says. After a break the stream goes on after
//! the last number heard, so nothing is missed; when what was missed is gone,
//! `reset` says so.

use std::future::pending;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, HeaderValue};
use reqwest::{StatusCode, Version};
use serde::Deserialize;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::session::Tokens;
use crate::wire::Line;
use crate::{Client, Clock, Failure};

/// Something the server said, or that became of the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The stream begins, for the first time or again. What is asked for from
    /// now on is current; what was missed since the last one follows
    /// (`resumed`).
    Hello(Hello),
    /// An `EngineEvent`, as JSON.
    Engine(String),
    /// A setting was changed on a device: `{"key","value","from"}`.
    Setting(String),
    /// A sign-in with Google or Microsoft ended: `{"state","ok"|"err"}`.
    Connect(String),
    /// What was missed is gone: everything held may be stale.
    Reset,
    /// The stream broke off: until the next beginning nothing is heard, so
    /// nothing held is sure to be current.
    Lost,
    /// Whether the server can be reached changed.
    Online(bool),
    /// The session ended: signed out on another device, or for want of use.
    SignedOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Hello {
    pub epoch: String,
    pub seq: u64,
    /// The server's.
    pub version: String,
    #[serde(default)]
    pub resumed: bool,
    #[serde(default)]
    pub stream: Option<String>,
}

type Hear = Arc<dyn Fn(Option<&str>, Event) + Send + Sync>;

/// How a connection ended.
#[derive(Debug)]
enum Ended {
    /// This sign-in answers no more, with these tokens at least.
    Refused,
    /// We gave it up: for a new one at once.
    GivenUp,
    /// The server ended it, or the network. `held`: after a good while.
    Closed { held: bool },
    /// There was none.
    Failed(Failure),
}

impl Client {
    /// Listens from now on, after the event `after` when that is known from
    /// an earlier time. `hear` gets each event with its number, one after the
    /// other, and must not take long. Listening again replaces the listener.
    pub fn listen(
        &self,
        after: Option<String>,
        hear: impl Fn(Option<&str>, Event) + Send + Sync + 'static,
    ) {
        let client = self.clone();
        let hear: Hear = Arc::new(hear);
        let task = tokio::spawn(async move {
            tokio::join!(
                client.stay_connected(after, hear.clone()),
                client.tell_reach(hear),
                client.tell_presence(),
            );
        });
        let before = self.inner.listening.lock().replace(task.abort_handle());
        if let Some(before) = before {
            before.abort();
        }
    }

    pub fn stop_listening(&self) {
        if let Some(task) = self.inner.listening.lock().take() {
            task.abort();
        }
        self.inner.stream.send_replace(None);
    }

    async fn stay_connected(&self, mut last: Option<String>, hear: Hear) {
        let mut news = self.inner.news.subscribe();
        let mut signed_in = self.session().signed_in();
        let mut refused: Option<Arc<Tokens>> = None;
        let mut tries = 0;
        loop {
            news.mark_unchanged();
            let tokens = match self.session().tokens(refused.take().as_deref()).await {
                Ok(tokens) => tokens,
                Err(e) if e.is_signed_out() => {
                    hear(None, Event::SignedOut);
                    signed_in.mark_unchanged();
                    while !*signed_in.borrow_and_update() {
                        if signed_in.changed().await.is_err() {
                            return;
                        }
                    }
                    // Somebody else's mailbox perhaps.
                    last = None;
                    tries = 0;
                    continue;
                }
                Err(e) => {
                    if e.is_network() {
                        self.set_reach(false);
                    }
                    tries += 1;
                    self.wait(tries, &e, &mut news).await;
                    continue;
                }
            };
            let mut greeted = false;
            let ended = self
                .connection(
                    &tokens,
                    &mut last,
                    &hear,
                    &mut news,
                    &mut signed_in,
                    &mut greeted,
                )
                .await;
            self.inner.stream.send_replace(None);
            if greeted {
                hear(None, Event::Lost);
            }
            tracing::debug!(?ended, "the event stream ended");
            match ended {
                Ended::GivenUp => tries = 0,
                Ended::Closed { held } => {
                    tries = if held { 0 } else { tries + 1 };
                    self.wait(tries, &Failure::unreachable(false), &mut news)
                        .await;
                }
                Ended::Refused => {
                    refused = Some(tokens);
                    // The first time a renewal helps; after that it is not
                    // the tokens.
                    tries += 1;
                    if tries > 1 {
                        self.wait(tries, &Failure::unreachable(false), &mut news)
                            .await;
                    }
                }
                Ended::Failed(failure) => {
                    if failure.is_network() {
                        self.set_reach(false);
                    }
                    tries += 1;
                    self.wait(tries, &failure, &mut news).await;
                }
            }
        }
    }

    /// Waits before try number `tries` + 1; less when there is news.
    async fn wait(&self, tries: u32, failure: &Failure, news: &mut watch::Receiver<u64>) {
        let wait = self
            .pace()
            .wait(tries)
            .max(failure.wait.unwrap_or_default());
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = news.changed() => {
                // Networks change in several steps.
                tokio::time::sleep(self.pace().settle.min(wait)).await;
            }
        }
    }

    /// One connection, from its beginning to its end. `greeted`: the server
    /// began to tell.
    async fn connection(
        &self,
        tokens: &Tokens,
        last: &mut Option<String>,
        hear: &Hear,
        news: &mut watch::Receiver<u64>,
        signed_in: &mut watch::Receiver<bool>,
        greeted: &mut bool,
    ) -> Ended {
        let mut line = self.wire().line();
        let mut request = line
            .http
            .get(self.server().url("/api/events"))
            .bearer_auth(&tokens.access)
            .header(ACCEPT, "text/event-stream")
            // A compressed event would wait for the next one.
            .header(ACCEPT_ENCODING, "identity");
        if let Ok(zone) = iana_time_zone::get_timezone() {
            request = request.query(&[("tz", zone)]);
        }
        // Browsers say it by themselves.
        let languages: Vec<_> = sys_locale::get_locales().take(8).collect();
        if let Ok(languages) = HeaderValue::from_str(&languages.join(",")) {
            request = request.header(ACCEPT_LANGUAGE, languages);
        }
        if let Some(last) = last {
            request = request.header("Last-Event-ID", last.as_str());
        }
        let answer = tokio::select! {
            answer = tokio::time::timeout(self.pace().quiet, request.send()) => answer,
            () = line.lost() => return Ended::GivenUp,
        };
        let mut response = match answer {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => return Ended::Failed(e.into()),
            Err(_) => return Ended::Failed(Failure::unreachable(false)),
        };
        if response.status() == StatusCode::UNAUTHORIZED {
            return Ended::Refused;
        }
        if !response.status().is_success() {
            return Ended::Failed(Failure::of(response).await);
        }

        let began = Instant::now();
        let mut parser = Parser::default();
        let mut deadline = began + self.pace().quiet;
        type Probe<'a> = Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
        let mut probe: Option<Probe<'_>> = None;
        loop {
            let probed = async {
                match &mut probe {
                    Some(probe) => probe.await,
                    None => pending().await,
                }
            };
            let piece = tokio::select! {
                piece = response.chunk() => piece,
                alive = probed => {
                    probe = None;
                    if alive {
                        continue;
                    }
                    tracing::debug!("the connection did not outlive a change of the network");
                    self.wire().renew();
                    return Ended::GivenUp;
                }
                () = tokio::time::sleep_until(deadline) => {
                    tracing::debug!("nothing heard for too long");
                    self.wire().renew();
                    return Ended::GivenUp;
                }
                () = line.lost() => return Ended::GivenUp,
                _ = news.changed() => {
                    probe = Some(Box::pin(self.works(line.clone(), response.version())));
                    continue;
                }
                _ = signed_in.changed() => {
                    if *signed_in.borrow_and_update() {
                        continue;
                    }
                    return Ended::Refused;
                }
            };
            let piece = match piece {
                Ok(Some(piece)) => piece,
                Ok(None) | Err(_) if *greeted => {
                    return Ended::Closed {
                        held: began.elapsed() >= self.pace().held,
                    };
                }
                Ok(None) => return Ended::Failed(Failure::unreachable(false)),
                Err(e) => return Ended::Failed(e.into()),
            };
            // Whatever it says, it says that the connection works.
            deadline = Instant::now() + self.pace().quiet;
            probe = None;
            *self.inner.clock.lock() = Clock::now();
            let mut bye = false;
            let told = parser.take(&piece, |said| {
                bye |= said.event == "bye";
                // Also of what a newer server says and we do not understand:
                // it would only say it again.
                if said.id.is_some() {
                    last.clone_from(&said.id);
                }
                let Some(event) = event(&said) else { return };
                if let Event::Hello(hello) = &event {
                    *greeted = true;
                    self.set_reach(true);
                    self.inner.stream.send_replace(hello.stream.clone());
                }
                hear(said.id.as_deref(), event);
            });
            if bye {
                return Ended::Refused;
            }
            if !told {
                tracing::warn!("the event stream makes no sense");
                return Ended::Failed(Failure::unreachable(false));
            }
        }
    }

    /// Whether the connection of the event stream still works, asked over the
    /// same one. The old protocol has one connection for each request, so
    /// there nobody can tell.
    async fn works(&self, line: Line, version: Version) -> bool {
        tokio::time::sleep(self.pace().settle).await;
        if version != Version::HTTP_2 {
            return false;
        }
        let asked = line.http.get(self.server().url("/healthz")).send();
        matches!(
            tokio::time::timeout(self.pace().probe, asked).await,
            Ok(Ok(_))
        )
    }

    /// Says whether the server can be reached, when that changes.
    async fn tell_reach(&self, hear: Hear) {
        let mut reach = self.inner.reach.subscribe();
        let mut told = reach.borrow_and_update().online;
        if !told {
            hear(None, Event::Online(false));
        }
        while reach.changed().await.is_ok() {
            let online = reach.borrow_and_update().online;
            if online != told {
                told = online;
                hear(None, Event::Online(online));
            }
        }
    }

    /// Tells the server whether a window is in front: after each beginning of
    /// the stream, when it changes, and every minute while one is, since a
    /// computer that was put to sleep cannot say that it is not.
    async fn tell_presence(&self) {
        const AGAIN: Duration = Duration::from_secs(60);
        let mut in_front = self.inner.in_front.subscribe();
        let mut stream = self.inner.stream.subscribe();
        let mut told: Option<(String, bool)> = None;
        loop {
            let id = stream.borrow_and_update().clone();
            let mut now = *in_front.borrow_and_update();
            if !now && told.as_ref().is_some_and(|(_, was)| *was) {
                // From one window of ours to another the focus is gone for a
                // moment.
                tokio::time::sleep(self.pace().settle).await;
                now = *in_front.borrow_and_update();
            }
            if let Some(id) = &id
                && (now || told.as_ref() != Some(&(id.clone(), false)))
            {
                let body = serde_json::json!({ "focused": now, "stream": id }).to_string();
                match self.request("POST", "/api/presence", Some(&body)).await {
                    Ok(_) => told = Some((id.clone(), now)),
                    Err(e) => tracing::debug!("the server was not told of the window: {e}"),
                }
            }
            tokio::select! {
                changed = in_front.changed() => if changed.is_err() { return },
                changed = stream.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(AGAIN), if now => {}
            }
        }
    }
}

/// What the server said, if we know what it means.
fn event(said: &Said) -> Option<Event> {
    match said.event.as_str() {
        "hello" => match serde_json::from_str(&said.data) {
            Ok(hello) => Some(Event::Hello(hello)),
            Err(e) => {
                tracing::warn!("a greeting that makes no sense: {e}");
                None
            }
        },
        "engine" => Some(Event::Engine(said.data.clone())),
        "setting" => Some(Event::Setting(said.data.clone())),
        "connect" => Some(Event::Connect(said.data.clone())),
        "reset" => Some(Event::Reset),
        _ => None,
    }
}

/// One event of a `text/event-stream`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Said {
    event: String,
    data: String,
    id: Option<String>,
}

/// Reads a `text/event-stream` as it arrives, cut anywhere.
#[derive(Default)]
struct Parser {
    line: Vec<u8>,
    said: Said,
    has_data: bool,
}

/// No event is longer; what is, is something else.
const LONGEST: usize = 16 * 1024 * 1024;

impl Parser {
    /// Hands each event that is complete to `each`. False when this is not
    /// what it should be.
    fn take(&mut self, piece: &[u8], mut each: impl FnMut(Said)) -> bool {
        let mut rest = piece;
        while let Some(at) = rest.iter().position(|b| *b == b'\n') {
            self.line.extend_from_slice(&rest[..at]);
            rest = &rest[at + 1..];
            let line = std::mem::take(&mut self.line);
            let line = line.strip_suffix(b"\r").unwrap_or(&line);
            let Ok(line) = std::str::from_utf8(line) else {
                return false;
            };
            if line.is_empty() {
                let said = std::mem::take(&mut self.said);
                if std::mem::take(&mut self.has_data) {
                    each(said);
                }
            } else {
                self.field(line);
            }
        }
        self.line.extend_from_slice(rest);
        self.line.len() + self.said.data.len() <= LONGEST
    }

    fn field(&mut self, line: &str) {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "event" => value.clone_into(&mut self.said.event),
            "data" => {
                if std::mem::replace(&mut self.has_data, true) {
                    self.said.data.push('\n');
                }
                self.said.data.push_str(value);
            }
            "id" if !value.is_empty() && !value.contains('\0') => {
                self.said.id = Some(value.to_owned());
            }
            // A comment begins with the colon.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(event: &str, data: &str, id: Option<&str>) -> Said {
        Said {
            event: event.into(),
            data: data.into(),
            id: id.map(Into::into),
        }
    }

    #[test]
    fn events_are_read_however_they_are_cut() {
        let text = "id: e.1\nevent: hello\ndata: {\"a\":\"ü\"}\n\n:\n\n: still here\n\n\
                    id: e.2\r\nevent: engine\r\ndata: one\r\ndata:two\r\ndata\r\n\r\n\
                    event: nothing\n\ndata: x\n\nid: e.3\nevent: late\ndata: not yet";
        let expected = vec![
            said("hello", "{\"a\":\"ü\"}", Some("e.1")),
            said("engine", "one\ntwo\n", Some("e.2")),
            said("", "x", None),
        ];
        for size in [1, 2, 3, 7, 1000] {
            let mut parser = Parser::default();
            let mut heard = Vec::new();
            for piece in text.as_bytes().chunks(size) {
                assert!(parser.take(piece, |s| heard.push(s)));
            }
            assert_eq!(heard, expected, "in pieces of {size}");
        }
    }

    #[test]
    fn what_is_no_event_stream_ends() {
        let mut parser = Parser::default();
        assert!(!parser.take(b"data: \xff\xfe\n", |_| panic!()));
        let mut parser = Parser::default();
        let megabyte = vec![b'x'; 1024 * 1024];
        assert!((0..20).any(|_| !parser.take(&megabyte, |_| panic!())));
    }
}
