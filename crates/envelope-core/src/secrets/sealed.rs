//! Secrets of an engine on a server: rows of its own database, each sealed
//! with AES-256-GCM under a key that is never stored, and bound to its name.

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use rusqlite::OptionalExtension;

use crate::db::Db;
use crate::error::{Error, Result};

/// Leads every sealed value, so that the format can change.
const VERSION: u8 = 1;

pub(super) struct Sealed {
    db: Db,
    key: RandomizedNonceKey,
}

fn failed() -> Error {
    Error::Other("a stored secret could not be read".into())
}

impl Sealed {
    pub(super) fn new(db: Db, key: &[u8; 32]) -> Sealed {
        Sealed {
            db,
            key: RandomizedNonceKey::new(&AES_256_GCM, key).expect("AES-256 takes 32 bytes"),
        }
    }

    fn seal(&self, name: &str, value: &str) -> Result<Vec<u8>> {
        let mut data = value.as_bytes().to_vec();
        let nonce = self
            .key
            .seal_in_place_append_tag(Aad::from(name.as_bytes()), &mut data)
            .map_err(|_| Error::Other("a secret could not be sealed".into()))?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + data.len());
        out.push(VERSION);
        out.extend_from_slice(nonce.as_ref());
        out.append(&mut data);
        Ok(out)
    }

    fn open(&self, name: &str, sealed: &[u8]) -> Result<String> {
        let (version, rest) = sealed.split_first().ok_or_else(failed)?;
        if *version != VERSION {
            return Err(failed());
        }
        let (nonce, data) = rest.split_at_checked(NONCE_LEN).ok_or_else(failed)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| failed())?;
        let mut data = data.to_vec();
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(name.as_bytes()), &mut data)
            .map_err(|_| failed())?;
        String::from_utf8(plain.to_vec()).map_err(|_| failed())
    }

    pub(super) fn get(&self, name: &str) -> Result<Option<String>> {
        let sealed: Option<Vec<u8>> = self.db.read(|c| {
            Ok(
                c.query_row("SELECT value FROM secrets WHERE name = ?", [name], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        })?;
        sealed.map(|s| self.open(name, &s)).transpose()
    }

    pub(super) fn set(&self, name: &str, value: &str) -> Result<()> {
        let sealed = self.seal(name, value)?;
        self.db.write(|tx| {
            // A token that was renewed has replaced the old one already: without it the account
            // would be signed out.
            crate::db::use_reserve(tx)?;
            tx.execute(
                "INSERT INTO secrets (name, value) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
                rusqlite::params![name, sealed],
            )?;
            Ok(())
        })
    }

    pub(super) fn delete(&self, name: &str) -> Result<()> {
        self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            tx.execute("DELETE FROM secrets WHERE name = ?", [name])?;
            Ok(())
        })
    }

    pub(super) fn delete_prefix(&self, prefix: &str) -> Result<()> {
        self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            tx.execute(
                "DELETE FROM secrets WHERE substr(name, 1, length(?1)) = ?1",
                [prefix],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn store() -> (Db, Sealed) {
        let db = Db::open(Path::new(":memory:")).unwrap();
        (db.clone(), Sealed::new(db, &[7; 32]))
    }

    #[test]
    fn keeps_values_sealed_under_their_names() {
        let (db, s) = store();
        s.set("account:1:password", "hunter2").unwrap();
        s.set("account:1:password", "correct horse").unwrap();
        s.set("account:12:password", "other").unwrap();
        assert_eq!(
            s.get("account:1:password").unwrap().as_deref(),
            Some("correct horse")
        );
        assert_eq!(s.get("account:2:password").unwrap(), None);
        let raw: Vec<u8> = db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT value FROM secrets WHERE name = 'account:1:password'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert!(!raw.windows(7).any(|w| w == b"correct"));

        // A value moved under another name, changed, or read with another key is refused.
        assert!(s.open("account:12:password", &raw).is_err());
        let mut changed = raw.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(s.open("account:1:password", &changed).is_err());
        assert!(Sealed::new(db, &[8; 32]).get("account:1:password").is_err());

        s.delete_prefix("account:1:").unwrap();
        assert_eq!(s.get("account:1:password").unwrap(), None);
        assert_eq!(
            s.get("account:12:password").unwrap().as_deref(),
            Some("other")
        );
        s.delete("account:12:password").unwrap();
        assert_eq!(s.get("account:12:password").unwrap(), None);
    }
}
