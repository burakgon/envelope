use std::io;

/// Errors returned by the IMAP client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error: {0}")]
    Io(#[from] io::Error),
    #[error("TLS error: {0}")]
    Tls(String),
    #[error("connection timed out")]
    Timeout,
    #[error("connection closed by server")]
    Closed,
    #[error("server said goodbye: {0}")]
    Bye(String),
    #[error("authentication failed: {0}")]
    AuthFailed(String),
    /// The server is not to be asked anything for a while: there was too much
    /// at once (`[LIMIT]`), or something behind it is down (`[UNAVAILABLE]`).
    /// `text` is what it said. The interface knows this sentence.
    #[error(
        "The mail server wants a break, which can take an hour or more. Envelope goes on by itself after it."
    )]
    NotNow { command: String, text: String },
    /// The server answered a command with `NO`.
    #[error("{command} failed: {text}")]
    No { command: String, text: String },
    /// The server answered a command with `BAD`.
    #[error("{command} rejected by server: {text}")]
    Bad { command: String, text: String },
    #[error("protocol error: {0}")]
    Protocol(String),
    /// More than is held of one answer (`envelope_net::answer_limit`), or one
    /// that does not end. The rest of it stays unread, so the connection is of
    /// no more use.
    #[error("the server's answer is too large")]
    TooLarge,
    #[error("{0}")]
    NoRoom(envelope_net::NoRoom),
    #[error("server does not support {0}")]
    Unsupported(&'static str),
}

impl Error {
    /// What a server means that answers `NO` or `BAD` to a sign-in.
    pub(crate) fn no_entry(command: &str, text: String) -> Error {
        // RFC 5530. A server that says so has not looked at the password.
        let not_now = matches!(code(&text), Some("LIMIT" | "UNAVAILABLE" | "INUSE"));
        if not_now || too_fast(&text) || says(&text, "too many") {
            return Error::NotNow {
                command: command.to_string(),
                text,
            };
        }
        Error::AuthFailed(text)
    }

    /// The server answered another command with `NO`.
    pub(crate) fn no(command: &str, text: String) -> Error {
        let command = command.to_string();
        // Its codes say less here: `[LIMIT]` is also for a message with too
        // many flags, which it would refuse for ever.
        if too_fast(&text) {
            return Error::NotNow { command, text };
        }
        Error::No { command, text }
    }

    /// The response code of a refusal, such as `CANNOT`.
    pub fn code(&self) -> Option<&str> {
        match self {
            Error::No { text, .. } | Error::Bad { text, .. } => code(text),
            _ => None,
        }
    }

    /// Whether the server wants to be left alone for a while. The connection
    /// can still be good.
    pub fn is_not_now(&self) -> bool {
        matches!(self, Error::NotNow { .. })
    }

    /// Whether retrying on a fresh connection may succeed.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Error::Io(_)
                | Error::Timeout
                | Error::Closed
                | Error::Bye(_)
                | Error::Tls(_)
                | Error::NoRoom(_)
                | Error::NotNow { .. }
        )
    }

    /// Whether the error indicates rejected credentials.
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::AuthFailed(_))
    }
}

/// The response code an answer begins with: `LIMIT` of `[LIMIT] Too fast`.
fn code(text: &str) -> Option<&str> {
    let (code, _) = text.strip_prefix('[')?.split_once(']')?;
    code.split(' ').next()
}

fn says(text: &str, words: &str) -> bool {
    text.to_ascii_lowercase().contains(words)
}

/// "Rate limit hit", says Yahoo.
fn too_fast(text: &str) -> bool {
    says(text, "rate limit")
}

impl From<envelope_net::NoRoom> for Error {
    fn from(why: envelope_net::NoRoom) -> Self {
        match why {
            envelope_net::NoRoom::Endless => Error::TooLarge,
            why => Error::NoRoom(why),
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_is_no_wrong_password() {
        let entry = |text: &str| Error::no_entry("AUTHENTICATE", text.into());
        for text in [
            "[LIMIT] AUTHENTICATE Rate limit hit.",
            "[UNAVAILABLE] Temporary authentication failure.",
            "[INUSE] Mailbox is busy",
            "[ALERT] Too many simultaneous connections. (Failure)",
            "LOGIN Rate limit hit",
        ] {
            let e = entry(text);
            assert!(e.is_not_now() && e.is_transient() && !e.is_auth(), "{text}");
            assert!(!e.to_string().contains("LIMIT"), "{text}");
        }
        for text in [
            "[AUTHENTICATIONFAILED] Invalid credentials",
            "[AUTHORIZATIONFAILED] not for you",
            "LOGIN failed.",
            "",
            "[",
        ] {
            assert!(entry(text).is_auth(), "{text}");
        }

        let no = |text: &str| Error::no("UID", text.into());
        assert!(no("[LIMIT] UID FETCH Rate limit hit.").is_not_now());
        assert!(matches!(no("[LIMIT] Too many flags"), Error::No { .. }));
        assert!(!no("[CANNOT] UID FETCH Command is not supported").is_transient());
    }
}
