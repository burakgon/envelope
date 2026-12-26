//! The keys inside a mailbox's key: one for its database and one for the
//! secrets sealed in it, so that neither tells anything about the other.

use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use envelope_core::DbKey;

// What is written with these can only be read with these: a new way of
// deriving gets a new label, and the old one stays for what is there.
const DATABASE: &[u8] = b"envelope mailbox v1 database";
const SECRETS: &[u8] = b"envelope mailbox v1 secrets";

pub(crate) struct Keys {
    pub database: DbKey,
    pub secrets: [u8; 32],
}

pub(crate) fn derive(mailbox: &[u8; 32]) -> Keys {
    Keys {
        database: DbKey::new(expand(mailbox, DATABASE)),
        secrets: expand(mailbox, SECRETS),
    }
}

struct Bytes32;

impl KeyType for Bytes32 {
    fn len(&self) -> usize {
        32
    }
}

/// HKDF-SHA256 (RFC 5869), without a salt: the mailbox's key is random.
fn expand(mailbox: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut key = [0; 32];
    Salt::new(HKDF_SHA256, &[])
        .extract(mailbox)
        .expand(&[label], Bytes32)
        .and_then(|okm| okm.fill(&mut key))
        .expect("HKDF-SHA256 gives up to 8160 bytes");
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is on disk was written with these keys: if this test fails, no
    /// mailbox opens any more. The values are from another implementation.
    #[test]
    fn derived_keys_never_change() {
        let hex = |label| {
            expand(&[7; 32], label)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(DATABASE),
            "1c64a4bc918d35377875ec51c51093d2767bb28374bd7a70549f5169b9ef7b36"
        );
        assert_eq!(
            hex(SECRETS),
            "e88c8abab9389e7d46770e77233aaa4869c825bcc95e54d2f59782e6bd5c162d"
        );
    }
}
