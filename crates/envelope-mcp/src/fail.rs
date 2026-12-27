use envelope_cloud::{Scope, Scopes};
use rmcp::model::InputRequiredResult;

/// Why a tool did not do what it was asked.
#[derive(Debug)]
pub enum Fail {
    /// Something the agent can do something about, in words for it.
    Told(String),
    /// The grant lacks these: the client is asked to get them (403).
    Scopes(Scopes),
    /// The person has to answer first.
    Ask(Box<InputRequiredResult>),
    /// Ours. Logged, and not told.
    Internal(String),
}

pub type Result<T, E = Fail> = std::result::Result<T, E>;

/// Shorthand for [`Fail::Told`].
pub fn told<T>(why: impl Into<String>) -> Result<T> {
    Err(Fail::Told(why.into()))
}

impl From<Scope> for Fail {
    fn from(scope: Scope) -> Fail {
        Fail::Scopes([scope].into_iter().collect())
    }
}

impl From<envelope_core::Error> for Fail {
    fn from(e: envelope_core::Error) -> Fail {
        use envelope_core::Error as E;
        match e {
            // What is asked for was looked up before: it went meanwhile.
            E::NotFound(_) => Fail::Told("That is not there any more.".into()),
            E::Invalid(why) => Fail::Told(why),
            E::Locked(_) | E::BadPassphrase => Fail::Told(
                "This needs an encryption key that is locked. The person can unlock it in Envelope."
                    .into(),
            ),
            e if e.is_auth() => Fail::Told(
                "The account's server refused the sign-in. The person has to sign in to it again in Envelope."
                    .into(),
            ),
            e if e.is_not_now() => Fail::Told(
                "The account's server wants to be left alone for some minutes, because it was asked too much. Try again later."
                    .into(),
            ),
            e if e.is_transient() => {
                tracing::info!("an account's server did not answer: {e}");
                Fail::Told("The account's server can't be reached. Try again in a moment.".into())
            }
            // The server's words help nobody but the person it belongs to.
            E::Imap(_) | E::Smtp(_) => {
                tracing::info!("an account's server refused: {e}");
                Fail::Told("The account's server refused this.".into())
            }
            e => Fail::Internal(e.to_string()),
        }
    }
}

impl From<envelope_cloud::Error> for Fail {
    fn from(e: envelope_cloud::Error) -> Fail {
        use envelope_cloud::Error as E;
        match e {
            E::Internal(why) => Fail::Internal(why),
            e => Fail::Told(e.to_string()),
        }
    }
}
