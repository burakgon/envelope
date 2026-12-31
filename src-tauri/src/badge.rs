//! The unread count of the inboxes, on the tray icon and on Envelope's entry in
//! the dock or task manager, kept here rather than by the interface so that it
//! stays right while no main window is open.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// The count shown, or −1 before the first.
static SHOWN: AtomicI64 = AtomicI64::new(-1);
/// A count is on its way.
static COUNTING: AtomicBool = AtomicBool::new(false);

/// The count shown, once there is one.
#[cfg(desktop)]
pub fn shown() -> Option<i64> {
    Some(SHOWN.load(Ordering::SeqCst)).filter(|count| *count >= 0)
}

/// Shows the count as Envelope starts, and says it again a little later:
/// started at login, Envelope may say it before the dock listens.
#[cfg(desktop)]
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
        tokio::time::sleep(Duration::from_millis(1500)).await;
        COUNTING.store(false, Ordering::SeqCst);
        let Some(count) = count(&app).await else {
            return;
        };
        #[cfg(mobile)]
        crate::system::push::clear(&app).await;
        if SHOWN.swap(count, Ordering::SeqCst) == count {
            return;
        }
        #[cfg(desktop)]
        crate::tray::set_unread(&app, count);
        crate::system::badge::show(&app, count).await;
    });
}

/// The unread mail of the inboxes; `None` when nobody can say it now.
async fn count(app: &AppHandle) -> Option<i64> {
    let cloud = app.try_state::<AppState>()?.cloud();
    match cloud.unread().await {
        // There is none while nobody is signed in.
        Ok(count) => Some(count.unwrap_or(0)),
        Err(e) if e.is_network() => None,
        Err(e) => {
            tracing::warn!("could not count the unread mail: {e}");
            None
        }
    }
}
