//! The session manager and GLib say when the connection needs a look.

use futures::StreamExt;
use tauri::AppHandle;

use crate::signals;

/// Begins to listen.
pub fn watch(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = sleep(&handle).await {
            tracing::debug!("nobody says when the computer wakes up: {e}");
        }
    });
    let handle = app.clone();
    // Where GLib tells of it.
    let _ = app.run_on_main_thread(move || {
        use gtk::gio::prelude::NetworkMonitorExt;
        let monitor = gtk::gio::NetworkMonitor::default();
        monitor.connect_network_changed(move |_, available| {
            signals::network_changed(&handle, available);
        });
        // It speaks as long as it is there.
        std::mem::forget(monitor);
    });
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
        signals::woke(app);
    }
    Ok(())
}
