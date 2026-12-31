//! OAuth clients: Envelope's own apps, those that publish a description of
//! themselves at the address that is their id (Client ID Metadata Documents),
//! and those that register themselves (RFC 7591).

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use envelope_cloud::{Error, Result};
use envelope_net::BodyError;
use http::StatusCode;
use http::header::{ACCEPT, CACHE_CONTROL};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use tokio::sync::{AcquireError, Semaphore};
use url::{Host, Url};

use super::token::refusal;
use crate::limit::{self, Kind};
use crate::people::clean_name;
use crate::store::{self, Failed, ask};
use crate::{Accounts, now, secret};

/// Envelope's own apps, the only ones that get the scope `app`. On a computer
/// the browser comes back to a port of it.
pub const DESKTOP: &str = "envelope-desktop";
/// On a phone it comes back to [`TO_PHONE`].
pub const PHONE: &str = "envelope-phone";
/// An address that iOS and Android hand to the app.
const TO_PHONE: &str = "io.github.burakgon.envelope:/signed-in";

/// Somebody who asks for access.
#[derive(Debug, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    /// As it calls itself.
    pub name: String,
    /// Its website, as it says.
    pub uri: Option<String>,
    /// The host that says all this, when its description is published there.
    pub host: Option<String>,
    pub first_party: bool,
    redirects: Vec<String>,
}

impl Client {
    /// One of our own, if this is its id.
    fn ours(id: &str) -> Option<Client> {
        [DESKTOP, PHONE].contains(&id).then(|| Client {
            id: id.into(),
            name: "Envelope".into(),
            uri: None,
            host: None,
            first_party: true,
            redirects: Vec::new(),
        })
    }

    /// Whether answers may go to `asked`: one of its own, letter for letter.
    /// On the person's own computer the port does not count, since programs
    /// get another one every time (RFC 8252, 7.3).
    pub fn may_redirect_to(&self, asked: &str) -> bool {
        if self.first_party {
            return match self.id.as_str() {
                PHONE => asked == TO_PHONE,
                _ => is_redirect(asked) && loopback(asked).is_some(),
            };
        }
        if self.redirects.iter().any(|known| known == asked) {
            return true;
        }
        let Some(asked) = loopback(asked) else {
            return false;
        };
        self.redirects
            .iter()
            .filter_map(|known| loopback(known))
            .any(|known| known == asked)
    }
}

/// An `http` address on this very computer, without its port.
fn loopback(uri: &str) -> Option<Url> {
    let mut url = Url::parse(uri).ok()?;
    let local = match url.host()? {
        Host::Domain(name) => name == "localhost",
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    };
    if !local || url.scheme() != "http" {
        return None;
    }
    url.set_port(None).ok()?;
    Some(url)
}

/// Whether an answer can be sent there at all: https, a program on the
/// person's computer, or an app by a scheme of its own. The web app follows
/// the redirect, so nothing a browser would run or open by itself.
fn is_redirect(uri: &str) -> bool {
    const BROWSERS: [&str; 20] = [
        "about",
        "blob",
        "chrome",
        "chrome-extension",
        "content",
        "data",
        "file",
        "filesystem",
        "ftp",
        "http",
        "intent",
        "javascript",
        "mailto",
        "moz-extension",
        "sms",
        "tel",
        "vbscript",
        "view-source",
        "ws",
        "wss",
    ];
    if uri.len() > 2048 || uri.contains(char::is_whitespace) || uri.contains(char::is_control) {
        return false;
    }
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => loopback(uri).is_some(),
        scheme => !BROWSERS.contains(&scheme) && !url.cannot_be_a_base(),
    }
}

/// What a client says about itself, registering or in its document.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Metadata {
    client_id: Option<String>,
    client_name: Option<String>,
    client_uri: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    token_endpoint_auth_methods_supported: Vec<String>,
}

impl Metadata {
    /// The website, when it is one to link to.
    fn website(&self) -> Option<String> {
        let url = Url::parse(self.client_uri.as_deref()?).ok()?;
        (url.scheme() == "https" && url.as_str().len() <= 500).then(|| url.to_string())
    }
}

/// The descriptions of clients, fetched from where their ids say.
pub struct Documents {
    http: reqwest::Client,
    /// In tests, the server that stands for every host.
    instead: Option<Url>,
    known: moka::future::Cache<String, Arc<Client>>,
    /// Anybody can make the server fetch one; not all of them at once.
    turns: Semaphore,
    /// Nor many from one site, which may be slow on purpose.
    sites: moka::sync::Cache<String, Arc<Semaphore>>,
}

/// The largest description (the draft's advice).
const MAX_DOCUMENT: usize = 5 * 1024;
/// Fetched at once, from everywhere and from one site.
const MAX_FETCHES: usize = 64;
const MAX_FROM_SITE: usize = 4;
/// How long somebody waits for their turn.
const PATIENCE: Duration = Duration::from_secs(3);

impl Documents {
    pub fn new(http: reqwest::Client, instead: Option<Url>) -> Documents {
        Documents {
            http,
            instead,
            known: moka::future::Cache::builder()
                .max_capacity(2_000)
                .time_to_live(Duration::from_secs(60 * 60))
                .build(),
            turns: Semaphore::new(MAX_FETCHES),
            sites: moka::sync::Cache::builder()
                .max_capacity(10_000)
                .time_to_idle(Duration::from_secs(60))
                .build(),
        }
    }

    async fn client(&self, id: &str) -> Result<Arc<Client>> {
        let url = document_url(id)?;
        self.known
            .try_get_with(id.to_owned(), async {
                let document = self.fetch(&url).await?;
                read_document(id, &url, &document).map(Arc::new)
            })
            .await
            .map_err(|e: Arc<Error>| match &*e {
                Error::Invalid(why) => Error::Invalid(why.clone()),
                Error::Unavailable(why) => Error::Unavailable(why.clone()),
                other => Error::Internal(format!("{other:?}")),
            })
    }

    async fn fetch(&self, url: &Url) -> Result<Bytes> {
        let host = url.host_str().unwrap_or_default();
        let of_site = self
            .sites
            .get_with_by_ref(site(host), || Arc::new(Semaphore::new(MAX_FROM_SITE)));
        let turn = async {
            // The site's first: whoever waits for a slow one is in nobody
            // else's way.
            Ok::<_, AcquireError>((of_site.acquire().await?, self.turns.acquire().await?))
        };
        let _turn = tokio::time::timeout(PATIENCE, turn)
            .await
            .map_err(|_| Error::Unavailable(format!("too many descriptions from {host} at once")))?
            .map_err(Error::internal)?;
        let failed = |e: reqwest::Error| {
            // Why is for the log: it may be an address inside our network that
            // somebody is looking for.
            tracing::warn!(host, error = ?e.without_url(), "could not read a client's description");
            Error::Invalid(format!(
                "The app's description could not be read: {host} does not answer."
            ))
        };
        let mut from = url.clone();
        if let Some(instead) = &self.instead {
            from = instead
                .join(&format!("/{host}{}", url.path()))
                .map_err(Error::internal)?;
        }
        // No redirects, and only public addresses: both are this client's.
        let response = self
            .http
            .get(from)
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(failed)?;
        if response.status() != StatusCode::OK {
            return Err(Error::Invalid(format!(
                "The app's description could not be read: {host} answered {}.",
                response.status().as_u16()
            )));
        }
        match envelope_net::read_limited(response, MAX_DOCUMENT).await {
            Ok(document) => Ok(document),
            Err(BodyError::TooLarge(_)) => {
                Err(Error::Invalid("The app's description is too long.".into()))
            }
            Err(BodyError::Http(e)) => Err(failed(e)),
        }
    }
}

/// The end of a host's name. Whoever has a domain can answer for as many
/// names in it as they like.
fn site(host: &str) -> &str {
    let mut dots = host.rmatch_indices('.');
    dots.nth(1).map_or(host, |(at, _)| &host[at + 1..])
}

/// The address a client's id is, when it can be one: https, a host with a
/// name, a path without tricks, and written the one way it can be.
fn document_url(id: &str) -> Result<Url> {
    let url = Url::parse(id).ok().filter(|url| {
        // Grants are found by it: an index of Aurora DSQL takes 1 KiB.
        id.len() <= 500
            && url.as_str() == id
            && url.scheme() == "https"
            && url.domain().is_some_and(|name| name.contains('.'))
            && url.path() != "/"
            && url.fragment().is_none()
            && url.query().is_none()
            && url.username().is_empty()
            && url.password().is_none()
    });
    url.ok_or_else(|| Error::Invalid("Envelope does not know this app.".into()))
}

fn read_document(id: &str, url: &Url, document: &[u8]) -> Result<Client> {
    let wrong = |why: &str| Error::Invalid(format!("The app's description is not valid: {why}."));
    let said: Metadata = serde_json::from_slice(document).map_err(|_| wrong("it does not read"))?;
    // Else it is a copy of somebody else's.
    if said.client_id.as_deref() != Some(id) {
        return Err(wrong("it is another app's"));
    }
    let name = said
        .client_name
        .as_deref()
        .and_then(|name| clean_name(name, 80))
        .ok_or_else(|| wrong("it has no name"))?;
    let method = said.token_endpoint_auth_method.as_deref();
    if !matches!(method, None | Some("none"))
        && !said
            .token_endpoint_auth_methods_supported
            .iter()
            .any(|m| m == "none")
    {
        return Err(wrong("Envelope only takes public clients"));
    }
    if said.redirect_uris.is_empty() || !said.redirect_uris.iter().any(|uri| is_redirect(uri)) {
        return Err(wrong("it does not say where to send people back to"));
    }
    let host = url.host_str().unwrap_or_default().to_owned();
    Ok(Client {
        id: id.to_owned(),
        name,
        uri: said.website().or_else(|| Some(format!("https://{host}/"))),
        host: Some(host),
        first_party: false,
        redirects: said
            .redirect_uris
            .into_iter()
            .filter(|uri| is_redirect(uri))
            .collect(),
    })
}

/// How ids of clients that registered themselves begin.
const REGISTERED: &str = "envc_";

impl Accounts {
    /// The client of this id. An error is for the person, who followed its
    /// link.
    pub(super) async fn client(&self, id: &str) -> Result<Arc<Client>> {
        if let Some(ours) = Client::ours(id) {
            return Ok(Arc::new(ours));
        }
        if !id.starts_with(REGISTERED) {
            return self.documents.client(id).await;
        }
        let unknown = || Error::Invalid("Envelope does not know this app.".into());
        if !secret::is_token(REGISTERED, id) {
            return Err(unknown());
        }
        let row = ask!(self.store, db => sqlx::query(
            "SELECT name, uri, redirects FROM clients WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(db))?
        .ok_or_else(unknown)?;
        let read = || -> Result<_, sqlx::Error> {
            Ok(Client {
                id: id.to_owned(),
                name: row.try_get("name")?,
                uri: row.try_get("uri")?,
                host: None,
                first_party: false,
                redirects: store::json(&row, "redirects")?,
            })
        };
        Ok(Arc::new(read().map_err(Failed::Db)?))
    }
}

/// `POST /oauth/register`: for clients that have no published description.
/// The answer repeats what was understood; what was not is left out.
pub async fn register(
    State(accounts): State<Accounts>,
    from: limit::Client,
    body: Bytes,
) -> Response {
    if accounts.limits.take(Kind::Register, from).is_err() {
        return refusal(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "too many registrations from this address",
        );
    }
    let wrong = |error: &str, why: &str| refusal(StatusCode::BAD_REQUEST, error, why);
    let Ok(asked) = serde_json::from_slice::<Value>(&body) else {
        return wrong("invalid_client_metadata", "the body is not JSON");
    };
    let Ok(said) = Metadata::deserialize(&asked) else {
        return wrong("invalid_client_metadata", "a field has the wrong type");
    };
    let redirects = &said.redirect_uris;
    if redirects.is_empty() || redirects.len() > 20 {
        return wrong("invalid_redirect_uri", "redirect_uris: 1 to 20 are needed");
    }
    if let Some(bad) = redirects.iter().find(|uri| !is_redirect(uri)) {
        tracing::debug!(uri = bad, "refused to register a client");
        return wrong(
            "invalid_redirect_uri",
            "redirect_uris: https, http on the loopback interface, or a scheme of the app's own, \
             without a fragment",
        );
    }
    let name = said
        .client_name
        .as_deref()
        .and_then(|name| clean_name(name, 80))
        // Better than nothing for the person who has to decide.
        .or_else(|| Some(Url::parse(redirects.first()?).ok()?.host_str()?.to_owned()))
        .unwrap_or_else(|| "?".into());
    let (id, now, uri) = (secret::token(REGISTERED), now(), said.website());
    let kept = json!(redirects).to_string();
    let done = ask!(accounts.store, db => sqlx::query(
        "INSERT INTO clients (id, name, uri, redirects, created_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&id)
    .bind(&name)
    .bind(&uri)
    .bind(&kept)
    .bind(now)
    .execute(db));
    if let Err(e) = done {
        tracing::error!(error = ?e, "could not register a client");
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "temporarily_unavailable",
            "try again in a moment",
        );
    }
    tracing::info!(client = %id, name, "registered a client");
    let mut answer = json!({
        "client_id": id,
        "client_id_issued_at": now / 1000,
        "client_name": name,
        "redirect_uris": redirects,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        // Whatever it asked for: there are no secrets here.
        "token_endpoint_auth_method": "none",
    });
    if let Some(uri) = uri {
        answer["client_uri"] = uri.into();
    }
    // Said back when it was said. A default of `web` would make some clients
    // think that they must not use a loopback address.
    if let Some(kind) = asked["application_type"].as_str() {
        answer["application_type"] = kind.into();
    }
    (
        StatusCode::CREATED,
        [(CACHE_CONTROL, "no-store")],
        axum::Json(answer),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(redirects: &[&str]) -> Client {
        Client {
            redirects: redirects.iter().map(|r| (*r).to_owned()).collect(),
            ..read_document(
                "https://app.example/client.json",
                &"https://app.example/client.json".parse().unwrap(),
                br#"{"client_id":"https://app.example/client.json","client_name":"App",
                     "redirect_uris":["https://app.example/back"]}"#,
            )
            .unwrap()
        }
    }

    #[test]
    fn answers_go_to_a_redirect_letter_for_letter() {
        let app = client(&["https://app.example/back", "cursor://app/back"]);
        assert!(app.may_redirect_to("https://app.example/back"));
        assert!(app.may_redirect_to("cursor://app/back"));
        for other in [
            "https://app.example/back/",
            "https://app.example/back?x=1",
            "https://app.example/Back",
            "https://app.example:443/back",
            "https://app.example:8443/back",
            "https://app.example/back/../back",
            "https://APP.example/back",
            "http://app.example/back",
            "https://evil.example/back",
            "https://app.example.evil.example/back",
            "https://app.example@evil.example/back",
            "http://localhost/back",
            "",
        ] {
            assert!(!app.may_redirect_to(other), "{other}");
        }
    }

    #[test]
    fn on_the_persons_computer_the_port_does_not_count() {
        let app = client(&["http://localhost:1234/cb", "http://127.0.0.1/cb"]);
        assert!(app.may_redirect_to("http://localhost:5678/cb"));
        assert!(app.may_redirect_to("http://localhost/cb"));
        assert!(app.may_redirect_to("http://127.0.0.1:40000/cb"));
        for other in [
            "http://localhost:5678/other",
            "http://localhost:5678/cb?x=1",
            "https://localhost:5678/cb",
            "http://[::1]:5678/cb",
            "http://192.168.1.2:5678/cb",
            "http://localhost.evil.example:1234/cb",
            "http://localhost:1234@evil.example/cb",
        ] {
            assert!(!app.may_redirect_to(other), "{other}");
        }
    }

    #[test]
    fn the_desktop_app_is_on_this_computer() {
        let app = Client::ours(DESKTOP).unwrap();
        assert!(app.may_redirect_to("http://127.0.0.1:40123/"));
        assert!(app.may_redirect_to("http://[::1]:40123/signed-in"));
        assert!(app.may_redirect_to("http://localhost:40123/"));
        for other in [
            "https://evil.example/",
            "http://10.0.0.1:40123/",
            "http://user@127.0.0.1:40123/",
            "http://127.0.0.1:40123/#x",
            "https://127.0.0.1:40123/",
            "envelope://signed-in",
            TO_PHONE,
        ] {
            assert!(!app.may_redirect_to(other), "{other}");
        }
    }

    #[test]
    fn the_phone_app_is_come_back_to_by_its_own_address() {
        let app = Client::ours(PHONE).unwrap();
        assert!(app.first_party && app.may_redirect_to(TO_PHONE));
        assert!(is_redirect(TO_PHONE));
        for other in [
            "http://127.0.0.1:40123/signed-in",
            "https://evil.example/",
            "io.github.burakgon.envelope:/signed-in?x=1",
            "io.github.burakgon.envelope://signed-in",
            "io.github.burakgon.envelope.evil:/signed-in",
        ] {
            assert!(!app.may_redirect_to(other), "{other}");
        }
        assert!(Client::ours("envelope-other").is_none());
    }

    #[test]
    fn a_redirect_is_nothing_a_browser_would_run() {
        for good in [
            "https://claude.ai/api/mcp/auth_callback",
            "http://localhost:33418/",
            "cursor://anysphere.cursor-mcp/oauth/callback",
            "com.example.app:/back",
        ] {
            assert!(is_redirect(good), "{good}");
        }
        for bad in [
            "javascript:alert(1)",
            "JavaScript://x/%0aalert(1)",
            "java\nscript:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "intent://x#Intent;end",
            "http://example.com/",
            "https://example.com/#x",
            "https://user:pass@example.com/",
            "mailto:a@b.example",
            "x:y",
            "/relative",
            "",
        ] {
            assert!(!is_redirect(bad), "{bad}");
        }
    }

    #[test]
    fn a_description_is_fetched_from_the_internet_only() {
        envelope_net::testing::run_alone("oauth::clients::tests::on_a_server", &[]);
    }

    #[tokio::test]
    #[ignore = "run by a_description_is_fetched_from_the_internet_only"]
    async fn on_a_server() {
        envelope_net::set_reach(envelope_net::Reach::Public);
        let inside = envelope_net::testing::Trap::set();
        let http = crate::state::Outside::new("1").unwrap().http;
        let documents = Documents::new(http, None);
        // A name that leads to this very computer.
        let id = format!("https://agent.localhost:{}/client", inside.port());
        assert!(document_url(&id).is_ok());
        let why = documents.client(&id).await.unwrap_err().to_string();
        assert!(why.ends_with("agent.localhost does not answer."), "{why}");
        inside.assert_untouched();
    }

    #[test]
    fn a_description_is_at_the_address_it_names() {
        for good in [
            "https://claude.ai/oauth/client.json",
            "https://app.example:8443/client",
        ] {
            assert!(document_url(good).is_ok(), "{good}");
        }
        for bad in [
            "http://app.example/client",
            "https://app.example",
            "https://app.example/",
            "https://app.example/a/../client",
            "https://app.example/client#x",
            "https://app.example/client?x=1",
            "https://user@app.example/client",
            "https://APP.example/client",
            "https://127.0.0.1/client",
            "https://[::1]/client",
            "https://localhost/client",
            "https://2130706433/client",
            "file:///client",
            "some-client",
        ] {
            assert!(document_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_description_is_the_clients_own_and_complete() {
        let id = "https://app.example/client";
        let read = |document: Value| {
            read_document(id, &id.parse().unwrap(), document.to_string().as_bytes())
        };
        let good = json!({
            "client_id": id,
            "client_name": "App",
            "redirect_uris": ["https://app.example/back", "javascript:alert(1)"],
        });
        let with = |key: &str, value: Value| {
            let mut document = good.clone();
            document[key] = value;
            read(document)
        };
        let app = read(good.clone()).unwrap();
        assert_eq!(app.host.as_deref(), Some("app.example"));
        assert_eq!(app.redirects, ["https://app.example/back"]);
        assert!(!app.first_party);

        assert!(with("client_id", json!("https://other.example/client")).is_err());
        assert!(with("client_id", Value::Null).is_err());
        assert!(with("client_name", json!(" \u{202e}")).is_err());
        assert!(with("redirect_uris", json!([])).is_err());
        assert!(with("redirect_uris", json!(["javascript:alert(1)"])).is_err());
        assert!(read_document(id, &id.parse().unwrap(), b"<html>").is_err());

        // ChatGPT's: it names one way and lists that it can do without.
        assert!(with("token_endpoint_auth_method", json!("none")).is_ok());
        assert!(with("token_endpoint_auth_method", json!("private_key_jwt")).is_err());
        let mut chatgpt = good.clone();
        chatgpt["token_endpoint_auth_method"] = "private_key_jwt".into();
        chatgpt["token_endpoint_auth_methods_supported"] = json!(["none", "private_key_jwt"]);
        assert!(read(chatgpt).is_ok());
    }
}
