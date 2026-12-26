//! The agents a person let in, and tokens made by hand for those that cannot
//! sign in by themselves.

use axum::Router;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use envelope_cloud::{Error, Result, Scopes, Who};
use http::HeaderMap;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::people::{Ended, clean_name};
use crate::session::{self, Fresh, Person};
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, Json, now, secret};

/// Tokens made by hand that one person can have.
const MAX_TOKENS: i64 = 200;
const DAY: i64 = 24 * 60 * 60 * 1000;

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/api/agents", get(list))
        .route("/api/agents/tokens", post(make_token))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Agent {
    id: Uuid,
    name: String,
    uri: Option<String>,
    kind: &'static str,
    scopes: Scopes,
    accounts: Option<Vec<i64>>,
    created_at: i64,
    last_used_at: Option<i64>,
    expires_at: Option<i64>,
}

impl Agent {
    fn read(row: &PgRow) -> Result<Agent, sqlx::Error> {
        let by_hand = row.try_get::<&str, _>("kind")? == "token";
        Ok(Agent {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            uri: row.try_get("uri")?,
            kind: if by_hand { "token" } else { "oauth" },
            scopes: Scopes::parse(row.try_get("scopes")?).intersection(Scopes::agent()),
            accounts: session::accounts(row)?,
            created_at: row.try_get("created_at")?,
            last_used_at: row.try_get("used_at")?,
            // The others renew themselves for as long as they are used.
            expires_at: if by_hand {
                row.try_get("expires_at")?
            } else {
                None
            },
        })
    }
}

async fn list(State(accounts): State<Accounts>, Person(who): Person) -> Result<impl IntoResponse> {
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT id, name, uri, kind, scopes, accounts, created_at, used_at, expires_at \
         FROM grants WHERE person = $1 AND kind <> 'app' \
         AND (expires_at IS NULL OR expires_at > $2) ORDER BY created_at DESC",
    )
    .bind(who.user)
    .bind(now())
    .fetch_all(db))?;
    let agents: Result<Vec<Agent>, sqlx::Error> = rows.iter().map(Agent::read).collect();
    Ok(axum::Json(agents.map_err(Failed::Db)?))
}

impl Accounts {
    /// Takes an agent's access away at once, and says whose it was. For `DELETE
    /// /api/agents/{id}`, which is the server's own route: it stops what the
    /// agent left to be sent later, which is in the person's mailbox, and then
    /// calls [`Accounts::stopped`]; if that did not work, it calls
    /// [`Accounts::stop_soon`]. The route needs the layer
    /// [`crate::to_the_end`].
    pub async fn remove_agent(&self, headers: &HeaderMap, id: Uuid) -> Result<Who> {
        let who = self.person(headers).await?;
        self.may_change(&who)?;
        let known = ask!(self.store, db => sqlx::query(
            "SELECT 1 FROM grants WHERE person = $1 AND id = $2 AND kind <> 'app'",
        )
        .bind(who.user)
        .bind(id)
        .fetch_optional(db))?;
        if known.is_none() || self.end_quietly(who.user, id).await? == Ended::Nothing {
            return Err(Error::NotFound("There is no such agent.".into()));
        }
        tracing::info!(person = %who.user, agent = %id, "revoked an agent");
        Ok(who)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewToken {
    name: String,
    scopes: Vec<String>,
    accounts: Option<Vec<i64>>,
    expires_in_days: Option<i64>,
}

#[derive(Serialize)]
struct Made {
    agent: Agent,
    token: String,
}

/// What a person allows an agent: something, and nothing but what agents can
/// have.
pub fn allowed(names: &[String]) -> Result<Scopes> {
    let scopes: Option<Scopes> = names.iter().map(|name| name.parse().ok()).collect();
    scopes
        .filter(|scopes| !scopes.is_empty() && scopes.is_subset(Scopes::agent()))
        .ok_or_else(|| Error::Invalid("Choose what the agent may do.".into()))
}

/// The mail accounts an agent is held to, as they are kept.
pub fn held_to(accounts: Option<&[i64]>) -> Result<Option<String>> {
    let Some(accounts) = accounts else {
        return Ok(None);
    };
    if accounts.len() > 1000 {
        return Err(Error::Invalid("These are too many mail accounts.".into()));
    }
    serde_json::to_string(accounts)
        .map(Some)
        .map_err(Error::internal)
}

async fn make_token(
    State(accounts): State<Accounts>,
    Fresh(who): Fresh,
    Json(new): Json<NewToken>,
) -> Result<impl IntoResponse> {
    let name =
        clean_name(&new.name, 100).ok_or_else(|| Error::Invalid("A name is needed.".into()))?;
    let scopes = allowed(&new.scopes)?;
    let held_to = held_to(new.accounts.as_deref())?;
    let now = now();
    let expires_at = match new.expires_in_days {
        None => None,
        Some(days @ 1..=3650) => Some(now + days * DAY),
        Some(_) => {
            return Err(Error::Invalid(
                "A token can last from 1 to 3650 days.".into(),
            ));
        }
    };
    let (id, token) = (Uuid::new_v4(), accounts.mark.token(session::BY_HAND));
    let row = transaction!(accounts.store, tx => {
        Store::turn(tx, who.user).await?;
        let there: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM grants WHERE person = $1 AND kind = 'token' \
             AND (expires_at IS NULL OR expires_at > $2)",
        )
        .bind(who.user)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        if there >= MAX_TOKENS {
            return Err(Failed::from(Error::Invalid(format!(
                "There are {MAX_TOKENS} tokens already. Remove one first."
            ))));
        }
        sqlx::query(
            "INSERT INTO tokens (token, grant_id, kind, created_at, expires_at) \
             VALUES ($1, $2, 'token', $3, $4)",
        )
        .bind(secret::hash(&token))
        .bind(id)
        .bind(now)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO grants (id, person, kind, name, scopes, accounts, resource, created_at, \
             expires_at) VALUES ($1, $2, 'token', $3, $4, $5, $6, $7, $8) \
             RETURNING id, name, uri, kind, scopes, accounts, created_at, used_at, expires_at",
        )
        .bind(id)
        .bind(who.user)
        .bind(&name)
        .bind(scopes.to_string())
        .bind(&held_to)
        .bind(&accounts.resource)
        .bind(now)
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?
    })?;
    tracing::info!(person = %who.user, agent = %id, %scopes, "made a token for an agent");
    let agent = Agent::read(&row).map_err(Failed::Db)?;
    Ok(axum::Json(Made { agent, token }))
}
