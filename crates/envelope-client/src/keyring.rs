//! The keyring of the desktop (Secret Service or KWallet, over D-Bus), with a
//! file that only its owner can read as a last resort where there is none.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::OnceCell;

use crate::Keep;

/// What the session is found by.
const NAME: &str = "cloud:session";
const ATTRIBUTES: [(&str, &str); 2] = [("application", "envelope"), ("key", NAME)];

type Result<T> = std::result::Result<T, String>;

/// Keeps the session with the server from one start to the next.
pub struct Keyring {
    keyring: OnceCell<Option<oo7::Keyring>>,
    file: PathBuf,
}

impl Keyring {
    /// `file` is for where there is no keyring. Others may keep something in
    /// it too.
    pub fn new(file: PathBuf) -> Keyring {
        Keyring {
            keyring: OnceCell::new(),
            file,
        }
    }

    async fn keyring(&self) -> Option<&oo7::Keyring> {
        let open = || async {
            // For tests, which leave the keyring of whoever runs them alone.
            if std::env::var("ENVELOPE_SECRETS").is_ok_and(|v| v == "file") {
                return None;
            }
            match tokio::time::timeout(Duration::from_secs(10), oo7::Keyring::new()).await {
                Ok(Ok(keyring)) => {
                    if let Err(e) = keyring.unlock().await {
                        tracing::warn!("the keyring stays locked: {e}");
                    }
                    Some(keyring)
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
        };
        self.keyring.get_or_init(open).await.as_ref()
    }

    /// Whether the session is only in the file.
    pub async fn is_insecure(&self) -> bool {
        self.keyring().await.is_none()
    }

    fn read(&self) -> io::Result<BTreeMap<String, String>> {
        match std::fs::read(&self.file) {
            Ok(data) => Ok(serde_json::from_slice(&data).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e),
        }
    }

    fn write(&self, all: &BTreeMap<String, String>) -> io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let next = self.file.with_extension("tmp");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&next)?;
        file.write_all(&serde_json::to_vec(all)?)?;
        file.sync_all()?;
        std::fs::rename(next, &self.file)
    }
}

#[async_trait]
impl Keep for Keyring {
    async fn load(&self) -> Result<Option<String>> {
        if let Some(keyring) = self.keyring().await {
            let items = keyring.search_items(&ATTRIBUTES).await.map_err(refused)?;
            if let Some(item) = items.first() {
                let secret = item.secret().await.map_err(refused)?;
                return Ok(Some(
                    String::from_utf8_lossy(secret.as_bytes()).into_owned(),
                ));
            }
        }
        // From a time without a keyring, perhaps.
        Ok(self.read().map_err(broken)?.remove(NAME))
    }

    async fn save(&self, session: &str) -> Result<()> {
        match self.keyring().await {
            Some(keyring) => keyring
                .create_item(&format!("Envelope: {NAME}"), &ATTRIBUTES, session, true)
                .await
                .map_err(refused),
            None => {
                let mut all = self.read().map_err(broken)?;
                all.insert(NAME.into(), session.into());
                self.write(&all).map_err(broken)
            }
        }
    }

    async fn clear(&self) -> Result<()> {
        if let Some(keyring) = self.keyring().await {
            let _ = keyring.delete(&ATTRIBUTES).await;
        }
        let mut all = self.read().map_err(broken)?;
        match all.remove(NAME) {
            Some(_) => self.write(&all).map_err(broken),
            None => Ok(()),
        }
    }
}

fn refused(e: oo7::Error) -> String {
    format!("keyring: {e}")
}

fn broken(e: io::Error) -> String {
    format!("file error: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is in the keyring of whoever runs the tests stays out of it.
    fn without_keyring(file: PathBuf) -> Keyring {
        Keyring {
            keyring: OnceCell::new_with(Some(None)),
            file,
        }
    }

    #[tokio::test]
    async fn keeps_the_session_in_a_file_where_there_is_no_keyring() {
        let dir = std::env::temp_dir().join(format!("envelope-keyring-{}", rand::random::<u64>()));
        let file = dir.join("deep/secrets.json");
        let keyring = without_keyring(file.clone());
        assert!(keyring.is_insecure().await);
        assert_eq!(keyring.load().await, Ok(None));
        keyring.clear().await.unwrap();
        assert!(!file.exists(), "nothing to keep, no file");

        keyring.save("first").await.unwrap();
        keyring.save("second").await.unwrap();
        assert_eq!(keyring.load().await, Ok(Some("second".into())));
        assert_eq!(
            without_keyring(file.clone()).load().await,
            Ok(Some("second".into()))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "only for its owner");
        }

        // What somebody else has in the file is left as it is.
        std::fs::write(
            &file,
            r#"{"account:1:password":"theirs","cloud:session":"x"}"#,
        )
        .unwrap();
        keyring.clear().await.unwrap();
        assert_eq!(keyring.load().await, Ok(None));
        let left = std::fs::read_to_string(&file).unwrap();
        assert_eq!(left, r#"{"account:1:password":"theirs"}"#);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
