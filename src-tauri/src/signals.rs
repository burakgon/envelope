//! What tells that the connection to the server needs a look: the computer
//! woke up, or its network changed. Nothing is asked at intervals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::cloud::Cloud;
use crate::state::AppState;
use crate::windows;

/// The computer woke up.
pub fn woke(app: &AppHandle) {
    tracing::debug!("the computer woke up");
    if let Some(cloud) = cloud(app) {
        cloud.client().woke();
    }
}

/// It has another network, or one at all (`available`), or none.
pub fn network_changed(app: &AppHandle, available: bool) {
    tracing::debug!(available, "the network changed");
    if let Some(cloud) = cloud(app) {
        cloud.client().network_changed();
    }
}

fn cloud(app: &AppHandle) -> Option<Cloud> {
    Some(app.try_state::<AppState>()?.cloud())
}

/// The focus went to a window or left one. The server hears whether somebody
/// looks at Envelope here: their phone stays quiet then.
pub fn focus_changed(app: &AppHandle) {
    static LOOKING: AtomicBool = AtomicBool::new(false);
    if LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // From one window to another it is gone for a moment.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            LOOKING.store(false, Ordering::SeqCst);
            let in_front = windows::in_front(&handle);
            if let Some(cloud) = cloud(&handle) {
                cloud.client().in_front(in_front);
            }
        });
    });
}
