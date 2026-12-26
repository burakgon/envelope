//! Browsers and apps a person is signed in on.

use axum::Router;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use envelope_cloud::{Error, Result};
use http::StatusCode;
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

use crate::session::Person;
use crate::store::{Failed, ask};
use crate::{Accounts, now};

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/api/devices", get(list))
        .route("/api/devices/{id}", delete(remove))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    id: Uuid,
    name: String,
    kind: &'static str,
    current: bool,
    created_at: i64,
    last_seen_at: i64,
}

async fn list(State(accounts): State<Accounts>, Person(who): Person) -> Result<impl IntoResponse> {
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT id, name, 'browser' AS kind, created_at, seen_at FROM sessions \
         WHERE person = $1 AND expires_at > $2 \
         UNION ALL \
         SELECT id, name, 'app', created_at, COALESCE(used_at, created_at) FROM grants \
         WHERE person = $1 AND kind = 'app' AND expires_at > $2",
    )
    .bind(who.user)
    .bind(now())
    .fetch_all(db))?;
    let read = || -> Result<Vec<Device>, sqlx::Error> {
        rows.iter()
            .map(|row| {
                let id = row.try_get("id")?;
                let current = id == who.id();
                Ok(Device {
                    id,
                    name: row.try_get("name")?,
                    kind: if row.try_get::<&str, _>("kind")? == "app" {
                        "app"
                    } else {
                        "browser"
                    },
                    current,
                    created_at: row.try_get("created_at")?,
                    // Written now and then only; whoever asks is here now.
                    last_seen_at: if current {
                        now()
                    } else {
                        row.try_get("seen_at")?
                    },
                })
            })
            .collect()
    };
    let mut devices = read().map_err(Failed::Db)?;
    devices.sort_by_key(|device| std::cmp::Reverse(device.last_seen_at));
    Ok(axum::Json(devices))
}

async fn remove(
    State(accounts): State<Accounts>,
    Person(who): Person,
    Path(id): Path<Uuid>,
) -> Result<Response> {
    // An agent is none of the devices, though its grant is kept beside them.
    let known = ask!(accounts.store, db => sqlx::query(
        "SELECT 1 FROM sessions WHERE person = $1 AND id = $2 UNION ALL \
         SELECT 1 FROM grants WHERE person = $1 AND id = $2 AND kind = 'app'",
    )
    .bind(who.user)
    .bind(id)
    .fetch_optional(db))?;
    if known.is_none() || !accounts.end(who.user, id).await? {
        return Err(Error::NotFound("This device is not signed in.".into()));
    }
    tracing::info!(person = %who.user, device = %id, by = %who.id(), "signed out a device");
    if id == who.id() {
        return Ok(accounts.signed_out());
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}
