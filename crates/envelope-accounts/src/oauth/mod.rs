//! The authorization server (OAuth 2.1) for AI agents, which find it through
//! the MCP server's metadata, and for Envelope's own desktop app.
//!
//! Every client is a public one: it proves with PKCE that it is who asked,
//! and the person decides what it gets. Codes and tokens are random and mean
//! something to our database only.

mod authorize;
mod clients;
mod token;

use axum::Router;
use axum::body::Bytes;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use envelope_cloud::{Scope, Scopes};
use http::Method;
use http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HeaderName};
use serde_json::{Value, json};
use tower_http::cors::{Any, CorsLayer};

pub use clients::Documents;
pub use token::replaced;

use crate::Accounts;

/// For the consent page: with the session's cookie.
pub fn our_routes() -> Router<Accounts> {
    Router::new()
        .route("/api/oauth/request", get(authorize::request))
        .route("/api/oauth/decision", post(authorize::decision))
}

/// For clients, wherever they run: without cookies, and open to scripts of
/// other sites.
pub fn open_routes(accounts: &Accounts) -> Router<Accounts> {
    let resource = fixed(&protected_resource(&accounts.origin, &accounts.resource));
    let server = fixed(&authorization_server(&accounts.origin));
    Router::new()
        .route("/oauth/token", post(token::token))
        .route("/oauth/register", post(clients::register))
        .route("/oauth/revoke", post(token::revoke))
        .route(
            "/.well-known/oauth-protected-resource",
            get(resource.clone()),
        )
        .route("/.well-known/oauth-protected-resource/mcp", get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET, Method::POST])
                .allow_headers([
                    AUTHORIZATION,
                    CONTENT_TYPE,
                    HeaderName::from_static("mcp-protocol-version"),
                ])
                .max_age(std::time::Duration::from_secs(24 * 60 * 60)),
        )
}

/// A handler that always answers the same document.
fn fixed(
    document: &Value,
) -> impl Fn() -> std::future::Ready<axum::response::Response> + Clone + Send + Sync + 'static {
    let body = Bytes::from(document.to_string());
    move || {
        std::future::ready(
            (
                [
                    (CONTENT_TYPE, "application/json"),
                    (CACHE_CONTROL, "public, max-age=300"),
                ],
                body.clone(),
            )
                .into_response(),
        )
    }
}

/// What an agent gets that does not say what it wants, and what is listed for
/// those that ask for everything listed: reading only.
fn read_scopes() -> Scopes {
    [
        Scope::MailRead,
        Scope::CalendarRead,
        Scope::ContactsRead,
        Scope::TasksRead,
    ]
    .into_iter()
    .collect()
}

/// RFC 9728.
fn protected_resource(origin: &str, resource: &str) -> Value {
    json!({
        "resource": resource,
        "authorization_servers": [origin],
        "scopes_supported": read_scopes(),
        "bearer_methods_supported": ["header"],
        "resource_name": "Envelope",
    })
}

/// Some programs ask for a refresh token only where they see this, and keep
/// nobody signed in without. Everybody gets one here, so it is read over when
/// they do. Not for the resource, which has no use for it (the Model Context
/// Protocol, "Refresh Tokens").
const OFFLINE: &str = "offline_access";

/// RFC 8414.
fn authorization_server(origin: &str) -> Value {
    let read = read_scopes();
    let scopes: Vec<&str> = read.iter().map(Scope::as_str).chain([OFFLINE]).collect();
    json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "registration_endpoint": format!("{origin}/oauth/register"),
        "revocation_endpoint": format!("{origin}/oauth/revoke"),
        "scopes_supported": scopes,
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "code_challenge_methods_supported": ["S256"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })
}

/// The parameters of a request, each of which may be there once (OAuth 2.1,
/// 3.1); only `resource` may come again (RFC 8707).
struct Params(Vec<(String, String)>);

impl Params {
    fn read(form: &[u8]) -> Params {
        Params(url::form_urlencoded::parse(form).into_owned().collect())
    }

    /// The value of a parameter; empty counts as absent.
    fn get(&self, name: &str) -> Option<&str> {
        self.all(name).next()
    }

    fn all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(key, value)| key == name && !value.is_empty())
            .map(|(_, value)| value.as_str())
    }

    /// Whether one is there more than once that must not be. Not which: its
    /// name can be any text, and what is wrong is shown on a page of ours.
    fn has_repeated(&self) -> bool {
        self.0.iter().enumerate().any(|(i, (key, _))| {
            key != "resource" && self.0[..i].iter().any(|(before, _)| before == key)
        })
    }
}

impl Accounts {
    /// Whether every resource a request names is ours; none is too.
    fn is_for_us(&self, params: &Params) -> bool {
        params
            .all("resource")
            .all(|resource| resource.strip_suffix('/').unwrap_or(resource) == self.resource)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_is_there_once() {
        let params = Params::read(b"a=1&b=&c=x%20y&resource=r&resource=s");
        assert_eq!(params.get("a"), Some("1"));
        assert_eq!(params.get("b"), None);
        assert_eq!(params.get("c"), Some("x y"));
        assert_eq!(params.all("resource").collect::<Vec<_>>(), ["r", "s"]);
        assert!(!params.has_repeated());
        assert!(Params::read(b"a=1&b=2&a=1").has_repeated());
        // An empty one beside it does not hide it.
        assert!(Params::read(b"a=&a=1").has_repeated());
    }
}
