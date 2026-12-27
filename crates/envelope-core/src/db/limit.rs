//! The size of a mailbox on a server, whose disk is everybody's. SQLite keeps
//! to it by itself (`max_page_count`): a write that needs more fails, for this
//! one person, and leaves everything as it was.
//!
//! A full mailbox still has to let go of what it holds. Deleting needs room to
//! work in before it makes any: the search index notes what is gone, the change
//! waits to go to the server. Such writes may take a part more, the reserve.

use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, Transaction};

use crate::error::{Error, Result};

/// The reserve: a quarter of the limit, and at least so many pages (4 MB). As
/// messages are deleted, the search index puts its parts together and writes
/// them anew, before it lets go of the old ones. Measured with everything
/// deleted from full mailboxes of 100 and 200 MB, some hundred or thousand at
/// a time: they grew by 13 to 30 % on the way, and new mail stops coming in
/// at 94 % of the limit already.
const RESERVE: u64 = 1024;

/// How far the database may grow ([`super::DbOptions::max_size`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct Limit {
    /// What it may hold, in pages.
    pages: u64,
    /// The same with the reserve.
    most: u64,
}

/// The size of a page is a text when SQLCipher answers.
fn pragma(conn: &Connection, name: &str) -> Result<u64> {
    let mut st = conn.prepare_cached(&format!("PRAGMA {name}"))?;
    let value = match st.query_row([], |r| r.get(0))? {
        Value::Integer(n) => u64::try_from(n).ok(),
        Value::Text(n) => n.parse().ok(),
        _ => None,
    };
    value.ok_or_else(|| Error::Other(format!("SQLite does not say its {name}")))
}

/// SQLite never sets it below the size the database has.
fn set_max_pages(conn: &Connection, pages: u64) -> Result<()> {
    pragma(conn, &format!("max_page_count = {pages}")).map(|_| ())
}

/// Lets a write take what a full database has left for it: one that makes
/// room, or that notes what has happened already and must not be lost. Ends
/// with the write. Every write that is not of this kind leaves it alone, or
/// there is nothing left when it is needed.
pub(crate) fn use_reserve(tx: &Transaction<'_>) -> Result<()> {
    let most: Option<i64> = tx
        .prepare_cached("SELECT pages_with_reserve()")?
        .query_row([], |r| r.get(0))?;
    match most {
        Some(most) => set_max_pages(tx, most as u64),
        None => Ok(()),
    }
}

impl Limit {
    /// Sets the limit of the connection that writes.
    pub(super) fn set(conn: &Connection, max_size: Option<u64>) -> Result<Option<Limit>> {
        let limit = match max_size {
            Some(size) => {
                let page_size = pragma(conn, "page_size")?.max(512);
                let pages = (size / page_size).clamp(1, u64::from(u32::MAX - 1));
                // Larger already (a migration, or the limit was higher): deleting still needs
                // some room to work in.
                let most = (pages + (pages / 4).max(RESERVE)).max(Limit::used(conn)? + RESERVE);
                set_max_pages(conn, pages)?;
                Some(Limit {
                    pages,
                    most: most.min(u64::from(u32::MAX - 1)),
                })
            }
            None => None,
        };
        let most = limit.map(|l| l.most as i64);
        conn.create_scalar_function(
            "pages_with_reserve",
            0,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            move |_| Ok(most),
        )?;
        Ok(limit)
    }

    /// Takes the reserve away again from a connection.
    pub(super) fn restore(&self, conn: &Connection) -> Result<()> {
        set_max_pages(conn, self.pages)
    }

    /// How much of the limit is taken, from 0 to 1.
    pub(super) fn fullness(&self, conn: &Connection) -> Result<f64> {
        Ok(Limit::used(conn)? as f64 / self.pages as f64)
    }

    /// Pages that hold something. What was deleted leaves empty ones, which are used again.
    fn used(conn: &Connection) -> Result<u64> {
        Ok(pragma(conn, "page_count")?.saturating_sub(pragma(conn, "freelist_count")?))
    }

    /// What a failed write means. SQLite says the same when the disk is full: that is not the
    /// person's doing, and nobody should delete mail for it. No single write needs a quarter of
    /// the limit, so with that much left it was the disk.
    pub(super) fn explain(&self, conn: &Connection, error: Error) -> Error {
        let full = matches!(
            &error,
            Error::Db(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
        );
        if full && Limit::used(conn).is_ok_and(|used| used + self.pages / 4 > self.pages) {
            Error::Full
        } else {
            error
        }
    }
}

#[cfg(test)]
mod tests;
