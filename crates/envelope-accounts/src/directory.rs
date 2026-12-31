//! What the other crates ask about people.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use envelope_cloud::{Directory, Error, Grant, PushTarget, Result, Who};
use http::HeaderMap;
use sqlx::Row;
use url::Url;
use uuid::Uuid;

use crate::store::{Failed, ask, transaction};
use crate::{Accounts, now, secret};

const MONTH: i64 = 30 * 24 * 60 * 60 * 1000;
/// Browsers of one person that get notifications.
const MAX_TARGETS: i64 = 50;

/// Where notifications of a person go, each with the session or grant that
/// asked for them.
pub type Targets = Arc<[(Uuid, PushTarget)]>;

fn nobody() -> Error {
    Error::NotFound("There is no such person.".into())
}

#[async_trait]
impl Directory for Accounts {
    async fn who(&self, headers: &HeaderMap) -> Result<Option<Who>> {
        self.find_who(headers).await
    }

    async fn grant(&self, user: Uuid, id: Uuid) -> Result<Option<Arc<Grant>>> {
        self.find_grant(user, id).await
    }

    async fn mailbox_key(&self, user: Uuid) -> Result<[u8; 32]> {
        let found = ask!(self.store, db => sqlx::query_as::<_, (String, bool)>(
            "SELECT mailbox_key, EXISTS (SELECT 1 FROM ended_agents WHERE person = $1) \
             FROM people WHERE id = $1",
        )
        .bind(user)
        .fetch_optional(db))?;
        let (wrapped, agents_to_stop) = found.ok_or_else(nobody)?;
        // The mailbox is about to open, and sends what is due. That of agents
        // waits a little, so that it can be stopped before.
        if agents_to_stop {
            self.stop_soon();
        }
        self.keys.open(user, &wrapped).await
    }

    async fn agents_to_stop(&self, user: Uuid) -> Result<bool> {
        let there_are = ask!(self.store, db => sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ended_agents WHERE person = $1)",
        )
        .bind(user)
        .fetch_one(db))?;
        if there_are {
            self.stop_soon();
        }
        Ok(there_are)
    }

    async fn mailboxes(&self) -> Result<Vec<Uuid>> {
        // Their mail has to keep arriving when it goes to a notification or an
        // agent, too; and for those who signed out everywhere, what they left
        // to be sent later.
        ask!(self.store, db => sqlx::query_scalar(
            "SELECT p.id FROM people p WHERE p.cell = $1 AND (p.seen_at > $2 \
             OR EXISTS (SELECT 1 FROM sessions s WHERE s.person = p.id AND s.seen_at > $2) \
             OR EXISTS (SELECT 1 FROM grants g WHERE g.person = p.id AND g.used_at > $2) \
             OR EXISTS (SELECT 1 FROM push_targets t WHERE t.person = p.id))",
        )
        .bind(&self.config.cell)
        .bind(now() - MONTH)
        .fetch_all(db))
    }

    async fn push_targets(&self, user: Uuid) -> Result<Vec<PushTarget>> {
        let targets = self
            .targets
            .try_get_with(user, self.find_targets(user))
            .await
            .map_err(|e: Arc<Error>| Error::Unavailable(format!("{e:?}")))?;
        // A device that has signed out here since gets nothing any more.
        let ended = |id: Uuid| self.known.has_ended(id);
        Ok(targets
            .iter()
            .filter(|(device, _)| !ended(*device) && !ended(user))
            .map(|(_, target)| target.clone())
            .collect())
    }

    async fn add_push_target(&self, who: &Who, target: PushTarget) -> Result<()> {
        check(&target)?;
        self.may_change(who)?;
        let id = secret::hash(&target.endpoint);
        let before = transaction!(self.store, tx => {
            let there = sqlx::query(
                "SELECT person, device, p256dh, auth FROM push_targets WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(&mut *tx)
            .await?;
            let mut before = None;
            if let Some(row) = there {
                let person: Uuid = row.try_get("person")?;
                // The app says it again at every start.
                if person == who.user
                    && row.try_get::<Uuid, _>("device")? == who.id()
                    && row.try_get::<&str, _>("p256dh")? == target.p256dh
                    && row.try_get::<&str, _>("auth")? == target.auth
                {
                    return Ok(None);
                }
                before = Some(person);
            }
            // A browser has one address for notifications, whoever is signed
            // in: it goes to the last one, and the one before gets no more.
            sqlx::query(
                "INSERT INTO push_targets (id, person, device, endpoint, p256dh, auth, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (id) DO UPDATE SET \
                 person = EXCLUDED.person, device = EXCLUDED.device, p256dh = EXCLUDED.p256dh, \
                 auth = EXCLUDED.auth, created_at = EXCLUDED.created_at",
            )
            .bind(&id)
            .bind(who.user)
            .bind(who.id())
            .bind(&target.endpoint)
            .bind(&target.p256dh)
            .bind(&target.auth)
            .bind(now())
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM push_targets WHERE id IN (SELECT id FROM push_targets \
                 WHERE person = $1 ORDER BY created_at DESC OFFSET $2)",
            )
            .bind(who.user)
            .bind(MAX_TARGETS)
            .execute(&mut *tx)
            .await?;
            before
        })?;
        for person in before.into_iter().chain([who.user]) {
            self.targets.invalidate(&person).await;
        }
        Ok(())
    }

    async fn remove_push_target(&self, user: Uuid, endpoint: &str) -> Result<()> {
        ask!(self.store, db => sqlx::query(
            "DELETE FROM push_targets WHERE id = $1 AND person = $2",
        )
        .bind(secret::hash(endpoint))
        .bind(user)
        .execute(db))?;
        self.targets.invalidate(&user).await;
        Ok(())
    }

    /// Asked of the database every time, and an error when it does not know:
    /// `false` lets an empty mailbox take the place of one that is only out of
    /// reach.
    async fn had_mailbox(&self, user: Uuid) -> Result<bool> {
        let kept = ask!(self.store, db => sqlx::query_scalar::<_, Option<i64>>(
            "SELECT mailbox_at FROM people WHERE id = $1",
        )
        .bind(user)
        .fetch_optional(db))?;
        Ok(kept.ok_or_else(nobody)?.is_some())
    }

    async fn mailbox_kept(&self, user: Uuid) -> Result<()> {
        let known = ask!(self.store, db => sqlx::query(
            "UPDATE people SET mailbox_at = COALESCE(mailbox_at, $2) WHERE id = $1",
        )
        .bind(user)
        .bind(now())
        .execute(db))?;
        if known.rows_affected() == 0 {
            return Err(nobody());
        }
        Ok(())
    }
}

impl Accounts {
    async fn find_targets(&self, user: Uuid) -> Result<Targets> {
        // Only of devices that are still signed in: notifications say what
        // came, and nobody else is to read that.
        let rows = ask!(self.store, db => sqlx::query(
            "SELECT t.device, t.endpoint, t.p256dh, t.auth, EXISTS (SELECT 1 FROM grants a \
             WHERE a.id = t.device AND a.kind = 'app') AS app \
             FROM push_targets t WHERE t.person = $1 AND ( \
             EXISTS (SELECT 1 FROM sessions s WHERE s.person = t.person AND s.id = t.device \
             AND s.expires_at > $2) OR EXISTS (SELECT 1 FROM grants g WHERE g.person = t.person \
             AND g.id = t.device AND (g.expires_at IS NULL OR g.expires_at > $2)))",
        )
        .bind(user)
        .bind(now())
        .fetch_all(db))?;
        let read = || -> Result<_, sqlx::Error> {
            rows.iter()
                .map(|row| {
                    let device = row.try_get("device")?;
                    let target = PushTarget {
                        endpoint: row.try_get("endpoint")?,
                        p256dh: row.try_get("p256dh")?,
                        auth: row.try_get("auth")?,
                        app: row.try_get::<bool, _>("app")?.then_some(device),
                    };
                    Ok((device, target))
                })
                .collect()
        };
        Ok(read().map_err(Failed::Db)?)
    }
}

/// Whether this can be a browser's subscription. The server will send to it
/// what the person gets in their mail.
fn check(target: &PushTarget) -> Result<()> {
    let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok();
    let endpoint = Url::parse(&target.endpoint).ok();
    let good = target.endpoint.len() <= 2048
        && endpoint.is_some_and(|url| url.scheme() == "https" && url.host().is_some())
        && bytes(&target.p256dh).is_some_and(|key| key.len() == 65 && key[0] == 4)
        && bytes(&target.auth).is_some_and(|secret| secret.len() == 16);
    if !good {
        return Err(Error::Invalid(
            "This is not an address for notifications.".into(),
        ));
    }
    Ok(())
}
