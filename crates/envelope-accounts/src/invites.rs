//! Invitations: whoever may invite makes a link that lets one person in, and
//! sees who came with it.

use axum::Router;
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::{delete, get};
use envelope_cloud::{Error, Result};
use http::StatusCode;
use serde::Serialize;
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};
use uuid::Uuid;

use crate::session::Person;
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, SignUps, now, secret};

const DAY: i64 = 24 * 60 * 60 * 1000;
/// How long somebody has to come with one, as whoever made it is told.
const GOOD_FOR: i64 = 14 * DAY;
/// It lasts a day longer than that: the last day counts in full, wherever
/// somebody is.
const SPARE: i64 = DAY;
/// Invitations of one person that nobody has come with yet.
const MAX_OPEN: i64 = 50;

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/api/invites", get(list).post(make))
        .route("/api/invites/{id}", delete(take_back))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Invite {
    id: Uuid,
    created_at: i64,
    expires_at: i64,
    joined: Option<Joined>,
}

/// Who came with it: what they call themselves now, and when that was.
#[derive(Serialize)]
struct Joined {
    name: String,
    at: i64,
}

impl Invite {
    fn read(row: &PgRow) -> Result<Invite, sqlx::Error> {
        let name: Option<String> = row.try_get("name")?;
        let at: Option<i64> = row.try_get("used_at")?;
        Ok(Invite {
            id: row.try_get("id")?,
            created_at: row.try_get("created_at")?,
            expires_at: row.try_get::<i64, _>("expires_at")? - SPARE,
            joined: name.zip(at).map(|(name, at)| Joined { name, at }),
        })
    }
}

/// A new one. The link is shown this once: the database has only its hash.
#[derive(Serialize)]
struct Made {
    invite: Invite,
    link: String,
}

impl Accounts {
    /// Whether whoever runs the server lets this person invite others, and
    /// that is how one comes in here.
    pub(crate) fn can_invite(&self, may_invite: bool) -> bool {
        may_invite && matches!(self.config.sign_ups, SignUps::Invite(_))
    }

    async fn inviting(&self, person: Uuid) -> Result<()> {
        let may: Option<bool> = ask!(self.store, db => sqlx::query_scalar(
            "SELECT COALESCE(may_invite, false) FROM people WHERE id = $1",
        )
        .bind(person)
        .fetch_optional(db))?;
        if !self.can_invite(may.unwrap_or(false)) {
            return Err(Error::Forbidden(
                "Only whoever runs this server lets people invite others.".into(),
            ));
        }
        Ok(())
    }

    /// The invitation that somebody new has brought, if it still lets anybody
    /// in, for [`use_up`]. What cannot be one asks the database nothing.
    pub(crate) async fn invitation(&self, typed: &str) -> Result<Option<String>> {
        let Some(code) = secret::read_invitation(typed) else {
            return Ok(None);
        };
        let code = secret::hash(&code);
        let there = ask!(self.store, db => sqlx::query(
            "SELECT 1 FROM invites WHERE code = $1 AND used_by IS NULL AND expires_at > $2",
        )
        .bind(&code)
        .bind(now())
        .fetch_optional(db))?;
        Ok(there.map(|_| code))
    }
}

/// Somebody new comes in with it, and from then on nobody else does. Whether
/// they do: another one can have been faster. It was good when they began, and
/// signing up may take longer than it lasted.
pub async fn use_up(tx: &mut PgConnection, code: &str, person: Uuid) -> Result<bool, sqlx::Error> {
    let used = sqlx::query(
        "UPDATE invites SET used_by = $2, used_at = $3 WHERE code = $1 AND used_by IS NULL",
    )
    .bind(code)
    .bind(person)
    .bind(now())
    .execute(tx)
    .await?;
    Ok(used.rows_affected() > 0)
}

/// The ones that wait for somebody, then those that somebody came with, each
/// with the newest first.
async fn list(State(accounts): State<Accounts>, Person(who): Person) -> Result<impl IntoResponse> {
    accounts.inviting(who.user).await?;
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT i.id, i.created_at, i.expires_at, i.used_at, p.name \
         FROM invites i LEFT JOIN people p ON p.id = i.used_by \
         WHERE i.person = $1 AND (p.id IS NOT NULL OR (i.used_by IS NULL AND i.expires_at > $2)) \
         ORDER BY i.used_at DESC NULLS FIRST, i.created_at DESC LIMIT 200",
    )
    .bind(who.user)
    .bind(now())
    .fetch_all(db))?;
    let invites: Result<Vec<Invite>, sqlx::Error> = rows.iter().map(Invite::read).collect();
    Ok(axum::Json(invites.map_err(Failed::Db)?))
}

async fn make(State(accounts): State<Accounts>, Person(who): Person) -> Result<impl IntoResponse> {
    accounts.inviting(who.user).await?;
    let code = secret::invitation();
    let kept = secret::read_invitation(&code).map(|code| secret::hash(&code));
    let now = now();
    let invite = Invite {
        id: Uuid::new_v4(),
        created_at: now,
        expires_at: now + GOOD_FOR,
        joined: None,
    };
    transaction!(accounts.store, tx => {
        Store::turn(tx, who.user).await?;
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM invites WHERE person = $1 AND used_by IS NULL AND expires_at > $2",
        )
        .bind(who.user)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        if open >= MAX_OPEN {
            return Err(Failed::from(Error::Invalid(format!(
                "{MAX_OPEN} invitations are waiting already. Take one back first."
            ))));
        }
        sqlx::query(
            "INSERT INTO invites (code, id, person, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(&kept)
        .bind(invite.id)
        .bind(who.user)
        .bind(invite.created_at)
        .bind(invite.expires_at + SPARE)
        .execute(&mut *tx)
        .await?;
    })?;
    tracing::info!(person = %who.user, invite = %invite.id, "made an invitation");
    let mut link = accounts.config.public_url.clone();
    link.query_pairs_mut().append_pair("invite", &code);
    Ok(axum::Json(Made {
        invite,
        link: link.into(),
    }))
}

/// Its link lets nobody in any more. For one's own only, and not once somebody
/// has come with it.
async fn take_back(
    State(accounts): State<Accounts>,
    Person(who): Person,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let gone = ask!(accounts.store, db => sqlx::query(
        "DELETE FROM invites WHERE id = $1 AND person = $2 AND used_by IS NULL",
    )
    .bind(id)
    .bind(who.user)
    .execute(db))?;
    if gone.rows_affected() == 0 {
        return Err(Error::NotFound(
            "This invitation is not waiting any more.".into(),
        ));
    }
    tracing::info!(person = %who.user, invite = %id, "took back an invitation");
    Ok(StatusCode::NO_CONTENT)
}
