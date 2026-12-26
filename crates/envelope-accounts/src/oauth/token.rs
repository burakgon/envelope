//! The token endpoint: codes and refresh tokens for tokens, and their end.
//!
//! A refresh token is replaced when it is used, and one that comes again after
//! that was stolen, then or now: everything the grant gave ends. But answers
//! get lost (a laptop's lid closes on one, and it comes back hours later with
//! the token it had), and that must not look like theft. So a refresh token
//! only counts as replaced once something that came of it was used, which is
//! when its client surely has it:
//!
//! - Refreshing with R1 gives the pair (A2, R2), which remembers R1.
//! - While neither is used R1 is still good, and gives another pair. The one
//!   before is dropped, unless it is so new that a second process of the same
//!   client may be about to use it.
//! - The first use of A2 (`Accounts::find_token`) or R2 marks R1 as replaced.
//! - Then R1 gives more pairs for a minute, for processes that share one
//!   stored token and ask at once; after that it ends the grant.
//!
//! All of these write the grant's row before anything else, so that of two
//! that meet the later one is run again and sees what the first one did.

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use envelope_cloud::{Error, Result};
use http::header::{AUTHORIZATION, CACHE_CONTROL, PRAGMA, USER_AGENT};
use http::{HeaderMap, HeaderValue, StatusCode};
use serde::Serialize;
use serde_json::json;
use sqlx::Row;
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use super::Params;
use crate::limit::{Client, Kind};
use crate::people::{clean_name, end_grant};
use crate::session::{self, ACCESS, BY_HAND, REFRESH};
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, now, secret};

/// Access tokens last an hour.
const ACCESS_FOR: i64 = 60 * 60 * 1000;
/// Refresh tokens 90 days from their last use.
const REFRESH_FOR: i64 = 90 * 24 * 60 * 60 * 1000;
/// For how long processes of one client can ask with the same token.
const GRACE: i64 = 60 * 1000;
/// How many of them.
const MAX_PAIRS: i64 = 50;
/// Agents with OAuth, and apps, one person can have; the longest unused make
/// room.
const MAX_GRANTS: i64 = 200;

/// An error as OAuth writes it.
pub fn refusal(status: StatusCode, error: &str, why: &str) -> Response {
    let mut response = (
        status,
        axum::Json(json!({ "error": error, "error_description": why })),
    )
        .into_response();
    not_kept(&mut response);
    response
}

fn not_kept(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
}

/// Why there are no tokens.
#[derive(Debug)]
struct No {
    error: &'static str,
    why: &'static str,
}

const NO_GRANT: No = No {
    error: "invalid_grant",
    why: "it is not valid, or no longer",
};

#[derive(Serialize)]
struct Tokens {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    refresh_token: String,
    scope: String,
}

/// `POST /oauth/token`.
pub async fn token(
    State(accounts): State<Accounts>,
    from: Client,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let busy = || {
        refusal(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "too many requests; try again in a minute",
        )
    };
    if accounts.limits.take(Kind::Token, from).is_err() {
        return busy();
    }
    if headers.contains_key(AUTHORIZATION) {
        // Clients have no secrets here, and one that thinks it has should not
        // believe that it was checked.
        return refusal(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "clients do not authenticate here (token_endpoint_auth_method: none)",
        );
    }
    match accounts.tokens(&Params::read(&body), &headers).await {
        Ok(Ok((grant, tokens))) => {
            // Unless this one cannot get enough.
            if accounts
                .limits
                .take(Kind::Refresh, Client::known(grant))
                .is_ok()
            {
                accounts.limits.give_back(Kind::Token, from);
            }
            let mut response = axum::Json(tokens).into_response();
            not_kept(&mut response);
            response
        }
        Ok(Err(no)) => refusal(StatusCode::BAD_REQUEST, no.error, no.why),
        Err(Error::TooMany) => busy(),
        Err(e) => {
            accounts.limits.give_back(Kind::Token, from);
            unanswered(&e)
        }
    }
}

/// When it is not the client's fault.
fn unanswered(e: &Error) -> Response {
    tracing::error!(error = ?e, "could not answer a client");
    let error = match e {
        Error::Unavailable(_) => "temporarily_unavailable",
        _ => "server_error",
    };
    refusal(e.status(), error, "try again in a moment")
}

/// `POST /oauth/revoke` (RFC 7009). Whoever has a token can end everything
/// that came of the same consent; for one that is nobody's the answer is the
/// same.
pub async fn revoke(State(accounts): State<Accounts>, from: Client, body: Bytes) -> Response {
    if accounts.limits.take(Kind::Token, from).is_err() {
        return refusal(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "too many requests; try again in a minute",
        );
    }
    let params = Params::read(&body);
    let Some(token) = params.get("token") else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "token is needed",
        );
    };
    match accounts.revoke(token).await {
        Ok(ended) => {
            if ended {
                accounts.limits.give_back(Kind::Token, from);
            }
            let mut response = StatusCode::OK.into_response();
            not_kept(&mut response);
            response
        }
        Err(e) => unanswered(&e),
    }
}

/// What came of a code or a refresh token.
enum Outcome {
    /// New tokens of a grant.
    Tokens(Uuid, Tokens),
    /// Why there are none, for the log.
    No(&'static str),
    /// It was used before, and whoever has it now, or had it then, is not the
    /// client. The grant has ended.
    Again(Uuid),
}

impl Accounts {
    async fn tokens(
        &self,
        params: &Params,
        headers: &HeaderMap,
    ) -> Result<Result<(Uuid, Tokens), No>> {
        let no = |error, why| Ok(Err(No { error, why }));
        if params.has_repeated() {
            return no("invalid_request", "a parameter is there twice");
        }
        if !self.is_for_us(params) {
            return no("invalid_target", "resource must be the MCP server's");
        }
        let Some(client) = params.get("client_id") else {
            return no("invalid_request", "client_id is needed");
        };
        let outcome = match params.get("grant_type") {
            Some("authorization_code") => {
                let (Some(code), Some(verifier)) =
                    (params.get("code"), params.get("code_verifier"))
                else {
                    return no("invalid_request", "code and code_verifier are needed");
                };
                if !secret::is_token("", code) || !(43..=128).contains(&verifier.len()) {
                    return Ok(Err(NO_GRANT));
                }
                let device = device(params, headers);
                self.exchange(code, client, params.get("redirect_uri"), verifier, &device)
                    .await?
            }
            Some("refresh_token") => {
                let Some(token) = params.get("refresh_token") else {
                    return no("invalid_request", "refresh_token is needed");
                };
                if !self.mark.is_token(REFRESH, token) {
                    return Ok(Err(NO_GRANT));
                }
                self.refresh(token, client).await?
            }
            Some(_) => return no("unsupported_grant_type", "a code or a refresh token"),
            None => return no("invalid_request", "grant_type is needed"),
        };
        match outcome {
            Outcome::Tokens(grant, tokens) => Ok(Ok((grant, tokens))),
            Outcome::No(why) => {
                tracing::warn!(why, "refused a client's code or refresh token");
                Ok(Err(NO_GRANT))
            }
            Outcome::Again(grant) => {
                tracing::warn!(agent = %grant, "a code or refresh token came again: revoked");
                self.known.end(grant);
                self.stop_soon();
                self.forget_rest(grant).await;
                Ok(Err(NO_GRANT))
            }
        }
    }

    /// The tokens for a code, once.
    async fn exchange(
        &self,
        code: &str,
        client: &str,
        redirect: Option<&str>,
        verifier: &str,
        device: &str,
    ) -> Result<Outcome> {
        let (code, challenge) = (secret::hash(code), secret::hash(verifier));
        let grant = Uuid::new_v4();
        let (outcome, made_room) = transaction!(self.store, tx => { 'done: {
            let row = sqlx::query(
                "SELECT c.person, c.kind, c.client, c.name, c.uri, c.redirect, c.challenge, \
                 c.resource, c.scopes, c.accounts, c.expires_at, c.grant_id \
                 FROM codes c JOIN people p ON p.id = c.person WHERE c.code = $1",
            )
            .bind(&code)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(row) = row else {
                break 'done (Outcome::No("no such code"), Vec::new());
            };
            let person: Uuid = row.try_get("person")?;
            if let Some(before) = row.try_get::<Option<Uuid>, _>("grant_id")? {
                end_grant(tx, person, before).await?;
                break 'done (Outcome::Again(before), Vec::new());
            }
            let why = if row.try_get::<&str, _>("client")? != client {
                Some("the code is another client's")
            } else if redirect.is_some_and(|r| row.try_get::<&str, _>("redirect").ok() != Some(r)) {
                Some("the code was sent somewhere else")
            } else if row.try_get::<&str, _>("challenge")? != challenge {
                Some("the code's verifier is wrong")
            } else if row.try_get::<&str, _>("resource")? != self.resource {
                Some("the code is for another resource")
            } else if row.try_get::<i64, _>("expires_at")? <= now() {
                Some("the code came late")
            } else {
                None
            };
            if let Some(why) = why {
                // It is not only the client's any more, so it is spent.
                sqlx::query("DELETE FROM codes WHERE code = $1")
                    .bind(&code)
                    .execute(&mut *tx)
                    .await?;
                break 'done (Outcome::No(why), Vec::new());
            }
            // Of two that come at once the later one is run again, and finds
            // this.
            sqlx::query("UPDATE codes SET grant_id = $2 WHERE code = $1")
                .bind(&code)
                .bind(grant)
                .execute(&mut *tx)
                .await?;
            Store::turn(tx, person).await?;
            let kind: &str = row.try_get("kind")?;
            let made_room: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM grants WHERE person = $1 AND kind = $2 \
                 ORDER BY COALESCE(used_at, created_at) DESC OFFSET $3",
            )
            .bind(person)
            .bind(kind)
            .bind(MAX_GRANTS - 1)
            .fetch_all(&mut *tx)
            .await?;
            for oldest in &made_room {
                end_grant(tx, person, *oldest).await?;
            }
            let (now, scopes) = (now(), row.try_get::<&str, _>("scopes")?);
            sqlx::query(
                "INSERT INTO grants (id, person, kind, client, name, uri, scopes, accounts, \
                 resource, created_at, expires_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(grant)
            .bind(person)
            .bind(kind)
            .bind(client)
            .bind(if kind == "app" { device } else { row.try_get("name")? })
            .bind(row.try_get::<Option<&str>, _>("uri")?)
            .bind(scopes)
            .bind(row.try_get::<Option<&str>, _>("accounts")?)
            .bind(&self.resource)
            .bind(now)
            .bind(now + REFRESH_FOR)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE clients SET used_at = $2 WHERE id = $1")
                .bind(client)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            (Outcome::Tokens(grant, self.give(tx, grant, scopes, None).await?), made_room)
        } })?;
        for gone in made_room {
            self.known.end(gone);
            self.stop_soon();
        }
        if let Outcome::Tokens(_, tokens) = &outcome {
            tracing::info!(agent = %grant, client, scopes = tokens.scope, "let in a client");
        }
        Ok(outcome)
    }

    /// New tokens for a refresh token.
    async fn refresh(&self, token: &str, client: &str) -> Result<Outcome> {
        let token = secret::hash(token);
        transaction!(self.store, tx => { 'done: {
            let row = sqlx::query(
                "SELECT t.grant_id, t.expires_at, t.replaced_at, b.token AS before, g.person, \
                 g.client, g.scopes, g.resource, \
                 (SELECT count(*) FROM tokens c WHERE c.came_from = t.token \
                 AND c.kind = 'refresh') AS pairs, \
                 (SELECT count(*) FROM tokens c WHERE c.came_from = t.token \
                 AND c.kind = 'refresh' AND c.created_at <= $2) AS old_pairs \
                 FROM tokens t JOIN grants g ON g.id = t.grant_id \
                 JOIN people p ON p.id = g.person \
                 LEFT JOIN tokens b ON b.token = t.came_from AND b.replaced_at IS NULL \
                 WHERE t.token = $1 AND t.kind = 'refresh'",
            )
            .bind(&token)
            .bind(now() - GRACE)
            .fetch_optional(&mut *tx)
            .await?;
            let Some(row) = row else {
                break 'done Outcome::No("no such refresh token");
            };
            let now = now();
            if row.try_get::<Option<&str>, _>("client")? != Some(client) {
                break 'done Outcome::No("the refresh token is another client's");
            }
            if row.try_get::<&str, _>("resource")? != self.resource {
                break 'done Outcome::No("the refresh token is for another resource");
            }
            if row.try_get::<Option<i64>, _>("expires_at")?.is_none_or(|at| at <= now) {
                break 'done Outcome::No("the refresh token has expired");
            }
            let grant: Uuid = row.try_get("grant_id")?;
            sqlx::query("UPDATE grants SET used_at = $2, expires_at = $3 WHERE id = $1")
                .bind(grant)
                .bind(now)
                .bind(now + REFRESH_FOR)
                .execute(&mut *tx)
                .await?;
            let mut pairs: i64 = row.try_get("pairs")?;
            match row.try_get::<Option<i64>, _>("replaced_at")? {
                Some(at) if now - at > GRACE => {
                    end_grant(tx, row.try_get("person")?, grant).await?;
                    break 'done Outcome::Again(grant);
                }
                Some(_) => {}
                // Nothing that came of it was ever used.
                None => {
                    let old: i64 = row.try_get("old_pairs")?;
                    if old > 0 {
                        sqlx::query("DELETE FROM tokens WHERE came_from = $1 AND created_at <= $2")
                            .bind(&token)
                            .bind(now - GRACE)
                            .execute(&mut *tx)
                            .await?;
                        pairs -= old;
                    }
                }
            }
            if pairs >= MAX_PAIRS {
                return Err(Failed::from(Error::TooMany));
            }
            // Its own first use.
            if let Some(before) = row.try_get::<Option<&str>, _>("before")? {
                replaced(tx, before, now).await?;
            }
            Outcome::Tokens(grant, self.give(tx, grant, row.try_get("scopes")?, Some(&token)).await?)
        } })
    }

    /// Whether there was something to end.
    async fn revoke(&self, token: &str) -> Result<bool> {
        if ![ACCESS, REFRESH, BY_HAND]
            .iter()
            .any(|kind| self.mark.is_token(kind, token))
        {
            return Ok(false);
        }
        let row = ask!(self.store, db => sqlx::query(
            "SELECT g.id, g.person FROM tokens t JOIN grants g ON g.id = t.grant_id \
             WHERE t.token = $1",
        )
        .bind(secret::hash(token))
        .fetch_optional(db))?;
        let Some(row) = row else { return Ok(false) };
        let read = || -> Result<(Uuid, Uuid), sqlx::Error> {
            Ok((row.try_get("person")?, row.try_get("id")?))
        };
        let (person, grant) = read().map_err(Failed::Db)?;
        let ended = self.end(person, grant).await?;
        tracing::info!(%person, agent = %grant, "a client gave its access back");
        Ok(ended)
    }
}

/// How the desktop app's computer is listed: by its name, when the app says
/// it. That is a field of this one request, and not in its `User-Agent`, which
/// goes along with every request into every log.
fn device(params: &Params, headers: &HeaderMap) -> String {
    let name = params
        .get("device_name")
        .and_then(|name| clean_name(name, 64));
    let system = headers
        .get(USER_AGENT)
        .and_then(|agent| session::system(agent.to_str().ok()?));
    match name.as_deref().or(system) {
        Some(on) => format!("Envelope on {on}"),
        None => "Envelope".into(),
    }
}

/// Marks a refresh token as replaced: something that came of it is in use.
pub async fn replaced(tx: &mut PgConnection, token: &str, now: i64) -> Result<(), Failed> {
    sqlx::query("UPDATE tokens SET replaced_at = $2 WHERE token = $1 AND replaced_at IS NULL")
        .bind(token)
        .bind(now)
        .execute(tx)
        .await?;
    Ok(())
}

impl Accounts {
    /// New tokens of a grant, for the refresh token that they come from.
    async fn give(
        &self,
        tx: &mut PgConnection,
        grant: Uuid,
        scopes: &str,
        came_from: Option<&str>,
    ) -> Result<Tokens, Failed> {
        let tokens = Tokens {
            access_token: self.mark.token(ACCESS),
            token_type: "Bearer",
            expires_in: ACCESS_FOR / 1000,
            refresh_token: self.mark.token(REFRESH),
            scope: scopes.to_owned(),
        };
        let now = now();
        sqlx::query(
            "INSERT INTO tokens (token, grant_id, kind, came_from, created_at, expires_at) \
             VALUES ($1, $3, 'access', $4, $5, $6), ($2, $3, 'refresh', $4, $5, $7)",
        )
        .bind(secret::hash(&tokens.access_token))
        .bind(secret::hash(&tokens.refresh_token))
        .bind(grant)
        .bind(came_from)
        .bind(now)
        .bind(now + ACCESS_FOR)
        .bind(now + REFRESH_FOR)
        .execute(tx)
        .await?;
        Ok(tokens)
    }
}
