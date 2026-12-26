use axum::Json;
use axum::response::{IntoResponse, Response};
use http::StatusCode;

/// Why a request to Envelope Cloud failed: a status, and what the interface
/// gets as `{"message","kind"}`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Sign in to continue.")]
    SignedOut,
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("Too many attempts. Wait a little and try again.")]
    TooMany,
    /// Something Envelope Cloud needs does not answer; trying again may help.
    #[error("Envelope is not reachable right now. Try again in a moment.")]
    Unavailable(String),
    /// A bug or a broken setup. The text is logged, never sent.
    #[error("Something went wrong.")]
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn internal(e: impl std::fmt::Display) -> Error {
        Error::Internal(e.to_string())
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Error::SignedOut => StatusCode::UNAUTHORIZED,
            Error::Forbidden(_) => StatusCode::FORBIDDEN,
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::TooMany => StatusCode::TOO_MANY_REQUESTS,
            Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Error::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Error::SignedOut => "signedOut",
            Error::Forbidden(_) => "forbidden",
            Error::NotFound(_) => "notFound",
            Error::Invalid(_) => "invalid",
            Error::TooMany => "tooMany",
            Error::Unavailable(_) => "network",
            Error::Internal(_) => "error",
        }
    }
}

impl From<envelope_core::Error> for Error {
    fn from(e: envelope_core::Error) -> Error {
        use envelope_core::Error as E;
        match e {
            E::NotFound(what) => Error::NotFound(what),
            E::Invalid(why) => Error::Invalid(why),
            // Nothing broke, and the person can do something about it.
            E::Full => Error::Invalid(e.to_string()),
            // The mailbox opens again, and the store answers again.
            E::Closed | E::NotStored(_) => Error::Unavailable(e.to_string()),
            other => Error::Internal(other.to_string()),
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        match &self {
            Error::Internal(why) => tracing::error!(why, "request failed"),
            Error::Unavailable(why) => tracing::warn!(why, "a dependency is unavailable"),
            _ => {}
        }
        let body = serde_json::json!({ "message": self.to_string(), "kind": self.kind() });
        (self.status(), Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use envelope_core::Error as Core;

    #[test]
    fn what_passes_by_itself_may_be_tried_again() {
        for e in [Core::Closed, Core::NotStored("Not stored yet.")] {
            let e = Error::from(e);
            assert_eq!((e.status().as_u16(), e.kind()), (503, "network"));
        }
        let e = Error::from(Core::Other("a table is missing".into()));
        assert_eq!((e.status().as_u16(), e.kind()), (500, "error"));
        // The reason is for the log, not for people.
        assert_eq!(e.to_string(), "Something went wrong.");
    }

    #[test]
    fn a_full_mailbox_is_no_failure_of_ours() {
        let e = Error::from(Core::Full);
        assert_eq!((e.status().as_u16(), e.kind()), (400, "invalid"));
        assert_eq!(e.to_string(), Core::Full.to_string());
    }
}
