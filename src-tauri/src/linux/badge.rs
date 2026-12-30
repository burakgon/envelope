//! Docks and task managers (KDE Plasma's, Dash to Dock, Ubuntu's) read the
//! count from the Unity launcher API: a signal on the session bus naming
//! Envelope's desktop file.

use std::path::PathBuf;
use std::sync::OnceLock;

use tauri::AppHandle;

/// Shows the count. It is said on the connection that holds Envelope's name:
/// docks forget it when that goes.
pub async fn show(_: &AppHandle, count: i64) {
    let Some(bus) = super::instance::bus() else {
        return;
    };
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
