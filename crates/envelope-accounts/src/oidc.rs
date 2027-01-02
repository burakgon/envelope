//! Signing in with Google or Microsoft: OpenID Connect's authorization code
//! flow with PKCE and a nonce. The `state` belongs to one browser, by a
//! cookie, and works once; for a moment that browser hears the same again.
//!
//! Somebody is (provider, subject), never an e-mail address: addresses change
//! hands, and whoever runs a tenant writes any of them into its accounts. So
//! two accounts are never joined because an address matches.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use envelope_cloud::{Directory, Error, Result};
use http::header::SET_COOKIE;
use http::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

use crate::limit::{Client, Kind};
use crate::passkeys::PENDING;
use crate::people::{MAX_INVITE, NewPerson, NoSignUp, clean_name};
use crate::secret::{self, Digest};
use crate::session::{self, Browser, NotNow, SignedIn};
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, Config, ProviderClient, now};

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/auth/{provider}/start", get(start))
        .route("/auth/{provider}/callback", get(callback))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Microsoft,
}

/// Where a provider is.
#[derive(Clone)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub keys: String,
    /// Who its id tokens are from. Microsoft's name the tenant of the person,
    /// `{tenantid}` here.
    pub issuer: String,
}

impl Provider {
    fn as_str(self) -> &'static str {
        match self {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
        }
    }

    pub fn endpoints(self) -> Endpoints {
        match self {
            Provider::Google => Endpoints {
                authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token: "https://oauth2.googleapis.com/token".into(),
                keys: "https://www.googleapis.com/oauth2/v3/certs".into(),
                issuer: "https://accounts.google.com".into(),
            },
            Provider::Microsoft => {
                let at = "https://login.microsoftonline.com";
                Endpoints {
                    authorize: format!("{at}/common/oauth2/v2.0/authorize"),
                    token: format!("{at}/common/oauth2/v2.0/token"),
                    keys: format!("{at}/common/discovery/v2.0/keys"),
                    issuer: format!("{at}/{TENANT}/v2.0"),
                }
            }
        }
    }
}

/// Stands for the tenant in Microsoft's issuers.
const TENANT: &str = "{tenantid}";

/// The providers this server has a client at.
pub struct Providers {
    google: Option<Known>,
    microsoft: Option<Known>,
}

struct Known {
    provider: Provider,
    client: ProviderClient,
    endpoints: Endpoints,
    keys: Mutex<Option<Keys>>,
}

impl Providers {
    pub fn new(config: &Config, google: Endpoints, microsoft: Endpoints) -> Providers {
        let known = |provider, client: &Option<ProviderClient>, endpoints| {
            Some(Known {
                provider,
                client: client.clone()?,
                endpoints,
                keys: Mutex::new(None),
            })
        };
        Providers {
            google: known(Provider::Google, &config.google, google),
            microsoft: known(Provider::Microsoft, &config.microsoft, microsoft),
        }
    }

    fn get(&self, provider: Provider) -> Result<&Known> {
        match provider {
            Provider::Google => &self.google,
            Provider::Microsoft => &self.microsoft,
        }
        .as_ref()
        .ok_or_else(|| Error::NotFound("This server does not offer this way to sign in.".into()))
    }
}

/// How the visits ended that came back a moment ago, by their `state` and the
/// browser's cookie. Chrome on Android asks for a page, and may then give it to
/// an app that takes this server's links, which Envelope's own web app on the
/// home screen does: that one asks once more, and nobody gets the first answer.
pub type Visits = moka::future::Cache<(Digest, Digest), Ended>;

pub fn visits() -> Visits {
    moka::future::Cache::builder()
        .max_capacity(10_000)
        .time_to_live(AGAIN)
        .build()
}

/// For how long the same is said to a browser that asks again.
const AGAIN: Duration = Duration::from_secs(60);

/// Where somebody goes when they are back, and the session they have then.
#[derive(Clone)]
pub struct Ended {
    to: String,
    cookie: Option<HeaderValue>,
}

impl IntoResponse for Ended {
    fn into_response(self) -> Response {
        let to = Redirect::to(&self.to);
        match self.cookie {
            Some(cookie) => (AppendHeaders([(SET_COOKIE, cookie)]), to).into_response(),
            None => to.into_response(),
        }
    }
}

/// A visit to a provider, from here to there and back.
#[derive(Serialize, Deserialize)]
struct Visit {
    provider: Provider,
    /// The hash of the cookie of the browser that went.
    browser: String,
    nonce: String,
    verifier: String,
    next: String,
    invite: Option<String>,
    /// The person who is adding another way to sign in.
    adding: Option<Uuid>,
    remember: Option<bool>,
}

/// Why a visit did not end in a sign-in, as the web app reads it.
#[derive(Debug)]
enum Why {
    NoSignUp(NoSignUp),
    Cancelled,
    /// To add a way to sign in the person has to have signed in just now.
    Again,
    Expired,
    /// The identity signs in somebody else.
    Taken,
    Failed(Error),
}

impl From<Error> for Why {
    fn from(e: Error) -> Why {
        Why::Failed(e)
    }
}

impl Why {
    fn as_str(&self) -> &'static str {
        match self {
            Why::NoSignUp(NoSignUp::Invite) => "invite",
            Why::NoSignUp(NoSignUp::Closed) => "closed",
            Why::Cancelled => "cancelled",
            Why::Again => "again",
            Why::Expired => "expired",
            Why::Taken => "taken",
            Why::Failed(_) => "failed",
        }
    }
}

/// Where the web app says it, in the person's language.
fn back(provider: Provider, next: &str, why: &Why) -> String {
    let error = match why {
        Why::Failed(e) => Some(e),
        _ => None,
    };
    let (provider_name, why) = (provider.as_str(), why.as_str());
    tracing::warn!(provider = provider_name, why, error = ?error, "no sign-in");
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("signInError", why)
        .append_pair("provider", provider_name)
        .append_pair("next", next);
    format!("/?{}", query.finish())
}

#[derive(Deserialize)]
struct Start {
    next: Option<String>,
    invite: Option<String>,
    add: Option<String>,
    remember: Option<String>,
}

async fn start(
    State(accounts): State<Accounts>,
    Path(provider): Path<Provider>,
    Query(asked): Query<Start>,
    client: Client,
    headers: HeaderMap,
) -> Response {
    let next = accounts.local(asked.next.as_deref());
    match begin(&accounts, provider, asked, &next, client, &headers).await {
        Ok(response) => response,
        // No link of ours leads here like that.
        Err(e @ (Error::Forbidden(_) | Error::SignedOut | Error::NotFound(_))) => e.into_response(),
        Err(e) => Redirect::to(&back(provider, &next, &e.into())).into_response(),
    }
}

async fn begin(
    accounts: &Accounts,
    provider: Provider,
    asked: Start,
    next: &str,
    client: Client,
    headers: &HeaderMap,
) -> Result<Response> {
    let known = accounts.providers.get(provider)?;
    accounts.limits.take(Kind::SignIn, client)?;
    // It is kept until the person comes back.
    if asked
        .invite
        .as_ref()
        .is_some_and(|code| code.len() > MAX_INVITE)
    {
        return Err(Error::Invalid("That invite code is too long.".into()));
    }
    let adding = match asked.add {
        None => None,
        Some(_) => {
            // From a link of our own only: another site could otherwise lead
            // somebody through this until its account signs in to theirs.
            if headers
                .get("sec-fetch-site")
                .is_none_or(|site| site != "same-origin")
            {
                return Err(Error::Forbidden(
                    "Add ways to sign in from the settings of Envelope.".into(),
                ));
            }
            match accounts.just_signed_in(headers).await {
                Ok(who) => Some(who.user),
                Err(NotNow::SignInAgain) => {
                    let to = back(provider, next, &Why::Again);
                    return Ok(Redirect::to(&to).into_response());
                }
                Err(NotNow::Other(e)) => return Err(e),
            }
        }
    };
    // One value for all the visits this browser has under way.
    let name = accounts.visit_cookie();
    let browser = session::cookie(headers, name)
        .filter(|value| secret::is_token("", value))
        .map_or_else(|| secret::token(""), str::to_owned);
    let visit = Visit {
        provider,
        browser: secret::hash(&browser),
        nonce: secret::token(""),
        verifier: secret::token(""),
        next: next.to_owned(),
        invite: asked.invite,
        adding,
        remember: asked.remember.map(|remember| remember != "0"),
    };
    let state = accounts.keep_pending("visit", &visit).await?;
    let mut url = Url::parse(&known.endpoints.authorize).map_err(Error::internal)?;
    url.query_pairs_mut()
        .append_pair("client_id", &known.client.id)
        .append_pair("redirect_uri", &accounts.callback(provider))
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("state", &state)
        .append_pair("nonce", &visit.nonce)
        .append_pair("code_challenge", &secret::hash(&visit.verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("prompt", "select_account");
    let cookie = accounts.set_cookie(name, &browser, Some(PENDING / 1000));
    Ok((
        AppendHeaders([(SET_COOKIE, cookie)]),
        Redirect::to(url.as_str()),
    )
        .into_response())
}

/// What a provider sends the browser back with.
#[derive(Deserialize)]
struct Answer {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
    iss: Option<String>,
}

async fn callback(
    State(accounts): State<Accounts>,
    Path(provider): Path<Provider>,
    Query(answer): Query<Answer>,
    client: Client,
    browser: Browser,
    headers: HeaderMap,
) -> Response {
    if let Err(e) = accounts.limits.take(Kind::SignIn, client) {
        return Redirect::to(&back(provider, "/", &e.into())).into_response();
    }
    let of = |value: Option<&str>| secret::digest(value.unwrap_or_default().as_bytes());
    let visit = (
        of(answer.state.as_deref()),
        of(session::cookie(&headers, accounts.visit_cookie())),
    );
    let ended = accounts.end_visit(provider, answer, &browser, &headers);
    match accounts.visits.try_get_with(visit, ended).await {
        Ok(ended) => ended.into_response(),
        Err(to) => Redirect::to(&to).into_response(),
    }
}

impl Accounts {
    fn visit_cookie(&self) -> &'static str {
        if self.secure() {
            "__Host-envelope-auth"
        } else {
            "envelope-auth"
        }
    }

    fn callback(&self, provider: Provider) -> String {
        format!("{}/auth/{}/callback", self.origin, provider.as_str())
    }

    /// A path of ours to go to after signing in, or the start page: never
    /// another site, however it is written.
    fn local(&self, next: Option<&str>) -> String {
        next.filter(|next| next.len() <= 8 * 1024 && next.starts_with('/'))
            .and_then(|next| self.config.public_url.join(next).ok())
            .filter(|url| url.origin() == self.config.public_url.origin())
            .map(|url| url[url::Position::BeforePath..].to_owned())
            // `//host` is another site once more when it stands alone.
            .filter(|path| !path.starts_with("//"))
            .unwrap_or_else(|| "/".into())
    }

    /// What comes of an answer. An error is where to go when there is no such
    /// visit, or nobody knows: that may be otherwise a moment later.
    async fn end_visit(
        &self,
        provider: Provider,
        answer: Answer,
        browser: &Browser,
        headers: &HeaderMap,
    ) -> Result<Ended, String> {
        let state = answer.state.as_deref().unwrap_or_default();
        let visit = match self.take_pending::<Visit>("visit", state).await {
            Ok(Some(visit)) => visit,
            Ok(None) => return Err(back(provider, "/", &Why::Expired)),
            Err(e) => return Err(back(provider, "/", &e.into())),
        };
        let came = self.come_back(provider, &visit, answer, browser, headers);
        let (to, cookie) = match came.await {
            Ok(Some(signed_in)) => {
                signed_in.done(self, provider.as_str(), browser).await;
                (visit.next, Some(signed_in.cookie))
            }
            // Another way to sign in was added; the session stays.
            Ok(None) => (visit.next, None),
            Err(why) => (back(provider, &visit.next, &why), None),
        };
        Ok(Ended { to, cookie })
    }

    async fn come_back(
        &self,
        provider: Provider,
        visit: &Visit,
        answer: Answer,
        browser: &Browser,
        headers: &HeaderMap,
    ) -> Result<Option<SignedIn>, Why> {
        // Somebody who got hold of a `state` cannot finish the visit in
        // another browser, nor have somebody else finish theirs.
        let same_browser = session::cookie(headers, self.visit_cookie())
            .is_some_and(|value| secret::hash(value) == visit.browser);
        if !same_browser {
            return Err(Why::Expired);
        }
        let known = self.providers.get(provider)?;
        let issuer = answer.iss.as_deref();
        if visit.provider != provider || !known.may_be_from(issuer) {
            // An answer of one provider passed off as another's.
            return Err(Error::Forbidden("the answer is not from that provider".into()).into());
        }
        if let Some(error) = answer.error {
            return Err(match error.as_str() {
                "access_denied" | "consent_required" | "interaction_required" => Why::Cancelled,
                _ => Error::Unavailable(format!("the provider says {error:?}")).into(),
            });
        }
        let code = answer
            .code
            .ok_or_else(|| Error::Invalid("the provider sent no code".into()))?;
        let token = known
            .fetch_id_token(&self.http, &code, &visit.verifier, &self.callback(provider))
            .await?;
        let somebody = known.verify(&self.http, &token, &visit.nonce).await?;
        match visit.adding {
            Some(person) => {
                // The same person still, not whoever signed in here since.
                let who = self.who(headers).await?.map(|who| who.user);
                if who != Some(person) {
                    return Err(Why::Expired);
                }
                self.add_identity(provider, somebody, person).await?;
                Ok(None)
            }
            None => self
                .sign_in_with(provider, somebody, visit, browser)
                .await
                .map(Some),
        }
    }

    async fn sign_in_with(
        &self,
        provider: Provider,
        somebody: Somebody,
        visit: &Visit,
        browser: &Browser,
    ) -> Result<SignedIn, Why> {
        let known = ask!(self.store, db => find(provider, &somebody).fetch_optional(db))?;
        // The mailbox's key is made before the transaction, and only for
        // those who are new and may come in.
        let new = match known {
            Some(_) => None,
            None => {
                let admitted = self
                    .may_sign_up(visit.invite.as_deref())
                    .await?
                    .map_err(Why::NoSignUp)?;
                let name = somebody.name.clone();
                let new = NewPerson::new(self, Uuid::new_v4(), name, somebody.email.clone());
                Some((new.await?, admitted))
            }
        };
        let (signed_in, is_new) = transaction!(self.store, tx => {
            // Again: they may have come in by another tab meanwhile.
            let known = find(provider, &somebody).fetch_optional(&mut *tx).await?;
            match (known, &new) {
                (Some(row), _) => {
                    let person = row.try_get("person")?;
                    (self.sign_in(tx, person, browser, visit.remember).await?, false)
                }
                (None, Some((new, admitted))) => {
                    new.add(self, tx).await?;
                    admitted.come_in(tx, new.id).await?;
                    insert(tx, provider, &somebody, new.id).await?;
                    (self.sign_in(tx, new.id, browser, visit.remember).await?, true)
                }
                // They were removed at this very moment.
                (None, None) => return Err(Failed::from(Error::SignedOut)),
            }
        })
        .map_err(|e| match e {
            // Somebody else has come with the same invitation meanwhile.
            Error::Forbidden(_) => Why::NoSignUp(NoSignUp::Invite),
            e => Why::Failed(e),
        })?;
        if is_new {
            tracing::info!(person = %signed_in.person, how = provider.as_str(), "signed up");
        }
        Ok(signed_in)
    }

    async fn add_identity(
        &self,
        provider: Provider,
        somebody: Somebody,
        person: Uuid,
    ) -> Result<(), Why> {
        let added = transaction!(self.store, tx => {
            Store::turn(tx, person).await?;
            match find(provider, &somebody).fetch_optional(&mut *tx).await? {
                Some(row) => row.try_get::<Uuid, _>("person")? == person,
                None => {
                    insert(tx, provider, &somebody, person).await?;
                    // Shown in the account, where there was none.
                    sqlx::query("UPDATE people SET email = $2 WHERE id = $1 AND email IS NULL")
                        .bind(person)
                        .bind(&somebody.email)
                        .execute(&mut *tx)
                        .await?;
                    true
                }
            }
        })?;
        if !added {
            return Err(Why::Taken);
        }
        tracing::info!(%person, how = provider.as_str(), "added a way to sign in");
        Ok(())
    }
}

type Query1<'q> = sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>;

fn find(provider: Provider, somebody: &Somebody) -> Query1<'_> {
    sqlx::query(
        "SELECT i.person FROM identities i JOIN people p ON p.id = i.person \
         WHERE i.provider = $1 AND i.subject = $2",
    )
    .bind(provider.as_str())
    .bind(&somebody.subject)
}

async fn insert(
    tx: &mut sqlx::PgConnection,
    provider: Provider,
    somebody: &Somebody,
    person: Uuid,
) -> Result<(), Failed> {
    sqlx::query(
        "INSERT INTO identities (provider, subject, id, person, email, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(provider.as_str())
    .bind(&somebody.subject)
    .bind(Uuid::new_v4())
    .bind(person)
    .bind(&somebody.email)
    .bind(now())
    .execute(tx)
    .await?;
    Ok(())
}

/// Who a provider says it is.
#[derive(Debug, PartialEq, Eq)]
struct Somebody {
    /// Theirs for good at this provider.
    subject: String,
    name: String,
    /// To show; it proves nothing.
    email: Option<String>,
}

/// The keys a provider signs with.
struct Keys {
    fetched: Instant,
    keys: Arc<Vec<Jwk>>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    n: Option<String>,
    e: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    /// Microsoft: whose tokens it signs, `{tenantid}` for every tenant's.
    issuer: Option<String>,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: Option<String>,
    /// What has to be understood besides; we know of nothing.
    crit: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    azp: Option<String>,
    exp: f64,
    nbf: Option<f64>,
    nonce: Option<String>,
    tid: Option<String>,
    name: Option<String>,
    email: Option<String>,
    preferred_username: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

/// How far our clock and a provider's may differ, in seconds.
const SKEW: f64 = 120.0;
const KEYS_GOOD_FOR: Duration = Duration::from_secs(60 * 60);
/// For a key that is not among them they are fetched again, not more often
/// than this: anybody can name a key.
const KEYS_AGAIN: Duration = Duration::from_secs(60);

fn no_good(why: &str) -> Error {
    Error::Forbidden(format!("the id token: {why}"))
}

impl Known {
    /// Whether an answer that names its sender (RFC 9207; Google does) names
    /// this provider.
    fn may_be_from(&self, issuer: Option<&str>) -> bool {
        match (self.provider, issuer) {
            (_, None) => true,
            (Provider::Google, Some(issuer)) => issuer == self.endpoints.issuer,
            (Provider::Microsoft, Some(issuer)) => self
                .endpoints
                .issuer
                .split_once(TENANT)
                .is_some_and(|(start, end)| issuer.starts_with(start) && issuer.ends_with(end)),
        }
    }

    async fn fetch_id_token(
        &self,
        http: &reqwest::Client,
        code: &str,
        verifier: &str,
        redirect: &str,
    ) -> Result<String> {
        #[derive(Deserialize)]
        struct Tokens {
            id_token: Option<String>,
        }
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        let unavailable =
            |e: reqwest::Error| Error::Unavailable(format!("the provider: {}", e.without_url()));
        let response = http
            .post(&self.endpoints.token)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect),
                ("client_id", &self.client.id),
                ("client_secret", &self.client.secret),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .map_err(unavailable)?;
        let status = response.status();
        let answer = read(response).await?;
        if !status.is_success() {
            let error = serde_json::from_slice::<Refusal>(&answer)
                .map_or_else(|_| "nothing more".into(), |refusal| refusal.error);
            return Err(Error::Unavailable(format!(
                "the provider answered {status} for the code: {error}"
            )));
        }
        serde_json::from_slice::<Tokens>(&answer)
            .ok()
            .and_then(|tokens| tokens.id_token)
            .ok_or_else(|| no_good("there is none"))
    }

    async fn verify(&self, http: &reqwest::Client, token: &str, nonce: &str) -> Result<Somebody> {
        let mut parts = token.split('.');
        let (Some(header), Some(claims), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(no_good("it has not three parts"));
        };
        let read = |part: &str| {
            URL_SAFE_NO_PAD
                .decode(part)
                .map_err(|_| no_good("it is not base64url"))
        };
        let parsed: Header =
            serde_json::from_slice(&read(header)?).map_err(|_| no_good("its header"))?;
        // The one algorithm every provider has to have. What the token names
        // decides nothing.
        if parsed.alg != "RS256" || parsed.crit.is_some() {
            return Err(no_good("it is not signed with RS256 alone"));
        }
        let signed = &token.as_bytes()[..header.len() + 1 + claims.len()];
        let signature = read(signature)?;
        let key = self
            .key(http, parsed.kid.as_deref())
            .await?
            .ok_or_else(|| no_good("it is signed with a key the provider does not have"))?;
        key.verify(signed, &signature)?;
        let claims: Claims =
            serde_json::from_slice(&read(claims)?).map_err(|_| no_good("its claims"))?;
        self.check(claims, &key, nonce)
    }

    fn check(&self, claims: Claims, key: &Jwk, nonce: &str) -> Result<Somebody> {
        let subject = match self.provider {
            Provider::Google => {
                // Google writes it both ways.
                let bare = self.endpoints.issuer.trim_start_matches("https://");
                if claims.iss != self.endpoints.issuer && claims.iss != bare {
                    return Err(no_good("it is from somebody else"));
                }
                claims.sub.clone()
            }
            Provider::Microsoft => {
                // Every tenant's tokens are from an issuer of its own, and a
                // key that signs for one tenant signs for no other.
                let tenant = claims
                    .tid
                    .as_deref()
                    .filter(|tid| Uuid::try_parse(tid).is_ok())
                    .ok_or_else(|| no_good("it names no tenant"))?;
                let expected = self.endpoints.issuer.replace(TENANT, tenant);
                if claims.iss != expected {
                    return Err(no_good("its issuer is not its tenant's"));
                }
                let signs_for = key.issuer.as_deref().unwrap_or(&self.endpoints.issuer);
                if signs_for.replace(TENANT, tenant) != expected {
                    return Err(no_good("its key does not sign for that tenant"));
                }
                format!("{tenant}/{}", claims.sub)
            }
        };
        let for_us = match &claims.aud {
            Audience::One(aud) => *aud == self.client.id,
            Audience::Many(auds) => {
                auds.contains(&self.client.id)
                    && (auds.len() == 1 || claims.azp.as_deref() == Some(&self.client.id))
            }
        };
        if !for_us
            || claims
                .azp
                .as_ref()
                .is_some_and(|azp| *azp != self.client.id)
        {
            return Err(no_good("it is for another client"));
        }
        let now = now() as f64 / 1000.0;
        if claims.exp + SKEW < now {
            return Err(no_good("it has expired"));
        }
        if claims.nbf.is_some_and(|nbf| nbf - SKEW > now) {
            return Err(no_good("it is not valid yet"));
        }
        let ours = |theirs: &String| secret::same(theirs.as_bytes(), nonce.as_bytes());
        if !claims.nonce.as_ref().is_some_and(ours) {
            return Err(no_good("it was not made for this sign-in"));
        }
        if claims.sub.is_empty() || claims.sub.len() > 255 {
            return Err(no_good("its subject"));
        }
        let email = claims
            .email
            .or(claims.preferred_username)
            .and_then(|email| clean_name(&email, 254));
        let name = claims
            .name
            .as_deref()
            .and_then(|name| clean_name(name, 100))
            .or_else(|| clean_name(email.as_deref()?.split('@').next()?, 100))
            .unwrap_or_else(|| "Envelope".into());
        Ok(Somebody {
            subject,
            name,
            email,
        })
    }

    /// The provider's key of this name, from those fetched lately.
    async fn key(&self, http: &reqwest::Client, kid: Option<&str>) -> Result<Option<Arc<Jwk>>> {
        // Held while fetching: the others wait for the same answer.
        let mut held = self.keys.lock().await;
        let age = held.as_ref().map(|keys| keys.fetched.elapsed());
        let find = |held: &Option<Keys>| held.as_ref().and_then(|keys| keys.find(kid));
        let found = find(&held);
        let fetch = match age {
            None => true,
            Some(age) => age > KEYS_GOOD_FOR || (found.is_none() && age > KEYS_AGAIN),
        };
        if !fetch {
            return Ok(found);
        }
        match fetch_keys(http, &self.endpoints.keys).await {
            Ok(keys) => {
                *held = Some(Keys {
                    fetched: Instant::now(),
                    keys: Arc::new(keys),
                });
                Ok(find(&held))
            }
            // Providers keep their keys for days.
            Err(e) if found.is_some() => {
                tracing::warn!(error = ?e, "going on with the provider's keys from before");
                Ok(found)
            }
            Err(e) => Err(e),
        }
    }
}

impl Keys {
    fn find(&self, kid: Option<&str>) -> Option<Arc<Jwk>> {
        let i = self
            .keys
            .iter()
            .position(|key| key.kid.is_some() && key.kid.as_deref() == kid)?;
        Some(Arc::new(self.keys[i].clone()))
    }
}

/// An answer of a provider, which is never long.
async fn read(response: reqwest::Response) -> Result<Bytes> {
    envelope_net::read_limited(response, 256 * 1024)
        .await
        .map_err(|e| Error::Unavailable(format!("the provider: {e}")))
}

async fn fetch_keys(http: &reqwest::Client, url: &str) -> Result<Vec<Jwk>> {
    let failed =
        |e: reqwest::Error| Error::Unavailable(format!("the provider's keys: {}", e.without_url()));
    let response = http
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let keys: Jwks = serde_json::from_slice(&read(response).await?)
        .map_err(|e| Error::Unavailable(format!("the provider's keys: {e}")))?;
    // Keys of a kind we do not know are none of our business.
    Ok(keys
        .keys
        .into_iter()
        .filter_map(|key| serde_json::from_value::<Jwk>(key).ok())
        .filter(|key| key.kty == "RSA" && key.usage.as_deref().is_none_or(|u| u == "sig"))
        .collect())
}

impl Clone for Jwk {
    fn clone(&self) -> Jwk {
        Jwk {
            kty: self.kty.clone(),
            kid: self.kid.clone(),
            n: self.n.clone(),
            e: self.e.clone(),
            usage: self.usage.clone(),
            issuer: self.issuer.clone(),
        }
    }
}

impl Jwk {
    /// At least 2048 bits, PKCS #1 v1.5 with SHA-256.
    fn verify(&self, signed: &[u8], signature: &[u8]) -> Result<()> {
        let part = |part: &Option<String>| {
            part.as_deref()
                .and_then(|text| URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok())
                .ok_or_else(|| Error::Unavailable("a key of the provider does not read".into()))
        };
        let (n, e) = (part(&self.n)?, part(&self.e)?);
        RsaPublicKeyComponents {
            n: n.strip_prefix(&[0]).unwrap_or(&n),
            e: &e[..],
        }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed, signature)
        .map_err(|_| no_good("its signature is wrong"))
    }
}
