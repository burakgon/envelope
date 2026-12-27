//! OAuth 2.0 with Google and Microsoft: authorization code + PKCE, token refresh
//! and storage. The answer comes to a page of the server.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::secrets::{Secrets, oauth_key};
use crate::shared::SharedMailbox;

/// An OAuth identity provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Google,
    Microsoft,
}

/// Client registration used for a provider.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
    /// Microsoft tenant (`common`, `organizations`, `consumers` or a tenant id).
    pub tenant: Option<String>,
}

/// The clients of a server, for Google and Microsoft.
static SERVER: OnceLock<[ClientConfig; 2]> = OnceLock::new();

/// The clients that every engine in this process signs in with. Called once,
/// as the server starts; a provider without a client cannot be signed in to.
pub fn set_clients(google: Option<ClientConfig>, microsoft: Option<ClientConfig>) {
    let _ = SERVER.set([google.unwrap_or_default(), microsoft.unwrap_or_default()]);
}

impl Provider {
    fn server_client(&self) -> Option<&'static ClientConfig> {
        let [google, microsoft] = SERVER.get()?;
        Some(match self {
            Provider::Google => google,
            Provider::Microsoft => microsoft,
        })
    }

    fn auth_url(&self, cfg: &ClientConfig) -> String {
        match self {
            Provider::Google => "https://accounts.google.com/o/oauth2/v2/auth".into(),
            Provider::Microsoft => format!(
                "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize",
                cfg.tenant.as_deref().unwrap_or("common")
            ),
        }
    }

    fn token_url(&self, cfg: &ClientConfig) -> String {
        match self {
            Provider::Google => "https://oauth2.googleapis.com/token".into(),
            Provider::Microsoft => format!(
                "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
                cfg.tenant.as_deref().unwrap_or("common")
            ),
        }
    }

    /// Scopes requested for mail, calendar, contacts, mail settings
    /// (automatic replies) and tasks.
    pub fn scopes(&self) -> &'static str {
        match self {
            Provider::Google => {
                "https://mail.google.com/ https://www.googleapis.com/auth/calendar \
                 https://www.googleapis.com/auth/contacts \
                 https://www.googleapis.com/auth/contacts.other.readonly \
                 https://www.googleapis.com/auth/gmail.settings.basic \
                 https://www.googleapis.com/auth/tasks openid email profile"
            }
            Provider::Microsoft => {
                "offline_access openid email profile User.Read Mail.ReadWrite Mail.Send \
                 Calendars.ReadWrite Contacts.ReadWrite People.Read MailboxSettings.ReadWrite \
                 Tasks.ReadWrite"
            }
        }
    }

    /// Scopes to ask for when refreshing `tokens`. Microsoft refuses refreshes
    /// that ask for more than was consented, so a Microsoft refresh asks only
    /// for what the grant reported: each permission Envelope requests in the
    /// form the grant holds it (`Contacts.Read` for `Contacts.ReadWrite` in
    /// grants from before contacts became writable), and none the grant lacks
    /// (`Tasks.ReadWrite` in grants from before tasks). Signing in again
    /// upgrades a grant. A grant that reported no scopes is taken to hold
    /// what the first sign-ins asked for.
    fn refresh_scopes(tokens: &TokenSet) -> String {
        let requested = tokens.provider.scopes();
        if tokens.provider != Provider::Microsoft {
            return requested.to_owned();
        }
        let requested = format!("{requested} {SHARED_MAIL}");
        let mut granted: Vec<&str> = granted_scopes(tokens).collect();
        if granted.is_empty() {
            granted = MICROSOFT_FIRST_GRANT.split_whitespace().collect();
        }
        let holds = |scope: &str| granted.iter().any(|g| g.eq_ignore_ascii_case(scope));
        requested
            .split_whitespace()
            .filter_map(|scope| {
                if SIGN_IN_SCOPES.contains(&scope) || holds(scope) {
                    return Some(scope.to_owned());
                }
                // Read access granted where Envelope asks for read and write.
                let read = format!("{}Read", scope.strip_suffix("ReadWrite")?);
                holds(&read).then_some(read)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn name(&self) -> &'static str {
        match self {
            Provider::Google => "Google",
            Provider::Microsoft => "Microsoft",
        }
    }

    /// The server's client registration ([`set_clients`]), or an empty one.
    pub fn client(&self) -> ClientConfig {
        self.server_client().cloned().unwrap_or_default()
    }
}

/// What is written down of the client a grant belongs to. A server's secret
/// stays with the server: it is not copied into every mailbox, and it can be
/// replaced (Microsoft's last two years at most) without anybody signing in
/// again.
fn kept(client: ClientConfig, server: Option<&ClientConfig>) -> ClientConfig {
    match server {
        Some(server) if server.client_id == client.client_id => ClientConfig {
            client_secret: None,
            ..client
        },
        _ => client,
    }
}

/// The client to ask with, from what was written down: `ours` with its secret
/// of today, or the one that the server had before, as it was.
fn current(written: &ClientConfig, ours: ClientConfig) -> ClientConfig {
    if written.client_id.is_empty() {
        return ours;
    }
    let mut client = written.clone();
    if client.client_id == ours.client_id && ours.client_secret.is_some() {
        client.client_secret = ours.client_secret;
    }
    client
}

/// A provider that turns down a server's own client (its secret ran out) says
/// nothing about anybody's account: that is for whoever runs the server to
/// repair, and until then every account waits as if it were offline.
fn server_refused(provider: Provider, error: Error, server: Option<&ClientConfig>) -> Error {
    match error {
        Error::Auth(why)
            if server.is_some()
                && ["invalid_client", "unauthorized_client"]
                    .iter()
                    .any(|code| why.starts_with(code)) =>
        {
            tracing::error!(provider = provider.name(), %why, "this server's OAuth client is refused");
            Error::Network(format!("{} does not answer this server", provider.name()))
        }
        other => other,
    }
}

/// Sign-in scopes (OpenID Connect, and the refresh token itself): part of
/// every refresh, whether the provider reports them or not.
const SIGN_IN_SCOPES: [&str; 4] = ["offline_access", "openid", "email", "profile"];

/// What Envelope asks Microsoft for on top of [`Provider::scopes`] once
/// somebody wants to open a mailbox that is shared with them. Not before: an
/// organization may have an administrator agree to each of these.
const SHARED_MAIL: &str = "Mail.ReadWrite.Shared Mail.Send.Shared";

/// The Microsoft Graph permissions the first Envelope sign-ins asked for:
/// what a grant that reported no scopes is assumed to hold.
const MICROSOFT_FIRST_GRANT: &str = "User.Read Mail.ReadWrite Mail.Send Calendars.ReadWrite \
                                     Contacts.Read People.Read MailboxSettings.ReadWrite";

/// The scopes the provider reported granting. Microsoft may name a Graph
/// permission with its resource (`https://graph.microsoft.com/Mail.Send`),
/// which is left off.
fn granted_scopes(tokens: &TokenSet) -> impl Iterator<Item = &str> {
    let provider = tokens.provider;
    tokens
        .scope
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .map(move |scope| match provider {
            Provider::Google => scope,
            Provider::Microsoft => scope.rsplit('/').next().unwrap_or(scope),
        })
}

/// Whether the grant reported the given Google scope or Microsoft Graph
/// permission.
fn has_scope(tokens: &TokenSet, google: &str, microsoft: &str) -> bool {
    granted_scopes(tokens).any(|scope| match tokens.provider {
        Provider::Google => scope == google,
        Provider::Microsoft => scope.eq_ignore_ascii_case(microsoft),
    })
}

/// Whether a grant covers writing contacts, judged by the scopes the
/// provider reported granting.
fn contacts_writable(tokens: &TokenSet) -> bool {
    has_scope(
        tokens,
        "https://www.googleapis.com/auth/contacts",
        "Contacts.ReadWrite",
    )
}

/// Whether a grant covers tasks (Google Tasks, Microsoft To Do), judged by
/// the scopes the provider reported granting. Grants from before Envelope
/// asked for tasks do not: task sync skips those accounts until the user
/// signs in again.
pub fn tasks_granted(tokens: &TokenSet) -> bool {
    has_scope(
        tokens,
        "https://www.googleapis.com/auth/tasks",
        "Tasks.ReadWrite",
    )
}

/// Whether a grant covers mailboxes that are shared with the person.
fn opens_shared(tokens: &TokenSet) -> bool {
    let holds = |scope| has_scope(tokens, "", scope);
    SHARED_MAIL.split_whitespace().all(holds)
}

/// Stored tokens for an account.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenSet {
    pub provider: Provider,
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
    pub scope: Option<String>,
    #[serde(default)]
    pub client: ClientConfig,
}

/// Result of an interactive sign-in.
#[derive(Debug, Clone)]
pub struct Authorized {
    pub tokens: TokenSet,
    pub email: String,
    pub name: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

fn random_token(len: usize) -> String {
    let mut rng = rand::rng();
    let bytes: Vec<u8> = (0..len).map(|_| rng.random()).collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A sign-in under way: the person is at `url`, and its answer comes to the
/// redirect address with `state`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    /// The provider's page, for the person's browser.
    pub url: String,
    /// What the redirect must bring back.
    pub state: String,
    provider: Provider,
    client: ClientConfig,
    redirect_uri: String,
    verifier: String,
    /// The shared mailbox it is for: to be added when Microsoft agreed.
    #[serde(default)]
    pub(crate) mailbox: Option<SharedMailbox>,
}

/// Starts a sign-in whose answer comes to `redirect_uri`. With `shared`, it
/// asks Microsoft for mailboxes that are shared with the person as well.
pub fn begin(
    provider: Provider,
    client: ClientConfig,
    redirect_uri: &str,
    login_hint: Option<&str>,
    shared: bool,
) -> Result<SignIn> {
    if client.client_id.is_empty() {
        return Err(Error::Auth(format!(
            "No {} OAuth client is configured. See docs/OAUTH.md to set one up, or use an app password.",
            provider.name()
        )));
    }
    let verifier = random_token(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_token(16);
    let mut scopes = provider.scopes().to_owned();
    if shared && provider == Provider::Microsoft {
        scopes = format!("{scopes} {SHARED_MAIL}");
    }
    let mut url =
        url::Url::parse(&provider.auth_url(&client)).map_err(|e| Error::Other(e.to_string()))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", &client.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &scopes)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        match provider {
            Provider::Google => {
                q.append_pair("access_type", "offline")
                    .append_pair("prompt", "consent");
            }
            Provider::Microsoft => {
                q.append_pair("prompt", "select_account");
            }
        }
        if let Some(hint) = login_hint.filter(|h| !h.is_empty()) {
            q.append_pair("login_hint", hint);
        }
    }
    Ok(SignIn {
        url: url.to_string(),
        state,
        provider,
        client: kept(client, provider.server_client()),
        redirect_uri: redirect_uri.to_owned(),
        verifier,
        mailbox: None,
    })
}

/// Exchanges the `code` a sign-in's redirect brought for its tokens.
pub async fn finish(sign_in: SignIn, code: &str) -> Result<Authorized> {
    let SignIn {
        provider,
        client,
        redirect_uri: redirect,
        verifier,
        ..
    } = sign_in;
    let client = current(&client, provider.client());
    let mut form = vec![
        ("client_id", client.client_id.clone()),
        ("code", code.to_owned()),
        ("code_verifier", verifier),
        ("grant_type", "authorization_code".to_string()),
        ("redirect_uri", redirect),
    ];
    if let Some(secret) = &client.client_secret {
        form.push(("client_secret", secret.clone()));
    }
    let resp = token_request(&provider.token_url(&client), &form)
        .await
        .map_err(|e| server_refused(provider, e, provider.server_client()))?;
    let claims = resp
        .id_token
        .as_deref()
        .and_then(jwt_claims)
        .unwrap_or_default();
    let email = claims
        .get("email")
        .or_else(|| claims.get("preferred_username"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let name = claims
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let tokens = TokenSet {
        provider,
        access_token: resp.access_token,
        refresh_token: resp.refresh_token,
        expires_at: chrono::Utc::now().timestamp() + resp.expires_in.unwrap_or(3600),
        scope: resp.scope,
        client: kept(client, provider.server_client()),
    };
    let email = match email {
        Some(e) => e,
        None => fetch_email(&tokens).await?,
    };
    Ok(Authorized {
        tokens,
        email,
        name,
    })
}

async fn fetch_email(tokens: &TokenSet) -> Result<String> {
    let url = match tokens.provider {
        Provider::Google => "https://openidconnect.googleapis.com/v1/userinfo",
        Provider::Microsoft => "https://graph.microsoft.com/v1.0/me",
    };
    let answer = http()
        .get(url)
        .bearer_auth(&tokens.access_token)
        .send()
        .await?
        .error_for_status()?;
    let answer = envelope_net::read_limited(answer, MAX_ANSWER).await?;
    let v: serde_json::Value = serde_json::from_slice(&answer)?;
    v.get("email")
        .or_else(|| v.get("mail"))
        .or_else(|| v.get("userPrincipalName"))
        .and_then(|e| e.as_str())
        .map(str::to_string)
        .ok_or_else(|| Error::Auth("could not determine the account e-mail address".into()))
}

fn jwt_claims(token: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The largest answer taken, in bytes; tokens and profiles are far smaller.
const MAX_ANSWER: usize = 1024 * 1024;

fn http() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            envelope_net::http()
                .timeout(Duration::from_secs(30))
                .user_agent(concat!("Envelope/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("a client with fixed settings")
        })
        .clone()
}

async fn token_request(url: &str, form: &[(&str, String)]) -> Result<TokenResponse> {
    let resp = http().post(url).form(form).send().await?;
    let status = resp.status();
    let body = envelope_net::read_limited(resp, MAX_ANSWER).await?;
    if !status.is_success() {
        let msg = serde_json::from_slice::<ErrorResponse>(&body)
            .map(|e| format!("{}: {}", e.error, e.error_description.unwrap_or_default()))
            .unwrap_or_else(|_| String::from_utf8_lossy(&body).into_owned());
        // An unavailable identity provider is not a rejected sign-in.
        if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::Network(format!("{status}: {msg}")));
        }
        return Err(Error::Auth(msg));
    }
    Ok(serde_json::from_slice(&body)?)
}

/// Hands out valid access tokens, refreshing (once, even under concurrency)
/// when they are about to expire.
pub struct TokenManager {
    secrets: Arc<Secrets>,
    locks: parking_lot::Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

impl TokenManager {
    pub fn new(secrets: Arc<Secrets>) -> TokenManager {
        TokenManager {
            secrets,
            locks: parking_lot::Mutex::new(HashMap::new()),
        }
    }

    pub async fn store(&self, account_id: i64, tokens: &TokenSet) -> Result<()> {
        self.secrets
            .set(&oauth_key(account_id), &serde_json::to_string(tokens)?)
            .await
    }

    /// Whether the account's grant lets Envelope change contacts (`None`:
    /// not an OAuth account, or no tokens are stored).
    pub async fn contacts_writable(&self, account_id: i64) -> Option<bool> {
        self.load(account_id)
            .await
            .ok()
            .map(|tokens| contacts_writable(&tokens))
    }

    /// Whether the account's grant covers tasks (`None`: not an OAuth
    /// account, or no tokens are stored).
    pub async fn tasks_granted(&self, account_id: i64) -> Option<bool> {
        self.load(account_id)
            .await
            .ok()
            .map(|tokens| tasks_granted(&tokens))
    }

    /// Whether the account's grant opens mailboxes that are shared with the
    /// person (`None`: not an OAuth account, or no tokens are stored).
    pub async fn opens_shared(&self, account_id: i64) -> Option<bool> {
        self.load(account_id)
            .await
            .ok()
            .map(|tokens| opens_shared(&tokens))
    }

    async fn load(&self, account_id: i64) -> Result<TokenSet> {
        let raw = self
            .secrets
            .get(&oauth_key(account_id))
            .await?
            .ok_or_else(|| Error::Auth("not signed in".into()))?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Returns a valid access token, refreshing it when needed. With `force`,
    /// refreshes even if the cached token looks valid (after a 401).
    pub async fn access_token(&self, account_id: i64, force: bool) -> Result<String> {
        let lock = self
            .locks
            .lock()
            .entry(account_id)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        let _guard = lock.lock().await;
        let mut tokens = self.load(account_id).await?;
        let now = chrono::Utc::now().timestamp();
        if !force && tokens.expires_at - 120 > now {
            return Ok(tokens.access_token);
        }
        let refresh = tokens
            .refresh_token
            .clone()
            .ok_or_else(|| Error::Auth("session expired, please sign in again".into()))?;
        let client = current(&tokens.client, tokens.provider.client());
        let mut form = vec![
            ("client_id", client.client_id.clone()),
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh),
        ];
        if let Some(secret) = &client.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        if tokens.provider == Provider::Microsoft {
            form.push(("scope", Provider::refresh_scopes(&tokens)));
        }
        let resp = token_request(&tokens.provider.token_url(&client), &form)
            .await
            .map_err(|e| server_refused(tokens.provider, e, tokens.provider.server_client()))
            .map_err(|e| match e {
                Error::Auth(m) if m.contains("invalid_grant") => {
                    Error::Auth("access was revoked or expired, please sign in again".into())
                }
                other => other,
            })?;
        tokens.access_token = resp.access_token;
        if let Some(r) = resp.refresh_token {
            tokens.refresh_token = Some(r);
        }
        tokens.expires_at = now + resp.expires_in.unwrap_or(3600);
        if resp.scope.is_some() {
            tokens.scope = resp.scope;
        }
        self.store(account_id, &tokens).await?;
        Ok(tokens.access_token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(provider: Provider, scope: Option<&str>) -> TokenSet {
        TokenSet {
            provider,
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            expires_at: 0,
            scope: scope.map(str::to_owned),
            client: ClientConfig::default(),
        }
    }

    #[test]
    fn a_servers_secret_stays_with_the_server_and_may_change() {
        let client = |id: &str, secret: Option<&str>| ClientConfig {
            client_id: id.into(),
            client_secret: secret.map(str::to_owned),
            tenant: None,
        };
        let ours = client("ours", Some("first"));
        // Written down without it, asked with as it is today.
        let written = kept(ours.clone(), Some(&ours));
        assert_eq!(written.client_id, "ours");
        assert_eq!(written.client_secret, None);
        let today = current(&written, client("ours", Some("second")));
        assert_eq!(today.client_secret.as_deref(), Some("second"));

        // On a computer everything is written down, as it always was, and a
        // secret that changed with an update is the one that counts.
        let written = kept(ours.clone(), None);
        assert_eq!(written.client_secret.as_deref(), Some("first"));
        let updated = current(&written, client("ours", Some("second")));
        assert_eq!(updated.client_secret.as_deref(), Some("second"));
        let gone = current(&written, client("ours", None));
        assert_eq!(gone.client_secret.as_deref(), Some("first"));

        // Somebody's own client is left alone, tenant and all.
        let own = ClientConfig {
            tenant: Some("contoso".into()),
            ..client("own", Some("theirs"))
        };
        let kept = kept(own, Some(&ours));
        let asked = current(&kept, ours);
        assert_eq!(asked.client_id, "own");
        assert_eq!(asked.client_secret.as_deref(), Some("theirs"));
        assert_eq!(asked.tenant.as_deref(), Some("contoso"));
    }

    #[test]
    fn a_server_whose_secret_ran_out_signs_nobody_out() {
        let ours = ClientConfig::default();
        let error = |why: &str| Error::Auth(why.into());
        let expired = "invalid_client: AADSTS7000222: The provided client secret keys are expired";
        let refused = |why, server| server_refused(Provider::Microsoft, error(why), server);
        assert!(matches!(refused(expired, Some(&ours)), Error::Network(_)));
        assert!(matches!(
            refused("invalid_grant: revoked", Some(&ours)),
            Error::Auth(_)
        ));
        // On a computer there is nobody else to tell.
        assert!(matches!(refused(expired, None), Error::Auth(_)));
    }

    #[test]
    fn contact_write_access_follows_the_grant() {
        let google = |s| contacts_writable(&tokens(Provider::Google, s));
        assert!(google(Some(
            "openid https://www.googleapis.com/auth/contacts https://mail.google.com/"
        )));
        assert!(!google(Some(
            "https://www.googleapis.com/auth/contacts.readonly https://www.googleapis.com/auth/contacts.other.readonly"
        )));
        assert!(!google(None));
        let microsoft = |s| contacts_writable(&tokens(Provider::Microsoft, s));
        assert!(microsoft(Some(
            "https://graph.microsoft.com/Contacts.ReadWrite https://graph.microsoft.com/Mail.Send"
        )));
        assert!(microsoft(Some("Contacts.ReadWrite User.Read")));
        assert!(!microsoft(Some("Contacts.Read User.Read")));
    }

    #[test]
    fn task_access_follows_the_grant() {
        let google = |s| tasks_granted(&tokens(Provider::Google, s));
        assert!(google(Some(
            "openid https://www.googleapis.com/auth/tasks https://mail.google.com/"
        )));
        assert!(!google(Some(
            "https://www.googleapis.com/auth/tasks.readonly"
        )));
        assert!(!google(Some(
            "https://www.googleapis.com/auth/calendar https://www.googleapis.com/auth/contacts"
        )));
        assert!(!google(None));
        let microsoft = |s| tasks_granted(&tokens(Provider::Microsoft, s));
        assert!(microsoft(Some(
            "https://graph.microsoft.com/Tasks.ReadWrite https://graph.microsoft.com/User.Read"
        )));
        assert!(microsoft(Some("openid profile tasks.readwrite")));
        assert!(!microsoft(Some("Tasks.Read User.Read")));
        assert!(!microsoft(Some("Tasks.ReadWrite.Shared")));
        assert!(!microsoft(None));
    }

    #[test]
    fn microsoft_refreshes_ask_only_for_what_was_granted() {
        // The first releases asked for read-only contacts and no tasks.
        let first = "openid profile email https://graph.microsoft.com/User.Read \
                     https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send \
                     https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/Contacts.Read \
                     https://graph.microsoft.com/People.Read https://graph.microsoft.com/MailboxSettings.ReadWrite";
        let refresh_first = "offline_access openid email profile User.Read Mail.ReadWrite Mail.Send \
                             Calendars.ReadWrite Contacts.Read People.Read MailboxSettings.ReadWrite";
        let refresh = |s| Provider::refresh_scopes(&tokens(Provider::Microsoft, s));
        assert_eq!(refresh(Some(first)), refresh_first);
        // A grant that reported nothing is taken to be one of those.
        assert_eq!(refresh(None), refresh_first);
        assert_eq!(refresh(Some(" ")), refresh_first);
        // Writable contacts, still no tasks.
        let contacts = refresh(Some(
            "User.Read Mail.ReadWrite Mail.Send Calendars.ReadWrite Contacts.ReadWrite \
             People.Read MailboxSettings.ReadWrite",
        ));
        assert!(contacts.contains(" Contacts.ReadWrite "), "{contacts}");
        assert!(!contacts.contains("Tasks"), "{contacts}");
        // A current grant asks for everything, however Microsoft spells it.
        assert_eq!(
            refresh(Some(
                "user.read mail.readwrite mail.send calendars.readwrite contacts.readwrite \
                 people.read mailboxsettings.readwrite tasks.readwrite offline_access"
            )),
            Provider::Microsoft.scopes()
        );
        // Read access stands in for read and write; the rest is left out.
        assert_eq!(
            refresh(Some("User.Read Mail.Read Tasks.Read")),
            "offline_access openid email profile User.Read Mail.Read Tasks.Read"
        );
        assert!(Provider::Microsoft.scopes().ends_with(" Tasks.ReadWrite"));
        // Shared mailboxes only once they were agreed to.
        let shared = "User.Read Mail.ReadWrite mail.readwrite.shared Mail.Send.Shared";
        assert_eq!(
            refresh(Some(shared)),
            "offline_access openid email profile User.Read Mail.ReadWrite \
             Mail.ReadWrite.Shared Mail.Send.Shared"
        );
        assert!(opens_shared(&tokens(Provider::Microsoft, Some(shared))));
        let half = Some("Mail.ReadWrite Mail.ReadWrite.Shared Mail.Send");
        assert!(!opens_shared(&tokens(Provider::Microsoft, half)));
        assert!(!opens_shared(&tokens(Provider::Microsoft, None)));
        // Google refreshes name no scopes; the set is left as it is.
        assert_eq!(
            Provider::refresh_scopes(&tokens(Provider::Google, None)),
            Provider::Google.scopes()
        );
        assert!(Provider::Google.scopes().contains("auth/contacts "));
        assert!(
            Provider::Google
                .scopes()
                .contains(" https://www.googleapis.com/auth/tasks ")
        );
    }
}
