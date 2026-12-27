//! Envelope's MCP server: a person's mail, calendars, contacts and tasks as
//! tools for the AI agents they let in, each held to its grant.
//!
//! Every request carries its grant (`gate`), every tool sees the mailbox
//! through it (`access`), and what others wrote is cleaned of what they hid
//! in it before an agent reads it (`text`). None of that makes a message safe
//! to obey: the instructions say so, sending names who gets what, and the
//! person can stop it for a minute.

mod access;
mod attach;
mod calendar;
mod confirm;
mod contacts;
mod drafts;
mod fail;
mod gate;
mod ids;
mod limits;
mod links;
mod mail;
mod markup;
mod overview;
mod query;
mod queue;
mod schema;
mod server;
mod show;
mod tasks;
mod text;
mod when;

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use envelope_cloud::{Directory, Mailboxes};
use envelope_reader::Reader;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use url::Url;

pub use queue::stop_all_of;

/// Requests are arguments of tools: the longest is the text of a mail.
const MAX_BODY: usize = 1 << 20;

#[derive(Clone)]
pub struct Config {
    /// `https://envelope.example.com`; the server is at `/mcp`.
    pub public_url: Url,
    pub version: String,
    /// Reads the documents in mail: for a server, in processes of their own.
    pub reader: Reader,
}

/// Every tool, in the order it is listed.
fn tools() -> Vec<server::Tool> {
    let mut all = overview::tools();
    all.extend(mail::tools());
    all.extend(attach::tools());
    all.extend(drafts::tools());
    all.extend(calendar::tools());
    all.extend(contacts::tools());
    all.extend(tasks::tools());
    all
}

/// The route `/mcp`. Requests without a good token are answered with 401 and
/// where to get one (RFC 9728). Next to it, `/mcp/files` has the files that its
/// tools give out addresses for.
pub fn router(
    config: Config,
    directory: Arc<dyn Directory>,
    mailboxes: Arc<dyn Mailboxes>,
) -> Router {
    let url = &config.public_url;
    let host = url.host_str().unwrap_or_default().to_string();
    // Under no other name: another site could have one that leads here (DNS
    // rebinding). What it could do through somebody's browser under ours, the
    // gate looks after.
    let hosts = [match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }];
    let mut transport = StreamableHttpServerConfig::default()
        // Nothing is kept between requests, for clients of any version: each
        // brings its token, and the answer is one piece of JSON.
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(hosts);
    transport.max_request_body_bytes = MAX_BODY;
    let limits = Arc::new(limits::Limits::default());
    let links = links::Links::new(directory.clone(), mailboxes.clone(), limits.clone(), url);
    let links = Arc::new(links);
    let server = server::Server::new(&config, mailboxes, limits, links.clone());
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        LocalSessionManager::default().into(),
        transport,
    );
    let gate = Arc::new(gate::Gate::new(directory, url));
    Router::new()
        .route_service("/mcp", service)
        .layer(middleware::from_fn_with_state(gate, gate::check))
        .merge(links::router(links))
}
