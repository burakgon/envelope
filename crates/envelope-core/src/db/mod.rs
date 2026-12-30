//! SQLite storage: one writer connection plus a small pool of readers (WAL mode
//! lets them run concurrently), migrations, and typed query modules.

pub mod blocks;
pub mod calendar;
pub mod contacts;
pub mod crypto;
mod limit;
pub mod mail;
pub mod misc;
pub mod smime;
pub mod tasks;

use std::path::Path;
use std::sync::Arc;

use parking_lot::{Condvar, Mutex};
use rusqlite::functions::FunctionFlags;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row, Rows, Statement, Transaction};

use crate::error::{Error, Result};
use limit::Limit;
pub(crate) use limit::use_reserve;

const SCHEMA: &str = concat!(
    include_str!("schema.sql"),
    include_str!("sort.sql"),
    include_str!("contacts.sql"),
    include_str!("crypto.sql"),
    include_str!("tasks.sql"),
    include_str!("vips.sql"),
    include_str!("smime.sql"),
    include_str!("hosted.sql"),
    include_str!("ids.sql")
);
/// There is no 19 here: servers of December 2026 gave it to their mailboxes, with the tables `moved`
/// and `moved_marks`, which nothing uses any more.
const SCHEMA_VERSION: i64 = 21;
/// The oldest version that can still work with a database of this one: on a server the release
/// before takes over again when a new one does not come up (infra/README.md).
///
/// It stays while the steps after it only add tables, and columns with a default. One that removes
/// or renames something, or gives it another meaning, raises this to its own version.
const WORKS_FROM: i64 = 18;
/// Where a database says so (`kv`).
const WORKS_FROM_KEY: &str = "schema.worksFrom";

/// Steps from one schema version to the next, applied in order to older databases.
const MIGRATIONS: &[(i64, &str)] = &[
    (
        2,
        "CREATE INDEX IF NOT EXISTS messages_reply ON messages(account_id, in_reply_to) WHERE in_reply_to IS NOT NULL;
         CREATE INDEX IF NOT EXISTS thread_folders_unread ON thread_folders(folder_id, last_date DESC) WHERE unread > 0;",
    ),
    // Address books. The draft `contacts` table of version 1 was never filled.
    (
        3,
        concat!(
            "DROP TABLE IF EXISTS contacts;\n",
            include_str!("contacts.sql")
        ),
    ),
    // Follow-up reminders.
    (
        4,
        "CREATE TABLE IF NOT EXISTS followups (
             message_id TEXT PRIMARY KEY,
             account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             subject TEXT NOT NULL DEFAULT '',
             since INTEGER NOT NULL,
             due_at INTEGER NOT NULL,
             notified INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS followups_due ON followups(notified, due_at);",
    ),
    // OpenPGP keys, Autocrypt peers and encrypted or signed messages.
    (5, include_str!("crypto.sql")),
    // Task lists and tasks.
    (7, include_str!("tasks.sql")),
    // VIP senders.
    (10, include_str!("vips.sql")),
    // S/MIME certificates.
    (12, include_str!("smime.sql")),
    // Sealed secrets, the log of agents and uploads, for engines on a server, and ids that do
    // not come back. Which ones were given out before is not known: all of them count as used.
    // (16 and 17 never left development, and lacked some of it.)
    (
        18,
        concat!(
            include_str!("hosted.sql"),
            include_str!("ids.sql"),
            "UPDATE used_ids SET id = max(id, 1);"
        ),
    ),
];

/// Columns added to existing tables: (version, table, column, declaration).
/// SQLite cannot add a column only if it is missing, so they are checked.
const NEW_COLUMNS: &[(i64, &str, &str, &str)] = &[
    // Muted conversations.
    (6, "threads", "muted", "INTEGER NOT NULL DEFAULT 0"),
    // Task deletions that can be undone, and creates whose answer got lost.
    (8, "tasks", "deleted_state", "INTEGER"),
    (8, "tasks", "deleted_with", "INTEGER"),
    (8, "tasks", "sent_at", "INTEGER"),
    // Drafts know their server copy by Message-ID, and which version it holds.
    (9, "drafts", "message_id", "TEXT"),
    (9, "drafts", "synced_at", "INTEGER"),
    // Lists by sender, and of messages one by one (filled in by `mail::fill_sort_keys`).
    (13, "threads", "sender", "TEXT"),
    (13, "thread_folders", "sender", "TEXT"),
    (13, "message_folders", "date", "INTEGER"),
    (13, "message_folders", "sender", "TEXT"),
    // How important the sender marked a message.
    (14, "messages", "importance", "INTEGER NOT NULL DEFAULT 0"),
    // Which sizes are the files' own.
    (20, "attachments", "measured", "INTEGER NOT NULL DEFAULT 0"),
    // Times of tasks whose service keeps the day only.
    (21, "tasks", "minutes", "INTEGER"),
    (21, "tasks", "day_there", "TEXT"),
    (21, "tasks", "web_id", "TEXT"),
    (21, "tasks", "block", "TEXT"),
    (21, "events", "task", "TEXT"),
];

/// The key of an encrypted database: 32 bytes, used as they are.
#[derive(Clone)]
pub struct DbKey([u8; 32]);

impl DbKey {
    pub fn new(key: [u8; 32]) -> DbKey {
        DbKey(key)
    }
}

impl std::fmt::Debug for DbKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DbKey")
    }
}

/// Who moves the write-ahead log into the database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Checkpoint {
    /// SQLite by itself, as the log grows and as the database closes.
    #[default]
    Auto,
    /// Only whoever replicates the database (`envelope-replica`): never by
    /// itself, and not on closing either.
    Replicator,
}

/// How a database is opened.
#[derive(Debug, Clone)]
pub struct DbOptions {
    /// Encrypts the database (SQLCipher).
    pub key: Option<DbKey>,
    /// Page cache of each connection.
    pub cache_kib: u32,
    pub mmap_bytes: u64,
    /// Idle read connections kept open.
    pub max_readers: usize,
    pub checkpoint: Checkpoint,
    /// How large the database may get, in bytes: what does not fit fails
    /// with [`Error::Full`]. What makes room, or notes what has happened
    /// already, may take a quarter more (4 MB at least; [`use_reserve`]).
    pub max_size: Option<u64>,
}

/// How large the mailbox of one person on a server may get, unless it is
/// told otherwise: its disk is everybody's.
const HOSTED_SIZE: u64 = 2 << 30;

impl Default for DbOptions {
    /// For the one mailbox of a computer.
    fn default() -> DbOptions {
        DbOptions {
            key: None,
            cache_kib: 32 * 1024,
            mmap_bytes: 256 * 1024 * 1024,
            max_readers: 6,
            checkpoint: Checkpoint::Auto,
            max_size: None,
        }
    }
}

impl DbOptions {
    /// For one mailbox of many on a server.
    pub fn hosted(key: DbKey) -> DbOptions {
        DbOptions {
            key: Some(key),
            cache_kib: 2048,
            mmap_bytes: 0,
            max_readers: 3,
            checkpoint: Checkpoint::Replicator,
            max_size: Some(HOSTED_SIZE),
        }
    }
}

/// Handle to the local database. Cheap to clone.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

struct Inner {
    path: String,
    options: DbOptions,
    limit: Option<Limit>,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    /// Hears of every committed change ([`Db::watch`]).
    watch: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    gate: Gate,
}

/// Lets reads and writes in until the database is closed, and knows when the
/// last one has ended.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    empty: Condvar,
}

#[derive(Default)]
struct GateState {
    closed: bool,
    inside: usize,
    #[cfg(test)]
    entries: usize,
}

/// A read or write under way.
struct Inside<'a>(&'a Gate);

impl Gate {
    fn enter(&self) -> Result<Inside<'_>> {
        let mut state = self.state.lock();
        if state.closed {
            return Err(Error::Closed);
        }
        state.inside += 1;
        #[cfg(test)]
        {
            state.entries += 1;
        }
        Ok(Inside(self))
    }

    /// Lets nobody in any more, and waits for those inside.
    fn close(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        while state.inside > 0 {
            self.empty.wait(&mut state);
        }
    }
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock();
        state.inside -= 1;
        if state.closed && state.inside == 0 {
            self.0.empty.notify_all();
        }
    }
}

/// The most that is gathered for one answer, in bytes. Whoever sends mail,
/// runs a calendar or keeps tasks can make a text as long as they like, and
/// some thousand of them would take all the memory of a server.
pub(crate) const ONE_ANSWER: usize = 16 << 20;

/// Reads rows into a list, until they hold [`ONE_ANSWER`]. For lists to look
/// at: whoever has to get at every row asks for their ids instead.
pub(crate) fn gather<T>(
    mut rows: Rows<'_>,
    read: impl Fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut list = Vec::new();
    let mut held = 0;
    while let Some(row) = rows.next()? {
        held += held_by(row);
        // The first one comes in any case, or whoever asks for page after page gets nowhere.
        if held > ONE_ANSWER && !list.is_empty() {
            tracing::warn!("a list was too large and ends after {} rows", list.len());
            break;
        }
        list.push(read(row)?);
    }
    Ok(list)
}

/// The same for a list in an order that no index has. SQLite sorts in memory,
/// each row with everything that is asked for: so `ids` alone are sorted, and
/// `one` reads the row with an id.
pub(crate) fn gather_sorted<T>(
    one: &mut Statement<'_>,
    ids: &[i64],
    read: impl Fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut list = Vec::new();
    let mut held = 0;
    for id in ids {
        let mut rows = one.query([id])?;
        // Deleted a moment ago, maybe.
        let Some(row) = rows.next()? else { continue };
        held += held_by(row);
        if held > ONE_ANSWER && !list.is_empty() {
            tracing::warn!("a list was too large and ends after {} rows", list.len());
            break;
        }
        list.push(read(row)?);
    }
    Ok(list)
}

/// What a row holds, in bytes: its texts, and a little for each column.
pub(crate) fn held_by(row: &Row<'_>) -> usize {
    (0..row.as_ref().column_count())
        .map(|column| match row.get_ref(column) {
            Ok(ValueRef::Text(data) | ValueRef::Blob(data)) => 24 + data.len(),
            _ => 8,
        })
        .sum()
}

/// A text for a list, which only ever shows the beginning of it.
pub(crate) fn beginning(text: &str) -> &str {
    &text[..text.floor_char_boundary(1000)]
}

/// Runs `f` in a transaction. Whatever it returns, none is open afterwards.
fn transact<T>(conn: &mut Connection, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    let tx = conn.transaction()?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}

/// Starts SQLite, once for the process and with everybody else waiting: it says that it is ready
/// a moment before SQLCipher is, and a database which another thread opens in that moment takes no
/// key. A server that starts opens many at once.
fn start_sqlite() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| drop(Connection::open_in_memory()));
}

fn configure(conn: &Connection, options: &DbOptions) -> Result<()> {
    // Before anything is read: a database that does not open is closed again, and its log must
    // stay where it is then, too.
    if options.checkpoint == Checkpoint::Replicator {
        conn.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )?;
        conn.execute_batch("PRAGMA wal_autocheckpoint = 0;")?;
    }
    // The key comes next: nothing can be read without it.
    if let Some(DbKey(key)) = &options.key {
        unlock(conn, key)?;
    }
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = {};
         PRAGMA cache_size = -{};
         PRAGMA busy_timeout = 5000;",
        options.mmap_bytes, options.cache_kib,
    ))?;
    // How a sender sorts, for the queries and triggers of sort.sql.
    conn.create_scalar_function(
        "sort_key",
        2,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |ctx| {
            let name = ctx.get::<Option<String>>(0)?;
            let email = ctx.get::<Option<String>>(1)?;
            Ok(mail::sort_key(name.as_deref(), email.as_deref()))
        },
    )?;
    Ok(())
}

/// Gives SQLCipher its key, and makes sure the database opens with it.
fn unlock(conn: &Connection, key: &[u8; 32]) -> Result<()> {
    use std::fmt::Write;
    let mut literal = String::with_capacity(67);
    literal.push_str("x'");
    for byte in key {
        let _ = write!(literal, "{byte:02x}");
    }
    literal.push('\'');
    conn.pragma_update(None, "key", &literal)?;
    conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
        .map_err(|_| Error::Other("the mailbox does not open with its key".into()))
}

impl Db {
    /// Opens (and migrates) the database at `path`. Use `:memory:` for tests.
    pub fn open(path: &Path) -> Result<Db> {
        Db::open_with(path, &DbOptions::default())
    }

    /// Opens (and migrates) the database at `path` as `options` say.
    pub fn open_with(path: &Path, options: &DbOptions) -> Result<Db> {
        let path_str = path.to_string_lossy().to_string();
        let in_memory = path_str == ":memory:";
        let uri = if in_memory {
            // A shared in-memory database so readers see the writer's data.
            format!(
                "file:envelope-{}?mode=memory&cache=shared",
                uuid::Uuid::new_v4()
            )
        } else {
            path_str.clone()
        };
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        start_sqlite();
        let writer = Connection::open_with_flags(&uri, flags)?;
        configure(&writer, options)?;
        migrate(&writer)?;
        // Only now: a full mailbox has to get through a migration, too.
        let limit = Limit::set(&writer, options.max_size)?;
        Ok(Db {
            inner: Arc::new(Inner {
                path: uri,
                options: options.clone(),
                limit,
                watch: Mutex::new(None),
                gate: Gate::default(),
                writer: Mutex::new(writer),
                readers: Mutex::new(Vec::new()),
            }),
        })
    }

    /// Runs `f` inside a write transaction.
    pub fn write<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let _inside = self.inner.gate.enter()?;
        let (out, changed) = {
            let mut conn = self.inner.writer.lock();
            let before = conn.total_changes();
            let mut out = transact(&mut conn, f);
            if let Some(limit) = &self.inner.limit {
                out = out.map_err(|e| limit.explain(&conn, e));
                // The reserve is for the one write that asked for it.
                if let Err(e) = limit.restore(&conn) {
                    tracing::warn!("the limit of a mailbox was not set again: {e}");
                }
            }
            (out?, conn.total_changes() != before)
        };
        // Nothing to copy after a write that found nothing to do.
        if changed {
            let watch = self.inner.watch.lock().clone();
            if let Some(watch) = watch {
                watch();
            }
        }
        Ok(out)
    }

    /// Calls `f` after every committed change (replication), until the
    /// database is closed. Only the first one asked for is kept.
    pub fn watch(&self, f: impl Fn() + Send + Sync + 'static) {
        self.inner.watch.lock().get_or_insert_with(|| Arc::new(f));
    }

    /// Refuses every read and write from now on, and returns once those
    /// under way have ended. [`Db::with_writer`] still works: what was
    /// written may have to be copied yet.
    pub fn close(&self) {
        self.inner.gate.close();
        self.inner.watch.lock().take();
        self.inner.readers.lock().clear();
    }

    /// How much of its limit the database takes, from 0 to 1 (a little more
    /// when the reserve is in use). 0 without a limit.
    pub(crate) fn fullness(&self) -> Result<f64> {
        match &self.inner.limit {
            Some(limit) => self.read(|c| limit.fullness(c)),
            None => Ok(0.0),
        }
    }

    /// The database file.
    pub fn path(&self) -> &Path {
        Path::new(&self.inner.path)
    }

    /// Runs `f` with a read-only connection from the pool.
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let _inside = self.inner.gate.enter()?;
        let conn = {
            let mut pool = self.inner.readers.lock();
            pool.pop()
        };
        let conn = match conn {
            Some(c) => c,
            None => {
                let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX;
                let c = Connection::open_with_flags(&self.inner.path, flags)?;
                configure(&c, &self.inner.options)?;
                c
            }
        };
        let out = f(&conn);
        let mut pool = self.inner.readers.lock();
        if pool.len() < self.inner.options.max_readers {
            pool.push(conn);
        }
        out
    }

    /// Runs `f` with the writer connection, outside a transaction, while
    /// nothing else writes (replication: checkpoints).
    pub fn with_writer<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        f(&self.inner.writer.lock())
    }

    /// How many hold on to the database, for tests.
    #[cfg(test)]
    pub(crate) fn handles(&self) -> usize {
        Arc::strong_count(&self.inner)
    }

    /// What is noted of the rounds of synchronization, all of it, for tests.
    #[cfg(test)]
    pub(crate) fn notes(&self) -> Vec<String> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT 'folder ' || id || sync_state FROM folders
                 UNION ALL SELECT 'calendar ' || id || sync_state FROM calendars
                 UNION ALL SELECT 'book ' || id || sync_state FROM address_books
                 UNION ALL SELECT 'list ' || id || sync_state FROM task_lists ORDER BY 1",
            )?;
            let notes = st.query_map([], |r| r.get(0))?;
            Ok(notes.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap()
    }

    /// The last rounds of synchronization were `ms` milliseconds earlier, for tests.
    #[cfg(test)]
    pub(crate) fn age(&self, ms: i64) {
        self.write(|tx| {
            for (table, key) in [
                ("folders", "$.last_sync"),
                ("calendars", "$.lastSync"),
                ("address_books", "$.lastSync"),
                ("task_lists", "$.lastSync"),
            ] {
                tx.execute(
                    &format!(
                        "UPDATE {table} SET sync_state = json_set(sync_state, ?1, json_extract(sync_state, ?1) - ?2)
                         WHERE json_extract(sync_state, ?1) IS NOT NULL"
                    ),
                    rusqlite::params![key, ms],
                )?;
            }
            Ok(())
        })
        .unwrap();
    }

    /// Reads and writes so far, for tests.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> usize {
        self.inner.gate.state.lock().entries
    }

    /// Closes the read connections that are idle, to give their memory back;
    /// they open again as they are needed.
    pub fn rest(&self) {
        self.inner.readers.lock().clear();
        let _ = self.inner.writer.lock().release_memory();
    }

    /// Runs a write on the blocking thread pool (for large batches).
    pub async fn write_async<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.write(f))
            .await
            .map_err(|e| Error::Other(format!("db task failed: {e}")))?
    }

    /// Runs a read on the blocking thread pool.
    pub async fn read_async<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read(f))
            .await
            .map_err(|e| Error::Other(format!("db task failed: {e}")))?
    }
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        let works_from: Option<i64> = misc::kv_get(conn, WORKS_FROM_KEY).unwrap_or_default();
        return match works_from {
            // It stays as the newer version left it: nothing is written, its number least of all.
            Some(oldest) if oldest <= SCHEMA_VERSION => Ok(()),
            _ => Err(Error::Other(format!(
                "database was created by a newer version of Envelope (schema {version})"
            ))),
        };
    }
    if version < 1 {
        conn.execute_batch(SCHEMA)?;
    } else {
        for (to, sql) in MIGRATIONS {
            if version < *to {
                conn.execute_batch(sql)?;
            }
        }
        for (to, table, column, declaration) in NEW_COLUMNS {
            let exists: bool = conn.query_row(
                "SELECT count(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
                [table, column],
                |r| r.get(0),
            )?;
            if version < *to && !exists {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {column} {declaration};"
                ))?;
            }
        }
        // The sort keys of the mail already here, then their indexes and triggers.
        if version < 13 {
            let tx = conn.unchecked_transaction()?;
            mail::fill_sort_keys(&tx)?;
            tx.execute_batch(include_str!("sort.sql"))?;
            tx.commit()?;
        }
        if version < 14 {
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS messages_important ON messages(thread_id) WHERE importance > 0;",
            )?;
        }
        if version < 15 {
            recolor(conn)?;
        }
        // Parts without an encoding come from messages that were here as a whole.
        if version < 20 {
            conn.execute_batch("UPDATE attachments SET measured = 1 WHERE encoding IS NULL;")?;
        }
        if version < 21 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS events_task ON events(task) WHERE task IS NOT NULL;
                 CREATE INDEX IF NOT EXISTS tasks_web ON tasks(web_id) WHERE web_id IS NOT NULL;
                 CREATE INDEX IF NOT EXISTS tasks_timed ON tasks(list_id, title) WHERE due_at IS NOT NULL;",
            )?;
            blocks::fill(&tx)?;
            tx.commit()?;
        }
    }
    let tx = conn.unchecked_transaction()?;
    if version < SCHEMA_VERSION {
        misc::kv_set(&tx, WORKS_FROM_KEY, &WORKS_FROM)?;
    }
    tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    tx.commit()?;
    Ok(())
}

/// The colors Envelope gave accounts, local and subscribed calendars and local task lists by
/// itself before 0.6, and the calmer color that takes each one's place: the same hue where the new
/// colors have it. Sky becomes teal and teal slate, so the first two accounts of earlier versions,
/// violet and sky, stay far apart as blue and teal; each old set of colors stays distinct.
const RECOLOR: [(&str, &str); 9] = [
    ("#6d5efc", "#3e72d8"), // violet, the old default: blue
    ("#0ea5e9", "#1a9b8c"), // sky: teal
    ("#14b8a6", "#6b7686"), // teal: slate
    ("#10b981", "#3e9a4a"), // emerald: green
    ("#22c55e", "#3e9a4a"), // green
    ("#f59e0b", "#d48a1c"), // amber
    ("#ef4444", "#d0453b"), // red
    ("#ec4899", "#cc4f8e"), // pink
    ("#8b5cf6", "#8a5bd6"), // purple
];

/// Moves the colors of [`RECOLOR`] to their new ones, once. A calendar's or a task list's color
/// that a server sent is left as the server has it.
fn recolor(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (old, new) in RECOLOR {
        tx.execute(
            "UPDATE accounts SET color = ?2 WHERE lower(color) = ?1",
            [old, new],
        )?;
        tx.execute(
            "UPDATE calendars SET color = ?2 WHERE kind IN ('local', 'subscription') AND lower(color) = ?1",
            [old, new],
        )?;
        tx.execute(
            "UPDATE task_lists SET color = ?2 WHERE kind = 'local' AND lower(color) = ?1",
            [old, new],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Ids that go on from the clock count the seconds since then (2026-01-01).
const IDS_SINCE_MS: i64 = 1_767_225_600_000;

/// The id for a new row of a table whose ids never come back (ids.sql).
///
/// Once ids have been in use that the table no longer has, new ones go on from the clock at least:
/// it is ahead of whatever was given out before they were written down, and of what the original
/// gave out after a copy was made that now takes its place. For accounts, which agents are limited
/// to, that goes from the second one on.
pub(crate) fn new_id(tx: &Transaction<'_>, table: &str) -> Result<i64> {
    let mut st = tx.prepare_cached(&format!(
        "SELECT coalesce((SELECT max(id) FROM {table}), 0),
                coalesce((SELECT id FROM used_ids WHERE name = ?), 0)"
    ))?;
    let (last, used): (i64, i64) = st.query_row([table], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let clock = if used > 0 || (table == "accounts" && last > 0) {
        (now_ms() - IDS_SINCE_MS) / 1000
    } else {
        0
    };
    Ok(last.max(used).max(clock) + 1)
}

/// Compresses text for storage.
pub fn pack(text: &str) -> Vec<u8> {
    zstd::bulk::compress(text.as_bytes(), 3).unwrap_or_else(|_| text.as_bytes().to_vec())
}

/// Reverses [`pack`].
pub fn unpack(data: &[u8]) -> String {
    // zstd frames start with the magic number 0xFD2FB528 (little endian).
    if data.len() >= 4
        && data[..4] == [0x28, 0xB5, 0x2F, 0xFD]
        && let Ok(raw) = zstd::stream::decode_all(data)
    {
        return String::from_utf8_lossy(&raw).into_owned();
    }
    String::from_utf8_lossy(data).into_owned()
}

/// Current time in unix milliseconds.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::model::{AccountConfig, AccountKind, DraftInput};

    #[test]
    fn opens_and_migrates() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let n: i64 = db
            .read(|c| Ok(c.query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn adds_new_columns_to_older_databases() {
        let path = std::env::temp_dir().join(format!("envelope-v5-{}.db", uuid::Uuid::new_v4()));
        {
            // A version 5 database: threads without the muted column.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "ALTER TABLE threads DROP COLUMN muted; PRAGMA user_version = 5;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let muted: i64 = db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM pragma_table_info('threads') WHERE name = 'muted'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(muted, 1);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn the_version_before_can_take_over_again() {
        let path = std::env::temp_dir().join(format!("envelope-back-{}.db", uuid::Uuid::new_v4()));
        let number = |db: &Db| -> i64 {
            db.read(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
                .unwrap()
        };
        // What the next version does as it opens a database.
        let next = |works_from: Option<i64>| {
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute("DELETE FROM kv WHERE key = ?", [WORKS_FROM_KEY])?;
                if let Some(oldest) = works_from {
                    misc::kv_set(tx, WORKS_FROM_KEY, &oldest)?;
                }
                tx.execute_batch(&format!(
                    "CREATE TABLE IF NOT EXISTS later (id INTEGER PRIMARY KEY);
                     PRAGMA user_version = {};",
                    SCHEMA_VERSION + 1
                ))?;
                Ok(())
            })
            .unwrap();
        };
        let db = Db::open(&path).unwrap();
        let says = db.read(|c| misc::kv_get::<i64>(c, WORKS_FROM_KEY)).unwrap();
        assert_eq!((number(&db), says), (SCHEMA_VERSION, Some(WORKS_FROM)));
        drop(db);

        next(Some(SCHEMA_VERSION));
        let db = Db::open(&path).unwrap();
        // The next version finds it as it left it.
        assert_eq!(number(&db), SCHEMA_VERSION + 1);
        db.write(|tx| misc::kv_set(tx, "still", &"works")).unwrap();
        drop(db);

        for changed in [Some(SCHEMA_VERSION + 1), None] {
            next(changed);
            let refused = Db::open(&path).err().unwrap().to_string();
            assert!(refused.contains("newer version"), "{refused}");
            // Lets the next round open it.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))
                .unwrap();
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn migrates_version_2_contacts() {
        let path = std::env::temp_dir().join(format!("envelope-v2-{}.db", uuid::Uuid::new_v4()));
        {
            // A version 2 database, with the draft contacts table.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "DROP TABLE contacts; DROP TABLE address_books;
                     CREATE TABLE contacts (id INTEGER PRIMARY KEY, account_id INTEGER, book TEXT NOT NULL DEFAULT '',
                       remote_id TEXT NOT NULL, etag TEXT, name TEXT NOT NULL DEFAULT '', emails TEXT NOT NULL DEFAULT '',
                       data TEXT NOT NULL, raw TEXT, UNIQUE (account_id, book, remote_id));
                     PRAGMA user_version = 2;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let (version, books, has_book_id): (i64, i64, i64) = db
            .read(|c| {
                Ok((
                    c.query_row("PRAGMA user_version", [], |r| r.get(0))?,
                    c.query_row("SELECT count(*) FROM address_books", [], |r| r.get(0))?,
                    c.query_row(
                        "SELECT count(*) FROM pragma_table_info('contacts') WHERE name = 'book_id'",
                        [],
                        |r| r.get(0),
                    )?,
                ))
            })
            .unwrap();
        assert_eq!((version, books, has_book_id), (SCHEMA_VERSION, 0, 1));
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn recolors_what_envelope_chose_before_0_6() {
        let path = std::env::temp_dir().join(format!("envelope-v14-{}.db", uuid::Uuid::new_v4()));
        {
            // A version 14 database: colors 0.5 chose by itself, one a person chose, and colors
            // servers sent.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "INSERT INTO accounts (id, kind, provider, email, name, color, config, created_at) VALUES
                         (1, 'imap', 'generic', 'a@example.com', 'A', '#6D5EFC', '{}', 0),
                         (2, 'imap', 'generic', 'b@example.com', 'B', '#0ea5e9', '{}', 0),
                         (3, 'imap', 'generic', 'c@example.com', 'C', '#123456', '{}', 0);
                     INSERT INTO calendars (account_id, kind, remote_id, name, color) VALUES
                         (NULL, 'local', 'local-1', 'Personal', '#6d5efc'),
                         (NULL, 'subscription', 'https://example.com/a.ics', 'Holidays', '#14b8a6'),
                         (1, 'caldav', '/calendars/work/', 'Work', '#0ea5e9');
                     INSERT INTO task_lists (account_id, kind, remote_id, name, color) VALUES
                         (NULL, 'local', 'local-1', 'Tasks', '#6d5efc'),
                         (1, 'caldav', '/tasks/', 'Shared', '#ef4444');
                     PRAGMA user_version = 14;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let colors = |sql: &str| -> Vec<String> {
            db.read(|c| {
                let mut st = c.prepare(sql)?;
                let colors = st
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(colors)
            })
            .unwrap()
        };
        assert_eq!(
            colors("SELECT color FROM accounts ORDER BY id"),
            ["#3e72d8", "#1a9b8c", "#123456"]
        );
        assert_eq!(
            colors("SELECT color FROM calendars ORDER BY id"),
            ["#3e72d8", "#6b7686", "#0ea5e9"]
        );
        assert_eq!(
            colors("SELECT color FROM task_lists ORDER BY id"),
            ["#3e72d8", "#ef4444"]
        );
        let version: i64 = db
            .read(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn each_old_set_of_colors_stays_distinct() {
        let new = |old: &str| {
            RECOLOR
                .iter()
                .find(|(o, _)| *o == old)
                .map(|(_, n)| *n)
                .unwrap()
        };
        // The colors 0.5 gave accounts, then subscribed calendars, in their order.
        for set in [
            &[
                "#6d5efc", "#0ea5e9", "#10b981", "#f59e0b", "#ef4444", "#ec4899", "#8b5cf6",
                "#14b8a6",
            ][..],
            &[
                "#0ea5e9", "#14b8a6", "#f59e0b", "#ec4899", "#8b5cf6", "#22c55e",
            ][..],
        ] {
            let mut moved: Vec<&str> = set.iter().map(|c| new(c)).collect();
            moved.sort_unstable();
            moved.dedup();
            assert_eq!(moved.len(), set.len());
        }
        // No new color is an old one, so the order of the updates does not matter.
        assert!(
            RECOLOR
                .iter()
                .all(|(_, n)| RECOLOR.iter().all(|(o, _)| o != n))
        );
    }

    #[test]
    fn ids_never_come_back() {
        let path = std::env::temp_dir().join(format!("envelope-ids-{}.db", uuid::Uuid::new_v4()));
        let account = |tx: &Transaction<'_>| {
            let config = AccountConfig::default();
            mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "me@example.com",
                "Me",
                "#000",
                &config,
            )
        };
        // Everything that is told apart by an id outside the engine, one of each.
        let one_of_each = |db: &Db, account_id: i64| -> Vec<(&'static str, i64)> {
            db.write(|tx| {
                let data = DraftInput {
                    account_id,
                    ..DraftInput::default()
                };
                let draft = misc::draft_store(tx, None, &data)?.id;
                let meta = misc::OutboxMeta::default();
                let folder = mail::FolderUpsert {
                    remote_id: "Projects".into(),
                    name: "Projects".into(),
                    path: "Projects".into(),
                    parent_remote_id: None,
                    role: None,
                    kind: "folder".into(),
                    delimiter: None,
                    selectable: true,
                    sort_order: 0,
                    color: None,
                };
                let folder = mail::upsert_folder(tx, account_id, &folder, None)?;
                let message = mail::MessageMeta {
                    subject: "Hello".into(),
                    ..Default::default()
                };
                let stored = mail::upsert_message(tx, account_id, folder, Some(1), &message)?;
                let file = mail::AttachmentMeta {
                    filename: "plan.pdf".into(),
                    ..Default::default()
                };
                mail::replace_attachments(tx, stored.message_id, &[file])?;
                let attachment =
                    tx.query_row("SELECT max(id) FROM attachments", [], |r| r.get(0))?;
                let identity = tx.query_row("SELECT max(id) FROM identities", [], |r| r.get(0))?;
                Ok(vec![
                    ("accounts", account_id),
                    ("identities", identity),
                    ("folders", folder),
                    ("threads", stored.thread_id),
                    ("messages", stored.message_id),
                    ("attachments", attachment),
                    ("drafts", draft),
                    (
                        "outbox",
                        misc::outbox_add(tx, account_id, Some(draft), b"", &meta, 0)?,
                    ),
                    (
                        "calendars",
                        calendar::create_local_calendar(tx, "Mine", "#000")?,
                    ),
                    ("task_lists", tasks::create_local_list(tx, "Mine", false)?),
                    ("address_books", contacts::create_local_book(tx, "Mine")?),
                ])
            })
            .unwrap()
        };
        let clear = |db: &Db| {
            db.write(|tx| {
                tx.execute_batch(
                    "DELETE FROM accounts; DELETE FROM threads; DELETE FROM calendars;
                     DELETE FROM task_lists; DELETE FROM address_books;",
                )?;
                Ok(())
            })
            .unwrap();
        };
        let mut db = Db::open(&path).unwrap();
        let first = db.write(account).unwrap();
        assert_eq!(first, 1);
        let mut given: HashSet<(&str, i64)> = HashSet::new();
        let mut fresh = |ids: Vec<(&'static str, i64)>| {
            for id in ids {
                assert!(given.insert(id), "{id:?} came back");
            }
        };
        fresh(one_of_each(&db, first));
        // Everything goes. SQLite alone would begin with 1 again.
        clear(&db);
        let second = db.write(account).unwrap();
        fresh(one_of_each(&db, second));
        clear(&db);
        drop(db);
        db = Db::open(&path).unwrap();
        let third = db.write(account).unwrap();
        fresh(one_of_each(&db, third));

        // A mailbox brought back from a copy that is older than the last account: the next one
        // is not taken for it. (It takes a second to be sure.)
        let copy = std::env::temp_dir().join(format!("envelope-ids-{}.db", uuid::Uuid::new_v4()));
        db.write(|tx| {
            tx.execute("DELETE FROM accounts", [])?;
            tx.execute_batch("UPDATE used_ids SET id = 0; DELETE FROM threads;")?;
            tx.execute(
                "INSERT INTO accounts (id, kind, provider, email, name, color, config, created_at)
                 VALUES (1, 'imap', 'generic', 'me@example.com', 'Me', '#000', '{}', 0)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        db.read(|c| Ok(c.execute("VACUUM INTO ?", [copy.to_str()])?))
            .unwrap();
        let fourth = db.write(account).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let restored = Db::open(&copy).unwrap();
        assert!(restored.write(account).unwrap() > fourth);
        drop(restored);

        // A database of a version that did not write them down: nobody knows how many accounts
        // there have been, and an agent may still be limited to one of them.
        db.write(|tx| {
            let mut undo = String::new();
            let mut st = tx.prepare(
                "SELECT name FROM sqlite_schema WHERE type = 'trigger' AND name LIKE '%_used'",
            )?;
            for name in st.query_map([], |r| r.get::<_, String>(0))? {
                undo.push_str(&format!("DROP TRIGGER {};", name?));
            }
            tx.execute_batch(&undo)?;
            tx.execute_batch(
                "DROP TABLE used_ids; DROP TABLE sent_drafts; DROP TABLE uploads;
                 DROP TABLE secrets; DROP TABLE agent_log; DELETE FROM accounts;
                 PRAGMA user_version = 15;",
            )?;
            Ok(())
        })
        .unwrap();
        drop(db);
        db = Db::open(&path).unwrap();
        assert!(db.write(account).unwrap() > 1_000_000);
        let empty: i64 = db
            .read(|c| {
                let count =
                    "SELECT (SELECT count(*) FROM uploads) + (SELECT count(*) FROM sent_drafts)";
                Ok(c.query_row(count, [], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(empty, 0);
        drop(db);
        for path in [path, copy] {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
        }
    }

    #[test]
    fn migrates_version_6_to_tasks() {
        let path = std::env::temp_dir().join(format!("envelope-v6-{}.db", uuid::Uuid::new_v4()));
        {
            // A version 6 database: everything but tasks.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "DROP TABLE tasks; DROP TABLE task_lists; PRAGMA user_version = 6;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let (version, lists, columns): (i64, i64, i64) = db
            .read(|c| {
                Ok((
                    c.query_row("PRAGMA user_version", [], |r| r.get(0))?,
                    c.query_row("SELECT count(*) FROM task_lists", [], |r| r.get(0))?,
                    c.query_row(
                        "SELECT count(*) FROM pragma_table_info('tasks')
                         WHERE name IN ('due_at', 'local_state', 'push_error', 'source', 'notified')",
                        [],
                        |r| r.get(0),
                    )?,
                ))
            })
            .unwrap();
        assert_eq!((version, lists, columns), (SCHEMA_VERSION, 0, 5));
        let list = db
            .write(|tx| tasks::create_local_list(tx, "Tasks", true))
            .unwrap();
        assert_eq!(db.read(tasks::local_default_list).unwrap(), Some(list));
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn adds_task_columns_to_version_7_databases() {
        let path = std::env::temp_dir().join(format!("envelope-v7-{}.db", uuid::Uuid::new_v4()));
        let added = ["deleted_state", "deleted_with", "sent_at"];
        {
            // A version 7 database: tasks without the columns added since.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                for column in added {
                    tx.execute_batch(&format!("ALTER TABLE tasks DROP COLUMN {column};"))?;
                }
                tx.execute_batch("PRAGMA user_version = 7;")?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let (version, columns): (i64, i64) = db
            .read(|c| {
                let mut columns = 0;
                for column in added {
                    columns += c.query_row(
                        "SELECT count(*) FROM pragma_table_info('tasks') WHERE name = ?",
                        [column],
                        |r| r.get::<_, i64>(0),
                    )?;
                }
                Ok((
                    c.query_row("PRAGMA user_version", [], |r| r.get(0))?,
                    columns,
                ))
            })
            .unwrap();
        assert_eq!((version, columns), (SCHEMA_VERSION, added.len() as i64));
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn adds_draft_columns_to_version_8_databases() {
        let path = std::env::temp_dir().join(format!("envelope-v8-{}.db", uuid::Uuid::new_v4()));
        {
            // A version 8 database, with a draft saved before drafts knew their Message-ID.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "ALTER TABLE drafts DROP COLUMN message_id;
                     ALTER TABLE drafts DROP COLUMN synced_at;
                     INSERT INTO accounts (id, kind, provider, email, name, color, config, created_at)
                       VALUES (1, 'imap', 'generic', 'me@example.com', 'Me', '#000', '{}', 0);
                     INSERT INTO drafts (account_id, data, remote_uid, updated_at) VALUES (1, '{}', 7, 5);
                     PRAGMA user_version = 8;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let (version, row) = db
            .read(|c| {
                let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
                Ok((version, misc::draft_list(c)?))
            })
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(row.len(), 1);
        // On the server already (a UID), so not listed as only on this computer.
        assert!(!row[0].local_only);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn finds_the_times_of_tasks_of_version_20_databases() {
        let path = std::env::temp_dir().join(format!("envelope-v20-{}.db", uuid::Uuid::new_v4()));
        let google = |id: &str, link: Option<&str>| {
            serde_json::json!({
                "id": id, "etag": null, "title": id, "notes": null, "status": "needsAction", "due": null,
                "completed": null, "updated": null, "parent": null, "position": "1", "links": [],
                "webViewLink": link, "deleted": false, "hidden": false, "assigned": false,
            })
            .to_string()
        };
        {
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "INSERT INTO accounts (id, kind, provider, email, name, color, config, created_at)
                       VALUES (1, 'google', 'gmail', 'me@example.com', 'Me', '#000', '{}', 0);
                     INSERT INTO task_lists (id, account_id, kind, remote_id, name)
                       VALUES (1, 1, 'google', 'g', 'My Tasks'), (2, NULL, 'local', 'l', 'Tasks');
                     INSERT INTO calendars (id, account_id, kind, remote_id, name, color, sync_state)
                       VALUES (1, 1, 'google', 'me@example.com', 'Me', '#000', '{\"cursor\":\"a\"}'),
                              (2, 1, 'google', 'team', 'Team', '#000', '{\"cursor\":\"b\"}');
                     INSERT INTO events (calendar_id, uid, start_ts, end_ts, data) VALUES
                       (1, 'a', 0, 60000, '{\"description\":\"https://tasks.google.com/task/Ab-_1\"}'),
                       (2, 'b', 0, 60000, '{\"description\":\"Standup\"}');",
                )?;
                let mut add = tx.prepare(
                    "INSERT INTO tasks (id, list_id, title, due_date, due_at, data, created_at, updated_at)
                     VALUES (?, ?, 't', '2026-12-28', ?, ?, 0, 0)",
                )?;
                let link = "https://tasks.google.com/task/Ab-_1?sa=6";
                add.execute(rusqlite::params![1, 1, None::<i64>, google("x", Some(link))])?;
                add.execute(rusqlite::params![2, 1, None::<i64>, google("y", None)])?;
                add.execute(rusqlite::params![3, 2, 1_798_000_000_000_i64, None::<String>])?;
                tx.execute_batch(
                    "DROP INDEX tasks_web; DROP INDEX tasks_timed; DROP INDEX events_task;
                     ALTER TABLE tasks DROP COLUMN minutes; ALTER TABLE tasks DROP COLUMN day_there;
                     ALTER TABLE tasks DROP COLUMN web_id; ALTER TABLE tasks DROP COLUMN block;
                     ALTER TABLE events DROP COLUMN task; PRAGMA user_version = 20;",
                )?;
                Ok(())
            })
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let all = |sql: &str| -> Vec<(i64, Option<String>, Option<i64>)> {
            db.read(|c| {
                let mut st = c.prepare(sql)?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
        };
        assert_eq!(
            all("SELECT id, web_id, due_at FROM tasks ORDER BY id"),
            [
                (1, Some("Ab-_1".to_owned()), None),
                (2, None, None),
                (3, None, Some(1_798_000_000_000)),
            ]
        );
        // The calendar with something like a task's time is read again as a whole.
        assert_eq!(
            all("SELECT id, sync_state, NULL FROM calendars ORDER BY id"),
            [
                (1, Some("{}".to_owned()), None),
                (2, Some("{\"cursor\":\"b\"}".to_owned()), None),
            ]
        );
        // As in a new one, so that both are searched as fast.
        assert_eq!(
            all("SELECT count(*), NULL, NULL FROM sqlite_master
                 WHERE name IN ('tasks_web', 'tasks_timed', 'events_task')"),
            [(3, None, None)]
        );
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn knows_which_sizes_are_exact_in_version_19_databases() {
        let path = std::env::temp_dir().join(format!("envelope-v19-{}.db", uuid::Uuid::new_v4()));
        let file = |part: &str, size: i64, encoding: Option<&str>| mail::AttachmentMeta {
            part_id: part.into(),
            filename: format!("{part}.pdf"),
            mime_type: "application/pdf".into(),
            size,
            encoding: encoding.map(str::to_string),
            ..Default::default()
        };
        // 160 characters were sent of each. The first is as it was guessed then, the second was
        // put right after somebody opened it.
        let sent = [
            file("2", 120, Some("base64")),
            file("3", 115, Some("base64")),
        ];
        let part = |id: &str| serde_json::json!({ "part_id": id, "mime_type": "application/pdf", "encoding": "base64", "size": 160 });
        let structure = serde_json::json!({ "mime_type": "multipart/mixed", "children": [part("2"), part("3")] });
        let read = |structure: &serde_json::Value| {
            serde_json::from_value::<envelope_imap::BodyPart>(structure.clone())
        };
        let messages = {
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                tx.execute_batch(
                    "INSERT INTO accounts (id, kind, provider, email, name, color, config, created_at)
                       VALUES (1, 'imap', 'generic', 'me@example.com', 'Me', '#000', '{}', 0);",
                )?;
                let folder = mail::FolderUpsert {
                    remote_id: "INBOX".into(),
                    name: "INBOX".into(),
                    path: "INBOX".into(),
                    parent_remote_id: None,
                    role: None,
                    kind: "folder".into(),
                    delimiter: None,
                    selectable: true,
                    sort_order: 0,
                    color: None,
                };
                let folder = mail::upsert_folder(tx, 1, &folder, None)?;
                let mut messages = Vec::new();
                // The other message was here as a whole when its files were noted.
                for (uid, files) in [(1, &sent[..]), (2, &[file("0", 42, None)])] {
                    let meta = mail::MessageMeta {
                        message_id: Some(format!("{uid}@example.com")),
                        ..Default::default()
                    };
                    let id = mail::upsert_message(tx, 1, folder, Some(uid), &meta)?.message_id;
                    mail::replace_attachments(tx, id, files)?;
                    messages.push(id);
                }
                tx.execute(
                    "UPDATE messages SET structure = ? WHERE id = ?",
                    rusqlite::params![
                        serde_json::to_string(&read(&structure).unwrap()).unwrap(),
                        messages[0]
                    ],
                )?;
                tx.execute_batch(
                    "ALTER TABLE attachments DROP COLUMN measured; PRAGMA user_version = 19;",
                )?;
                Ok(messages)
            })
            .unwrap()
        };
        let db = Db::open(&path).unwrap();
        let files = |id: i64| {
            let files = db.read(|c| mail::attachments_of(c, id)).unwrap();
            let told = files.iter().map(|f| (f.size, f.exact));
            (
                told.collect::<Vec<_>>(),
                files.iter().map(|f| f.id).collect::<Vec<_>>(),
            )
        };
        let (told, ids) = files(messages[0]);
        assert_eq!(told, [(117, false), (115, true)]);
        assert_eq!(files(messages[1]).0, [(42, true)]);
        let row = db.read(|c| mail::get_attachment(c, ids[1])).unwrap();
        assert_eq!((row.size, row.measured), (115, true));

        // Read once more, now as a whole: they stay the same files.
        let whole = sent.map(|f| mail::AttachmentMeta {
            size: 115,
            measured: true,
            ..f
        });
        db.write(|tx| mail::replace_attachments(tx, messages[0], &whole))
            .unwrap();
        assert_eq!(files(messages[0]), (vec![(115, true); 2], ids.clone()));
        // Told from the outside again, nothing that was measured is forgotten.
        let guessed = whole.map(|f| mail::AttachmentMeta {
            size: 117,
            measured: false,
            ..f
        });
        db.write(|tx| mail::replace_attachments(tx, messages[0], &guessed))
            .unwrap();
        assert_eq!(files(messages[0]), (vec![(115, true); 2], ids));
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn adds_sort_keys_to_version_12_databases() {
        use crate::db::mail;
        use crate::model::{AccountConfig, AccountKind, Address, FolderRole};

        let path = std::env::temp_dir().join(format!("envelope-v12-{}.db", uuid::Uuid::new_v4()));
        let folder = |remote: &str, role| mail::FolderUpsert {
            remote_id: remote.into(),
            name: remote.into(),
            path: remote.into(),
            parent_remote_id: None,
            role,
            kind: "folder".into(),
            delimiter: None,
            selectable: true,
            sort_order: 0,
            color: None,
        };
        let (message, work) = {
            // A version 12 database with a message, before lists could be sorted.
            let db = Db::open(&path).unwrap();
            db.write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let folders = mail::sync_folders(
                    tx,
                    account,
                    &[
                        folder("INBOX", Some(FolderRole::Inbox)),
                        folder("Work", None),
                    ],
                )?;
                let meta = mail::MessageMeta {
                    message_id: Some("z@x".into()),
                    subject: "Hello".into(),
                    from: Some(Address::new(Some("Zoë Adams".into()), "zoe@example.com")),
                    date: 1_000,
                    ..Default::default()
                };
                let stored = mail::upsert_message(tx, account, folders["INBOX"], Some(1), &meta)?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                tx.execute_batch(
                    "DROP TRIGGER messages_sort;
                     DROP INDEX thread_folders_sender; DROP INDEX message_folders_date; DROP INDEX message_folders_sender;
                     ALTER TABLE threads DROP COLUMN sender; ALTER TABLE thread_folders DROP COLUMN sender;
                     ALTER TABLE message_folders DROP COLUMN date; ALTER TABLE message_folders DROP COLUMN sender;
                     PRAGMA user_version = 12;",
                )?;
                Ok((stored.message_id, folders["Work"]))
            })
            .unwrap()
        };
        let db = Db::open(&path).unwrap();
        let keys = |db: &Db| {
            db.read(|c| {
                let mut st = c.prepare(
                    "SELECT mf.date, mf.sender, tf.sender, t.sender FROM message_folders mf
                     JOIN messages m ON m.id = mf.message_id JOIN threads t ON t.id = m.thread_id
                     JOIN thread_folders tf ON tf.thread_id = t.id AND tf.folder_id = mf.folder_id
                     ORDER BY mf.folder_id",
                )?;
                let rows = st
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect::<rusqlite::Result<Vec<(i64, String, String, String)>>>()?;
                Ok(rows)
            })
            .unwrap()
        };
        let zoe = |date: i64| {
            (
                date,
                "zoe adams".to_string(),
                "zoe adams".to_string(),
                "zoe adams".to_string(),
            )
        };
        assert_eq!(keys(&db), [zoe(1_000)]);
        // A message put in another folder takes its date and sender along, and
        // with the trigger back they follow a change.
        db.write(|tx| {
            assert!(mail::add_location(tx, work, message)?);
            tx.execute("UPDATE messages SET date = 2000 WHERE id = ?", [message])?;
            let thread: i64 = tx.query_row(
                "SELECT thread_id FROM messages WHERE id = ?",
                [message],
                |r| r.get(0),
            )?;
            mail::refresh_threads(tx, &[thread].into())?;
            Ok(())
        })
        .unwrap();
        assert_eq!(keys(&db), [zoe(2_000), zoe(2_000)]);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn muted_conversations_stay_muted_as_replies_arrive() {
        use crate::db::mail;
        use crate::model::{AccountConfig, AccountKind, Address, FolderRole};

        let db = Db::open(Path::new(":memory:")).unwrap();
        let (account, inbox) = db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let folders = mail::sync_folders(
                    tx,
                    account,
                    &[mail::FolderUpsert {
                        remote_id: "INBOX".into(),
                        name: "Inbox".into(),
                        path: "INBOX".into(),
                        parent_remote_id: None,
                        role: Some(FolderRole::Inbox),
                        kind: "folder".into(),
                        delimiter: None,
                        selectable: true,
                        sort_order: 0,
                        color: None,
                    }],
                )?;
                Ok((account, folders["INBOX"]))
            })
            .unwrap();
        let message = |id: &str, date: i64, reply_to: Option<&str>| mail::MessageMeta {
            message_id: Some(id.into()),
            in_reply_to: reply_to.map(Into::into),
            references: reply_to.map(|r| vec![r.to_string()]).unwrap_or_default(),
            subject: "Lunch plans".into(),
            from: Some(Address::new(None, "team@example.com")),
            date,
            ..Default::default()
        };
        let thread = db
            .write(|tx| {
                let stored = mail::upsert_message(
                    tx,
                    account,
                    inbox,
                    Some(1),
                    &message("a@x", 1_000, None),
                )?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                mail::set_muted(tx, &[stored.thread_id], true)?;
                Ok(stored.thread_id)
            })
            .unwrap();
        assert!(db.read(|c| mail::thread_summary(c, thread)).unwrap().muted);

        // A reply joins the conversation and finds it muted.
        let reply = db
            .write(|tx| {
                let stored = mail::upsert_message(
                    tx,
                    account,
                    inbox,
                    Some(2),
                    &message("b@x", 2_000, Some("a@x")),
                )?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                Ok(stored.thread_id)
            })
            .unwrap();
        assert_eq!(reply, thread);
        assert_eq!(
            db.read(|c| mail::muted_among(c, &[reply, reply, 999]))
                .unwrap(),
            [thread]
        );

        db.write(|tx| mail::set_muted(tx, &[thread], false))
            .unwrap();
        assert!(
            db.read(|c| mail::muted_among(c, &[thread]))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_reply_being_written_leaves_its_conversation_in_place() {
        use crate::db::mail;
        use crate::model::{AccountConfig, AccountKind, Address, Flags, FolderRole};

        let db = Db::open(Path::new(":memory:")).unwrap();
        let folder = |name: &str, role| mail::FolderUpsert {
            remote_id: name.into(),
            name: name.into(),
            path: name.into(),
            parent_remote_id: None,
            role: Some(role),
            kind: "folder".into(),
            delimiter: None,
            selectable: true,
            sort_order: 0,
            color: None,
        };
        let (account, inbox, drafts) = db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let folders = mail::sync_folders(
                    tx,
                    account,
                    &[
                        folder("INBOX", FolderRole::Inbox),
                        folder("Drafts", FolderRole::Drafts),
                    ],
                )?;
                Ok((account, folders["INBOX"], folders["Drafts"]))
            })
            .unwrap();
        let put = |folder: i64, uid: u32, id: &str, date: i64, reply_to: Option<&str>, flags| {
            db.write(|tx| {
                let meta = mail::MessageMeta {
                    message_id: Some(id.into()),
                    in_reply_to: reply_to.map(Into::into),
                    references: reply_to.map(|r| vec![r.to_string()]).unwrap_or_default(),
                    subject: "Lunch plans".into(),
                    from: Some(Address::new(None, "team@example.com")),
                    date,
                    flags,
                    ..Default::default()
                };
                let stored = mail::upsert_message(tx, account, folder, Some(uid), &meta)?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                Ok(stored.thread_id)
            })
            .unwrap()
        };
        let dated = |thread: i64, folder: i64| -> i64 {
            db.read(|c| {
                Ok(c.query_row(
                    "SELECT last_date FROM thread_folders WHERE thread_id = ? AND folder_id = ?",
                    [thread, folder],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
        };
        let draft = Flags::SEEN | Flags::DRAFT;

        let thread = put(inbox, 1, "a@x", 1_000, None, 0);
        assert_eq!(put(drafts, 1, "b@x", 5_000, Some("a@x"), draft), thread);
        let last = |thread| {
            db.read(|c| mail::thread_summary(c, thread))
                .unwrap()
                .last_date
        };
        assert_eq!(last(thread), 1_000);
        assert_eq!(dated(thread, inbox), 1_000);
        // Among the drafts the one written last is on top.
        assert_eq!(dated(thread, drafts), 5_000);
        assert!(
            db.read(|c| mail::threads_out_of_step(c, 0))
                .unwrap()
                .1
                .is_empty()
        );

        // A draft that answers nothing has only its own date.
        let alone = put(drafts, 2, "c@x", 7_000, None, draft);
        assert_ne!(alone, thread);
        assert_eq!(last(alone), 7_000);
        assert!(
            db.read(|c| mail::threads_out_of_step(c, 0))
                .unwrap()
                .1
                .is_empty()
        );
    }

    #[test]
    fn a_message_in_two_folders_counts_once() {
        use crate::db::mail;
        use crate::model::{AccountConfig, AccountKind, Address, Flags, FolderRole};

        let db = Db::open(Path::new(":memory:")).unwrap();
        let folder = |name: &str, role| mail::FolderUpsert {
            remote_id: name.into(),
            name: name.into(),
            path: name.into(),
            parent_remote_id: None,
            role: Some(role),
            kind: "folder".into(),
            delimiter: None,
            selectable: true,
            sort_order: 0,
            color: None,
        };
        let (account, folders) = db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let folders = mail::sync_folders(
                    tx,
                    account,
                    &[
                        folder("INBOX", FolderRole::Inbox),
                        folder("Sent", FolderRole::Sent),
                        folder("Drafts", FolderRole::Drafts),
                    ],
                )?;
                Ok((account, folders))
            })
            .unwrap();
        let put = |folder: &str, uid: u32, id: Option<&str>, date: i64, flags| {
            db.write(|tx| {
                let meta = mail::MessageMeta {
                    message_id: id.map(Into::into),
                    references: vec!["a@x".into()],
                    subject: "A note to myself".into(),
                    from: Some(Address::new(None, "me@example.com")),
                    date,
                    flags,
                    ..Default::default()
                };
                let stored = mail::upsert_message(tx, account, folders[folder], Some(uid), &meta)?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                Ok(stored.thread_id)
            })
            .unwrap()
        };
        let counts = |thread| {
            let shown = db.read(|c| mail::get_thread(c, thread, 0)).unwrap();
            assert_eq!(shown.thread.message_count, shown.messages.len() as i64);
            let (_, wrong) = db.read(|c| mail::threads_out_of_step(c, 0)).unwrap();
            assert!(wrong.is_empty());
            shown.thread.message_count
        };

        let thread = put("Sent", 1, Some("a@x"), 1_000, Flags::SEEN);
        assert_eq!(counts(thread), 1);
        assert_eq!(put("INBOX", 1, Some("a@x"), 1_001, 0), thread);
        assert_eq!(counts(thread), 1);
        assert_eq!(put("INBOX", 2, Some("b@x"), 2_000, 0), thread);
        assert_eq!(counts(thread), 2);
        // Each time a draft is saved it is another one, whatever it calls itself.
        let draft = Flags::SEEN | Flags::DRAFT;
        assert_eq!(put("Drafts", 1, Some("c@x"), 3_000, draft), thread);
        assert_eq!(put("Drafts", 2, Some("c@x"), 3_001, draft), thread);
        assert_eq!(counts(thread), 4);

        // Mailboxes from before counted every copy. They are found and mended.
        db.write(|tx| Ok(tx.execute("UPDATE threads SET message_count = 5", [])?))
            .unwrap();
        let (_, wrong) = db.read(|c| mail::threads_out_of_step(c, 0)).unwrap();
        assert_eq!(wrong, [(account, thread)]);
    }

    #[test]
    fn follow_ups_wait_for_a_reply() {
        use crate::db::{mail, misc};
        use crate::model::{AccountConfig, AccountKind, Address, FolderRole};

        let db = Db::open(Path::new(":memory:")).unwrap();
        let (account, sent) = db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let folders = mail::sync_folders(
                    tx,
                    account,
                    &[mail::FolderUpsert {
                        remote_id: "Sent".into(),
                        name: "Sent".into(),
                        path: "Sent".into(),
                        parent_remote_id: None,
                        role: Some(FolderRole::Sent),
                        kind: "folder".into(),
                        delimiter: None,
                        selectable: true,
                        sort_order: 0,
                        color: None,
                    }],
                )?;
                Ok((account, folders["Sent"]))
            })
            .unwrap();
        let message = |id: &str, from: &str, date: i64, reply_to: Option<&str>| mail::MessageMeta {
            message_id: Some(id.into()),
            in_reply_to: reply_to.map(Into::into),
            references: reply_to.map(|r| vec![r.to_string()]).unwrap_or_default(),
            subject: "Proposal".into(),
            from: Some(Address::new(None, from)),
            date,
            ..Default::default()
        };
        let thread = db
            .write(|tx| {
                misc::followup_add(
                    tx,
                    "<sent-1@example.com>",
                    account,
                    "Proposal",
                    1_000,
                    2_000,
                )?;
                let stored = mail::upsert_message(
                    tx,
                    account,
                    sent,
                    Some(1),
                    &message("sent-1@example.com", "me@example.com", 1_000, None),
                )?;
                mail::refresh_threads(tx, &[stored.thread_id].into())?;
                Ok(stored.thread_id)
            })
            .unwrap();
        // Not due yet.
        assert!(
            db.read(|c| misc::followups_to_check(c, 1_500))
                .unwrap()
                .is_empty()
        );
        // Due without a reply (the user's own follow-up doesn't count).
        db.write(|tx| {
            mail::upsert_message(
                tx,
                account,
                sent,
                Some(2),
                &message(
                    "own@example.com",
                    "ME@example.com",
                    1_500,
                    Some("sent-1@example.com"),
                ),
            )?;
            Ok(())
        })
        .unwrap();
        let due = db.read(|c| misc::followups_to_check(c, 2_500)).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(
            (due[0].thread_id, due[0].replied, due[0].notified),
            (Some(thread), false, false)
        );
        db.write(|tx| misc::followup_mark_notified(tx, &due[0].message_id))
            .unwrap();
        let listed = db
            .read(|c| {
                let sql = mail::list_sql(
                    c,
                    &crate::model::Mailbox::FollowUp,
                    &Default::default(),
                    None,
                    crate::model::SortOrder::Newest,
                    false,
                )?;
                mail::query_threads(c, &sql, 0, 10)
            })
            .unwrap();
        assert_eq!(
            listed.items.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![thread]
        );
        // A reply from someone else ends the reminder.
        db.write(|tx| {
            mail::upsert_message(
                tx,
                account,
                sent,
                Some(3),
                &message(
                    "reply@other.example",
                    "them@other.example",
                    3_000,
                    Some("sent-1@example.com"),
                ),
            )?;
            Ok(())
        })
        .unwrap();
        let after = db.read(|c| misc::followups_to_check(c, 3_500)).unwrap();
        assert!(after[0].replied);
    }

    #[test]
    fn pack_round_trip() {
        let s = "hello ".repeat(100);
        let p = pack(&s);
        assert!(p.len() < s.len());
        assert_eq!(unpack(&p), s);
        assert_eq!(unpack(b"plain"), "plain");
    }
}
