//! Continuous replication of SQLite databases to object storage: whatever is
//! committed is copied there within seconds or minutes, and a database is
//! brought back from there on any machine. The store is the truth, the disk of
//! a server is a cache.
//!
//! It works below encryption: pages of a SQLCipher database are copied as they
//! are, so the store never sees anything readable, and neither does restoring
//! need the key.
//!
//! # Using it
//!
//! [`restore`], open the database, [`Replica::attach`], and after commits say
//! [`Replica::changed`] or [`Replica::urgent`]. The database must
//!
//! * be used with SQLite 3.51 or newer,
//! * be in WAL mode, with `synchronous` at least `NORMAL`,
//! * be written by one connection only, the one [`Source`] lends,
//! * not be checkpointed by anybody else: automatic checkpoints have to be off
//!   on every connection before it does anything, and the one on closing too.
//!   Should it happen anyway, the size and the time of the file tell, and all of
//!   the database is copied again. (Linux before 6.13 counts that time in steps
//!   of some milliseconds.)
//!
//! The store must be able to create an object only if there is none of that
//! name (on S3 `If-None-Match: *`, which it can). Multipart uploads that a crash
//! leaves unfinished cost money until a rule of the bucket removes them.
//!
//! # What is in the store
//!
//! Below the prefix of a database are
//!
//! * `log/<number>`, the entries of its history, numbered from 1 without gaps.
//!   Each was created only if there was none of that number, and is never
//!   changed;
//! * `snapshots/<number>`, the whole database as it was after that entry;
//! * `pages/<number>-<uuid>`, page data of the entry or the snapshot of that
//!   number that is too much to be in it (more than 8 MiB).
//!
//! Numbers are 16 hexadecimal digits. An entry has every page that was changed
//! by the transactions it is about, as it was after the last of them. An entry
//! without pages is a *claim*: somebody opened the database, and goes on with
//! it from here.
//!
//! Entries and snapshots look the same. All numbers are big-endian.
//!
//! | at | bytes | |
//! |--:|--:|---|
//! | 0 | 8 | `EnvRepl1` |
//! | 8 | 4 | flags: 1 if it has all pages of the database, 2 if the page data is outside, in `pages/` |
//! | 12 | 4 | bytes in a page (0 in the first claim) |
//! | 16 | 4 | pages in the database after this entry |
//! | 20 | 4 | pages in the entry |
//! | 24 | 8 | its number |
//! | 32 | 8 | when it was made, in milliseconds since 1970; never less than in the entry before |
//! | 40 | 16 | the attachment that made it, a UUID that is new with every claim |
//! | 56 | 16 | the copy of the database it was made from, a UUID that is new whenever a disk gets the database from the store |
//! | 72 | 32 | the hash of the entry before, zeros in the first; in a snapshot, the hash of the entry with the same number |
//! | 104 | 8 | the number of the last entry with pages, up to this one; 0 if there is none |
//! | 112 | 20 | where in that copy's write-ahead log everything up to here ends: its two salts, the number of frames, and the two checksums in the last of them; zeros if none of it is there |
//! | 132 | 4 | bytes in a part of the page data outside, if it is there |
//! | 136 | 8 | the newest snapshot its writer knew; 0 if none |
//! | 144 | 8 | bytes of page data in the entries after that snapshot, up to this one |
//! | 152 | 8 | when there will be something old to delete, in milliseconds since 1970; 0 if nothing |
//! | 160 | 16 | the UUID in the name of the page data outside, or zeros |
//! | 176 | 32 each | if the page data is outside: the hash of each part of it, the last of which may be shorter |
//! | | 4 each | unless it has all pages: their numbers, from 1, ascending |
//! | | | unless it is outside: the page data, one page after the other in that order |
//! | | 32 | the hash of all the bytes before this |
//!
//! Hashes are SHA-256.
//!
//! ## Bringing a database back
//!
//! 1. Take the newest snapshot. Check its hash, and those of the parts of its
//!    page data if that is outside, and write the pages to a new file, page `n`
//!    at `(n - 1) * page size`. Without a snapshot, begin with an empty file
//!    and the first entry.
//! 2. List the entries from the number of the snapshot on. There must be no gap
//!    between them. The hash of the first must be the one that the snapshot
//!    names, and from then on each entry names the hash of the one before.
//! 3. For each entry after the snapshot, in order: if it has all pages, empty
//!    the file. Write its pages. Then make the file as long as the database is
//!    after it; what that adds is zeros. Leave out entries without pages.
//! 4. For an older state stop before the first entry that was made later, and
//!    take a snapshot that was not either.
//!
//! If a snapshot is damaged, an older one leads to the same state with the
//! entries after it. The file is a SQLite database that never had a log: when
//! it takes the place of another, that one's `-wal` and `-shm` have to go first.
//!
//! ## Who may write
//!
//! There is one history, which only grows at its end, and only one can create
//! the next entry. Whoever opens the database creates a claim there. The one
//! that had it open before finds that in the place of its own next entry, and
//! knows from the attachment in it that it is not its own: it is *fenced off*,
//! and what it has not stored by then is lost. Nobody has to ask, or to agree
//! on the time. If the answer to a request got lost, the entry in its place
//! turns out to be one's own.
//!
//! A claim names the hash of the entry before it, so that one has to be read
//! first. While the one before stores entries without a rest, it could always
//! be first again. So after every sixteenth in a row it leaves a pause, five
//! times as long as one of them took, and at least a quarter of a second.
//!
//! Old entries are deleted once there is a snapshot after them that is itself
//! older than [`Config::keep`], and than an hour. That frees their places, so
//! being the first in a place says nothing to one that comes that late. Claims
//! stay for 30 days, for a machine that was cut off for long to run into the
//! one after its last entry. And whoever stores an entry although it saw the
//! one before more than ten minutes ago (or made that itself, but more than a
//! day ago) looks for entries after its own: if there are any, it is too late.
//!
//! # What is on the disk
//!
//! Beside the database is `<database>-replica`, with what saves copying it
//! again: which entry of the history the database file is, and which copy of
//! the database this is. It is written before a checkpoint begins and after it
//! is done, so the file can always be told: it only changes in checkpoints. If
//! the newest entry in the store is from this copy, nobody else went on, and
//! what is in the log after it is new. If it is not, the store wins, and the
//! file needs only what came after the entry that it is. Whenever something
//! does not add up the store wins as well, or if nobody else wrote to it, all of
//! the database is copied again. The file can be deleted at any time while the
//! database is closed; what was not stored by then is lost.
//!
//! The log can have more in it than SQLite goes by, and it can look good. When
//! the power goes, a transaction may be missing with later ones still there:
//! SQLite stops at the gap, but if it writes the same into it again, the
//! checksums of the later ones are right once more. And a transaction can fail
//! after all of it was written. So attaching and every checkpoint first cut off
//! what SQLite does not count, while they hold its lock for writing. The log can
//! also have less in it than went into the database file, if the disk lost what
//! it had said it has. Then the file may be anything between two states, and
//! the store wins.
//!
//! # Why not generations
//!
//! Litestream and others keep generations, each a snapshot and the log after
//! it. Here snapshots are only shortcuts through one history. So a damaged one
//! costs nothing but time, there is no moment between two generations in which
//! something could be missing, and two machines cannot each have a generation
//! that looks good: the numbers alone decide.

mod entry;
mod hooks;
mod local;
mod log;
mod raw;
mod replica;
mod restore;
mod store;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

pub use replica::Replica;
pub use restore::{erase, restore, restore_at};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the store failed: {0}")]
    Store(#[from] object_store::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("the replica is damaged: {0}")]
    Damaged(String),
    /// Another machine replicates this database now; this one must stop using it.
    #[error("another machine took this database over")]
    Fenced,
    /// Replication ended, and not because another machine took over. Nobody
    /// knows whether the last changes are stored, so what is on the disk has
    /// to stay: attaching the database again copies them.
    #[error("replication ended: {0}")]
    Broken(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The database being replicated. Nobody else checkpoints it: automatic
/// checkpoints are off on every connection, and on closing too.
pub trait Source: Send + Sync + 'static {
    /// The database file; its log is beside it (`-wal`).
    fn path(&self) -> &Path;

    /// Runs `f` with the one connection that writes, outside a transaction,
    /// while nothing else writes.
    fn with_writer(&self, f: &mut dyn FnMut(&rusqlite::Connection));
}

#[derive(Debug, Clone)]
pub struct Config {
    /// How long something the person did may wait to be copied.
    pub quick: Duration,
    /// How long changes that syncing would bring again may wait.
    pub lazy: Duration,
    /// When this much waits to be copied, it is like something the person did.
    pub batch_bytes: u64,
    /// A log longer than this is moved into the database file.
    pub log_bytes: u64,
    /// There is a new snapshot once the changes since the last one are this
    /// much, and half of the database.
    pub snapshot_bytes: u64,
    /// Or once there are this many entries since: each is a request when the
    /// database is restored.
    pub snapshot_entries: u64,
    /// How far back an older state can be brought back. An hour at least.
    pub keep: Duration,
    #[cfg(test)]
    pub(crate) hooks: hooks::Hooks,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            quick: Duration::from_secs(5),
            lazy: Duration::from_secs(120),
            batch_bytes: 4 * 1024 * 1024,
            log_bytes: 4 * 1024 * 1024,
            snapshot_bytes: 16 * 1024 * 1024,
            snapshot_entries: 500,
            keep: Duration::from_secs(24 * 60 * 60),
            #[cfg(test)]
            hooks: hooks::Hooks::default(),
        }
    }
}

impl Config {
    fn hooks(&self) -> hooks::Hooks {
        #[cfg(test)]
        {
            self.hooks.clone()
        }
        #[cfg(not(test))]
        {
            hooks::Hooks::none()
        }
    }
}

/// Runs what waits for a disk or a lock where that holds nobody up.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(result) => result,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(e) => Err(Error::Io(std::io::Error::other(e))),
    }
}

fn unix_ms() -> u64 {
    #[cfg(not(test))]
    let now = std::time::SystemTime::now();
    #[cfg(test)]
    let now = tests::now();
    now.duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_millis() as u64)
}
