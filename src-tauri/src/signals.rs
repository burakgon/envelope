//! What tells that the connection to the server needs a look: the computer
//! woke up, or its network changed. Nothing is asked at intervals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt;
use tauri::{AppHandle, Manager};

use crate::cloud::Cloud;
use crate::state::AppState;
use crate::windows;

/// Begins to listen.
pub fn watch(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = sleep(&handle).await {
            tracing::debug!("nobody says when the computer wakes up: {e}");
        }
    });
    #[cfg(target_os = "linux")]
    {
        let handle = app.clone();
        // Where GLib tells of it.
        let _ = app.run_on_main_thread(move || {
            use gtk::gio::prelude::NetworkMonitorExt;
            let monitor = gtk::gio::NetworkMonitor::default();
            monitor.connect_network_changed(move |_, available| {
                tracing::debug!(available, "the network changed");
                if let Some(cloud) = cloud(&handle) {
                    cloud.client().network_changed();
                }
            });
            // It speaks as long as it is there.
            std::mem::forget(monitor);
        });
    }
}

fn cloud(app: &AppHandle) -> Option<Cloud> {
    Some(app.try_state::<AppState>()?.cloud())
}

/// Hears from the session manager when the computer has slept.
async fn sleep(app: &AppHandle) -> zbus::Result<()> {
    let bus = zbus::Connection::system().await?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.login1")
        .path("/org/freedesktop/login1")
        .interface("org.freedesktop.login1.Manager")
        .member("PrepareForSleep")
        .build()?;
    let mut signals = zbus::MessageStream::for_match_rule(rule, &bus, None).await?;
    while let Some(signal) = signals.next().await {
        // True as it falls asleep, false once it is awake.
        if signal?.body().deserialize::<bool>()? {
            continue;
        }
        tracing::debug!("the computer woke up");
        if let Some(cloud) = cloud(app) {
            cloud.client().woke();
        }
    }
    Ok(())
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
