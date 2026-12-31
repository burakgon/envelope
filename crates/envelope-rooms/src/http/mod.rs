//! The routes of a mailbox (ROUTES.md has them exactly). All of them are for
//! the person, never for an agent; the buttons of a notification bring their
//! own word for it.

mod agents;
mod ai;
mod answer;
mod body;
mod call;
mod connect;
mod events;
mod files;
mod push;

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Query};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use envelope_cloud::{Error, Via, Who};
use http::request::Parts;
use http::{HeaderValue, Method, StatusCode, header};
use serde::de::DeserializeOwned;

use crate::limits::{self, Permit};
use crate::rooms::{Inner, Person};

const EVENTS: &str = "/api/events";

pub(crate) fn router(inner: Arc<Inner>) -> Router {
    Router::new()
        .route("/api/call", post(call::many))
        .route("/api/call/{command}", post(call::one))
        .route(EVENTS, get(events::listen))
        .route("/api/presence", post(events::presence))
        .route("/api/files", post(files::upload))
        .route("/api/files/{id}/{name}", get(files::made))
        .route("/api/attachments/{id}", get(files::attachment))
        .route("/api/inline/{message}/{cid}", get(files::inline))
        .route("/api/ai/run", post(ai::run))
        .route(
            "/api/connect/{provider}",
            get(connect::stands).post(connect::begin),
        )
        .route("/connect/callback", get(connect::callback))
        .route("/api/agents/log", get(agents::log))
        .route("/api/push/key", get(push::key))
        .route("/api/push", post(push::add).delete(push::remove))
        .route("/api/push/act/{button}", post(push::act))
        // Each route reads its body itself, once it is known who sends it, and
        // knows how much it takes. This is for one that would forget it.
        .layer(DefaultBodyLimit::max(limits::BODY))
        .with_state(inner)
}

/// Why a request was not answered.
#[derive(Debug)]
pub(crate) enum Refused {
    Because(Error),
    TooLarge(&'static str),
    /// The disk is nearly full.
    NoRoom,
}

/// What people read then, also from a command.
const NO_ROOM: &str = "Envelope has no room for files right now. Try again later.";

impl From<Error> for Refused {
    fn from(e: Error) -> Refused {
        Refused::Because(e)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let refused = |status, message, kind| {
            let why = serde_json::json!({ "message": message, "kind": kind });
            (status, axum::Json(why)).into_response()
        };
        match self {
            Refused::TooLarge(message) => {
                refused(StatusCode::PAYLOAD_TOO_LARGE, message, "tooLarge")
            }
            Refused::NoRoom => refused(StatusCode::INSUFFICIENT_STORAGE, NO_ROOM, "noRoom"),
            Refused::Because(e) => {
                let full = matches!(&e, Error::Unavailable(why) if why == crate::rooms::FULL);
                let mut response = e.into_response();
                let soon = match response.status() {
                    _ if full => "30",
                    StatusCode::TOO_MANY_REQUESTS => "1",
                    StatusCode::SERVICE_UNAVAILABLE => "3",
                    _ => return response,
                };
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static(soon));
                response
            }
        }
    }
}

/// The person a request is from.
pub(crate) struct Caller {
    pub who: Who,
    pub person: Arc<Person>,
    /// A place among their requests, which goes with the answer.
    pub request: Permit,
}

/// The person that looks at a file or picture. With many of these at once each
/// waits for its turn, where any other request would be refused.
pub(crate) struct Viewer {
    pub who: Who,
    pub turn: (Permit, Permit),
}

async fn person(parts: &Parts, inner: &Inner) -> Result<(Who, Arc<Person>), Refused> {
    let who = inner
        .directory
        .who(&parts.headers)
        .await?
        .ok_or(Error::SignedOut)?;
    if !who.is_person() {
        return Err(Error::Forbidden("Agents reach a mailbox at /mcp.".into()).into());
    }
    if matches!(who.via, Via::Browser(_)) && !same_origin(inner, parts) {
        return Err(Error::Forbidden("This request came from another site.".into()).into());
    }
    let person = inner.person(who.user);
    Ok((who, person))
}

impl FromRequestParts<Arc<Inner>> for Caller {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, inner: &Arc<Inner>) -> Result<Caller, Refused> {
        let (who, person) = person(parts, inner).await?;
        Ok(Caller {
            request: person.limits.request()?,
            who,
            person,
        })
    }
}

impl FromRequestParts<Arc<Inner>> for Viewer {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, inner: &Arc<Inner>) -> Result<Viewer, Refused> {
        let (who, person) = person(parts, inner).await?;
        Ok(Viewer {
            turn: person.limits.file_out().await?,
            who,
        })
    }
}

/// What stands behind the `?` of an address.
struct Asked<T>(T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Asked<T> {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Asked<T>, Refused> {
        Query::try_from_uri(&parts.uri)
            .map(|Query(asked)| Asked(asked))
            .map_err(|e| Error::Invalid(format!("This request is not understood: {e}")).into())
    }
}

/// Whether a request that a browser sent the person's cookie with is one of
/// our own pages'. Reading is safe: no other site gets to see the answer.
/// Listening is not quite reading, as it sets the time zone, and a link from
/// elsewhere could do it.
fn same_origin(inner: &Inner, parts: &Parts) -> bool {
    let reads = matches!(parts.method, Method::GET | Method::HEAD);
    if reads && parts.uri.path() != EVENTS {
        return true;
    }
    if let Some(site) = parts.headers.get("sec-fetch-site") {
        return site == "same-origin";
    }
    let ours = inner.config.public_url.origin().ascii_serialization();
    match parts.headers.get(header::ORIGIN) {
        Some(origin) => origin.as_bytes() == ours.as_bytes(),
        // Browsers do not say it when a page reads from its own server.
        None => reads,
    }
}
