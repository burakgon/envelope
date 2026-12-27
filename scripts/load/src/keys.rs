//! Opens a mailbox's database by hand, as somebody would after a disaster:
//! with the server's key file and the person's wrapped key from the accounts.

use std::path::Path;

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rusqlite::Connection;

type Failed = Box<dyn std::error::Error + Send + Sync>;

struct Bytes32;

impl KeyType for Bytes32 {
    fn len(&self) -> usize {
        32
    }
}

/// The key of a person's database (`envelope-accounts/src/keys.rs` wraps it,
/// `envelope-rooms/src/keys.rs` derives from it).
pub fn database_key(key_file: &Path, user: &str, wrapped: &str) -> Result<[u8; 32], Failed> {
    let server = B64.decode(std::fs::read_to_string(key_file)?.trim())?;
    let mut sealed = B64.decode(
        wrapped
            .strip_prefix("file:")
            .ok_or("not wrapped by a key file")?,
    )?;
    let user: Vec<u8> = user
        .replace('-', "")
        .as_bytes()
        .chunks(2)
        .map(|two| Ok(u8::from_str_radix(std::str::from_utf8(two)?, 16)?))
        .collect::<Result<_, Failed>>()?;
    let (nonce, sealed) = sealed.split_at_mut(12);
    let mailbox = RandomizedNonceKey::new(&AES_256_GCM, &server)
        .and_then(|key| {
            key.open_in_place(
                Nonce::try_assume_unique_for_key(nonce)?,
                Aad::from(&user[..]),
                sealed,
            )
            .map(|k| k.to_vec())
        })
        .map_err(|_| "the wrapped key does not open")?;
    let mut key = [0; 32];
    Salt::new(HKDF_SHA256, &[])
        .extract(&mailbox)
        .expand(&[b"envelope mailbox v1 database"], Bytes32)
        .and_then(|okm| okm.fill(&mut key))
        .map_err(|_| "no key")?;
    Ok(key)
}

/// Opens a database that nobody else has open.
pub fn open(database: &Path, key: &[u8; 32]) -> Result<Connection, Failed> {
    let db = Connection::open(database)?;
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    db.pragma_update(None, "key", format!("x'{hex}'"))?;
    Ok(db)
}

/// What `PRAGMA integrity_check` and `cipher_integrity_check` find wrong.
pub fn faults(db: &Connection) -> Result<Vec<String>, Failed> {
    let mut out = Vec::new();
    for pragma in [
        "integrity_check",
        "cipher_integrity_check",
        "foreign_key_check",
    ] {
        let mut statement = db.prepare(&format!("PRAGMA {pragma}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let text: String = row
                .get::<_, rusqlite::types::Value>(0)
                .map(|v| format!("{v:?}"))?;
            if text != "Text(\"ok\")" {
                out.push(format!("{pragma}: {text}"));
            }
        }
    }
    Ok(out)
}
