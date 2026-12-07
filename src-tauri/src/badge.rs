//! The unread count of the inboxes, on the tray icon and on Envelope's entry in
//! the dock or task manager, kept here rather than by the interface so that it
//! stays right while no main window is open. Docks and task managers (KDE
//! Plasma's, Dash to Dock, Ubuntu's) read it from the Unity launcher API: a
//! signal on the session bus naming Envelope's desktop file.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use envelope_core::model::FolderRole;
use tauri::{AppHandle, Manager};

use crate::AppState;

/// The connection Envelope holds its bus name on: docks forget the count when
/// it goes.
static BUS: OnceLock<zbus::Connection> = OnceLock::new();
/// The count shown, or −1 before the first.
static SHOWN: AtomicI64 = AtomicI64::new(-1);
/// A count is on its way.
static COUNTING: AtomicBool = AtomicBool::new(false);

/// Envelope's own connection to the session bus, to say the count on.
pub fn set_bus(bus: zbus::Connection) {
    let _ = BUS.set(bus);
}

/// The count shown, once there is one.
pub fn shown() -> Option<i64> {
    Some(SHOWN.load(Ordering::SeqCst)).filter(|count| *count >= 0)
}

/// Shows the count as Envelope starts, and says it again a little later:
/// started at login, Envelope may say it before the dock listens.
pub fn start(app: &AppHandle) {
    refresh(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        SHOWN.store(-1, Ordering::SeqCst);
        refresh(&app);
    });
}

/// Counts the unread mail of the inboxes again, a moment after mail or folders
/// changed (once for a burst of changes), and shows the count where it changed.
pub fn refresh(app: &AppHandle) {
    if COUNTING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        COUNTING.store(false, Ordering::SeqCst);
        let Some(count) = count(&app) else {
            return;
        };
        if SHOWN.swap(count, Ordering::SeqCst) == count {
            return;
        }
        crate::tray::set_unread(&app, count);
        if let Some(bus) = BUS.get() {
            for uri in desktop_uris() {
                let properties = std::collections::HashMap::from([
                    ("count", zbus::Variant::from(count)),
                    ("count-visible", zbus::Variant::from(count > 0)),
                ]);
                if let Err(e) = bus
                    .emit_signal(
                        None::<zbus::names::BusName<'_>>,
                        "/io/github/burakgon/Envelope/LauncherEntry",
                        "com.canonical.Unity.LauncherEntry",
                        "Update",
                        &(uri.as_str(), properties),
                    )
                    .await
                {
                    tracing::debug!("could not show the unread count on the launcher: {e}");
                }
            }
        }
    });
}

/// The unread mail of the inboxes, as the interface counts it.
fn count(app: &AppHandle) -> Option<i64> {
    let state = app.try_state::<AppState>()?;
    match state.engine.folders() {
        Ok(folders) => Some(
            folders
                .iter()
                .filter(|f| f.role == Some(FolderRole::Inbox))
                .map(|f| f.unread_count)
                .sum(),
        ),
        Err(e) => {
            tracing::warn!("could not count the unread mail: {e}");
            None
        }
    }
}

/// Envelope's desktop file as docks name it (`application://…`): the one
/// installed, of the names the packages give it (the AUR package and the
/// desktop's own conventions use the application id, the Debian and RPM
/// packages the product name).
fn desktop_uris() -> &'static [String] {
    static URIS: OnceLock<Vec<String>> = OnceLock::new();
    URIS.get_or_init(|| {
        const IDS: [&str; 2] = ["io.github.burakgon.Envelope.desktop", "Envelope.desktop"];
        let installed: Vec<&str> = IDS.into_iter().filter(|id| installed(id)).collect();
        // Not installed (run from the build folder): the application id.
        let ids = if installed.is_empty() {
            vec![IDS[0]]
        } else {
            installed
        };
        ids.into_iter()
            .map(|id| format!("application://{id}"))
            .collect()
    })
}

/// Whether a desktop file is installed where the desktop looks for them.
fn installed(id: &str) -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    home.into_iter()
        .chain(system.split(':').map(PathBuf::from))
        .any(|dir| dir.join("applications").join(id).is_file())
}
