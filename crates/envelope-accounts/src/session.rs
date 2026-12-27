//! Who a request is from: the browser's session by its cookie, an app or an
//! agent by its token.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::response::{IntoResponse, Response};
use envelope_cloud::{Error, Grant, Result, Scope, Scopes, Via, Who};
use http::header::{AUTHORIZATION, COOKIE, USER_AGENT};
use http::request::Parts;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use moka::policy::EvictionPolicy;
use serde_json::json;
use sqlx::postgres::PgConnection;
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

use crate::limit::{Client, Kind};
use crate::oauth;
use crate::secret::{self, Digest};
use crate::store::{self, Failed, ask, transaction};
use crate::{Accounts, now};

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;
/// How long a browser stays signed in without being used.
const SESSION: i64 = 365 * DAY;
/// The same for one that is not the person's own. Its cookie ends with the
/// browser, unless the browser brings it back at its next start.
const VISIT: i64 = 12 * 60 * MINUTE;
/// Browsers of one person; beyond that the longest unused is signed out.
const MAX_SESSIONS: i64 = 100;
/// How long after signing in a browser may do what outlives its session.
const FRESH: i64 = 15 * MINUTE;
/// "Last seen" and "last used" are not written more often than this.
const SEEN_EVERY: i64 = 30 * MINUTE;

/// How long the answer for a good session or token is used again before the
/// database is asked. What ends in this process ends at once; what ends in
/// another one, once there is a second cell, ends here after at most this
/// long. Every question costs money at Aurora DSQL, and a device asks all day.
pub const GOOD_FOR: Duration = Duration::from_secs(5 * 60);
/// The same for those that are nobody's.
const UNKNOWN_FOR: Duration = Duration::from_secs(30);
/// How old an answer may be to go by when the database gives none.
const BEFORE: Duration = Duration::from_secs(15 * 60);

/// The web app says with this who it thinks is signed in. A tab that slept
/// while somebody else signed in to the browser gets nothing of theirs.
pub const PERSON: HeaderName = HeaderName::from_static("x-envelope-person");

pub const ACCESS: &str = "enva_";
pub const REFRESH: &str = "envr_";
/// Made by a person, for an agent.
pub const BY_HAND: &str = "env_";

/// What a request brought, as the database knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Credential {
    Session(Digest),
    Token(Digest),
}

pub struct Found {
    pub who: Who,
    /// When a browser signed in.
    since: Option<i64>,
    expires_at: Option<i64>,
    /// A browser that stays signed in when it is closed.
    remembered: bool,
}

#[derive(Clone)]
struct Answer {
    /// `None` for what is nobody's any more.
    found: Option<Arc<Found>>,
    good_for: Duration,
}

struct GoodFor;

impl moka::Expiry<Credential, Answer> for GoodFor {
    fn expire_after_create(&self, _: &Credential, answer: &Answer, _: Instant) -> Option<Duration> {
        Some(answer.good_for)
    }
}

/// The credentials seen lately, so that requests do not each ask the database.
pub struct Known {
    recent: moka::future::Cache<Credential, Answer>,
    /// For when the database does not answer: nobody can be signed out then
    /// either, so what was true some minutes ago still is.
    before: moka::sync::Cache<Credential, Arc<Found>>,
    /// Sessions, grants and people that ended here. Longer than anything
    /// above is kept, so what ended stays so whatever is still in there, or
    /// was being looked up at the time.
    ended: moka::sync::Cache<Uuid, ()>,
}

impl Known {
    pub fn new() -> Known {
        Known {
            recent: moka::future::Cache::builder()
                .max_capacity(50_000)
                .expire_after(GoodFor)
                .build(),
            before: moka::sync::Cache::builder()
                .max_capacity(50_000)
                .time_to_live(BEFORE)
                .build(),
            ended: moka::sync::Cache::builder()
                .max_capacity(200_000)
                // The default policy may refuse a new entry; these must go in.
                .eviction_policy(EvictionPolicy::lru())
                .time_to_live(2 * (BEFORE + GOOD_FOR))
                .build(),
        }
    }

    /// A session, a grant or a person is no more, from now on.
    pub fn end(&self, id: Uuid) {
        self.ended.insert(id, ());
    }

    pub fn has_ended(&self, id: Uuid) -> bool {
        self.ended.contains_key(&id)
    }

    /// As if some minutes had passed.
    #[cfg(test)]
    pub async fn forget_recent(&self) {
        self.recent.invalidate_all();
        self.recent.run_pending_tasks().await;
    }
}

impl Accounts {
    pub(crate) async fn find_who(&self, headers: &HeaderMap) -> Result<Option<Who>> {
        Ok(self.found(headers).await?.map(|found| found.who.clone()))
    }

    /// The person a request is from; never an agent.
    pub(crate) async fn person(&self, headers: &HeaderMap) -> Result<Who> {
        let who = self.find_who(headers).await?;
        person(&who.ok_or(Error::SignedOut)?)
    }

    /// Counts a change by this session or app ([`Kind::Change`]).
    pub(crate) fn may_change(&self, who: &Who) -> Result<()> {
        self.limits.take(Kind::Change, Client::known(who.id()))
    }

    /// Who a request is from, if they have signed in to this browser within
    /// the last minutes. Else the answer is 403 of the kind `signInAgain`, upon
    /// which the web app asks for the passkey and sends the request again.
    ///
    /// For all that outlives a session or keeps the owner of an account out of
    /// it. Whoever finds a browser open, or has got hold of an app's token,
    /// could otherwise stay for good when that device has long been signed out.
    pub async fn just_signed_in(&self, headers: &HeaderMap) -> Result<Who, NotNow> {
        let found = self.found(headers).await?.ok_or(Error::SignedOut)?;
        let who = person(&found.who)?;
        if matches!(who.via, Via::Browser(_)) && found.since.is_some_and(|at| now() - at < FRESH) {
            return Ok(who);
        }
        tracing::info!(person = %who.user, device = %who.id(), "has to sign in again for this");
        Err(NotNow::SignInAgain)
    }

    pub(crate) async fn found(&self, headers: &HeaderMap) -> Result<Option<Arc<Found>>> {
        let Some(credential) = self.credential(headers) else {
            return Ok(None);
        };
        // Those who ask for the same at once wait for one answer.
        let answer = self
            .known
            .recent
            .try_get_with(credential, self.find(credential))
            .await
            .map_err(|e: Arc<Error>| match &*e {
                Error::Unavailable(why) => Error::Unavailable(why.clone()),
                other => Error::Internal(format!("{other:?}")),
            })?;
        Ok(answer.found.filter(|found| {
            found.expires_at.is_none_or(|at| at > now())
                && !self.known.has_ended(found.who.id())
                && !self.known.has_ended(found.who.user)
                && is_expected(headers, found.who.user)
        }))
    }

    fn credential(&self, headers: &HeaderMap) -> Option<Credential> {
        // With an `Authorization` header the cookie does not count, not even
        // when the token is no good: `SameOrigin` lets such requests through.
        if let Some(value) = headers.get(AUTHORIZATION) {
            let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
            let token = token.trim();
            let is_ours = |prefix| self.mark.is_token(prefix, token);
            return (scheme.eq_ignore_ascii_case("bearer")
                && (is_ours(ACCESS) || is_ours(BY_HAND)))
            .then(|| Credential::Token(secret::digest(token.as_bytes())));
        }
        cookie(headers, self.session_cookie())
            .filter(|value| self.mark.is_token("", value))
            .map(|value| Credential::Session(secret::digest(value.as_bytes())))
    }

    async fn find(&self, credential: Credential) -> Result<Answer> {
        let found = match credential {
            Credential::Session(token) => self.find_session(&secret::written(&token)).await,
            Credential::Token(token) => self.find_token(&secret::written(&token)).await,
        };
        match found {
            Ok(Some(found)) => {
                let found = Arc::new(found);
                self.known.before.insert(credential, found.clone());
                // Some sooner than others, so that they do not all ask again
                // together after a start.
                let sooner = u16::from_le_bytes(secret::random()) % 60_000;
                Ok(Answer {
                    found: Some(found),
                    good_for: GOOD_FOR - Duration::from_millis(sooner.into()),
                })
            }
            Ok(None) => {
                self.known.before.invalidate(&credential);
                Ok(Answer {
                    found: None,
                    good_for: UNKNOWN_FOR,
                })
            }
            Err(e) => match self.known.before.get(&credential) {
                Some(found) if matches!(e, Error::Unavailable(_)) => {
                    tracing::warn!(error = ?e, "going by who it was some minutes ago");
                    Ok(Answer {
                        found: Some(found),
                        good_for: UNKNOWN_FOR,
                    })
                }
                _ => Err(e),
            },
        }
    }

    async fn find_session(&self, token: &str) -> Result<Option<Found>> {
        let now = now();
        let row = ask!(self.store, db => sqlx::query(
            "SELECT s.id, s.person, s.lasts, s.created_at, s.seen_at, s.expires_at FROM sessions s \
             JOIN people p ON p.id = s.person WHERE s.token = $1 AND s.expires_at > $2",
        )
        .bind(token)
        .bind(now)
        .fetch_optional(db))?;
        let Some(row) = row else { return Ok(None) };
        let read = |row: &PgRow| -> Result<_, sqlx::Error> {
            let found = Found {
                who: Who {
                    user: row.try_get("person")?,
                    via: Via::Browser(row.try_get("id")?),
                },
                since: Some(row.try_get("created_at")?),
                expires_at: Some(row.try_get("expires_at")?),
                remembered: row.try_get::<i64, _>("lasts")? >= SESSION,
            };
            Ok((found, row.try_get::<i64, _>("seen_at")?))
        };
        let (found, seen_at) = read(&row).map_err(Failed::Db)?;
        if now - seen_at > SEEN_EVERY {
            self.seen_session(token.to_owned(), now);
        }
        Ok(Some(found))
    }

    async fn find_token(&self, token: &str) -> Result<Option<Found>> {
        let now = now();
        let row = ask!(self.store, db => sqlx::query(
            "SELECT t.expires_at AS token_expires_at, b.token IS NOT NULL AS is_new, g.id, \
             g.person, g.kind, g.name, g.scopes, g.accounts, g.used_at, g.expires_at \
             FROM tokens t JOIN grants g ON g.id = t.grant_id JOIN people p ON p.id = g.person \
             LEFT JOIN tokens b ON b.token = t.came_from AND b.replaced_at IS NULL \
             WHERE t.token = $1 AND t.kind <> 'refresh' AND g.resource = $2",
        )
        .bind(token)
        .bind(&self.resource)
        .fetch_optional(db))?;
        let Some(row) = row else { return Ok(None) };
        let read = |row: &PgRow| -> Result<_, sqlx::Error> {
            let via = via(row)?;
            let ends: [Option<i64>; 2] =
                [row.try_get("token_expires_at")?, row.try_get("expires_at")?];
            let found = Found {
                who: Who {
                    user: row.try_get("person")?,
                    via,
                },
                since: None,
                expires_at: ends.into_iter().flatten().min(),
                remembered: false,
            };
            Ok((found, row.try_get("is_new")?, row.try_get("used_at")?))
        };
        let (found, is_new, used_at): (_, bool, Option<i64>) = read(&row).map_err(Failed::Db)?;
        if found.expires_at.is_some_and(|at| at <= now) {
            return Ok(None);
        }
        if is_new {
            // Before it is good for anything: from here on its client can rely
            // on it.
            match self.first_use(token, now).await {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                // The one before stays good for longer, which harms nobody.
                // The next lookup tries again.
                Err(e) => log_unseen::<()>(Err(e)),
            }
        } else if used_at.is_none_or(|at| now - at > SEEN_EVERY) {
            self.seen_grant(found.who.id(), now);
        }
        Ok(Some(found))
    }

    /// What a person lets an agent do at this moment, by its grant alone.
    pub(crate) async fn find_grant(&self, user: Uuid, id: Uuid) -> Result<Option<Arc<Grant>>> {
        if self.known.has_ended(id) || self.known.has_ended(user) {
            return Ok(None);
        }
        let row = ask!(self.store, db => sqlx::query(
            "SELECT id, kind, name, scopes, accounts FROM grants WHERE id = $1 AND person = $2 \
             AND resource = $3 AND (expires_at IS NULL OR expires_at > $4)",
        )
        .bind(id)
        .bind(user)
        .bind(&self.resource)
        .bind(now())
        .fetch_optional(db))?;
        let Some(row) = row else { return Ok(None) };
        Ok(match via(&row).map_err(Failed::Db)? {
            Via::Agent(grant) => Some(grant),
            _ => None,
        })
    }

    /// The first use of an access token: the refresh token it came from is
    /// replaced from now on (oauth/token.rs). `false` when that has given
    /// another one instead at this very moment.
    async fn first_use(&self, token: &str, now: i64) -> Result<bool> {
        transaction!(self.store, tx => {
            let row = sqlx::query("SELECT grant_id, came_from FROM tokens WHERE token = $1")
                .bind(token)
                .fetch_optional(&mut *tx)
                .await?;
            let Some(row) = row else { return Ok(false) };
            sqlx::query("UPDATE grants SET used_at = $2 WHERE id = $1")
                .bind(row.try_get::<Uuid, _>("grant_id")?)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            if let Some(before) = row.try_get::<Option<&str>, _>("came_from")? {
                oauth::replaced(tx, before, now).await?;
            }
            true
        })
    }

    /// Writes down that a browser was here, which also keeps it signed in for
    /// as long again. The request does not wait for it.
    fn seen_session(&self, token: String, now: i64) {
        let accounts = self.clone();
        tokio::spawn(async move {
            log_unseen(ask!(accounts.store, db => sqlx::query(
                "UPDATE sessions SET seen_at = $2, expires_at = $2 + lasts WHERE token = $1",
            )
            .bind(&token)
            .bind(now)
            .execute(db)));
        });
    }

    fn seen_grant(&self, grant: Uuid, now: i64) {
        let accounts = self.clone();
        tokio::spawn(async move {
            log_unseen(ask!(accounts.store, db => sqlx::query(
                "UPDATE grants SET used_at = $2 WHERE id = $1",
            )
            .bind(grant)
            .bind(now)
            .execute(db)));
        });
    }

    pub(crate) fn session_cookie(&self) -> &'static str {
        // The prefix makes browsers insist on https, and keeps hosts beside
        // ours from setting it.
        if self.secure() {
            "__Host-envelope"
        } else {
            "envelope"
        }
    }

    /// `Set-Cookie` for this browser alone, not for its scripts: for some
    /// seconds, or until the browser is closed. An empty value with no time
    /// left deletes it.
    pub(crate) fn set_cookie(&self, name: &str, value: &str, seconds: Option<i64>) -> HeaderValue {
        let secure = if self.secure() { "; Secure" } else { "" };
        let age = seconds.map_or(String::new(), |s| format!("; Max-Age={s}"));
        HeaderValue::from_str(&format!(
            "{name}={value}; Path=/{age}; HttpOnly{secure}; SameSite=Lax"
        ))
        .expect("cookies are made of our own letters")
    }

    pub(crate) fn no_session_cookie(&self) -> HeaderValue {
        self.set_cookie(self.session_cookie(), "", Some(0))
    }

    /// The session's cookie once more, for another year.
    pub(crate) fn renewed_cookie(&self, headers: &HeaderMap, found: &Found) -> Option<HeaderValue> {
        if !found.remembered {
            return None;
        }
        cookie(headers, self.session_cookie())
            .filter(|value| self.mark.is_token("", value))
            .map(|value| self.set_cookie(self.session_cookie(), value, Some(SESSION / 1000)))
    }

    /// Signs a person in, in the browser that asked: a new session with a new
    /// cookie, never one that was there before. When it is not to `remember`
    /// them the session is a short one. Who does not say so and was signed in
    /// here already stays for as long as before.
    pub(crate) async fn sign_in(
        &self,
        tx: &mut PgConnection,
        person: Uuid,
        browser: &Browser,
        remember: Option<bool>,
    ) -> Result<SignedIn, Failed> {
        let now = now();
        let id = Uuid::new_v4();
        let mut lasts = if remember == Some(false) {
            VISIT
        } else {
            SESSION
        };
        // The browser forgets the session it had, so it ends.
        let mut ended = Vec::new();
        if let Some(old) = &browser.session {
            let row =
                sqlx::query("DELETE FROM sessions WHERE token = $1 RETURNING id, person, lasts")
                    .bind(old)
                    .fetch_optional(&mut *tx)
                    .await?;
            if let Some(row) = row {
                let whose: Uuid = row.try_get("person")?;
                let was: Uuid = row.try_get("id")?;
                if whose == person {
                    if remember.is_none() {
                        lasts = row.try_get("lasts")?;
                    }
                    // This browser goes on getting its notifications.
                    sqlx::query(
                        "UPDATE push_targets SET device = $3 WHERE person = $1 AND device = $2",
                    )
                    .bind(whose)
                    .bind(was)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                } else {
                    sqlx::query("DELETE FROM push_targets WHERE person = $1 AND device = $2")
                        .bind(whose)
                        .bind(was)
                        .execute(&mut *tx)
                        .await?;
                }
                ended.push(was);
            }
        }
        let too_many: Vec<Uuid> = sqlx::query_scalar(
            "DELETE FROM sessions WHERE token IN (SELECT token FROM sessions WHERE person = $1 \
             ORDER BY seen_at DESC OFFSET $2) RETURNING id",
        )
        .bind(person)
        .bind(MAX_SESSIONS - 1)
        .fetch_all(&mut *tx)
        .await?;
        ended.extend(too_many);

        let value = self.mark.token("");
        sqlx::query(
            "INSERT INTO sessions (token, id, person, name, lasts, created_at, seen_at, \
             expires_at) VALUES ($1, $2, $3, $4, $5, $6, $6, $7)",
        )
        .bind(secret::hash(&value))
        .bind(id)
        .bind(person)
        .bind(&browser.name)
        .bind(lasts)
        .bind(now)
        .bind(now + lasts)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE people SET seen_at = $2 WHERE id = $1")
            .bind(person)
            .bind(now)
            .execute(tx)
            .await?;
        Ok(SignedIn {
            person,
            session: id,
            cookie: self.set_cookie(
                self.session_cookie(),
                &value,
                (lasts >= SESSION).then_some(SESSION / 1000),
            ),
            ended,
        })
    }
}

pub fn log_unseen<T>(done: Result<T>) {
    if let Err(e) = done {
        tracing::warn!(error = ?e, "could not write down who was here");
    }
}

/// Who comes with a grant: an agent held to it, or an app of ours.
fn via(row: &PgRow) -> Result<Via, sqlx::Error> {
    let id = row.try_get("id")?;
    let kind: &str = row.try_get("kind")?;
    let scopes = Scopes::parse(row.try_get("scopes")?);
    // Everything an agent is kept from hangs on this: both have to say that it
    // is an app of ours.
    if kind == "app" && scopes.contains(Scope::App) {
        return Ok(Via::App(id));
    }
    Ok(Via::Agent(Arc::new(Grant {
        id,
        name: row.try_get("name")?,
        scopes: scopes.intersection(Scopes::agent()),
        accounts: accounts(row)?,
        by_hand: kind == "token",
    })))
}

/// The `accounts` of a grant or a code: a JSON list, or null for all.
pub fn accounts(row: &PgRow) -> Result<Option<Vec<i64>>, sqlx::Error> {
    match row.try_get::<Option<&str>, _>("accounts")? {
        Some(_) => store::json(row, "accounts").map(Some),
        None => Ok(None),
    }
}

/// A new session, good once its transaction is done.
pub struct SignedIn {
    pub person: Uuid,
    pub session: Uuid,
    pub cookie: HeaderValue,
    /// Sessions that ended with it.
    pub ended: Vec<Uuid>,
}

impl SignedIn {
    /// After the transaction: from now on it counts.
    pub async fn done(&self, accounts: &Accounts, how: &str, browser: &Browser) {
        for id in &self.ended {
            accounts.known.end(*id);
        }
        if !self.ended.is_empty() {
            accounts.targets.invalidate(&self.person).await;
        }
        tracing::info!(
            person = %self.person,
            session = %self.session,
            device = browser.name,
            how,
            "signed in"
        );
    }
}

/// The browser a request is from.
pub struct Browser {
    /// "Firefox on Linux".
    pub name: String,
    /// The hash of the session it has, good or not.
    pub session: Option<String>,
}

impl FromRequestParts<Accounts> for Browser {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        accounts: &Accounts,
    ) -> Result<Browser, Self::Rejection> {
        Ok(Browser {
            name: device_name(&parts.headers),
            session: cookie(&parts.headers, accounts.session_cookie()).map(secret::hash),
        })
    }
}

/// A person signed in to a browser or an app of ours; never an agent.
pub struct Person(pub Who);

impl FromRequestParts<Accounts> for Person {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, accounts: &Accounts) -> Result<Person> {
        let who = accounts.person(&parts.headers).await?;
        if !parts.method.is_safe() {
            accounts.may_change(&who)?;
        }
        Ok(Person(who))
    }
}

fn person(who: &Who) -> Result<Who> {
    if !who.is_person() {
        tracing::warn!(person = %who.user, agent = %who.id(), "an agent asked for its person's settings");
        return Err(Error::Forbidden(
            "Agents have no access to the account itself.".into(),
        ));
    }
    Ok(who.clone())
}

/// A person who has just signed in ([`Accounts::just_signed_in`]).
pub struct Fresh(pub Who);

impl FromRequestParts<Accounts> for Fresh {
    type Rejection = NotNow;

    async fn from_request_parts(parts: &mut Parts, accounts: &Accounts) -> Result<Fresh, NotNow> {
        let who = accounts.just_signed_in(&parts.headers).await?;
        if !parts.method.is_safe() {
            accounts.may_change(&who)?;
        }
        Ok(Fresh(who))
    }
}

/// Why somebody has not just signed in.
#[derive(Debug)]
pub enum NotNow {
    /// It is them, but the sign-in is too long ago, or it is an app of ours
    /// and not a browser.
    SignInAgain,
    /// It is nobody, or an agent, or not known.
    Other(Error),
}

impl From<Error> for NotNow {
    fn from(e: Error) -> NotNow {
        NotNow::Other(e)
    }
}

impl IntoResponse for NotNow {
    fn into_response(self) -> Response {
        match self {
            NotNow::Other(e) => e.into_response(),
            NotNow::SignInAgain => {
                let body = json!({
                    "message": "Sign in again in your browser to do this.",
                    "kind": "signInAgain",
                });
                (StatusCode::FORBIDDEN, axum::Json(body)).into_response()
            }
        }
    }
}

/// Whether this is the person the web app thinks it is, when it says so.
pub fn is_expected(headers: &HeaderMap, person: Uuid) -> bool {
    headers.get(PERSON).is_none_or(|expected| {
        expected
            .to_str()
            .is_ok_and(|expected| Uuid::try_parse(expected) == Ok(person))
    })
}

/// The value of a cookie.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

pub fn device_name(headers: &HeaderMap) -> String {
    let agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let browser = browser(agent).unwrap_or("Browser");
    match system(agent) {
        Some(system) => format!("{browser} on {system}"),
        None => browser.to_owned(),
    }
}

/// Most browsers say they are several; the first of these it says it is.
fn browser(agent: &str) -> Option<&'static str> {
    [
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("Vivaldi/", "Vivaldi"),
        ("YaBrowser/", "Yandex Browser"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Chromium/", "Chromium"),
        ("Safari/", "Safari"),
        ("AppleWebKit/", "Safari"),
    ]
    .into_iter()
    .find_map(|(mark, name)| agent.contains(mark).then_some(name))
}

pub fn system(agent: &str) -> Option<&'static str> {
    [
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("CrOS", "ChromeOS"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("Macintosh", "macOS"),
        ("Linux", "Linux"),
        ("FreeBSD", "FreeBSD"),
    ]
    .into_iter()
    .find_map(|(mark, name)| agent.contains(mark).then_some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_have_short_names() {
        let name = |agent: &str| {
            device_name(&HeaderMap::from_iter([(
                USER_AGENT,
                agent.parse().unwrap(),
            )]))
        };
        for (agent, expected) in [
            (
                "Mozilla/5.0 (X11; Linux x86_64; rv:145.0) Gecko/20100101 Firefox/145.0",
                "Firefox on Linux",
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0",
                "Edge on Windows",
            ),
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, \
                 like Gecko) Version/26.1 Safari/605.1.15",
                "Safari on macOS",
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) CriOS/143.0.0.0 Mobile/15E148 Safari/604.1",
                "Chrome on iPhone",
            ),
            (
                "Mozilla/5.0 (Linux; Android 16; Pixel 10) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/143.0.0.0 Mobile Safari/537.36",
                "Chrome on Android",
            ),
            ("curl/8.17.0", "Browser"),
        ] {
            assert_eq!(name(agent), expected);
        }
        assert_eq!(device_name(&HeaderMap::new()), "Browser");
    }

    #[test]
    fn a_cookie_is_found_among_others() {
        let headers = HeaderMap::from_iter([
            (COOKIE, "a=1; __Host-envelope=x=y".parse().unwrap()),
            (COOKIE, "__Host-envelope-auth=z".parse().unwrap()),
        ]);
        assert_eq!(cookie(&headers, "__Host-envelope"), Some("x=y"));
        assert_eq!(cookie(&headers, "__Host-envelope-auth"), Some("z"));
        assert_eq!(cookie(&headers, "envelope"), None);
    }
}
