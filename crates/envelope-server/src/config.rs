//! What the service is told by its environment (docs/CLOUD.md,
//! "Configuration"). Every variable can also be given as a file, with `_FILE`
//! after its name: that is how systemd hands over credentials.

use std::fs::DirEntry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use envelope_accounts::{ProviderClient, SignUps};
use object_store::ObjectStore;
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::prefix::PrefixStore;
use url::Url;
use uuid::Uuid;

use crate::pages::Operator;

pub struct Config {
    pub public_url: Url,
    pub listen: String,
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub database: String,
    pub store: String,
    pub keys: String,
    pub cell: String,
    pub sign_ups: SignUps,
    pub google: Option<ProviderClient>,
    pub microsoft: Option<ProviderClient>,
    pub vapid_private_key: Option<String>,
    pub apple_push_key: Option<String>,
    /// Requests come through Cloudflare, whose headers say who asks.
    pub cloudflare: bool,
    /// Mail servers in private networks may be reached (development, or a
    /// server at home for the people there).
    pub reach_anywhere: bool,
    /// For the privacy and terms pages.
    pub operator: Operator,
    pub log: String,
}

/// Why the service cannot start, for whoever sets it up.
#[derive(Debug, PartialEq, Eq)]
pub struct Wrong(pub String);

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reads one variable, or the file named by it with `_FILE` after its name.
/// Empty counts as unset.
fn var(get: &impl Fn(&str) -> Option<String>, name: &str) -> Result<Option<String>, Wrong> {
    let value = match get(name) {
        Some(value) => Some(value),
        None => match get(&format!("{name}_FILE")) {
            Some(path) if !path.is_empty() => Some(
                std::fs::read_to_string(&path)
                    .map_err(|e| Wrong(format!("{name}_FILE: {path}: {e}")))?,
            ),
            _ => None,
        },
    };
    Ok(value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
}

impl Config {
    pub fn from_env() -> Result<Config, Wrong> {
        Config::read(&|name| std::env::var(name).ok())
    }

    fn read(get: &impl Fn(&str) -> Option<String>) -> Result<Config, Wrong> {
        let need = |name: &str| {
            var(get, name)?.ok_or_else(|| Wrong(format!("{name} is not set (see docs/CLOUD.md)")))
        };
        let yes = |name: &str| match var(get, name)?.as_deref() {
            None | Some("0" | "false" | "no") => Ok(false),
            Some("1" | "true" | "yes") => Ok(true),
            Some(other) => Err(Wrong(format!("{name}: 1 or 0, not \"{other}\""))),
        };
        let client = |provider: &str| {
            let id = var(get, &format!("ENVELOPE_{provider}_CLIENT_ID"))?;
            let secret = var(get, &format!("ENVELOPE_{provider}_CLIENT_SECRET"))?;
            match (id, secret) {
                (Some(id), Some(secret)) => Ok(Some(ProviderClient { id, secret })),
                (None, None) => Ok(None),
                _ => Err(Wrong(format!(
                    "ENVELOPE_{provider}_CLIENT_ID and ENVELOPE_{provider}_CLIENT_SECRET go together"
                ))),
            }
        };

        let public_url: Url = need("ENVELOPE_PUBLIC_URL")?
            .parse()
            .map_err(|e| Wrong(format!("ENVELOPE_PUBLIC_URL: {e}")))?;
        let local = matches!(public_url.host_str(), Some("localhost" | "127.0.0.1"));
        if public_url.scheme() != "https" && !local {
            return Err(Wrong(
                "ENVELOPE_PUBLIC_URL: https, except on localhost".into(),
            ));
        }
        if public_url.path() != "/" || public_url.query().is_some() {
            return Err(Wrong("ENVELOPE_PUBLIC_URL: without a path".into()));
        }

        let sign_ups = match var(get, "ENVELOPE_SIGN_UPS")?.as_deref() {
            Some("open") => SignUps::Open,
            Some("closed") => SignUps::Closed,
            // Nobody comes in by accident: without codes, only whom somebody
            // invites who may.
            None | Some("invite") => {
                let codes: Vec<String> = var(get, "ENVELOPE_INVITES")?
                    .unwrap_or_default()
                    .split(',')
                    .map(|code| code.trim().to_owned())
                    .filter(|code| !code.is_empty())
                    .collect();
                SignUps::Invite(codes)
            }
            Some(other) => {
                return Err(Wrong(format!(
                    "ENVELOPE_SIGN_UPS: open, invite or closed, not \"{other}\""
                )));
            }
        };

        Ok(Config {
            public_url,
            listen: var(get, "ENVELOPE_LISTEN")?.unwrap_or_else(|| "127.0.0.1:8080".into()),
            data_dir: need("ENVELOPE_DATA_DIR")?.into(),
            web_dir: need("ENVELOPE_WEB_DIR")?.into(),
            database: need("ENVELOPE_DATABASE")?,
            store: need("ENVELOPE_STORE")?,
            keys: need("ENVELOPE_KEYS")?,
            cell: var(get, "ENVELOPE_CELL")?.unwrap_or_else(|| "a".into()),
            sign_ups,
            google: client("GOOGLE")?,
            microsoft: client("MICROSOFT")?,
            vapid_private_key: var(get, "ENVELOPE_VAPID_PRIVATE_KEY")?,
            apple_push_key: var(get, "ENVELOPE_APPLE_PUSH_KEY")?,
            cloudflare: yes("ENVELOPE_BEHIND_CLOUDFLARE")?,
            reach_anywhere: yes("ENVELOPE_REACH_ANYWHERE")?,
            operator: Operator {
                name: var(get, "ENVELOPE_OPERATOR")?,
                contact: var(get, "ENVELOPE_CONTACT")?,
                place: var(get, "ENVELOPE_PLACE")?,
            },
            log: var(get, "ENVELOPE_LOG")?.unwrap_or_else(|| "info".into()),
        })
    }

    /// The store mailboxes are replicated to.
    pub fn open_store(&self) -> Result<Arc<dyn ObjectStore>, Wrong> {
        open_store(&self.store)
    }
}

fn open_store(address: &str) -> Result<Arc<dyn ObjectStore>, Wrong> {
    let wrong = |e: &dyn std::fmt::Display| Wrong(format!("ENVELOPE_STORE: {e}"));
    let url: Url = address.parse().map_err(|e| wrong(&e))?;
    let prefix = url.path().trim_matches('/').to_owned();
    match url.scheme() {
        "s3" => {
            let bucket = url.host_str().ok_or_else(|| wrong(&"no bucket"))?;
            let store = AmazonS3Builder::from_env()
                .with_bucket_name(bucket)
                .build()
                .map_err(|e| wrong(&e))?;
            Ok(if prefix.is_empty() {
                Arc::new(store)
            } else {
                Arc::new(PrefixStore::new(store, prefix))
            })
        }
        "file" => {
            let dir = url
                .to_file_path()
                .map_err(|()| wrong(&"not a local path"))?;
            std::fs::create_dir_all(&dir).map_err(|e| wrong(&e))?;
            sweep(&dir);
            let store = LocalFileSystem::new_with_prefix(&dir).map_err(|e| wrong(&e))?;
            // The empty directory of somebody who left would still say who.
            Ok(Arc::new(
                store.with_fsync(true).with_automatic_cleanup(true),
            ))
        }
        other => Err(wrong(&format!("s3:// or file://, not {other}://"))),
    }
}

/// Deletes what a crash cut off as it was being stored. The store writes that
/// beside its place, with `#` and a number after its name, and never lists it,
/// so it would stay for good, also of somebody who has left. No other name has
/// a `#` in it: the store writes `%23` for that.
fn sweep(store: &Path) {
    // Each person has a directory with their id. Whatever else somebody keeps
    // there is none of ours.
    for entry in entries(store) {
        let name = entry.file_name();
        let person = name.to_str().and_then(|name| name.parse::<Uuid>().ok());
        if person.is_some_and(|id| name == id.to_string().as_str()) {
            sweep_one(&entry);
        }
    }
}

fn sweep_one(entry: &DirEntry) {
    let path = entry.path();
    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
        for entry in entries(&path) {
            sweep_one(&entry);
        }
        // Only if nothing is in it any more.
        let _ = std::fs::remove_dir(&path);
        return;
    }
    let name = entry.file_name();
    let cut_off = name.to_str().and_then(|name| name.split_once('#'));
    if cut_off.is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && let Err(e) = std::fs::remove_file(&path)
    {
        tracing::warn!("cannot delete {}: {e}", path.display());
    }
}

fn entries(dir: &Path) -> Vec<DirEntry> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().collect(),
        Err(e) => {
            tracing::warn!("cannot look through {}: {e}", dir.display());
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn read(extra: &[(&str, &str)]) -> Result<Config, Wrong> {
        let mut vars: HashMap<String, String> = [
            ("ENVELOPE_PUBLIC_URL", "https://envelope.example.com"),
            ("ENVELOPE_DATA_DIR", "/data"),
            ("ENVELOPE_WEB_DIR", "/web"),
            ("ENVELOPE_DATABASE", "postgres:///envelope"),
            ("ENVELOPE_STORE", "s3://bucket/mail"),
            ("ENVELOPE_KEYS", "file:/key"),
        ]
        .into_iter()
        .chain(extra.iter().copied())
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        vars.retain(|_, v| v != "-");
        Config::read(&|name| vars.get(name).cloned())
    }

    fn refused(extra: &[(&str, &str)], says: &str) {
        match read(extra) {
            Ok(_) => panic!("{extra:?} was taken"),
            Err(Wrong(why)) => assert!(why.contains(says), "{why}"),
        }
    }

    #[test]
    fn nobody_can_sign_up_until_someone_says_who() {
        // Only with an invitation, of which there is none yet.
        assert_eq!(read(&[]).unwrap().sign_ups, SignUps::Invite(vec![]));
        assert_eq!(
            read(&[("ENVELOPE_SIGN_UPS", "invite"), ("ENVELOPE_INVITES", " , ")])
                .unwrap()
                .sign_ups,
            SignUps::Invite(vec![])
        );
        assert_eq!(
            read(&[("ENVELOPE_SIGN_UPS", "closed")]).unwrap().sign_ups,
            SignUps::Closed
        );
        assert_eq!(
            read(&[("ENVELOPE_INVITES", "one, two")]).unwrap().sign_ups,
            SignUps::Invite(vec!["one".into(), "two".into()])
        );
        assert_eq!(
            read(&[("ENVELOPE_SIGN_UPS", "open")]).unwrap().sign_ups,
            SignUps::Open
        );
        refused(&[("ENVELOPE_SIGN_UPS", "yes")], "open, invite or closed");
    }

    #[test]
    fn says_what_is_wrong_with_the_setup() {
        refused(
            &[("ENVELOPE_DATABASE", "-")],
            "ENVELOPE_DATABASE is not set",
        );
        refused(&[("ENVELOPE_PUBLIC_URL", "http://example.com")], "https");
        refused(
            &[("ENVELOPE_PUBLIC_URL", "https://example.com/mail")],
            "without a path",
        );
        refused(&[("ENVELOPE_GOOGLE_CLIENT_ID", "id")], "go together");
        refused(&[("ENVELOPE_BEHIND_CLOUDFLARE", "maybe")], "1 or 0");
        assert!(read(&[("ENVELOPE_PUBLIC_URL", "http://localhost:8080")]).is_ok());
    }

    #[test]
    fn secrets_can_come_from_files() {
        let dir = std::env::temp_dir().join(format!("envelope-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("secret");
        std::fs::write(&file, "from a file\n").unwrap();
        let config = read(&[
            ("ENVELOPE_GOOGLE_CLIENT_ID", "id"),
            ("ENVELOPE_GOOGLE_CLIENT_SECRET_FILE", file.to_str().unwrap()),
        ])
        .unwrap();
        assert_eq!(config.google.unwrap().secret, "from a file");
        refused(
            &[
                ("ENVELOPE_GOOGLE_CLIENT_ID", "id"),
                ("ENVELOPE_GOOGLE_CLIENT_SECRET_FILE", "/does/not/exist"),
            ],
            "/does/not/exist",
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_store_is_a_bucket_or_a_directory() {
        assert!(open_store("https://bucket").is_err());
        assert!(open_store("mail").is_err());
        let dir = std::env::temp_dir().join(format!("envelope-store-{}", std::process::id()));
        assert!(open_store(&format!("file://{}", dir.display())).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn nothing_is_left_of_somebody_who_left_a_local_store() {
        use object_store::ObjectStoreExt;
        use object_store::path::Path;
        let dir = std::env::temp_dir().join(format!("envelope-left-{}", std::process::id()));
        let open = || open_store(&format!("file://{}", dir.display())).unwrap();
        let store = open();
        let of = |who: &str| Path::from(format!("{who}/mailbox/log/1"));
        let [leaves, stays] = [1, 2].map(|n| Uuid::from_u128(n).to_string());
        for who in [&leaves, &stays] {
            store.put(&of(who), "x".into()).await.unwrap();
        }
        // A name that only looks like it, and what a crash cuts off.
        let odd = Path::from(format!("{stays}/mailbox/log/a#1"));
        store.put(&odd, "x".into()).await.unwrap();
        for who in [&leaves, &stays] {
            std::fs::write(dir.join(who).join("mailbox/log/2#1"), "x").unwrap();
        }
        // Somebody's own things in the same place.
        std::fs::create_dir_all(dir.join("theirs/empty")).unwrap();
        std::fs::write(dir.join("theirs/report#1"), "x").unwrap();
        let store = open();
        store.get(&odd).await.unwrap();
        store.get(&of(&stays)).await.unwrap();
        assert!(!dir.join(&stays).join("mailbox/log/2#1").exists());
        assert!(dir.join("theirs/empty").exists() && dir.join("theirs/report#1").exists());
        store.delete(&of(&leaves)).await.unwrap();
        let mut left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, [stays.as_str(), "theirs"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
