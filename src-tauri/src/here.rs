//! What Envelope keeps on this computer that is not about the mailbox: which
//! server the account is on (docs/CLOUD.md), and the settings that belong to
//! this computer.

use std::io;
use std::path::{Path, PathBuf};

use envelope_client::Server;
use parking_lot::Mutex;
use serde_json::{Map, Value};

/// What the system knows Envelope by.
#[cfg(desktop)]
pub const ID: &str = "io.github.burakgon.Envelope";
/// Settings about this computer and its screen. They do not follow the person
/// to other devices, which have others.
const OF_THIS_COMPUTER: &[&str] = &[
    "nativeTitlebar",
    "closeToTray",
    "zoom",
    "sidebarWidth",
    "listWidth",
    "listHeight",
    "checkUpdates",
    "dismissedUpdate",
    "lastVersion",
    "noticesOff",
    "noticesCome",
];
/// Where the server of the account is kept with them. No setting: the
/// interface changes it by signing in there.
const SERVER: &str = "server";

pub fn is_of_this_computer(key: &str) -> bool {
    OF_THIS_COMPUTER.contains(&key) || key.starts_with("windowSize.")
}

/// Where Envelope keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    /// What it knows of this computer and its account.
    pub data: PathBuf,
    /// What it can fetch again.
    pub cache: PathBuf,
}

impl Paths {
    /// The standard locations: of XDG (`~/.local/share/envelope`,
    /// `~/.cache/envelope`), or on macOS those in `~/Library` (`Application
    /// Support`, `Caches`), where folders are called by an app's identifier.
    #[cfg(desktop)]
    pub fn standard() -> Paths {
        const NAME: &str = if cfg!(target_os = "macos") {
            ID
        } else {
            "envelope"
        };
        let given = |name| std::env::var_os(name).map(PathBuf::from);
        let data = given("ENVELOPE_DATA_DIR")
            .or_else(|| dirs::data_dir().map(|d| d.join(NAME)))
            .unwrap_or_else(|| PathBuf::from(".envelope"));
        let cache = given("ENVELOPE_CACHE_DIR")
            .or_else(|| dirs::cache_dir().map(|d| d.join(NAME)))
            .unwrap_or_else(|| data.join("cache"));
        Paths { data, cache }
    }

    /// On a phone, those that it gives an app: [`Paths::here`].
    #[cfg(mobile)]
    pub fn standard() -> Paths {
        GIVEN.get().cloned().unwrap_or_else(|| Paths {
            data: PathBuf::from(".envelope"),
            cache: PathBuf::from(".envelope/cache"),
        })
    }

    /// The folders that the phone gives Envelope, said once as it starts.
    #[cfg(mobile)]
    pub fn here(data: PathBuf, cache: PathBuf) {
        let _ = GIVEN.set(Paths {
            data: data.join("envelope"),
            cache: cache.join("envelope"),
        });
    }
}

#[cfg(mobile)]
static GIVEN: std::sync::OnceLock<Paths> = std::sync::OnceLock::new();

pub struct Computer {
    path: PathBuf,
    kept: Mutex<Map<String, Value>>,
}

impl Computer {
    pub fn load(paths: &Paths) -> Computer {
        let path = paths.data.join("computer.json");
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Computer {
            path,
            kept: Mutex::new(kept),
        }
    }

    pub fn setting(&self, key: &str) -> Option<Value> {
        self.kept.lock().get(key).cloned()
    }

    pub fn settings(&self) -> Map<String, Value> {
        let mut settings = self.kept.lock().clone();
        settings.retain(|key, _| is_of_this_computer(key));
        settings
    }

    pub fn set(&self, key: &str, value: Value) -> io::Result<()> {
        let mut kept = self.kept.lock();
        if kept.get(key) == Some(&value) {
            return Ok(());
        }
        kept.insert(key.to_owned(), value);
        write(&self.path, &serde_json::to_vec(&*kept)?)
    }

    /// The server of the account: the one `ENVELOPE_SERVER` names, the one
    /// used last, or everybody's.
    pub fn server(&self) -> Server {
        let named = std::env::var_os("ENVELOPE_SERVER").is_some_and(|v| !v.is_empty());
        let used = self.setting(SERVER);
        let server = match used.as_ref().and_then(Value::as_str) {
            Some(used) if !named => Server::parse(used),
            _ => Server::standard(),
        };
        server.unwrap_or_else(|e| {
            tracing::warn!("no address of a server, so the standard one is used: {e}");
            Server::default()
        })
    }

    /// Keeps that the account is on `server` from now on.
    pub fn set_server(&self, server: &Server) -> io::Result<()> {
        let own = (*server != Server::default()).then(|| server.as_str());
        self.set(SERVER, own.into())
    }
}

/// Writes a file whole or not at all, for nobody else to read.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("partial");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&partial)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_keeps_its_settings_and_the_server() {
        let dir = std::env::temp_dir().join(format!("envelope-here-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        };
        let computer = Computer::load(&paths);
        assert_eq!(computer.server(), Server::default());
        computer.set("closeToTray", true.into()).unwrap();
        let own = Server::parse("mail.example.org").unwrap();
        computer.set_server(&own).unwrap();

        let again = Computer::load(&paths);
        assert_eq!(again.server(), own);
        // The interface hears of its settings, and of nothing else.
        let settings = again.settings();
        assert_eq!(settings.len(), 1);
        assert_eq!(settings["closeToTray"], true);
        again.set_server(&Server::default()).unwrap();
        assert_eq!(Computer::load(&paths).server(), Server::default());
        assert!(is_of_this_computer("windowSize.compose"));
        assert!(!is_of_this_computer("theme") && !is_of_this_computer(SERVER));

        std::fs::write(paths.data.join("computer.json"), "{").unwrap();
        assert!(Computer::load(&paths).settings().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
