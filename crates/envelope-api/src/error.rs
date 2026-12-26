use envelope_core::Error;
use serde::{Deserialize, Serialize};

/// Why a command failed, as the interface wants it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CallError {
    pub message: String,
    /// `auth`, `notFound`, `invalid`, `locked`, `badPassword`,
    /// `badPassphrase`, `network`, `cancelled`, `unknown` (no such command)
    /// or `error`.
    pub kind: String,
}

impl CallError {
    pub fn new(kind: &str, message: impl Into<String>) -> CallError {
        CallError {
            message: message.into(),
            kind: kind.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> CallError {
        CallError::new("invalid", message)
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CallError {}

impl From<Error> for CallError {
    fn from(e: Error) -> CallError {
        let kind = match &e {
            Error::Auth(_) => "auth",
            Error::NotFound(_) => "notFound",
            // `Full`: nothing broke, and the person can do something about it.
            Error::Invalid(_) | Error::Full => "invalid",
            Error::Locked(_) => "locked",
            Error::BadPassword => "badPassword",
            Error::BadPassphrase => "badPassphrase",
            // Done here, but the store cannot be reached to make sure of it.
            Error::Network(_) | Error::NotStored(_) => "network",
            Error::Imap(i) if i.is_auth() => "auth",
            // The network is fine, and trying again at once is no use.
            Error::Imap(i) if i.is_not_now() => "error",
            Error::Imap(i) if i.is_transient() => "network",
            _ => "error",
        };
        CallError::new(kind, shown(&e))
    }
}

impl From<String> for CallError {
    fn from(message: String) -> CallError {
        CallError::new("error", message)
    }
}

/// The error as shown to people: sentences written for them as they are,
/// short technical details with a readable label.
fn shown(e: &Error) -> String {
    match e {
        Error::NotFound(m) | Error::Network(m) if m.ends_with('.') && m.contains(' ') => m.clone(),
        Error::NotFound(m) => format!("Not found: {m}"),
        Error::Network(m) => format!("Network error: {m}"),
        other => other.to_string(),
    }
}
