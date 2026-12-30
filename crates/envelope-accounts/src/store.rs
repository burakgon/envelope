//! The database: PostgreSQL, or Aurora DSQL, which speaks its language with
//! some limits that everything here keeps to (docs.aws.amazon.com/aurora-dsql,
//! "Migrating from PostgreSQL"):
//!
//! - one statement that changes the schema per transaction, indexes are built
//!   `ASYNC`, and there are none on bytes: hashes are kept as text;
//! - nothing waits for a lock. Of two transactions that change the same row
//!   the later one fails as it commits (SQLSTATE 40001) and is run again;
//! - snapshots do not see what a transaction beside them decides. So whatever
//!   decides by reading several rows of a person first writes to theirs
//!   ([`Store::turn`]): two such transactions then never both succeed;
//! - at most 3000 rows change in one transaction;
//! - a password is a signed token good for minutes, a connection ends after an
//!   hour.
//!
//! PostgreSQL runs with the same isolation (`REPEATABLE READ`), so that both
//! behave alike and tests on one say something about the other.

use std::str::FromStr;
use std::time::{Duration, SystemTime};

use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_sdk_dsql::auth_token::{AuthTokenGenerator, Config as TokenConfig};
use envelope_cloud::{Error, Result};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPoolOptions, PgRow, PgSslMode};
use sqlx::{AssertSqlSafe, Connection, PgPool, Postgres, Row, Transaction};
use tokio::sync::OnceCell;
use tokio::task::AbortHandle;
use url::Url;
use uuid::Uuid;

use crate::{now, secret};

/// AWS's configuration, looked up once and only when something needs it.
#[derive(Default)]
pub struct Aws(OnceCell<SdkConfig>);

impl Aws {
    pub async fn config(&self) -> &SdkConfig {
        self.0
            .get_or_init(|| aws_config::load_defaults(BehaviorVersion::latest()))
            .await
    }
}

pub struct Store {
    pool: PgPool,
    /// Signs new passwords for Aurora DSQL.
    signer: Option<AbortHandle>,
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(signer) = &self.signer {
            signer.abort();
        }
    }
}

impl Store {
    /// Connects to `postgres://…` or `dsql://[role@]<endpoint>[/<schema>]` and
    /// brings the schema up to date.
    pub async fn connect(database: &str, aws: &Aws) -> Result<Store> {
        let address = Url::parse(database)
            .map_err(|e| Error::Internal(format!("the database's address: {e}")))?;
        let failed = |e: sqlx::Error| Error::from(Failed::Db(e));
        match address.scheme() {
            "postgres" | "postgresql" => {
                let options = PgConnectOptions::from_str(database).map_err(failed)?;
                migrate(&options, None).await?;
                let pool = pool(None).connect_with(options).await.map_err(failed)?;
                Ok(Store { pool, signer: None })
            }
            "dsql" => Store::on(Dsql::new(&address)?, aws).await,
            other => Err(Error::Internal(format!(
                "the database: postgres:// or dsql://, not {other}://"
            ))),
        }
    }

    async fn on(dsql: Dsql, aws: &Aws) -> Result<Store> {
        let aws = aws.config().await.clone();
        let options = dsql.options(&aws).await?;
        migrate(&options, Some(&dsql)).await?;
        let pool = pool(dsql.path())
            .connect_with(options)
            .await
            .map_err(Failed::Db)?;
        let signer = tokio::spawn(dsql.keep_signing(aws, pool.clone()));
        Ok(Store {
            pool,
            signer: Some(signer.abort_handle()),
        })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn begin(&self) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ")
            .await
    }

    /// Takes the person's turn for the rest of the transaction: of two that do,
    /// one is run again after the other, and sees what it did. Fails when there
    /// is no such person (any more).
    pub async fn turn(tx: &mut PgConnection, person: Uuid) -> Result<(), Failed> {
        let taken = sqlx::query("UPDATE people SET turn = turn + 1 WHERE id = $1")
            .bind(person)
            .execute(tx)
            .await?;
        if taken.rows_affected() == 0 {
            return Err(Error::SignedOut.into());
        }
        Ok(())
    }

    /// A random value that every server on this database has in common, made
    /// by the first one that asks.
    pub async fn in_common(&self, name: &str) -> Result<String> {
        ask!(self, db => sqlx::query(
            "INSERT INTO in_common (name, value) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING",
        )
        .bind(name)
        .bind(secret::token(""))
        .execute(db))?;
        ask!(self, db => sqlx::query_scalar("SELECT value FROM in_common WHERE name = $1")
            .bind(name)
            .fetch_one(db))
    }

    /// Deletes what has expired by now, some at a time: sign-ins never finished,
    /// which anybody can begin, or `all` there is.
    pub async fn sweep(&self, all: bool) {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let now = now();
        for (what, statement, before) in [
            (
                "ceremonies",
                "DELETE FROM pending WHERE id IN \
                 (SELECT id FROM pending WHERE expires_at < $1 LIMIT 100)",
                now,
            ),
            // Used codes stay for a while, to notice when one comes again.
            (
                "codes",
                "DELETE FROM codes WHERE code IN \
                 (SELECT code FROM codes WHERE expires_at < $1 LIMIT 1000)",
                now - DAY,
            ),
            // Replaced ones stay until then, too: when a client comes back
            // after weeks and its token has been used meanwhile, somebody else
            // has the grant.
            (
                "tokens",
                "DELETE FROM tokens WHERE token IN \
                 (SELECT token FROM tokens WHERE expires_at < $1 LIMIT 1000)",
                now,
            ),
            (
                "grants",
                "DELETE FROM grants WHERE id IN \
                 (SELECT id FROM grants WHERE expires_at < $1 LIMIT 1000)",
                now,
            ),
            (
                "sessions",
                "DELETE FROM sessions WHERE token IN \
                 (SELECT token FROM sessions WHERE expires_at < $1 LIMIT 1000)",
                now,
            ),
            // Whoever has some is somebody whose mail has to keep coming.
            (
                "notifications of devices that are gone",
                "DELETE FROM push_targets WHERE id IN \
                 (SELECT t.id FROM push_targets t WHERE t.created_at < $1 \
                 AND NOT EXISTS (SELECT 1 FROM sessions s \
                 WHERE s.person = t.person AND s.id = t.device) \
                 AND NOT EXISTS (SELECT 1 FROM grants g \
                 WHERE g.person = t.person AND g.id = t.device) LIMIT 1000)",
                now,
            ),
            // For a day longer than they are good for: somebody may have begun
            // to sign up with one.
            (
                "invitations nobody came with",
                "DELETE FROM invites WHERE code IN \
                 (SELECT code FROM invites WHERE used_by IS NULL AND expires_at < $1 LIMIT 1000)",
                now - DAY,
            ),
            // Clients that registered themselves and were never let in. They can
            // be large, so fewer at a time.
            (
                "clients never used",
                "DELETE FROM clients WHERE id IN \
                 (SELECT id FROM clients WHERE used_at IS NULL AND created_at < $1 LIMIT 100)",
                now - DAY,
            ),
            (
                "clients no longer used",
                "DELETE FROM clients WHERE id IN \
                 (SELECT c.id FROM clients c WHERE c.used_at < $1 AND NOT EXISTS \
                 (SELECT 1 FROM grants g WHERE g.client = c.id) LIMIT 100)",
                now - 90 * DAY,
            ),
        ]
        .into_iter()
        .take(if all { usize::MAX } else { 1 })
        {
            let mut gone = 0;
            loop {
                match ask!(self, db => sqlx::query(statement).bind(before).execute(db)) {
                    Ok(some) if some.rows_affected() == 0 => break,
                    Ok(some) => gone += some.rows_affected(),
                    // The others can go all the same.
                    Err(e) => {
                        tracing::warn!(what, error = ?e, "could not sweep");
                        break;
                    }
                }
            }
            if gone > 0 {
                tracing::debug!(what, gone, "swept");
            }
        }
    }
}

/// `first` is said on every connection when it opens.
fn pool(first: Option<String>) -> PgPoolOptions {
    let pool = PgPoolOptions::new()
        .max_connections(16)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        // Aurora DSQL ends them after 60 minutes, in the middle of things.
        .max_lifetime(Duration::from_secs(50 * 60))
        // Whether a connection is still there is only asked when nobody has
        // used it for a while: it takes as long as a statement does.
        .test_before_acquire(false)
        .before_acquire(|connection, meta| {
            Box::pin(async move {
                if meta.idle_for > Duration::from_secs(5) {
                    connection.ping().await?;
                }
                Ok(true)
            })
        });
    match first {
        None => pool,
        Some(first) => pool.after_connect(move |connection, _| {
            let first = first.clone();
            Box::pin(async move {
                sqlx::raw_sql(AssertSqlSafe(first))
                    .execute(connection)
                    .await?;
                Ok(())
            })
        }),
    }
}

/// Runs the steps of [`SCHEMA`] this database has not had yet. Several servers
/// may do it at once: every step can be repeated.
///
/// Over a connection of its own, before the others open: those of Aurora DSQL
/// do not see for a while what was made on another.
async fn migrate(options: &PgConnectOptions, dsql: Option<&Dsql>) -> Result<()> {
    let mut db = PgConnection::connect_with(options)
        .await
        .map_err(Failed::Db)?;
    let path = dsql.and_then(Dsql::path);
    if let Some(path) = &path {
        make(&mut db, path).await?;
    }
    let mut tries = Tries::patient();
    let done = loop {
        let done = sqlx::query_scalar("SELECT version FROM envelope_schema WHERE id = 1")
            .fetch_optional(&mut db)
            .await;
        let done: Result<Option<i64>, _> = match done {
            Err(e) if code(&e).as_deref() == Some(NO_TABLE) => Ok(None),
            done => done.map_err(Failed::Db),
        };
        if let Some(done) = tries.settle(done).await {
            break usize::try_from(done?.unwrap_or(0)).unwrap_or(0);
        }
    };
    if done < SCHEMA.len() {
        if let Some((schema, path)) = dsql.and_then(|d| d.schema.as_ref()).zip(path) {
            make(&mut db, &format!("CREATE SCHEMA IF NOT EXISTS {schema}")).await?;
            // It only looks into those that were there.
            make(&mut db, &path).await?;
        }
        for step in &SCHEMA[done..] {
            make(&mut db, &step.statement(dsql.is_some())).await?;
        }
        let version = SCHEMA.len();
        let written = format!(
            "INSERT INTO envelope_schema (id, version) VALUES (1, {version}) ON CONFLICT (id) \
             DO UPDATE SET version = GREATEST(envelope_schema.version, EXCLUDED.version)"
        );
        make(&mut db, &written).await?;
        tracing::info!(version, "the accounts' database is up to date");
    }
    // What is left to go wrong now does not matter.
    let _ = db.close().await;
    Ok(())
}

/// Runs a statement that can be repeated, for as long as others are in its way:
/// servers that start together meet at every one of them.
async fn make(db: &mut PgConnection, statement: &str) -> Result<()> {
    let mut tries = Tries::patient();
    loop {
        let made = sqlx::raw_sql(AssertSqlSafe(statement))
            .execute(&mut *db)
            .await;
        if let Some(made) = tries.settle(made.map_err(Failed::Db)).await {
            return made.map(drop);
        }
    }
}

/// Why work on the database stopped.
#[derive(Debug)]
pub enum Failed {
    Db(sqlx::Error),
    /// By our own rules; nothing to try again.
    Refused(Error),
}

impl From<sqlx::Error> for Failed {
    fn from(e: sqlx::Error) -> Failed {
        Failed::Db(e)
    }
}

impl From<Error> for Failed {
    fn from(e: Error) -> Failed {
        Failed::Refused(e)
    }
}

const NO_TABLE: &str = "42P01";

fn code(e: &sqlx::Error) -> Option<String> {
    Some(e.as_database_error()?.code()?.into_owned())
}

/// Whether another transaction was in the way of this one, which then changed
/// nothing and can run again.
fn in_the_way(e: &sqlx::Error) -> bool {
    // Serialization failure (in Aurora DSQL every conflict, also with a change
    // of the schema), deadlock, a row that somebody else has just added, and a
    // table, its type or an index that another server has just made: `IF NOT
    // EXISTS` does not see what is being made beside it, but does the next time.
    matches!(
        code(e).as_deref(),
        Some("40001" | "40P01" | "23505" | "42P07" | "42710")
    )
}

impl From<Failed> for Error {
    fn from(failed: Failed) -> Error {
        let e = match failed {
            Failed::Refused(e) => return e,
            Failed::Db(e) => e,
        };
        // sqlx's messages name tables and constraints, not values.
        let why = format!("the accounts' database: {e}");
        let passing = match &e {
            sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed => true,
            // Connections refused, a password that ended (Aurora DSQL's are
            // signed anew all the time), resources, an operator's shutdown.
            sqlx::Error::Database(_) => code(&e).is_some_and(|code| {
                ["08", "28", "53", "57"]
                    .iter()
                    .any(|class| code.starts_with(class))
            }),
            _ => false,
        };
        if passing || in_the_way(&e) {
            Error::Unavailable(why)
        } else {
            Error::Internal(why)
        }
    }
}

/// How often something was tried already, and may be.
pub struct Tries {
    done: u32,
    most: u32,
}

impl Default for Tries {
    /// While somebody waits: a second or two.
    fn default() -> Tries {
        Tries { done: 0, most: 8 }
    }
}

impl Tries {
    /// While nobody does: half a minute.
    fn patient() -> Tries {
        Tries { done: 0, most: 60 }
    }

    /// The result to go on with, or `None` to try again (it has waited).
    pub async fn settle<T>(&mut self, result: Result<T, Failed>) -> Option<Result<T>> {
        match result {
            Err(Failed::Db(e)) if in_the_way(&e) && self.done < self.most => {
                tracing::debug!(tries = self.done, error = %e, "again, somebody was in the way");
                // 5 ms at first, 640 at last, half of it by chance, so that
                // those who met do not meet again.
                let most = 5_000u64 << self.done.min(7);
                let chance = u64::from(u32::from_le_bytes(secret::random()));
                let wait = most / 2 + chance % (most / 2);
                self.done += 1;
                tokio::time::sleep(Duration::from_micros(wait)).await;
                None
            }
            result => Some(result.map_err(Error::from)),
        }
    }
}

/// Runs one statement by itself, again when another was in its way:
/// `ask!(store, db => sqlx::query(…).execute(db))`.
macro_rules! ask {
    ($store:expr, $db:ident => $query:expr) => {{
        let mut tries = $crate::store::Tries::default();
        loop {
            let $db = $store.pool();
            let done = $query.await.map_err($crate::store::Failed::from);
            if let Some(done) = tries.settle(done).await {
                break done;
            }
        }
    }};
}
pub(crate) use ask;

/// Runs a block in one transaction, all of it again when another was in its
/// way: `transaction!(store, tx => { …; value })`. An error (`?`) undoes it.
macro_rules! transaction {
    ($store:expr, $tx:ident => $work:block) => {{
        let mut tries = $crate::store::Tries::default();
        loop {
            let done: ::std::result::Result<_, $crate::store::Failed> = async {
                let mut transaction = $store.begin().await?;
                let value = {
                    let $tx = &mut *transaction;
                    $work
                };
                transaction.commit().await?;
                Ok(value)
            }
            .await;
            if let Some(done) = tries.settle(done).await {
                break done;
            }
        }
    }};
}
pub(crate) use transaction;

/// The scopes, account ids and lists that are kept as JSON in a column.
pub fn json<T: serde::de::DeserializeOwned>(row: &PgRow, column: &str) -> Result<T, sqlx::Error> {
    serde_json::from_str(row.try_get(column)?).map_err(|e| sqlx::Error::ColumnDecode {
        index: column.to_owned(),
        source: Box::new(e),
    })
}

/// Where Aurora DSQL is and who we are there.
struct Dsql {
    host: String,
    region: Region,
    /// The database role, which IAM lets us be.
    role: String,
    /// Where the tables are. Without one the role's own: the schema of its
    /// name, if there is one.
    schema: Option<String>,
    /// How long a password is good for. It is only looked at when a connection
    /// opens.
    good_for: Duration,
}

impl Dsql {
    fn new(address: &Url) -> Result<Dsql> {
        let wrong = || {
            Error::internal("the database: dsql://[role@]<cluster>.dsql.<region>.on.aws[/<schema>]")
        };
        let host = address.host_str().ok_or_else(wrong)?;
        // <cluster>.dsql.<region>.on.aws, or .dsql-<suffix>. inside a VPC.
        let mut names = host.split('.').skip(1);
        let region = match (names.next(), names.next(), names.next()) {
            (Some(dsql), Some(region), Some(_)) if dsql.starts_with("dsql") => region,
            _ => return Err(wrong()),
        };
        let schema = match address.path().trim_matches('/') {
            "" => None,
            // It is written into statements as it is.
            schema
                if schema.len() < 64
                    && schema.starts_with(|c: char| c.is_ascii_lowercase())
                    && schema
                        .bytes()
                        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_')) =>
            {
                Some(schema.to_owned())
            }
            _ => return Err(wrong()),
        };
        Ok(Dsql {
            host: host.to_owned(),
            region: Region::new(region.to_owned()),
            role: match address.username() {
                "" => "admin".to_owned(),
                role => role.to_owned(),
            },
            schema,
            good_for: Duration::from_secs(15 * 60),
        })
    }

    /// What a connection has to say first to find the tables.
    fn path(&self) -> Option<String> {
        self.schema
            .as_ref()
            .map(|schema| format!("SET search_path TO {schema}"))
    }

    /// Options with a password that has just been signed.
    async fn options(&self, aws: &SdkConfig) -> Result<PgConnectOptions> {
        let failed = |e| Error::Unavailable(format!("signing in to Aurora DSQL: {e}"));
        let signer = AuthTokenGenerator::new(
            TokenConfig::builder()
                .hostname(&self.host)
                .region(self.region.clone())
                .expires_in(self.good_for.as_secs())
                .build()
                .map_err(failed)?,
        );
        let token = if self.role == "admin" {
            signer.db_connect_admin_auth_token(aws).await
        } else {
            signer.db_connect_auth_token(aws).await
        }
        .map_err(failed)?;
        Ok(PgConnectOptions::new_without_pgpass()
            .host(&self.host)
            .port(5432)
            .username(&self.role)
            .password(token.as_str())
            .database("postgres")
            .ssl_mode(PgSslMode::VerifyFull)
            .application_name("envelope"))
    }

    /// Gives the pool a new password well before the last one ends. Signing
    /// asks nobody, so it costs nothing.
    async fn keep_signing(self, aws: SdkConfig, pool: PgPool) {
        let mut signed = SystemTime::now();
        loop {
            // A computer that slept wakes up with a password that has ended,
            // and only the clock on the wall knows.
            tokio::time::sleep(self.good_for / 45).await;
            let age = signed.elapsed().unwrap_or(self.good_for);
            if age < self.good_for / 3 {
                continue;
            }
            match self.options(&aws).await {
                Ok(options) => {
                    pool.set_connect_options(options);
                    signed = SystemTime::now();
                }
                Err(e) => {
                    tracing::warn!(error = ?e, "no new password for the accounts' database");
                }
            }
        }
    }
}

enum Step {
    /// A statement that can be repeated.
    Table(&'static str),
    /// An index: its name, and what it is on.
    Index(&'static str, &'static str),
}

impl Step {
    fn statement(&self, dsql: bool) -> String {
        match self {
            Step::Table(statement) => (*statement).to_owned(),
            Step::Index(name, on) => {
                let how = if dsql { "ASYNC " } else { "" };
                format!("CREATE INDEX {how}IF NOT EXISTS {name} ON {on}")
            }
        }
    }
}

/// The schema, step by step: only ever added to, at the end, and in a way that
/// the servers still running the version before get along with. (So statements
/// name the columns they want: with `*` a new one would break those that are
/// prepared.) A new column can have neither `NOT NULL` nor a default in Aurora
/// DSQL. Times are unix milliseconds, secrets are SHA-256 in base64url.
const SCHEMA: &[Step] = &[
    Step::Table(
        "CREATE TABLE IF NOT EXISTS envelope_schema (id int PRIMARY KEY, version bigint NOT NULL)",
    ),
    Step::Table(
        "CREATE TABLE IF NOT EXISTS people (
            id uuid PRIMARY KEY,
            name text NOT NULL,
            email text,
            mailbox_key text NOT NULL,
            mailbox_at bigint,
            recovery text,
            cell text NOT NULL,
            turn bigint NOT NULL DEFAULT 0,
            created_at bigint NOT NULL,
            seen_at bigint NOT NULL
        )",
    ),
    Step::Index("people_recovery", "people (recovery)"),
    Step::Index("people_cell", "people (cell)"),
    // A browser that is signed in, for as long as it `lasts` without being
    // used.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS sessions (
            token text PRIMARY KEY,
            id uuid NOT NULL,
            person uuid NOT NULL,
            name text NOT NULL,
            lasts bigint NOT NULL,
            created_at bigint NOT NULL,
            seen_at bigint NOT NULL,
            expires_at bigint NOT NULL
        )",
    ),
    Step::Index("sessions_person", "sessions (person)"),
    // `id` is the hash of the credential's id, which can be longer than a key
    // may be; `credential` is webauthn-rs's, as JSON.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS passkeys (
            id text PRIMARY KEY,
            person uuid NOT NULL,
            name text NOT NULL,
            credential text NOT NULL,
            created_at bigint NOT NULL,
            used_at bigint
        )",
    ),
    Step::Index("passkeys_person", "passkeys (person)"),
    // Somebody at Google or Microsoft. The address is only shown.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS identities (
            provider text NOT NULL,
            subject text NOT NULL,
            id uuid NOT NULL,
            person uuid NOT NULL,
            email text,
            created_at bigint NOT NULL,
            PRIMARY KEY (provider, subject)
        )",
    ),
    Step::Index("identities_person", "identities (person)"),
    // `id` is the hash of the endpoint; `device` the session or grant that
    // asked for notifications, and without which there are none.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS push_targets (
            id text PRIMARY KEY,
            person uuid NOT NULL,
            device uuid NOT NULL,
            endpoint text NOT NULL,
            p256dh text NOT NULL,
            auth text NOT NULL,
            created_at bigint NOT NULL
        )",
    ),
    Step::Index("push_targets_person", "push_targets (person)"),
    // OAuth clients that registered themselves; `redirects` is a JSON list.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS clients (
            id text PRIMARY KEY,
            name text NOT NULL,
            uri text,
            redirects text NOT NULL,
            created_at bigint NOT NULL,
            used_at bigint
        )",
    ),
    // `kind`: oauth, token (made by hand) or app. `accounts` is a JSON list,
    // or null for all of them.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS grants (
            id uuid PRIMARY KEY,
            person uuid NOT NULL,
            kind text NOT NULL,
            client text,
            name text NOT NULL,
            uri text,
            scopes text NOT NULL,
            accounts text,
            resource text NOT NULL,
            created_at bigint NOT NULL,
            used_at bigint,
            expires_at bigint
        )",
    ),
    Step::Index("grants_person", "grants (person)"),
    Step::Index("grants_client", "grants (client)"),
    // `kind`: access, refresh or token (made by hand). `came_from` is the
    // refresh token this one was given for.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS tokens (
            token text PRIMARY KEY,
            grant_id uuid NOT NULL,
            kind text NOT NULL,
            came_from text,
            created_at bigint NOT NULL,
            expires_at bigint,
            replaced_at bigint
        )",
    ),
    Step::Index("tokens_grant", "tokens (grant_id)"),
    Step::Index("tokens_origin", "tokens (came_from)"),
    Step::Index("tokens_expiry", "tokens (expires_at)"),
    // What a person allowed, until the client fetches its tokens with the
    // code; `grant_id` is set once it did.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS codes (
            code text PRIMARY KEY,
            person uuid NOT NULL,
            kind text NOT NULL,
            client text NOT NULL,
            name text NOT NULL,
            uri text,
            redirect text NOT NULL,
            challenge text NOT NULL,
            resource text NOT NULL,
            scopes text NOT NULL,
            accounts text,
            expires_at bigint NOT NULL,
            grant_id uuid
        )",
    ),
    Step::Index("codes_expiry", "codes (expires_at)"),
    // Sign-ins under way: passkey ceremonies and visits to a provider.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS pending (
            id text PRIMARY KEY,
            kind text NOT NULL,
            data text NOT NULL,
            expires_at bigint NOT NULL
        )",
    ),
    Step::Index("pending_expiry", "pending (expires_at)"),
    Step::Table(
        "CREATE TABLE IF NOT EXISTS in_common (name text PRIMARY KEY, value text NOT NULL)",
    ),
    // People who are gone, but whose mailboxes may not be yet.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS leaving (
            id uuid PRIMARY KEY,
            cell text NOT NULL,
            since bigint NOT NULL
        )",
    ),
    // When the recovery code was made.
    Step::Table("ALTER TABLE people ADD COLUMN IF NOT EXISTS recovery_at bigint"),
    // Agents without access whose mail may not be stopped yet.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS ended_agents (
            id uuid PRIMARY KEY,
            person uuid NOT NULL,
            cell text NOT NULL,
            since bigint NOT NULL
        )",
    ),
    // Whether somebody may invite others, by the word of whoever runs the
    // server; null as good as false.
    Step::Table("ALTER TABLE people ADD COLUMN IF NOT EXISTS may_invite boolean"),
    // Links that let one person in. `person` made it, `used_by` came with it.
    Step::Table(
        "CREATE TABLE IF NOT EXISTS invites (
            code text PRIMARY KEY,
            id uuid NOT NULL,
            person uuid NOT NULL,
            created_at bigint NOT NULL,
            expires_at bigint NOT NULL,
            used_by uuid,
            used_at bigint
        )",
    ),
    Step::Index("invites_person", "invites (person)"),
    Step::Index("invites_used_by", "invites (used_by)"),
];

/// How many indexes there are besides those of the keys.
#[cfg(test)]
pub fn indexes() -> usize {
    let indexes = SCHEMA.iter().filter(|s| matches!(s, Step::Index(..)));
    indexes.count()
}

#[cfg(test)]
mod tests {
    use aws_sdk_kms::config::{Credentials, SharedCredentialsProvider};

    use super::*;

    #[test]
    fn a_dsql_endpoint_says_where_it_is() {
        let dsql = |address: &str| Dsql::new(&address.parse().unwrap());
        let here = dsql("dsql://abc123.dsql.eu-central-1.on.aws").unwrap();
        assert_eq!(here.host, "abc123.dsql.eu-central-1.on.aws");
        assert_eq!(here.region.as_ref(), "eu-central-1");
        assert_eq!(here.role, "admin");
        assert_eq!(here.path(), None);
        let inside = dsql("dsql://envelope@abc123.dsql-fnh4.us-east-1.on.aws").unwrap();
        assert_eq!(inside.region.as_ref(), "us-east-1");
        assert_eq!(inside.role, "envelope");
        let beside = dsql("dsql://abc123.dsql.eu-central-1.on.aws/some_test").unwrap();
        assert_eq!(
            beside.path().as_deref(),
            Some("SET search_path TO some_test")
        );
        for schema in ["a;b", "a/b", "A", "1a", "a%20b", "\"a\"", "a-b"] {
            let address = format!("dsql://abc123.dsql.eu-central-1.on.aws/{schema}");
            assert!(dsql(&address).is_err(), "{schema}");
        }
        assert!(dsql("dsql://localhost").is_err());
        assert!(dsql("dsql://db.example.com").is_err());
    }

    #[tokio::test]
    async fn the_password_for_dsql_is_a_signed_request() {
        let mut aws = SdkConfig::builder()
            .behavior_version(BehaviorVersion::latest())
            .credentials_provider(SharedCredentialsProvider::new(Credentials::new(
                "key", "secret", None, None, "tests",
            )));
        aws.set_time_source(Some(Default::default()));
        let aws = aws.build();
        let dsql = |user: &str| {
            Dsql::new(
                &format!("dsql://{user}abc123.dsql.eu-central-1.on.aws")
                    .parse()
                    .unwrap(),
            )
            .unwrap()
        };
        let options = dsql("").options(&aws).await.unwrap();
        assert_eq!(options.get_username(), "admin");
        assert_eq!(options.get_database(), Some("postgres"));
        assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
        let password = |options: &PgConnectOptions| format!("{options:?}");
        assert!(password(&options).contains("Action=DbConnectAdmin&"));
        let options = dsql("envelope@").options(&aws).await.unwrap();
        assert!(password(&options).contains("Action=DbConnect&"));
    }

    /// In Aurora DSQL, with one that is good for seconds.
    #[tokio::test]
    async fn nobody_notices_when_a_password_ends() {
        let Some(address) = crate::tests::dsql_address() else {
            return;
        };
        crate::tests::listen();
        let short = || {
            let mut dsql = Dsql::new(&address.parse().unwrap()).unwrap();
            dsql.good_for = Duration::from_secs(15);
            dsql
        };
        let aws = Aws::default();
        let first = short().options(aws.config().await).await.unwrap();
        let store = Store::on(short(), &aws).await.unwrap();
        let mut db = store.pool().acquire().await.unwrap();
        tokio::time::sleep(Duration::from_secs(20)).await;
        // With the one from before nobody comes in any more,
        let refused = PgConnection::connect_with(&first).await.unwrap_err();
        eprintln!("{refused}");
        let refused = Error::from(Failed::Db(refused));
        assert!(matches!(refused, Error::Unavailable(_)), "{refused:?}");
        // whoever is in stays in,
        sqlx::raw_sql("SELECT 1").execute(&mut *db).await.unwrap();
        // and the store opens as many connections as it needs.
        let mut open = Vec::new();
        for _ in 0..4 {
            open.push(store.begin().await.unwrap());
        }
        assert_eq!(store.pool().size(), 5);
        for mut tx in open {
            sqlx::raw_sql("SELECT 1").execute(&mut *tx).await.unwrap();
        }
    }

    #[test]
    fn indexes_are_built_as_each_database_wants() {
        let index = Step::Index("a_b", "a (b)");
        assert_eq!(
            index.statement(false),
            "CREATE INDEX IF NOT EXISTS a_b ON a (b)"
        );
        assert_eq!(
            index.statement(true),
            "CREATE INDEX ASYNC IF NOT EXISTS a_b ON a (b)"
        );
        // One statement per step: Aurora DSQL takes no more in a transaction.
        for step in SCHEMA {
            assert!(!step.statement(true).contains(';'));
        }
    }
}
