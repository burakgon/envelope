//! The person: their session, name, recovery code and the ways they sign in.

use axum::Router;
use axum::extract::{Path, State};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use envelope_cloud::{Error, Result, Who};
use http::header::SET_COOKIE;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use crate::limit::{Client, Kind};
use crate::session::{self, Browser, Fresh, Person, SignedIn};
use crate::store::{Failed, Store, ask, transaction};
use crate::{Accounts, Json, SignUps, ended, invites, now, secret};

pub fn routes() -> Router<Accounts> {
    Router::new()
        .route("/api/session", get(session))
        .route("/api/session/methods", get(methods))
        .route("/api/session/fresh", get(fresh))
        .route("/api/session/sign-out", post(sign_out))
        .route("/api/account", patch(rename))
        .route("/api/recovery", post(new_recovery_code))
        .route("/api/recovery/sign-in", post(recover))
        .route("/api/identities", get(identities))
        .route("/api/identities/{id}", delete(remove_identity))
}

/// `CloudSession` of the interface.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSession {
    user: User,
    device: Uuid,
    connect: Connect,
    recoverable: bool,
    /// So that somebody notices when another one takes the place of theirs.
    recovery_code_at: Option<i64>,
    version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    id: Uuid,
    name: String,
    email: Option<String>,
    created_at: i64,
    /// Whether they can make invitations (`/api/invites`).
    may_invite: bool,
}

#[derive(Serialize)]
struct Connect {
    google: bool,
    microsoft: bool,
}

/// The ways a person has to sign in.
pub struct Ways {
    passkeys: i64,
    identities: i64,
    recovery: bool,
    /// When the code was made; one from before this was kept has none.
    recovery_at: Option<i64>,
}

const WAYS: &str = "SELECT p.name, p.email, p.created_at, \
     COALESCE(p.may_invite, false) AS may_invite, p.recovery IS NOT NULL AS recovery, \
     p.recovery_at, (SELECT count(*) FROM passkeys k WHERE k.person = p.id) AS passkeys, \
     (SELECT count(*) FROM identities i WHERE i.person = p.id) AS identities \
     FROM people p WHERE p.id = $1";

impl Ways {
    fn read(row: &sqlx::postgres::PgRow) -> Result<Ways, sqlx::Error> {
        Ok(Ways {
            passkeys: row.try_get("passkeys")?,
            identities: row.try_get("identities")?,
            recovery: row.try_get("recovery")?,
            recovery_at: row.try_get("recovery_at")?,
        })
    }

    /// Whether they get back in without the passkey of the device at hand, as
    /// far as we can tell which that is.
    fn recoverable(&self) -> bool {
        self.recovery || self.identities > 0 || self.passkeys > 1
    }
}

/// Fails when nothing is left to sign in with. After taking the person's turn
/// ([`Store::turn`]), so that two ways are not removed at once.
pub async fn still_reachable(tx: &mut PgConnection, person: Uuid) -> Result<(), Failed> {
    let row = sqlx::query(WAYS).bind(person).fetch_one(tx).await?;
    let ways = Ways::read(&row)?;
    if ways.passkeys + ways.identities == 0 && !ways.recovery {
        return Err(Error::Invalid(
            "This is the only way left to sign in. Add another one first.".into(),
        )
        .into());
    }
    Ok(())
}

impl Accounts {
    pub(crate) async fn user(&self, id: Uuid) -> Result<(User, Ways)> {
        let row = ask!(self.store, db => sqlx::query(WAYS).bind(id).fetch_optional(db))?
            .ok_or(Error::SignedOut)?;
        let read = || -> Result<_, sqlx::Error> {
            let user = User {
                id,
                name: row.try_get("name")?,
                email: row.try_get("email")?,
                created_at: row.try_get("created_at")?,
                may_invite: self.can_invite(row.try_get("may_invite")?),
            };
            Ok((user, Ways::read(&row)?))
        };
        Ok(read().map_err(Failed::Db)?)
    }

    pub(crate) async fn cloud_session(&self, person: Uuid, device: Uuid) -> Result<CloudSession> {
        let (user, ways) = self.user(person).await?;
        Ok(CloudSession {
            user,
            device,
            connect: Connect {
                google: self.config.google.is_some(),
                microsoft: self.config.microsoft.is_some(),
            },
            recoverable: ways.recoverable(),
            recovery_code_at: ways.recovery_at,
            version: self.config.version.clone(),
        })
    }

    /// The answer to a sign-in that worked: the cookie, and who it is.
    pub(crate) async fn welcome(&self, signed_in: SignedIn) -> Result<Response> {
        let session = self
            .cloud_session(signed_in.person, signed_in.session)
            .await?;
        Ok((
            AppendHeaders([(SET_COOKIE, signed_in.cookie)]),
            axum::Json(session),
        )
            .into_response())
    }

    /// Whether somebody new may come in, with the code they brought. When that
    /// is an invitation it is for them alone, and [`Admitted::come_in`] uses it
    /// up.
    pub(crate) async fn may_sign_up(
        &self,
        invite: Option<&str>,
    ) -> Result<Result<Admitted, NoSignUp>> {
        let codes = match &self.config.sign_ups {
            SignUps::Open => return Ok(Ok(Admitted::default())),
            SignUps::Closed => return Ok(Err(NoSignUp::Closed)),
            SignUps::Invite(codes) => codes,
        };
        let invite = invite.unwrap_or_default().trim();
        // Hashes have one length, and every code is compared: the time it
        // takes says nothing about any of them.
        let brought = secret::digest(invite.as_bytes());
        let good = codes.iter().fold(false, |good, code| {
            good | secret::same(&secret::digest(code.trim().as_bytes()), &brought)
        });
        if good {
            return Ok(Ok(Admitted::default()));
        }
        Ok(match self.invitation(invite).await? {
            Some(code) => Ok(Admitted {
                invitation: Some(code),
            }),
            None => Err(NoSignUp::Invite),
        })
    }

    /// Ends a session or a grant of this person's, with its notifications.
    /// Whether there was one. An error means that it goes on. The mail of an
    /// agent is stopped soon ([`Accounts::stop_ended`]).
    pub(crate) async fn end(&self, person: Uuid, id: Uuid) -> Result<bool> {
        let ended = self.end_quietly(person, id).await?;
        if ended == Ended::Agent {
            self.stop_soon();
        }
        Ok(ended != Ended::Nothing)
    }

    /// The same for whoever stops the mail of an agent at once themselves.
    pub(crate) async fn end_quietly(&self, person: Uuid, id: Uuid) -> Result<Ended> {
        let ended = transaction!(self.store, tx => {
            let session = sqlx::query("DELETE FROM sessions WHERE person = $1 AND id = $2")
                .bind(person)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            match end_grant(tx, person, id).await? {
                Ended::Nothing if session.rows_affected() > 0 => Ended::Device,
                ended => ended,
            }
        })?;
        if ended != Ended::Nothing {
            self.known.end(id);
            self.forget_rest(id).await;
            // They were here just now: what they left to be sent later still
            // goes out ([`envelope_cloud::Directory::mailboxes`]). Not in one
            // step with the above, which nobody who writes this row may stop.
            let seen = ask!(self.store, db => sqlx::query(
                "UPDATE people SET seen_at = $2 WHERE id = $1",
            )
            .bind(person)
            .bind(now())
            .execute(db));
            session::log_unseen(seen);
        }
        Ok(ended)
    }

    /// Deletes what is left of a grant that has ended. Should that fail it has
    /// ended all the same, and its tokens open nothing.
    pub(crate) async fn forget_rest(&self, grant: Uuid) {
        if let Err(e) = self.forget_tokens(grant).await {
            tracing::warn!(%grant, error = ?e, "tokens are left of a grant that has ended");
        }
    }

    /// Deletes the tokens of a grant that is gone, some at a time.
    pub(crate) async fn forget_tokens(&self, grant: Uuid) -> Result<()> {
        loop {
            let some = ask!(self.store, db => sqlx::query(
                "DELETE FROM tokens WHERE token IN \
                 (SELECT token FROM tokens WHERE grant_id = $1 LIMIT 1000)",
            )
            .bind(grant)
            .execute(db))?;
            if some.rows_affected() < 1000 {
                return Ok(());
            }
        }
    }
}

/// What there was to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Nothing,
    /// A browser, or an app of ours.
    Device,
    Agent,
}

/// Ends a grant, with its notifications. Its tokens open nothing any more.
pub async fn end_grant(tx: &mut PgConnection, person: Uuid, id: Uuid) -> Result<Ended, Failed> {
    sqlx::query("DELETE FROM push_targets WHERE person = $1 AND device = $2")
        .bind(person)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let kind: Option<String> =
        sqlx::query_scalar("DELETE FROM grants WHERE person = $1 AND id = $2 RETURNING kind")
            .bind(person)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    Ok(match kind.as_deref() {
        None => Ended::Nothing,
        Some("app") => Ended::Device,
        Some(_) => {
            ended::note(tx, person, id).await?;
            Ended::Agent
        }
    })
}

/// The longest invite code.
pub const MAX_INVITE: usize = 200;

/// Why somebody new cannot come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSignUp {
    Closed,
    /// An invite code is needed, and this was none.
    Invite,
}

impl From<NoSignUp> for Error {
    fn from(why: NoSignUp) -> Error {
        Error::Forbidden(
            match why {
                NoSignUp::Closed => "This server takes no new accounts.",
                NoSignUp::Invite => "That invite code is not valid.",
            }
            .into(),
        )
    }
}

/// Somebody new may come in ([`Accounts::may_sign_up`]).
#[derive(Default, Serialize, Deserialize)]
pub struct Admitted {
    /// The hash of the invitation they brought, unless they needed none.
    invitation: Option<String>,
}

impl Admitted {
    /// In the transaction that adds them. Fails when somebody else has come
    /// with the same invitation meanwhile, or it was taken back.
    pub async fn come_in(&self, tx: &mut PgConnection, person: Uuid) -> Result<(), Failed> {
        if let Some(code) = &self.invitation
            && !invites::use_up(tx, code, person).await?
        {
            return Err(Error::from(NoSignUp::Invite).into());
        }
        Ok(())
    }
}

/// Somebody new, with the wrapped key of the mailbox they will have: there is
/// never one without the other.
pub struct NewPerson {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    mailbox_key: String,
}

impl NewPerson {
    /// Before the transaction, since the key may come from far away.
    pub async fn new(
        accounts: &Accounts,
        id: Uuid,
        name: String,
        email: Option<String>,
    ) -> Result<NewPerson> {
        Ok(NewPerson {
            id,
            name,
            email,
            mailbox_key: accounts.keys.make(id).await?,
        })
    }

    pub async fn add(&self, accounts: &Accounts, tx: &mut PgConnection) -> Result<(), Failed> {
        sqlx::query(
            "INSERT INTO people (id, name, email, mailbox_key, cell, created_at, seen_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $6)",
        )
        .bind(self.id)
        .bind(&self.name)
        .bind(&self.email)
        .bind(&self.mailbox_key)
        .bind(&accounts.config.cell)
        .bind(now())
        .execute(tx)
        .await?;
        Ok(())
    }
}

/// A name as somebody typed it, or as a client calls itself, in one line and
/// without the marks that turn text around on the screen. `None` when nothing
/// is left.
pub fn clean_name(name: &str, most: usize) -> Option<String> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let shown: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !hidden(*c))
        .collect();
    let words: Vec<&str> = shown.split(' ').filter(|w| !w.is_empty()).collect();
    let name: String = words.join(" ").chars().take(most).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

fn named(name: &str) -> Result<String> {
    clean_name(name, 100).ok_or_else(|| Error::Invalid("A name is needed.".into()))
}

async fn session(
    State(accounts): State<Accounts>,
    headers: HeaderMap,
    Person(who): Person,
) -> Result<Response> {
    let session = accounts.cloud_session(who.user, who.id()).await?;
    // Every start of the app gives the cookie another year.
    let found = accounts.found(&headers).await?;
    let cookie = found.and_then(|found| accounts.renewed_cookie(&headers, &found));
    Ok((
        AppendHeaders(cookie.map(|cookie| (SET_COOKIE, cookie))),
        axum::Json(session),
    )
        .into_response())
}

/// Whether the person can do now what needs a sign-in of a moment ago, for
/// what is no request of the web app but a page to go to.
async fn fresh(Fresh(_): Fresh) -> StatusCode {
    StatusCode::NO_CONTENT
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Methods {
    passkey: bool,
    google: bool,
    microsoft: bool,
    sign_ups: &'static str,
}

async fn methods(State(accounts): State<Accounts>) -> impl IntoResponse {
    axum::Json(Methods {
        passkey: accounts.webauthn.is_some(),
        google: accounts.config.google.is_some(),
        microsoft: accounts.config.microsoft.is_some(),
        sign_ups: match accounts.config.sign_ups {
            SignUps::Open => "open",
            SignUps::Invite(_) => "invite",
            SignUps::Closed => "closed",
        },
    })
}

async fn sign_out(State(accounts): State<Accounts>, mut headers: HeaderMap) -> Result<Response> {
    let expected = headers.remove(session::PERSON);
    if let Some(who) = accounts.find_who(&headers).await? {
        // Not whoever signed in here since.
        if let Some(expected) = expected {
            headers.insert(session::PERSON, expected);
            if !session::is_expected(&headers, who.user) {
                return Err(Error::SignedOut);
            }
        }
        accounts.end(who.user, who.id()).await?;
        tracing::info!(person = %who.user, device = %who.id(), "signed out");
    }
    Ok(accounts.signed_out())
}

impl Accounts {
    /// 204, upon which the browser forgets its session and the pictures and
    /// files of the mail it has shown: the answer to signing out here, and to
    /// deleting the account.
    pub fn signed_out(&self) -> Response {
        (
            StatusCode::NO_CONTENT,
            AppendHeaders([
                (SET_COOKIE, self.no_session_cookie()),
                (
                    HeaderName::from_static("clear-site-data"),
                    HeaderValue::from_static("\"cache\""),
                ),
            ]),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
pub struct Rename {
    name: String,
}

impl Rename {
    pub fn name(&self) -> Result<String> {
        named(&self.name)
    }
}

async fn rename(
    State(accounts): State<Accounts>,
    Person(who): Person,
    Json(body): Json<Rename>,
) -> Result<StatusCode> {
    let name = body.name()?;
    ask!(accounts.store, db => sqlx::query("UPDATE people SET name = $2 WHERE id = $1")
        .bind(who.user)
        .bind(&name)
        .execute(db))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct RecoveryCode {
    code: String,
}

async fn new_recovery_code(
    State(accounts): State<Accounts>,
    Fresh(who): Fresh,
) -> Result<impl IntoResponse> {
    let code = secret::recovery_code();
    let kept = secret::read_recovery_code(&code)
        .map(|code| secret::hash(&code))
        .ok_or_else(|| Error::internal("a recovery code of ours does not read"))?;
    ask!(accounts.store, db => sqlx::query(
        "UPDATE people SET recovery = $2, recovery_at = $3 WHERE id = $1",
    )
    .bind(who.user)
    .bind(&kept)
    .bind(now())
    .execute(db))?;
    tracing::info!(person = %who.user, "made a recovery code");
    Ok(axum::Json(RecoveryCode { code }))
}

#[derive(Deserialize)]
struct Recover {
    code: String,
    remember: Option<bool>,
}

async fn recover(
    State(accounts): State<Accounts>,
    client: Client,
    browser: Browser,
    Json(body): Json<Recover>,
) -> Result<Response> {
    accounts.limits.take(Kind::Recovery, client)?;
    let wrong = || {
        tracing::warn!("a wrong recovery code");
        Error::Forbidden("That recovery code is not valid.".into())
    };
    let kept = secret::hash(&secret::read_recovery_code(&body.code).ok_or_else(wrong)?);
    let signed_in = transaction!(accounts.store, tx => {
        let person = sqlx::query_scalar::<_, Uuid>("SELECT id FROM people WHERE recovery = $1")
            .bind(&kept)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(wrong)?;
        accounts.sign_in(tx, person, &browser, body.remember).await?
    })?;
    signed_in.done(&accounts, "recovery code", &browser).await;
    accounts.welcome(signed_in).await
}

/// Somebody at Google or Microsoft who signs in this person.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    id: Uuid,
    provider: String,
    email: Option<String>,
    created_at: i64,
}

async fn identities(
    State(accounts): State<Accounts>,
    Person(who): Person,
) -> Result<impl IntoResponse> {
    let rows = ask!(accounts.store, db => sqlx::query(
        "SELECT id, provider, email, created_at FROM identities WHERE person = $1 \
         ORDER BY created_at",
    )
    .bind(who.user)
    .fetch_all(db))?;
    let read = || -> Result<Vec<Identity>, sqlx::Error> {
        rows.iter()
            .map(|row| {
                Ok(Identity {
                    id: row.try_get("id")?,
                    provider: row.try_get("provider")?,
                    email: row.try_get("email")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    };
    Ok(axum::Json(read().map_err(Failed::Db)?))
}

async fn remove_identity(
    State(accounts): State<Accounts>,
    Fresh(who): Fresh,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    remove_way(
        &accounts,
        &who,
        "DELETE FROM identities WHERE person = $1 AND id::text = $2",
        &id.to_string(),
    )
    .await
}

/// Removes a passkey or an identity, unless nothing would be left.
pub async fn remove_way(
    accounts: &Accounts,
    who: &Who,
    statement: &'static str,
    id: &str,
) -> Result<StatusCode> {
    transaction!(accounts.store, tx => {
        Store::turn(tx, who.user).await?;
        let gone = sqlx::query(statement).bind(who.user).bind(id).execute(&mut *tx).await?;
        if gone.rows_affected() == 0 {
            return Err(Failed::from(Error::NotFound("There is no such way to sign in.".into())));
        }
        still_reachable(tx, who.user).await?;
    })?;
    tracing::info!(person = %who.user, "removed a way to sign in");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_line_that_shows_as_it_is() {
        let clean = |name: &str| clean_name(name, 20);
        assert_eq!(
            clean("  Ada \n Lovelace\t").as_deref(),
            Some("Ada Lovelace")
        );
        assert_eq!(
            clean("Claude\u{202e}edualC\u{200b}").as_deref(),
            Some("ClaudeedualC")
        );
        assert_eq!(clean("👩‍🚀 نویسه‌ها").as_deref(), Some("👩‍🚀 نویسه‌ها"));
        assert_eq!(clean("a".repeat(50).as_str()).map(|n| n.len()), Some(20));
        for empty in ["", " \n", "\u{202e}\u{feff}", "\0\u{7}"] {
            assert_eq!(clean(empty), None);
        }
    }
}
