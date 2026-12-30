//! The people of Envelope Cloud, in PostgreSQL or Aurora DSQL: how they sign
//! in, on which devices, which agents they let into their mailbox, and the
//! wrapped keys of the mailboxes. ROUTES.md has every request and answer.

mod agents;
mod devices;
mod directory;
mod ended;
mod invites;
mod keys;
mod limit;
mod oauth;
mod oidc;
mod operator;
mod origin;
mod passkeys;
mod people;
mod secret;
mod session;
mod state;
mod store;
#[cfg(test)]
mod tests;

use std::net::IpAddr;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use envelope_cloud::{Error, Result};
use http::HeaderMap;
use http::header::{CACHE_CONTROL, HeaderValue};
use tracing::Instrument;
use url::Url;
use uuid::Uuid;

pub use operator::Somebody;
pub use origin::{SameOrigin, SameOriginService};
pub use session::NotNow;

use crate::limit::{Client, Kind};
use crate::state::{Inner, Outside};
use crate::store::{ask, transaction};

/// A client registered with Google or Microsoft.
#[derive(Clone)]
pub struct ProviderClient {
    pub id: String,
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignUps {
    Open,
    /// With one of these codes, any number of people each, or with the
    /// invitation of somebody who may invite.
    Invite(Vec<String>),
    Closed,
}

#[derive(Clone)]
pub struct Config {
    /// `https://envelope.example.com`, without a path.
    pub public_url: Url,
    /// `postgres://…`, or `dsql://[role@]<endpoint>[/<schema>]`: without a
    /// schema the tables are in the one named as the role.
    pub database: String,
    /// `kms:<key arn>` or `file:<path>` (32 bytes, base64).
    pub keys: String,
    pub cell: String,
    pub sign_ups: SignUps,
    pub google: Option<ProviderClient>,
    pub microsoft: Option<ProviderClient>,
    /// Requests come through Cloudflare, which says in `CF-Connecting-IP`
    /// where from. Anywhere else that header is anybody's word, and the
    /// connection's address counts (`into_make_service_with_connect_info`).
    pub cloudflare: bool,
    pub version: String,
}

/// The people the server knows. Cheap to clone.
#[derive(Clone)]
pub struct Accounts {
    inner: Arc<Inner>,
}

impl Deref for Accounts {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl Accounts {
    /// Connects to the database and brings its schema up to date.
    pub async fn connect(config: Config) -> Result<Accounts> {
        let outside = Outside::new(&config.version)?;
        Accounts::with(config, outside).await
    }

    /// As [`Accounts::connect`], with other providers than the real ones.
    async fn with(config: Config, outside: Outside) -> Result<Accounts> {
        let accounts = Accounts {
            inner: Arc::new(Inner::new(config, outside).await?),
        };
        // What expired goes some times a day, sign-ins that were never finished
        // every ten minutes, for as long as somebody has a use for this. Nothing
        // waits for it: every query looks at the time itself.
        let inner = Arc::downgrade(&accounts.inner);
        tokio::spawn(async move {
            for round in 0u64.. {
                tokio::time::sleep(Duration::from_secs(10 * 60)).await;
                let Some(inner) = inner.upgrade() else { break };
                inner.store.sweep(round % 36 == 0).await;
            }
        });
        Ok(accounts)
    }

    /// Every route of docs/CLOUD.md about people: `/api/session`, `/auth`,
    /// `/api/passkeys`, `/api/recovery`, `/api/identities`, `/api/devices`,
    /// `/api/invites`, `/api/agents` (not its log, and not `DELETE`, see
    /// [`Accounts::remove_agent`]), `PATCH /api/account`, `/oauth` (not the
    /// page, see [`Accounts::authorize`]), `/api/oauth`, `/.well-known`.
    pub fn router(&self) -> axum::Router {
        let ours = people::routes()
            .merge(passkeys::routes())
            .merge(devices::routes())
            .merge(invites::routes())
            .merge(agents::routes())
            .merge(oauth::our_routes())
            .layer(SameOrigin::new(&self.config.public_url))
            // Pages that browsers are sent to, from there and back.
            .merge(oidc::routes())
            .layer(axum::middleware::map_response(never_kept));
        ours.merge(oauth::open_routes(self))
            .layer(DefaultBodyLimit::max(64 * 1024))
            .layer(axum::middleware::from_fn(to_the_end))
            .with_state(self.clone())
    }

    /// Ends a person's account at once: nobody can sign in as them any more,
    /// no session and no token works, and the key of their mailbox is gone.
    /// Their id is kept until [`Accounts::delete`], when the mailbox is erased,
    /// too: a server that stops in between finds it in [`Accounts::leaving`].
    ///
    /// Again, or for somebody who is not there, does nothing. After an error
    /// they may be gone or not, so whoever gets one has to try again.
    pub async fn leave(&self, user: Uuid) -> Result<()> {
        // In one step, so that nobody is ever half there. Few rows each: all
        // of these are limited per person.
        let grants = transaction!(self.store, tx => {
            let cell = sqlx::query_scalar::<_, String>(
                "DELETE FROM people WHERE id = $1 RETURNING cell",
            )
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(cell) = cell {
                sqlx::query("INSERT INTO leaving (id, cell, since) VALUES ($1, $2, $3)")
                    .bind(user)
                    .bind(cell)
                    .bind(now())
                    .execute(&mut *tx)
                    .await?;
            }
            for statement in [
                "DELETE FROM sessions WHERE person = $1",
                "DELETE FROM passkeys WHERE person = $1",
                "DELETE FROM identities WHERE person = $1",
                "DELETE FROM push_targets WHERE person = $1",
                "DELETE FROM ended_agents WHERE person = $1",
                // Also the one they came with: it has their name.
                "DELETE FROM invites WHERE person = $1 OR used_by = $1",
                // The others have an end of their own.
                "DELETE FROM tokens WHERE kind = 'token' AND grant_id IN \
                 (SELECT id FROM grants WHERE person = $1)",
            ] {
                sqlx::query(statement).bind(user).execute(&mut *tx).await?;
            }
            sqlx::query_scalar::<_, Uuid>("DELETE FROM grants WHERE person = $1 RETURNING id")
                .bind(user)
                .fetch_all(&mut *tx)
                .await?
        })?;
        self.known.end(user);
        tracing::info!(person = %user, "ended an account");
        // They are gone, whatever becomes of the rest. It opens nothing any
        // more, and what stays of it goes when it has expired.
        if let Err(e) = self.forget_access(user, grants).await {
            tracing::warn!(person = %user, error = ?e, "something is left of an account");
        }
        Ok(())
    }

    /// Deletes the tokens and codes of somebody who is gone. There can be
    /// thousands, so not in one step with them.
    async fn forget_access(&self, user: Uuid, grants: Vec<Uuid>) -> Result<()> {
        for grant in grants {
            self.forget_tokens(grant).await?;
        }
        ask!(self.store, db => sqlx::query(
            "DELETE FROM codes WHERE code IN \
             (SELECT code FROM codes WHERE person = $1 LIMIT 1000)",
        )
        .bind(user)
        .execute(db))
        .map(drop)
    }

    /// The people of this cell who have left and whose mailboxes may not be
    /// erased yet, those who wait longest first. From now on none of them is
    /// known here, either: another process may have ended their accounts.
    pub async fn leaving(&self) -> Result<Vec<Uuid>> {
        let people: Vec<Uuid> = ask!(self.store, db => sqlx::query_scalar(
            "SELECT id FROM leaving WHERE cell = $1 ORDER BY since LIMIT 1000",
        )
        .bind(&self.config.cell)
        .fetch_all(db))?;
        for id in &people {
            self.known.end(*id);
        }
        Ok(people)
    }

    /// Forgets a person altogether, once their mailbox is erased. Does what
    /// [`Accounts::leave`] does if nobody has done so before.
    pub async fn delete(&self, user: Uuid) -> Result<()> {
        self.leave(user).await?;
        ask!(self.store, db => sqlx::query("DELETE FROM leaving WHERE id = $1")
            .bind(user)
            .execute(db))
        .map(drop)
    }

    /// Whether the database answers, or did within the last minute: whoever
    /// watches the server asks all the time.
    pub async fn ready(&self) -> Result<()> {
        if now() - self.ready_at.load(Ordering::Relaxed) < 60_000 {
            return Ok(());
        }
        ask!(self.store, db => sqlx::query("SELECT 1").execute(db))?;
        self.ready_at.store(now(), Ordering::Relaxed);
        Ok(())
    }

    /// Counts a request to a route outside [`Accounts::router`] that makes
    /// this server ask another one, as [`Accounts::authorize`] can: an error
    /// when its address had too many. `peer` is the connection's address.
    pub fn may_ask(&self, headers: &HeaderMap, peer: Option<IpAddr>) -> Result<()> {
        self.limits
            .take(Kind::Consent, Client::from(&self.config, headers, peer))
    }
}

/// Unix milliseconds.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A layer that answers in a task of its own. A handler ends where it is when the
/// browser has gone, which can be after the database has revoked something and
/// before this process knows: whoever had it would go on for as long as it is
/// remembered.
pub async fn to_the_end(request: Request, next: Next) -> Response {
    match tokio::spawn(next.run(request).in_current_span()).await {
        Ok(response) => response,
        Err(e) => Error::internal(e).into_response(),
    }
}

/// Answers about people are nobody else's: no cache keeps them.
async fn never_kept(mut response: Response) -> Response {
    response
        .headers_mut()
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

/// A JSON body whose mistakes are answered like every other error.
struct Json<T>(T);

impl<T, S> axum::extract::FromRequest<S> for Json<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Json<T>> {
        match axum::Json::<T>::from_request(request, state).await {
            Ok(axum::Json(value)) => Ok(Json(value)),
            Err(JsonRejection::JsonDataError(e)) => Err(Error::Invalid(e.body_text())),
            Err(e) => Err(Error::Invalid(format!("This request is not valid: {e}"))),
        }
    }
}
