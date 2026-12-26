use std::error::Error as _;
use std::time::Duration;

use envelope_model::CallError;
use reqwest::header::RETRY_AFTER;
use reqwest::{Response, StatusCode};
use serde::Deserialize;
use serde::ser::{Serialize, SerializeStruct, Serializer};

/// Why something asked of the server failed. As JSON it is what a command's
/// error is, with `unsent` beside it when the server did not answer the
/// command: by that the interface knows our server from a mail server that the
/// engine there could not reach (src/lib/api/cache.ts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// One of [`CallError`]'s, or of the server's routes: `network` (no
    /// answer), `unsure` (none for as long as the server would have known
    /// whether it did this), `signedOut`, `forbidden`, `tooMany`, `tooLarge`.
    pub kind: String,
    /// The server surely did nothing of it: asking again does nothing twice.
    pub unsent: bool,
    /// The file it is about, by its name, when it is too large to be sent.
    pub file: Option<String>,
    /// What the command itself answered.
    pub(crate) answered: bool,
    /// How long the server said to wait.
    pub(crate) wait: Option<Duration>,
}

pub type Result<T, E = Failure> = std::result::Result<T, E>;

const UNREACHABLE: &str = "Envelope is not reachable right now. Try again in a moment.";

impl Failure {
    pub fn new(kind: &str, message: impl Into<String>) -> Failure {
        Failure {
            message: message.into(),
            kind: kind.into(),
            unsent: false,
            file: None,
            answered: false,
            wait: None,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Failure {
        Failure {
            unsent: true,
            ..Failure::new("invalid", message)
        }
    }

    /// No answer. Whether the server did what it was asked nobody knows,
    /// unless it was not asked at all (`unsent`).
    pub(crate) fn unreachable(unsent: bool) -> Failure {
        Failure {
            unsent,
            ..Failure::new("network", UNREACHABLE)
        }
    }

    /// Something may have been changed, and nobody will know.
    pub(crate) fn unsure() -> Failure {
        Failure::new(
            "unsure",
            "Envelope could not be reached to find out whether this was done.",
        )
    }

    pub(crate) fn signed_out() -> Failure {
        Failure {
            unsent: true,
            ..Failure::new("signedOut", "Sign in to continue.")
        }
    }

    /// No answer from the server: the network, or the server for a moment.
    /// Not a command's answer that it did not reach a mail server.
    pub fn is_network(&self) -> bool {
        self.kind == "network" && !self.answered
    }

    pub fn is_signed_out(&self) -> bool {
        self.kind == "signedOut"
    }

    /// Whether the same may go well in a moment.
    pub(crate) fn passes(&self) -> bool {
        self.is_network() || self.kind == "tooMany"
    }

    /// The error of an answer that is not a good one.
    pub(crate) async fn of(response: Response) -> Failure {
        #[derive(Deserialize)]
        struct Said {
            message: String,
            kind: String,
        }
        let status = response.status();
        let wait = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.trim().parse().ok())
            .map(|seconds: u64| Duration::from_secs(seconds.min(600)));
        let said: Option<Said> = match short_text(response).await {
            Some(text) => serde_json::from_str(&text).ok(),
            None => None,
        };
        let ours = said.is_some();
        // Our server says 503 before it does anything. A proxy says that and
        // the others when it got no answer, and cannot know.
        if matches!(status.as_u16(), 502 | 503 | 504 | 520..=530) {
            return Failure {
                wait,
                ..Failure::unreachable(ours && status == StatusCode::SERVICE_UNAVAILABLE)
            };
        }
        let (message, kind) = match said {
            Some(said) => (said.message, said.kind),
            None => (
                format!("Envelope's server answered with an error ({status})."),
                "error".into(),
            ),
        };
        Failure {
            unsent: matches!(
                status,
                StatusCode::UNAUTHORIZED | StatusCode::TOO_MANY_REQUESTS
            ),
            wait,
            ..Failure::new(&kind, message)
        }
    }
}

impl Serialize for Failure {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let fields = 2 + usize::from(!self.answered) + usize::from(self.file.is_some());
        let mut out = serializer.serialize_struct("Failure", fields)?;
        out.serialize_field("message", &self.message)?;
        out.serialize_field("kind", &self.kind)?;
        if !self.answered {
            out.serialize_field("unsent", &self.unsent)?;
        }
        if let Some(file) = &self.file {
            out.serialize_field("file", file)?;
        }
        out.end()
    }
}

/// The text of a short answer; errors are.
async fn short_text(mut response: Response) -> Option<String> {
    const MOST: usize = 64 * 1024;
    let mut text = Vec::new();
    let read = async {
        while let Some(chunk) = response.chunk().await.ok()? {
            text.extend_from_slice(&chunk);
            if text.len() > MOST {
                return None;
            }
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .ok()??;
    String::from_utf8(text).ok()
}

impl From<reqwest::Error> for Failure {
    fn from(e: reqwest::Error) -> Failure {
        if e.is_builder() {
            return Failure::new("error", format!("This cannot be asked: {e}"));
        }
        tracing::debug!(why = why(&e), "no answer from Envelope's server");
        Failure::unreachable(e.is_connect())
    }
}

/// The last word of an error on what went wrong.
pub(crate) fn why(e: &reqwest::Error) -> String {
    let mut cause = e.source();
    let mut last = e.to_string();
    while let Some(e) = cause {
        last = e.to_string();
        cause = e.source();
    }
    last
}

impl From<Failure> for CallError {
    fn from(failure: Failure) -> CallError {
        CallError {
            message: failure.message,
            kind: failure.kind,
        }
    }
}

/// What a command answered.
impl From<CallError> for Failure {
    fn from(e: CallError) -> Failure {
        Failure {
            answered: true,
            ..Failure::new(&e.kind, e.message)
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}
