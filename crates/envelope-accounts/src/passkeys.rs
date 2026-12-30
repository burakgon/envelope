//! Passkeys: signing up, signing in without typing a name, and adding more.
//!
//! What a ceremony needs to remember between its two requests is kept in the
//! database under a random id that works once, so that no answer of a passkey
//! can be used again and any server can finish what another started.

use axum::Router;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use envelope_cloud::{Error, Result};
use http::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use uuid::Uuid;
use webauthn_rs::Webauthn;
use webauthn_rs::prelude::{
    CreationChallengeResponse, DiscoverableAuthentication, Passkey, PasskeyRegistration,
    PublicKeyCredential, RegisterPublicKeyCredential, WebauthnError,
};

use crate::limit::{Client, Kind};
use crate::people::{self, Admitted, NewPerson, clean_name};
use crate::session::{Browser, Fresh, Person};
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, Json, now, secret};

/// Passkeys of one person.
const MAX_PASSKEYS: i64 = 50;
/// How long a sign-in may take from its start to its end.
pub const PENDING: i64 = 10 * 60 * 1000;

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/api/passkeys/sign-up/start", post(start_sign_up))
        .route("/api/passkeys/sign-up/finish", post(finish_sign_up))
        .route("/api/passkeys/sign-in/start", post(start_sign_in))
        .route("/api/passkeys/sign-in/finish", post(finish_sign_in))
        .route("/api/passkeys/add/start", post(start_adding))
        .route("/api/passkeys/add/finish", post(finish_adding))
        .route("/api/passkeys", get(list))
        .route("/api/passkeys/{id}", patch(rename).delete(remove))
}

impl Accounts {
    fn webauthn(&self) -> Result<&Webauthn> {
        self.webauthn
            .as_ref()
            .ok_or_else(|| Error::Invalid("There are no passkeys at this address.".into()))
    }

    /// Keeps what a sign-in needs until it comes back with the secret given
    /// here.
    pub(crate) async fn keep_pending(&self, kind: &str, data: &impl Serialize) -> Result<String> {
        let id = secret::token("");
        let data = serde_json::to_string(data).map_err(Error::internal)?;
        ask!(self.store, db => sqlx::query(
            "INSERT INTO pending (id, kind, data, expires_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(secret::hash(&id))
        .bind(kind)
        .bind(&data)
        .bind(now() + PENDING)
        .execute(db))?;
        Ok(id)
    }

    /// What was kept under this secret, once: of two who come with it, one
    /// gets it.
    pub(crate) async fn take_pending<T: DeserializeOwned>(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<T>> {
        if !secret::is_token("", id) {
            return Ok(None);
        }
        let data = ask!(self.store, db => sqlx::query_scalar::<_, String>(
            "DELETE FROM pending WHERE id = $1 AND kind = $2 AND expires_at > $3 RETURNING data",
        )
        .bind(secret::hash(id))
        .bind(kind)
        .bind(now())
        .fetch_optional(db))?;
        data.map(|data| serde_json::from_str(&data).map_err(Error::internal))
            .transpose()
    }
}

/// What the browser makes the passkey with, and the secret to come back with.
#[derive(Serialize)]
struct Started {
    id: String,
    options: Value,
}

#[derive(Deserialize)]
struct Finish {
    id: String,
    credential: Value,
    remember: Option<bool>,
}

impl Finish {
    fn credential<T: DeserializeOwned>(&mut self) -> Result<T> {
        serde_json::from_value(self.credential.take())
            .map_err(|e| Error::Invalid(format!("This is not a passkey's answer: {e}")))
    }
}

fn too_late() -> Error {
    Error::Invalid("This took too long. Try again.".into())
}

fn refused(e: WebauthnError) -> Error {
    tracing::warn!(error = %e, "refused a passkey");
    Error::Forbidden("The passkey was not accepted.".into())
}

/// The options for a new passkey, which has to be one that the browser finds
/// by itself later: nobody types a name to sign in.
fn creation(options: CreationChallengeResponse) -> Result<Value> {
    let mut options = serde_json::to_value(options).map_err(Error::internal)?;
    let selection = &mut options["publicKey"]["authenticatorSelection"];
    selection["residentKey"] = "required".into();
    selection["requireResidentKey"] = true.into();
    Ok(options)
}

#[derive(Serialize, Deserialize)]
struct SigningUp {
    person: Uuid,
    name: String,
    state: PasskeyRegistration,
    /// Not there when a server of before 0.13 began it.
    #[serde(default)]
    admitted: Admitted,
}

#[derive(Deserialize)]
struct SignUp {
    name: String,
    invite: Option<String>,
}

async fn start_sign_up(
    State(accounts): State<Accounts>,
    client: Client,
    Json(body): Json<SignUp>,
) -> Result<impl IntoResponse> {
    accounts.limits.take(Kind::SignIn, client)?;
    let webauthn = accounts.webauthn()?;
    let admitted = accounts
        .may_sign_up(body.invite.as_deref())
        .await?
        .inspect_err(|why| tracing::warn!(?why, "refused a sign-up"))?;
    let name =
        clean_name(&body.name, 100).ok_or_else(|| Error::Invalid("A name is needed.".into()))?;
    let person = Uuid::new_v4();
    let (options, state) = webauthn
        .start_passkey_registration(person, &name, &name, None)
        .map_err(Error::internal)?;
    let signing_up = SigningUp {
        person,
        name,
        state,
        admitted,
    };
    Ok(axum::Json(Started {
        id: accounts.keep_pending("sign-up", &signing_up).await?,
        options: creation(options)?,
    }))
}

async fn finish_sign_up(
    State(accounts): State<Accounts>,
    client: Client,
    browser: Browser,
    Json(mut body): Json<Finish>,
) -> Result<Response> {
    accounts.limits.take(Kind::SignIn, client)?;
    let credential: RegisterPublicKeyCredential = body.credential()?;
    let started: SigningUp = accounts
        .take_pending("sign-up", &body.id)
        .await?
        .ok_or_else(too_late)?;
    let passkey = accounts
        .webauthn()?
        .finish_passkey_registration(&credential, &started.state)
        .map_err(refused)?;
    let person = NewPerson::new(&accounts, started.person, started.name, None).await?;
    let id = key(passkey.cred_id().as_ref());
    let signed_in = transaction!(accounts.store, tx => {
        let there = sqlx::query("SELECT 1 FROM passkeys WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut *tx)
            .await?;
        if there.is_some() {
            return Err(Failed::from(in_use()));
        }
        person.add(&accounts, tx).await?;
        started.admitted.come_in(tx, person.id).await?;
        add(tx, person.id, &browser.name, &passkey).await?;
        accounts.sign_in(tx, person.id, &browser, body.remember).await?
    })?;
    tracing::info!(person = %person.id, how = "passkey", "signed up");
    signed_in.done(&accounts, "new passkey", &browser).await;
    accounts.welcome(signed_in).await
}

async fn start_sign_in(
    State(accounts): State<Accounts>,
    client: Client,
) -> Result<impl IntoResponse> {
    accounts.limits.take(Kind::SignIn, client)?;
    let (mut options, state) = accounts
        .webauthn()?
        .start_discoverable_authentication()
        .map_err(Error::internal)?;
    // Whether the browser asks at once or offers it in a field is for the page
    // to say.
    options.mediation = None;
    Ok(axum::Json(Started {
        id: accounts.keep_pending("sign-in", &state).await?,
        options: serde_json::to_value(options).map_err(Error::internal)?,
    }))
}

async fn finish_sign_in(
    State(accounts): State<Accounts>,
    client: Client,
    browser: Browser,
    Json(mut body): Json<Finish>,
) -> Result<Response> {
    accounts.limits.take(Kind::SignIn, client)?;
    let webauthn = accounts.webauthn()?;
    let credential: PublicKeyCredential = body.credential()?;
    let state: DiscoverableAuthentication = accounts
        .take_pending("sign-in", &body.id)
        .await?
        .ok_or_else(too_late)?;
    let (person, credential_id) = webauthn
        .identify_discoverable_authentication(&credential)
        .map_err(refused)?;
    let id = key(credential_id);
    let unknown = || {
        tracing::warn!("a passkey that nobody has");
        Error::Forbidden("Envelope does not know this passkey (any more).".into())
    };
    let signed_in = transaction!(accounts.store, tx => {
        // The passkey says whose it is, and that has to be so.
        let kept = sqlx::query_scalar::<_, String>(
            "SELECT k.credential FROM passkeys k JOIN people p ON p.id = k.person \
             WHERE k.id = $1 AND k.person = $2",
        )
        .bind(&id)
        .bind(person)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(unknown)?;
        let mut passkey: Passkey = serde_json::from_str(&kept).map_err(Error::internal)?;
        let done = webauthn
            .finish_discoverable_authentication_v2(&credential, state.clone(), &passkey)
            .map_err(refused)?;
        // Its counter, by which a copied passkey is noticed.
        passkey.update_credential(&done);
        sqlx::query("UPDATE passkeys SET credential = $2, used_at = $3 WHERE id = $1")
            .bind(&id)
            .bind(serde_json::to_string(&passkey).map_err(Error::internal)?)
            .bind(now())
            .execute(&mut *tx)
            .await?;
        accounts.sign_in(tx, person, &browser, body.remember).await?
    })?;
    signed_in.done(&accounts, "passkey", &browser).await;
    accounts.welcome(signed_in).await
}

fn in_use() -> Error {
    Error::Invalid("This passkey is in use already.".into())
}

/// The id of a passkey here: its own can be longer than a key of the database
/// may be.
fn key(credential_id: &[u8]) -> String {
    secret::written(&secret::digest(credential_id))
}

async fn add(
    tx: &mut sqlx::PgConnection,
    person: Uuid,
    name: &str,
    passkey: &Passkey,
) -> Result<PasskeyView, Failed> {
    let view = PasskeyView {
        id: key(passkey.cred_id().as_ref()),
        name: name.to_owned(),
        created_at: now(),
        last_used_at: None,
    };
    sqlx::query(
        "INSERT INTO passkeys (id, person, name, credential, created_at) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&view.id)
    .bind(person)
    .bind(&view.name)
    .bind(serde_json::to_string(passkey).map_err(Error::internal)?)
    .bind(view.created_at)
    .execute(tx)
    .await?;
    Ok(view)
}

/// `Passkey` of the interface.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PasskeyView {
    id: String,
    name: String,
    created_at: i64,
    last_used_at: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct Adding {
    person: Uuid,
    name: String,
    state: PasskeyRegistration,
}

#[derive(Deserialize)]
struct Add {
    name: Option<String>,
}

async fn start_adding(
    State(accounts): State<Accounts>,
    client: Client,
    Fresh(who): Fresh,
    browser: Browser,
    Json(body): Json<Add>,
) -> Result<impl IntoResponse> {
    accounts.limits.take(Kind::SignIn, client)?;
    let webauthn = accounts.webauthn()?;
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT p.name, p.email, k.credential FROM people p \
         LEFT JOIN passkeys k ON k.person = p.id WHERE p.id = $1",
    )
    .bind(who.user)
    .fetch_all(db))?;
    let read = || -> Result<_, sqlx::Error> {
        let first = rows.first().ok_or(sqlx::Error::RowNotFound)?;
        let kept: Vec<Option<String>> = rows
            .iter()
            .map(|row| row.try_get("credential"))
            .collect::<Result<_, _>>()?;
        Ok((
            first.try_get::<String, _>("name")?,
            first.try_get::<Option<String>, _>("email")?,
            kept,
        ))
    };
    let (person, email, kept) = read().map_err(Failed::Db)?;
    // A device that has one already does not make another.
    let there = kept
        .iter()
        .flatten()
        .map(|kept| {
            serde_json::from_str::<Passkey>(kept)
                .map(|passkey| passkey.cred_id().clone())
                .map_err(Error::internal)
        })
        .collect::<Result<Vec<_>>>()?;
    let (options, state) = webauthn
        .start_passkey_registration(
            who.user,
            email.as_deref().unwrap_or(&person),
            &person,
            Some(there),
        )
        .map_err(Error::internal)?;
    let adding = Adding {
        person: who.user,
        name: body
            .name
            .and_then(|name| clean_name(&name, 100))
            .unwrap_or(browser.name),
        state,
    };
    Ok(axum::Json(Started {
        id: accounts.keep_pending("add", &adding).await?,
        options: creation(options)?,
    }))
}

/// Whoever comes with the id has started this, and had just signed in then.
async fn finish_adding(
    State(accounts): State<Accounts>,
    Person(who): Person,
    Json(mut body): Json<Finish>,
) -> Result<impl IntoResponse> {
    let credential: RegisterPublicKeyCredential = body.credential()?;
    let started: Adding = accounts
        .take_pending("add", &body.id)
        .await?
        // Somebody else may have signed in here meanwhile.
        .filter(|started: &Adding| started.person == who.user)
        .ok_or_else(too_late)?;
    let passkey = accounts
        .webauthn()?
        .finish_passkey_registration(&credential, &started.state)
        .map_err(refused)?;
    let id = key(passkey.cred_id().as_ref());
    let view = transaction!(accounts.store, tx => {
        Store::turn(tx, who.user).await?;
        let there: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM passkeys WHERE person = $1), \
             (SELECT count(*) FROM passkeys WHERE id = $2)",
        )
        .bind(who.user)
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
        if there.1 > 0 {
            return Err(Failed::from(in_use()));
        }
        if there.0 >= MAX_PASSKEYS {
            return Err(Failed::from(Error::Invalid(format!(
                "There are {MAX_PASSKEYS} passkeys already. Remove one first."
            ))));
        }
        add(tx, who.user, &started.name, &passkey).await?
    })?;
    tracing::info!(person = %who.user, "added a passkey");
    Ok(axum::Json(view))
}

async fn list(State(accounts): State<Accounts>, Person(who): Person) -> Result<impl IntoResponse> {
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT id, name, created_at, used_at FROM passkeys WHERE person = $1 ORDER BY created_at",
    )
    .bind(who.user)
    .fetch_all(db))?;
    let read = || -> Result<Vec<PasskeyView>, sqlx::Error> {
        rows.iter()
            .map(|row| {
                Ok(PasskeyView {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    created_at: row.try_get("created_at")?,
                    last_used_at: row.try_get("used_at")?,
                })
            })
            .collect()
    };
    Ok(axum::Json(read().map_err(Failed::Db)?))
}

async fn rename(
    State(accounts): State<Accounts>,
    Person(who): Person,
    Path(id): Path<String>,
    Json(body): Json<people::Rename>,
) -> Result<StatusCode> {
    let name = body.name()?;
    let known = ask!(accounts.store, db => sqlx::query(
        "UPDATE passkeys SET name = $3 WHERE person = $1 AND id = $2",
    )
    .bind(who.user)
    .bind(&id)
    .bind(&name)
    .execute(db))?;
    if known.rows_affected() == 0 {
        return Err(Error::NotFound("There is no such passkey.".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(accounts): State<Accounts>,
    Fresh(who): Fresh,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    people::remove_way(
        &accounts,
        &who,
        "DELETE FROM passkeys WHERE person = $1 AND id = $2",
        &id,
    )
    .await
}
