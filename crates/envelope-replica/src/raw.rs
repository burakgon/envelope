//! What rusqlite has no call for.

use std::ffi::c_int;
use std::io;
use std::path::Path;
use std::time::Duration;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, Transaction, TransactionBehavior, ffi};

use crate::log::{Log, path_of};
use crate::{Error, Result};

/// Reads the database file itself, as it is on the disk, through the file that
/// SQLite has open. A descriptor of our own would do harm: when a process
/// closes any descriptor of a file, POSIX drops all locks it has on that file,
/// SQLite's too. Past the end there are zeros.
pub(crate) fn read_file(conn: &Connection, offset: u64, to: &mut [u8]) -> Result<()> {
    let (Ok(length), Ok(offset)) = (c_int::try_from(to.len()), i64::try_from(offset)) else {
        return Err(Error::Damaged("a page beyond any database".into()));
    };
    let mut file: *mut ffi::sqlite3_file = std::ptr::null_mut();
    // SAFETY: the connection is open and not used by anybody else, since we
    // have it from `Source::with_writer`. For this file control SQLite stores a
    // pointer to its file object, which lives as long as the connection does,
    // and `xRead` writes at most `length` bytes to a buffer of that length.
    let code = unsafe {
        let code = ffi::sqlite3_file_control(
            conn.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_FILE_POINTER,
            (&raw mut file).cast(),
        );
        if code != ffi::SQLITE_OK {
            code
        } else if file.is_null() || (*file).pMethods.is_null() {
            ffi::SQLITE_CANTOPEN
        } else {
            match (*(*file).pMethods).xRead {
                Some(read) => read(file, to.as_mut_ptr().cast(), length, offset),
                None => ffi::SQLITE_CANTOPEN,
            }
        }
    };
    match code {
        ffi::SQLITE_OK | ffi::SQLITE_IOERR_SHORT_READ => Ok(()),
        code => Err(Error::Db(rusqlite::Error::SqliteFailure(
            ffi::Error::new(code),
            Some("the database file could not be read".into()),
        ))),
    }
}

/// Moves the log into the database file. Returns whether all of it is there
/// now, and whether the log is empty as well: readers can keep it from both,
/// and are waited for only for `patience`.
pub(crate) fn checkpoint(conn: &Connection, patience: Duration) -> Result<(bool, bool)> {
    let usual: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
    conn.busy_timeout(patience)?;
    let result = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    });
    conn.busy_timeout(Duration::from_millis(usual.max(0) as u64))?;
    let (busy, frames, moved) = result?;
    if frames < 0 {
        return Err(Error::Damaged(
            "the database has no write-ahead log, so it cannot be replicated".into(),
        ));
    }
    Ok((frames == moved, busy == 0))
}

/// Takes away what comes in the log of `database` after the last transaction
/// that SQLite goes by, whether it looks good or not.
///
/// Nobody may write meanwhile, or that would be cut off too. The writer is
/// ours, but somebody else could have the database open as well, so this takes
/// SQLite's own lock. It does not say in a transaction how long the log is,
/// so that is asked before, and again if anybody was faster.
pub(crate) fn only_what_counts(conn: &Connection, database: &Path) -> Result<()> {
    // Older ones do not know the word, and would make a checkpoint.
    if rusqlite::version_number() < 3_051_000 {
        let old = "replication needs SQLite 3.51 or newer";
        return Err(io::Error::new(io::ErrorKind::Unsupported, old).into());
    }
    for _ in 0..1000 {
        // First, because SQLite opens the log only when it reads.
        let seen = others(conn)?;
        let (busy, frames) = conn.query_row("PRAGMA main.wal_checkpoint(NOOP)", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        let lock = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        if busy == 0 && others(conn)? == seen {
            // Less than none when there is no log yet.
            if let Ok(frames) = u32::try_from(frames) {
                Log::cut(&path_of(database), frames)?;
            }
            lock.rollback()?;
            return Ok(());
        }
    }
    Err(Error::Db(rusqlite::Error::SqliteFailure(
        ffi::Error::new(ffi::SQLITE_BUSY),
        Some("somebody else keeps writing to the database".into()),
    )))
}

/// Another number whenever others have changed the database.
fn others(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA main.data_version", [], |r| r.get(0))
}

pub(crate) fn page_size(conn: &Connection) -> Result<usize> {
    // SQLCipher answers this one itself when there is a key, and as text.
    let size = conn.query_row("PRAGMA page_size", [], |r| {
        Ok(match r.get_ref(0)? {
            ValueRef::Integer(size) => usize::try_from(size).ok(),
            ValueRef::Text(size) => std::str::from_utf8(size).ok().and_then(|s| s.parse().ok()),
            _ => None,
        })
    })?;
    size.filter(|s| s.is_power_of_two() && (512..=65536).contains(s))
        .ok_or_else(|| Error::Damaged(format!("an impossible page size: {size:?}")))
}
