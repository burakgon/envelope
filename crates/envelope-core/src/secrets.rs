//! Passwords, tokens and private keys: in the engine's own database, each value
//! sealed with a key that is kept elsewhere.

use crate::db::Db;
use crate::error::Result;

mod sealed;

/// The key they are sealed with.
#[derive(Clone)]
pub struct SecretsKey([u8; 32]);

impl SecretsKey {
    pub fn new(key: [u8; 32]) -> SecretsKey {
        SecretsKey(key)
    }
}

impl std::fmt::Debug for SecretsKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretsKey")
    }
}

pub struct Secrets(sealed::Sealed);

impl Secrets {
    pub fn new(db: Db, key: &SecretsKey) -> Secrets {
        Secrets(sealed::Sealed::new(db, &key.0))
    }

    pub async fn get(&self, key: &str) -> Result<Option<String>> {
        self.0.get(key)
    }

    pub async fn set(&self, key: &str, value: &str) -> Result<()> {
        self.0.set(key, value)
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        self.0.delete(key)
    }

    /// Deletes every secret whose key starts with `prefix`.
    pub async fn delete_prefix(&self, prefix: &str) -> Result<()> {
        self.0.delete_prefix(prefix)
    }

    /// What was there before a test begins.
    #[cfg(test)]
    pub(crate) fn preload(&self, key: &str, value: &str) {
        self.0.set(key, value).unwrap();
    }
}

pub fn password_key(account_id: i64) -> String {
    format!("account:{account_id}:password")
}

/// The password for calendars and contacts that have one of their own.
pub fn dav_password_key(account_id: i64) -> String {
    format!("account:{account_id}:dav-password")
}

pub fn oauth_key(account_id: i64) -> String {
    format!("account:{account_id}:oauth")
}

pub fn account_prefix(account_id: i64) -> String {
    format!("account:{account_id}:")
}
