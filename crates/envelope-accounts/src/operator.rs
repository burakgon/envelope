//! What whoever runs the server can see of the people who use it: enough to
//! find an account that has to go, and nothing about anybody's mail.

use envelope_cloud::Result;
use sqlx::Row;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::store::{Failed, ask, transaction};
use crate::{Accounts, now};

/// Somebody with an account here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Somebody {
    pub id: Uuid,
    /// What they call themselves.
    pub name: String,
    pub created_at: i64,
    pub seen_at: i64,
    /// The ways to sign in: how many passkeys, how many accounts at Google and
    /// at Microsoft, and whether there is a recovery code.
    pub passkeys: i64,
    pub google: i64,
    pub microsoft: i64,
    pub recovery_code: bool,
    /// How many agents have access.
    pub agents: i64,
    /// Whether they may invite others ([`Accounts::let_invite`]).
    pub may_invite: bool,
}

impl Somebody {
    fn read(row: &PgRow) -> Result<Somebody, sqlx::Error> {
        Ok(Somebody {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            created_at: row.try_get("created_at")?,
            seen_at: row.try_get("seen_at")?,
            passkeys: row.try_get("passkeys")?,
            google: row.try_get("google")?,
            microsoft: row.try_get("microsoft")?,
            recovery_code: row.try_get("recovery_code")?,
            agents: row.try_get("agents")?,
            may_invite: row.try_get("may_invite")?,
        })
    }
}

/// How many to ask for at once.
const PAGE: i64 = 500;

impl Accounts {
    /// Everybody who has an account, whoever came first first.
    pub async fn people(&self) -> Result<Vec<Somebody>> {
        let mut people: Vec<Somebody> = Vec::new();
        let mut from = Some(Uuid::nil());
        while let Some(id) = from {
            let page = self.people_from(id, PAGE).await?;
            // By id, so that nobody is missed or there twice.
            from = match page.last() {
                Some(last) if page.len() as i64 == PAGE => {
                    last.id.as_u128().checked_add(1).map(Uuid::from_u128)
                }
                _ => None,
            };
            people.extend(page);
        }
        people.sort_by_key(|somebody| (somebody.created_at, somebody.id));
        Ok(people)
    }

    /// Who has this id, if anybody.
    pub async fn somebody(&self, id: Uuid) -> Result<Option<Somebody>> {
        let next = self.people_from(id, 1).await?.pop();
        Ok(next.filter(|somebody| somebody.id == id))
    }

    /// Lets somebody invite others from now on, or no longer: then what they
    /// made and nobody has come with lets nobody in any more. Whether there is
    /// such a person.
    pub async fn let_invite(&self, id: Uuid, may: bool) -> Result<bool> {
        let there = transaction!(self.store, tx => {
            let person = sqlx::query("UPDATE people SET may_invite = $2 WHERE id = $1")
                .bind(id)
                .bind(may)
                .execute(&mut *tx)
                .await?;
            if !may {
                sqlx::query("DELETE FROM invites WHERE person = $1 AND used_by IS NULL")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            person.rows_affected() > 0
        })?;
        tracing::info!(person = %id, may, there, "said whether somebody may invite");
        Ok(there)
    }

    /// The people with this id and the ones after it.
    async fn people_from(&self, id: Uuid, many: i64) -> Result<Vec<Somebody>> {
        let rows = ask!(self.store, db => sqlx::query(
            "SELECT p.id, p.name, p.created_at, p.seen_at, \
             p.recovery IS NOT NULL AS recovery_code, \
             (SELECT count(*) FROM passkeys k WHERE k.person = p.id) AS passkeys, \
             (SELECT count(*) FROM identities i WHERE i.person = p.id \
             AND i.provider = 'google') AS google, \
             (SELECT count(*) FROM identities i WHERE i.person = p.id \
             AND i.provider = 'microsoft') AS microsoft, \
             (SELECT count(*) FROM grants g WHERE g.person = p.id AND g.kind <> 'app' \
             AND (g.expires_at IS NULL OR g.expires_at > $2)) AS agents, \
             COALESCE(p.may_invite, false) AS may_invite \
             FROM people p WHERE p.id >= $1 ORDER BY p.id LIMIT $3",
        )
        .bind(id)
        .bind(now())
        .bind(many)
        .fetch_all(db))?;
        let people: Result<Vec<Somebody>, sqlx::Error> = rows.iter().map(Somebody::read).collect();
        Ok(people.map_err(Failed::Db)?)
    }
}
