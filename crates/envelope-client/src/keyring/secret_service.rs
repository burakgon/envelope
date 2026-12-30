//! The keyring of a Linux desktop.

use std::time::Duration;

use super::{NAME, Result};

const ATTRIBUTES: [(&str, &str); 2] = [("application", "envelope"), ("key", NAME)];

pub struct Ring(oo7::Keyring);

impl Ring {
    /// Unlocks it, if there is one.
    pub async fn open() -> Option<Ring> {
        match tokio::time::timeout(Duration::from_secs(10), oo7::Keyring::new()).await {
            Ok(Ok(keyring)) => {
                if let Err(e) = keyring.unlock().await {
                    tracing::warn!("the keyring stays locked: {e}");
                }
                Some(Ring(keyring))
            }
            Ok(Err(e)) => {
                tracing::warn!("no keyring, so a file is used: {e}");
                None
            }
            Err(_) => {
                tracing::warn!("the keyring does not answer, so a file is used");
                None
            }
        }
    }

    pub async fn load(&self) -> Result<Option<String>> {
        let items = self.0.search_items(&ATTRIBUTES).await.map_err(refused)?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        let secret = item.secret().await.map_err(refused)?;
        let session = String::from_utf8_lossy(secret.as_bytes());
        Ok(Some(session.into_owned()))
    }

    pub async fn save(&self, session: &str) -> Result<()> {
        self.0
            .create_item(&format!("Envelope: {NAME}"), &ATTRIBUTES, session, true)
            .await
            .map_err(refused)
    }

    pub async fn clear(&self) -> Result<()> {
        self.0.delete(&ATTRIBUTES).await.map_err(refused)
    }
}

fn refused(e: oo7::Error) -> String {
    format!("keyring: {e}")
}
