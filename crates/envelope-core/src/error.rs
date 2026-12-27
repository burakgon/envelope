use envelope_model::CallError;

/// Errors produced by the engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("{0}")]
    Imap(#[from] envelope_imap::Error),
    #[error("sending failed: {0}")]
    Smtp(String),
    /// A message was handed to the server, but the answer got lost: it may
    /// have gone out. Sending it again could be the second time.
    #[error("{0}")]
    MaybeSent(String),
    #[error("{0}")]
    Auth(String),
    /// The sign-in that calendars and contacts have of their own was refused,
    /// while the one of the mail may be fine.
    #[error("{0}")]
    CalendarAuth(String),
    /// Somebody may not open a mailbox that is meant to be shared with them:
    /// only an administrator can change that.
    #[error("{0}")]
    NotShared(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    /// An OpenPGP secret key (fingerprint) needs its passphrase.
    #[error("Your OpenPGP key is protected by a passphrase. Unlock it to continue.")]
    Locked(String),
    /// The password of a certificate file (PKCS #12) is wrong.
    #[error("Wrong password")]
    BadPassword,
    /// The passphrase does not unlock an OpenPGP secret key.
    #[error("Wrong passphrase")]
    BadPassphrase,
    #[error("{0}")]
    Other(String),
    #[error("invalid data: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    /// The engine was closed ([`crate::Engine::close`]) while this was asked for.
    #[error("Envelope is closing. Try again in a moment.")]
    Closed,
    /// It is done here, but not yet stored where it outlives this machine
    /// ([`crate::Durable`]).
    #[error("{0}")]
    NotStored(&'static str),
    /// A mailbox on a server has reached its size ([`crate::DbOptions::max_size`]).
    #[error("Your mailbox on the server is full. Delete some mail in Envelope to make room.")]
    Full,
}

impl Error {
    /// Whether the error is caused by rejected credentials.
    pub fn is_auth(&self) -> bool {
        match self {
            Error::Auth(_) => true,
            Error::Imap(e) => e.is_auth(),
            _ => false,
        }
    }

    /// Whether the mail server wants to be left alone for a while.
    pub fn is_not_now(&self) -> bool {
        matches!(self, Error::Imap(e) if e.is_not_now())
    }

    /// Whether the operation may succeed if retried later (network trouble).
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Imap(e) => e.is_transient(),
            Error::Network(_) | Error::Closed => true,
            _ => false,
        }
    }
}

impl From<envelope_pgp::Error> for Error {
    fn from(e: envelope_pgp::Error) -> Self {
        use envelope_pgp::Error as P;
        match e {
            P::Locked(fingerprint) => Error::Locked(fingerprint),
            P::BadPassphrase => Error::BadPassphrase,
            P::NoKey | P::Invalid(_) => Error::Invalid(e.to_string()),
            P::Pgp(m) => Error::Other(format!("OpenPGP: {m}")),
        }
    }
}

impl From<envelope_smime::Error> for Error {
    fn from(e: envelope_smime::Error) -> Self {
        use envelope_smime::Error as S;
        match e {
            S::BadPassword => Error::BadPassword,
            S::Invalid(_) | S::Unsupported(_) | S::NoKey => {
                Error::Invalid(sentence(&e.to_string()))
            }
            S::Crypto(m) => Error::Other(format!("S/MIME: {m}")),
        }
    }
}

/// A message starting with a capital letter.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::Network(e.to_string())
    }
}

impl From<envelope_net::BodyError> for Error {
    fn from(e: envelope_net::BodyError) -> Self {
        Error::Network(e.to_string())
    }
}

/// As the interface wants it.
impl From<Error> for CallError {
    fn from(e: Error) -> CallError {
        let kind = match &e {
            Error::Auth(_) => "auth",
            Error::CalendarAuth(_) => "calendarAuth",
            Error::NotShared(_) => "notShared",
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

pub type Result<T, E = Error> = std::result::Result<T, E>;
