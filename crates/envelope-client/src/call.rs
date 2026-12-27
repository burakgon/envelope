//! What is asked of the server: the engine's commands, AI tasks, and the
//! routes about the account.

use std::time::Duration;

use envelope_model::CallError;
use futures::FutureExt;
use futures::future::{BoxFuture, ready};
use rand::RngExt;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_TYPE};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use tokio::time::Instant;

use crate::wire::Line;
use crate::{Client, Failure, Result};

/// What a command answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// JSON, as the interface gets it.
    pub json: String,
    /// The file it wrote, `<id>/<name>`, when it was asked for one
    /// ([`Client::download`]).
    pub download: Option<String>,
}

/// Whether a request may go out a second time when nobody knows what became
/// of the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Again {
    /// It does nothing twice, and is asked for while somebody waits.
    Always,
    /// The same, but once it may have been done it is asked for until that is
    /// known.
    UntilKnown,
    /// Only when the first surely did nothing.
    Unsent,
}

/// What the server knows a change by, however often it is asked for
/// (`Idempotency-Key`).
const KEY: &str = "idempotency-key";

/// Bodies take their time on slow lines: this many bytes a second at least.
const SLOW: u64 = 16 * 1024;

impl Client {
    /// Runs a command of the engine on the server, with its
    /// arguments as a JSON object. What it answered is passed on as it came.
    ///
    /// The server does a change once, however often it is asked for it. So
    /// when the answer gets lost it is asked for until it is known what became
    /// of it, or fails as `unsure`.
    pub async fn call(&self, command: &str, args: &str) -> Result<Reply> {
        self.call_as(command, args, None).await
    }

    /// The same for a change that whoever asks keeps until it is made, with
    /// the `key` they know it by. It fails when nobody would wait any longer,
    /// and can be asked for again with its key for nine minutes.
    pub async fn call_as(&self, command: &str, args: &str, key: Option<&str>) -> Result<Reply> {
        if command.is_empty() || !command.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(Failure::new(
                "unknown",
                format!("There is no command {command:?}."),
            ));
        }
        let args = match args.trim() {
            "" => "{}",
            args => args,
        };
        let (again, key) = match key {
            _ if envelope_model::only_reads(command) => (Again::Always, None),
            Some(key) => (Again::Always, Some(key.to_owned())),
            None => (Again::UntilKnown, Some(new_key())),
        };
        let url = self.server().url(&format!("/api/call/{command}"));
        let pause = self.pace().pause;
        let text = self
            .ask(
                again,
                args.len() as u64,
                |http| {
                    let mut request = json(http.post(&url), args);
                    if let Some(key) = &key {
                        request = request.header(KEY, key);
                    }
                    ready(Ok(request)).boxed()
                },
                |response, _| whole(response, pause).boxed(),
            )
            .await?;
        answer(text)
    }

    /// Runs an AI task (`AiTask` as JSON). Its events arrive in `hear` as they
    /// are written. Dropping the future cancels the run.
    pub async fn ai_run(&self, task: &str, hear: impl Fn(Box<RawValue>) + Send) -> Result<String> {
        #[derive(Deserialize)]
        struct Said {
            event: Option<Box<RawValue>>,
            ok: Option<String>,
            err: Option<CallError>,
        }
        let body = format!("{{\"task\":{task}}}");
        let url = self.server().url("/api/ai/run");
        let (response, line) = self
            .ask(
                Again::Unsent,
                body.len() as u64,
                |http| {
                    // Compressed, a word would wait for the next ones.
                    let request = http.post(&url).header(ACCEPT_ENCODING, "identity");
                    ready(Ok(json(request, &body))).boxed()
                },
                |response, line| ready(Ok((response, line))).boxed(),
            )
            .await?;
        let mut lines = Lines::new(response, line, self.pace().pause);
        while let Some(text) = lines.next().await? {
            let Ok(said) = serde_json::from_str::<Said>(&text) else {
                tracing::warn!("a line of an AI run makes no sense");
                continue;
            };
            if let Some(event) = said.event {
                hear(event);
            } else if let Some(text) = said.ok {
                return Ok(text);
            } else if let Some(e) = said.err {
                return Err(e.into());
            }
        }
        // It broke off before the end.
        Err(Failure::unreachable(false))
    }

    /// Asks one of the server's own routes about the account (`/api/devices`
    /// and the like), JSON both ways. An answer without a body is `null`.
    pub async fn request(&self, method: &str, path: &str, body: Option<&str>) -> Result<String> {
        let method = Method::from_bytes(method.as_bytes())
            .map_err(|_| Failure::invalid(format!("There is no method {method:?}.")))?;
        if !path.starts_with("/api/") || path.contains("..") {
            return Err(Failure::invalid(format!("There is no route {path:?}.")));
        }
        let again = if method == Method::GET {
            Again::Always
        } else {
            Again::Unsent
        };
        let url = self.server().url(path);
        let pause = self.pace().pause;
        let text = self
            .ask(
                again,
                body.map_or(0, str::len) as u64,
                |http| {
                    let request = http.request(method.clone(), &url);
                    let request = match body {
                        Some(body) => json(request, body),
                        None => request,
                    };
                    ready(Ok(request)).boxed()
                },
                |response, _| {
                    if response.status() == StatusCode::NO_CONTENT {
                        return ready(Ok("null".to_owned())).boxed();
                    }
                    whole(response, pause).boxed()
                },
            )
            .await?;
        match text.trim() {
            "" => Ok("null".into()),
            trimmed if serde_json::from_str::<&RawValue>(trimmed).is_ok() => Ok(text),
            _ => Err(not_ours()),
        }
    }

    /// Sends a request and reads its answer, with the session's token, and
    /// again where that does nothing twice: once at least, and for as long as
    /// a person has patience, or the server remembers what it did.
    ///
    /// `size`: of the body, for how long sending it may take. `read` gets
    /// good answers only.
    pub(crate) async fn ask<'a, T>(
        &self,
        again: Again,
        size: u64,
        build: impl Fn(reqwest::Client) -> BoxFuture<'a, Result<RequestBuilder>> + Send + Sync,
        read: impl Fn(Response, Line) -> BoxFuture<'a, Result<T>> + Send + Sync,
    ) -> Result<T> {
        self.mind_sleep();
        let limit = self.pace().answer + Duration::from_secs(size / SLOW);
        let began = Instant::now();
        let mut refused = None;
        let mut tries = 0;
        // Since when it may have been done.
        let mut unsure: Option<Instant> = None;
        let mut told = false;
        loop {
            let tokens = self.session().tokens(refused.as_deref()).await?;
            let mut line = self.wire().line();
            let request = build(line.http.clone()).await?;
            let request = request.bearer_auth(&tokens.access);
            let handed = line.clone();
            let exchange = async {
                let response = tokio::time::timeout(limit, request.send())
                    .await
                    .map_err(|_| Failure::unreachable(false))??;
                // "Not modified" is what was hoped for by who asks like that.
                if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
                    read(response, handed).await
                } else {
                    Err(Failure::of(response).await)
                }
            };
            let result = tokio::select! {
                result = exchange => result,
                () = line.lost() => Err(Failure::unreachable(false)),
            };
            let mut failure = match result {
                Ok(value) => {
                    self.reached();
                    return Ok(value);
                }
                Err(failure) => failure,
            };
            if !failure.is_network() {
                self.reached();
            }
            if failure.is_signed_out() {
                if refused.is_none() {
                    refused = Some(tokens);
                    continue;
                }
                // Tokens it gave a moment ago. That ends no session: only a
                // renewal that is refused does.
                tracing::warn!("the server does not take the tokens it has just given");
                failure = Failure::unreachable(true);
            }
            if failure.is_network() && !failure.unsent {
                unsure.get_or_insert_with(Instant::now);
            }
            let safe = failure.unsent || again != Again::Unsent;
            let wait = self
                .pace()
                .wait(tries)
                .max(failure.wait.unwrap_or_default());
            let waited_for = (tries == 0 || began.elapsed() + wait < self.pace().patience)
                && wait <= self.pace().patience
                && !self.away_for_long();
            let remembered = match unsure {
                Some(since) if again == Again::UntilKnown => {
                    since.elapsed() + wait < self.pace().remembered
                }
                _ => false,
            };
            let over = !failure.passes() || !safe || !(waited_for || remembered);
            if (over || !waited_for) && failure.is_network() && !told {
                told = true;
                self.not_reached();
            }
            if over {
                if unsure.is_some() {
                    // Not even when the last try did not get out.
                    failure.unsent = false;
                    if again == Again::UntilKnown && failure.passes() {
                        return Err(Failure::unsure());
                    }
                }
                return Err(failure);
            }
            tries += 1;
            tracing::debug!(tries, "asking again");
            self.rest(wait).await;
        }
    }
}

fn new_key() -> String {
    format!("{:032x}", rand::rng().random::<u128>())
}

fn json(request: RequestBuilder, body: &str) -> RequestBuilder {
    request
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_owned())
}

/// What comes from somewhere on the way, not from our server: as good as no
/// answer.
fn not_ours() -> Failure {
    tracing::warn!("an answer that is not from Envelope's server");
    Failure::unreachable(false)
}

/// The next piece of an answer; `None` at its end.
pub(crate) async fn piece(
    response: &mut Response,
    pause: Duration,
) -> Result<Option<bytes::Bytes>> {
    match tokio::time::timeout(pause, response.chunk()).await {
        Ok(piece) => Ok(piece?),
        Err(_) => Err(Failure::unreachable(false)),
    }
}

/// The text of an answer. A slow command sends spaces until it is done.
async fn whole(mut response: Response, pause: Duration) -> Result<String> {
    let size = response.content_length().unwrap_or(0).min(64 * 1024 * 1024);
    let mut all = Vec::with_capacity(size as usize);
    while let Some(piece) = piece(&mut response, pause).await? {
        all.extend_from_slice(&piece);
    }
    String::from_utf8(all).map_err(|_| not_ours())
}

/// Takes `{"ok":…}`, `{"ok":…,"download":"…"}` or `{"err":…}` apart, without
/// reading what is in `ok`: it can be megabytes, and the interface reads it.
fn answer(mut text: String) -> Result<Reply> {
    #[derive(Deserialize)]
    struct Answer<'a> {
        /// `null` is an answer too.
        #[serde(borrow, default, deserialize_with = "there")]
        ok: Option<&'a RawValue>,
        err: Option<CallError>,
        download: Option<String>,
    }
    fn there<'de: 'a, 'a, D: Deserializer<'de>>(d: D) -> Result<Option<&'a RawValue>, D::Error> {
        <&RawValue>::deserialize(d).map(Some)
    }
    let (from, to, download) = match serde_json::from_str::<Answer>(&text) {
        Ok(Answer { err: Some(e), .. }) => return Err(e.into()),
        Ok(Answer {
            ok: Some(ok),
            download,
            ..
        }) => {
            let from = ok.get().as_ptr() as usize - text.as_ptr() as usize;
            (from, from + ok.get().len(), download)
        }
        _ => return Err(not_ours()),
    };
    text.truncate(to);
    text.drain(..from);
    Ok(Reply {
        json: text,
        download,
    })
}

/// The lines of an answer as they arrive. Blank ones only say that somebody
/// is still there.
struct Lines {
    response: Response,
    line: Line,
    pause: Duration,
    rest: Vec<u8>,
    /// Up to where `rest` was searched.
    seen: usize,
    over: bool,
}

impl Lines {
    fn new(response: Response, line: Line, pause: Duration) -> Lines {
        Lines {
            response,
            line,
            pause,
            rest: Vec::new(),
            seen: 0,
            over: false,
        }
    }

    async fn next(&mut self) -> Result<Option<String>> {
        loop {
            while let Some(at) = self.rest[self.seen..].iter().position(|b| *b == b'\n') {
                let end = self.seen + at;
                let line: Vec<u8> = self.rest.drain(..=end).collect();
                self.seen = 0;
                if let Some(line) = said(&line)? {
                    return Ok(Some(line));
                }
            }
            self.seen = self.rest.len();
            if self.over {
                return said(&std::mem::take(&mut self.rest));
            }
            let piece = tokio::select! {
                piece = piece(&mut self.response, self.pause) => piece?,
                () = self.line.lost() => return Err(Failure::unreachable(false)),
            };
            match piece {
                Some(piece) => self.rest.extend_from_slice(&piece),
                None => self.over = true,
            }
        }
    }
}

fn said(line: &[u8]) -> Result<Option<String>> {
    let text = std::str::from_utf8(line).map_err(|_| not_ours())?.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_passed_on_as_they_came() {
        let ok = |text: &str| answer(text.to_owned()).unwrap();
        // Spaces first, as a slow command has them; numbers and order stay.
        let reply = ok("    {\"ok\":{\"b\":1.50, \"a\":[12345678901234567890]}}");
        assert_eq!(reply.json, "{\"b\":1.50, \"a\":[12345678901234567890]}");
        assert_eq!(reply.download, None);
        assert_eq!(ok("{\"ok\":null}").json, "null");
        assert_eq!(ok(" {\"ok\": \"ü\" }").json, "\"ü\"");
        let reply = ok("{\"ok\":3,\"download\":\"a1/plan%20b.pdf\"}");
        assert_eq!(
            (reply.json.as_str(), reply.download.as_deref()),
            ("3", Some("a1/plan%20b.pdf"))
        );
        let e = answer("{\"err\":{\"message\":\"No.\",\"kind\":\"invalid\"}}".into()).unwrap_err();
        assert_eq!((e.message.as_str(), e.kind.as_str()), ("No.", "invalid"));
        // Broken off, or somebody else's page.
        for not in [
            "",
            "   ",
            "{\"ok\":",
            "{}",
            "<html>",
            "[1]",
            "{\"ok\":1} {\"ok\":2}",
        ] {
            assert!(answer(not.into()).unwrap_err().is_network(), "{not:?}");
        }
    }
}
