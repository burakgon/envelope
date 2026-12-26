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
        )
    }

    /// Whether the error indicates rejected credentials.
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::AuthFailed(_))
    }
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
