//! Who may come in. The door of `/mcp`: a request without an agent's token is
//! told where to get one (401, RFC 9728), and a call that needs more than its
//! grant which scopes to ask the person for (403, step-up).

use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use envelope_cloud::{Directory, Grant, Scope, Scopes, Via};
use url::Url;
use uuid::Uuid;

/// What a client that asks for nothing in particular should ask for: reading.
/// Changing, writing and sending are asked for when they are needed.
const FIRST: [Scope; 4] = [
    Scope::MailRead,
    Scope::CalendarRead,
    Scope::ContactsRead,
    Scope::TasksRead,
];

pub struct Gate {
    directory: Arc<dyn Directory>,
    origin: String,
    /// Where the protected resource metadata is.
    metadata: String,
}

/// Who a request is from, for the tools; and what they found it lacks.
#[derive(Clone)]
pub struct Caller {
    pub user: Uuid,
    pub grant: Arc<Grant>,
    lacks: Arc<Mutex<Scopes>>,
    gate: Arc<Gate>,
    /// The token alone.
    headers: HeaderMap,
    /// ChatGPT asks the person for more only when a tool says beforehand what
    /// it needs, and its result what is missing. A 403 does not occur in its
    /// documentation (developers.openai.com/plugins/build/auth).
    pub is_chatgpt: bool,
}

impl Caller {
    /// Whether the person took the connection away since the request came.
    pub async fn is_gone(&self) -> bool {
        match self.gate.directory.who(&self.headers).await {
            Ok(who) => who.is_none_or(|w| w.id() != self.grant.id),
            Err(envelope_cloud::Error::SignedOut) => true,
            Err(e) => {
                // It was there a moment ago.
                tracing::warn!("asking for a connection again: {e}");
                false
            }
        }
    }

    /// Has the answer replaced by a 403 that says what to ask the person for.
    pub fn lacks(&self, scopes: Scopes) {
        let mut lacks = self.lacks.lock().unwrap_or_else(PoisonError::into_inner);
        *lacks = lacks.union(scopes);
    }

    /// What that 403 would say in its head.
    pub fn challenge(&self, lacks: Scopes) -> String {
        self.gate.header(&self.gate.more(&self.grant, lacks).0)
    }

    fn lacking(&self) -> Scopes {
        *self.lacks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Gate {
    pub fn new(directory: Arc<dyn Directory>, public_url: &Url) -> Gate {
        let origin = public_url.origin().ascii_serialization();
        Gate {
            directory,
            metadata: format!("{origin}/.well-known/oauth-protected-resource/mcp"),
            origin,
        }
    }

    /// Whether a page of another site made somebody's browser send this, which
    /// has to be refused. Browsers say so in a header no page can write. An
    /// `Origin` alone is no reason: the servers of some agents send their own,
    /// and are who their token says.
    fn is_another_sites(&self, headers: &HeaderMap) -> bool {
        let foreign = headers
            .get(header::ORIGIN)
            .is_some_and(|origin| origin.as_bytes() != self.origin.as_bytes());
        foreign
            && headers
                .get("sec-fetch-site")
                .is_some_and(|site| !matches!(site.as_bytes(), b"same-origin" | b"none"))
    }

    fn header(&self, params: &str) -> String {
        format!(r#"Bearer {params}, resource_metadata="{}""#, self.metadata)
    }

    fn challenge(&self, status: StatusCode, params: &str, error: &str, why: &str) -> Response {
        let body = serde_json::json!({ "error": error, "error_description": why });
        let mut response = (status, axum::Json(body)).into_response();
        // Scopes and our own address: always fit for a header.
        if let Ok(value) = HeaderValue::from_str(&self.header(params)) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        no_store(response)
    }

    fn sign_in(&self, sent_token: bool) -> Response {
        let scope: Scopes = FIRST.into_iter().collect();
        if sent_token {
            self.challenge(
                StatusCode::UNAUTHORIZED,
                &format!(r#"error="invalid_token", scope="{scope}""#),
                "invalid_token",
                "The access token is not good, or not any more.",
            )
        } else {
            self.challenge(
                StatusCode::UNAUTHORIZED,
                &format!(r#"scope="{scope}""#),
                "unauthorized",
                "Sign in to Envelope to use this server.",
            )
        }
    }

    /// Asks for what the grant has and what it lacks, so that nobody loses
    /// what they had by allowing more; and says why.
    fn more(&self, grant: &Grant, lacks: Scopes) -> (String, String) {
        let all = grant.scopes.union(lacks);
        let why = format!("This needs {lacks}, which the person has not allowed yet.");
        let params =
            format!(r#"error="insufficient_scope", scope="{all}", error_description="{why}""#);
        (params, why)
    }

    fn step_up(&self, grant: &Grant, lacks: Scopes) -> Response {
        let (params, why) = self.more(grant, lacks);
        self.challenge(StatusCode::FORBIDDEN, &params, "insufficient_scope", &why)
    }
}

/// By the name it publishes or registers, or that of its requests. Only how it
/// is told of a missing permission depends on it.
fn is_chatgpt(grant: &Grant, headers: &HeaderMap) -> bool {
    grant.name == "ChatGPT"
        || headers
            .get(header::USER_AGENT)
            .is_some_and(|agent| agent.as_bytes().starts_with(b"openai-mcp"))
}

/// Mail is nobody else's, a cache's in between neither.
fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub async fn check(State(gate): State<Arc<Gate>>, mut request: Request, next: Next) -> Response {
    if gate.is_another_sites(request.headers()) {
        let error = serde_json::json!({
            "jsonrpc": "2.0",
            "error": { "code": -32600, "message": "Other sites can't use this server." },
        });
        return no_store((StatusCode::FORBIDDEN, axum::Json(error)).into_response());
    }
    // A browser's cookie opens the app, never this: another site could make
    // the browser send it along.
    request.headers_mut().remove(header::COOKIE);
    let sent_token = request.headers().contains_key(header::AUTHORIZATION);
    let who = match gate.directory.who(request.headers()).await {
        Ok(who) => who,
        Err(envelope_cloud::Error::SignedOut) => None,
        Err(e) => return no_store(e.into_response()),
    };
    let Some((user, Via::Agent(grant))) = who.map(|w| (w.user, w.via)) else {
        return gate.sign_in(sent_token);
    };
    let mut headers = HeaderMap::new();
    if let Some(token) = request.headers().get(header::AUTHORIZATION) {
        headers.insert(header::AUTHORIZATION, token.clone());
    }
    let caller = Caller {
        user,
        is_chatgpt: is_chatgpt(&grant, request.headers()),
        grant,
        lacks: Arc::new(Mutex::new(Scopes::none())),
        gate: gate.clone(),
        headers,
    };
    request.extensions_mut().insert(caller.clone());
    // Answers are JSON in one piece: the tool is done when this returns.
    let response = next.run(request).await;
    let lacks = caller.lacking();
    if lacks.is_empty() {
        no_store(response)
    } else {
        gate.step_up(&caller.grant, lacks)
    }
}
