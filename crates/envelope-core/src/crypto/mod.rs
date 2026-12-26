//! End-to-end encryption and signing with OpenPGP, Autocrypt style: keys are
//! created and exchanged in the background so encryption is available
//! whenever every recipient has a key, while experts can import, export,
//! verify and choose keys themselves. S/MIME (`smime`) goes through the same
//! steps with certificates. See `docs/ENCRYPTION.md`.
//!
//! - Secret keys live in the system keyring (`pgp:secret:<fingerprint>`),
//!   never in the database. Public keys and what is known about them are in
//!   `pgp_keys`; Autocrypt peer state in `pgp_peers`.
//! - Encrypted mail is stored as received (ciphertext). It is decrypted when
//!   opened and kept in memory for the session; only with the "remember
//!   decrypted messages" setting is the decrypted text written to the local
//!   database, where it can be searched.
//! - Drafts of encrypted messages are encrypted to the sender's own key
//!   before they are stored on the server.

mod incoming;
pub(crate) mod keys;
mod outgoing;
pub(crate) mod smime;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use envelope_pgp::pgpmime;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub use incoming::{OpenedMessage, SignatureView};
pub use keys::{KeyInfo, OwnKey};
pub use outgoing::{ComposeCrypto, RecipientKey};
pub use smime::{CertificateInfo, RecipientCertificate, SmimeCompose, SmimeSignature};

pub(crate) use incoming::{my_emails, on_headers, on_source};
pub(crate) use outgoing::{apply_plan, plan_outgoing};

use crate::db::misc;
use crate::engine::Engine;
use crate::error::Result;

/// Shown instead of the content of a message that is still encrypted.
pub const ENCRYPTED_SNIPPET: &str = "Encrypted message";

/// What protects a message: OpenPGP or S/MIME, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protection {
    Pgp(pgpmime::Kind),
    Smime(envelope_smime::Kind),
}

impl Protection {
    /// Finds OpenPGP or S/MIME content in a message.
    pub fn detect(raw: &[u8]) -> Option<Protection> {
        pgpmime::detect(raw)
            .map(Protection::Pgp)
            .or_else(|| envelope_smime::mime::detect(raw).map(Protection::Smime))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Protection::Pgp(k) => k.as_str(),
            Protection::Smime(k) => k.as_str(),
        }
    }

    pub fn parse(s: &str) -> Option<Protection> {
        pgpmime::Kind::parse(s)
            .map(Protection::Pgp)
            .or_else(|| envelope_smime::Kind::parse(s).map(Protection::Smime))
    }

    pub fn is_encrypted(self) -> bool {
        match self {
            Protection::Pgp(k) => k.is_encrypted(),
            Protection::Smime(k) => k.is_encrypted(),
        }
    }

    /// The content is inside the protection (encrypted, or opaque signed
    /// data): its attachments are known once the message is opened.
    pub fn is_contained(self) -> bool {
        self.is_encrypted() || self == Protection::Smime(envelope_smime::Kind::Opaque)
    }
}

/// Whether a stored kind of protection is encryption.
pub(crate) fn is_encrypted_kind(kind: &str) -> bool {
    Protection::parse(kind).is_some_and(Protection::is_encrypted)
}

const SETTINGS_KEY: &str = "crypto.settings";

/// Encryption preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CryptoSettings {
    /// Encrypt automatically when every recipient has a key (and tell
    /// others so with Autocrypt `prefer-encrypt=mutual`).
    pub encrypt_when_possible: bool,
    /// Sign messages by default.
    pub sign_by_default: bool,
    /// Include the sender's public key in outgoing mail (`Autocrypt`
    /// header); a key is created for an address when it has none.
    pub send_autocrypt: bool,
    /// Replace the subject of encrypted messages with `...` (it travels
    /// inside the encryption instead).
    pub protect_subject: bool,
    /// Keep decrypted copies in the local database so encrypted mail can be
    /// searched and shows a preview.
    pub keep_decrypted: bool,
    /// Look up missing keys in the recipient's domain (Web Key Directory)
    /// while composing.
    pub wkd_lookup: bool,
}

impl Default for CryptoSettings {
    fn default() -> Self {
        CryptoSettings {
            encrypt_when_possible: false,
            sign_by_default: false,
            send_autocrypt: true,
            protect_subject: true,
            keep_decrypted: false,
            wkd_lookup: true,
        }
    }
}

/// A decrypted (or verified) message held for the session.
pub(crate) struct Opened {
    pub view: OpenedMessage,
    /// The decrypted MIME entity, for its attachments and inline images.
    pub entity: Option<Arc<Vec<u8>>>,
    /// The entity is too large to keep: it is decrypted again when needed.
    pub let_go: bool,
}

impl Opened {
    /// How much memory it takes, about.
    fn size(&self) -> usize {
        let body = self.view.body.as_ref().map_or(0, |b| {
            let len = |t: &Option<String>| t.as_ref().map_or(0, String::len);
            len(&b.html) + len(&b.text)
        });
        body + self.entity.as_ref().map_or(0, |e| e.len())
    }
}

/// How many opened messages are kept, and how much memory they may take
/// together: a small message can be large inside. On a server that is for
/// each of its many mailboxes.
const OPENED_MAX: usize = 300;
const OPENED_BYTES: usize = 32 << 20;
const HOSTED_OPENED_BYTES: usize = 8 << 20;

/// Session state: unlocked passphrases and decrypted messages. Nothing here
/// is written to disk.
#[derive(Default)]
pub struct Session {
    passphrases: Mutex<HashMap<String, String>>,
    opened: Mutex<(HashMap<i64, Arc<Opened>>, VecDeque<i64>)>,
    /// When each address was last looked up in a Web Key Directory (ms).
    lookups: Mutex<HashMap<String, i64>>,
}

impl Session {
    pub(crate) fn passphrase(&self, fingerprint: &str) -> Option<String> {
        self.passphrases.lock().get(fingerprint).cloned()
    }

    pub(crate) fn remember_passphrase(&self, fingerprint: &str, passphrase: &str) {
        self.passphrases
            .lock()
            .insert(fingerprint.to_string(), passphrase.to_string());
    }

    pub(crate) fn forget_passphrase(&self, fingerprint: &str) {
        self.passphrases.lock().remove(fingerprint);
    }

    pub(crate) fn opened(&self, message_id: i64) -> Option<Arc<Opened>> {
        self.opened.lock().0.get(&message_id).cloned()
    }

    /// Keeps an opened message, all of them together within `most` bytes.
    pub(crate) fn remember_opened(&self, message_id: i64, mut opened: Arc<Opened>, most: usize) {
        if opened.size() > most {
            opened = Arc::new(Opened {
                view: opened.view.clone(),
                entity: None,
                let_go: opened.entity.is_some(),
            });
        }
        let mut guard = self.opened.lock();
        let (map, order) = &mut *guard;
        if map.insert(message_id, opened).is_none() {
            order.push_back(message_id);
        }
        let mut size: usize = map.values().map(|o| o.size()).sum();
        while order.len() > OPENED_MAX || size > most {
            let Some(old) = order.pop_front() else { break };
            size -= map.remove(&old).map_or(0, |old| old.size());
        }
    }

    pub(crate) fn forget_one(&self, message_id: i64) {
        let mut guard = self.opened.lock();
        guard.0.remove(&message_id);
        guard.1.retain(|id| *id != message_id);
    }

    /// Drops decrypted messages (keys changed, or the user locked up).
    pub(crate) fn forget_opened(&self) {
        let mut guard = self.opened.lock();
        guard.0.clear();
        guard.1.clear();
    }

    /// Whether `email` may be looked up again (once an hour).
    pub(crate) fn may_look_up(&self, email: &str, now: i64) -> bool {
        let mut map = self.lookups.lock();
        match map.get(email) {
            Some(t) if now - t < 3_600_000 => false,
            _ => {
                map.insert(email.to_string(), now);
                true
            }
        }
    }
}

impl Engine {
    pub fn crypto_settings(&self) -> Result<CryptoSettings> {
        Ok(self
            .db
            .read(|c| misc::kv_get(c, SETTINGS_KEY))?
            .unwrap_or_default())
    }

    pub fn set_crypto_settings(&self, settings: &CryptoSettings) -> Result<()> {
        let before = self.crypto_settings()?;
        self.db
            .write(|tx| misc::kv_set(tx, SETTINGS_KEY, settings))?;
        if before.keep_decrypted && !settings.keep_decrypted {
            self.forget_decrypted_copies()?;
        }
        Ok(())
    }

    /// Gives back the memory of what only makes answers faster, while nobody
    /// looks at the mailbox.
    pub fn rest(&self) {
        self.db.rest();
        self.crypto.forget_opened();
    }

    /// Forgets unlocked passphrases and decrypted messages of this session.
    pub fn crypto_lock(&self) {
        self.crypto.passphrases.lock().clear();
        self.crypto.forget_opened();
        let _ = std::fs::remove_dir_all(self.paths.cache.join("decrypted"));
    }
}

#[cfg(test)]
mod smime_tests;
#[cfg(test)]
mod tests;
