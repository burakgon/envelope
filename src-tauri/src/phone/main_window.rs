//! The window of Envelope on a phone. What it is asked to do before its
//! interface has loaded (a conversation to open) waits for that, which takes
//! it with `app_ready`.

use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

const LABEL: &str = "main";

/// Something for the interface to do once it has loaded: what it would have
/// heard as the event `event`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pending {
    pub event: &'static str,
    pub payload: serde_json::Value,
}

/// What waits for the interface; `None` once it has loaded.
static WAITING: Mutex<Option<Vec<Pending>>> = Mutex::new(Some(Vec::new()));

pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let config = app.config().app.windows.first().cloned();
    let window = WebviewWindowBuilder::from_config(app, &config.unwrap_or_default())?;
    // Above the keyboard iOS would put a bar for going through the fields of
    // a page. This is not a page with a form.
    #[cfg(target_os = "ios")]
    let window = window.with_input_accessory_view_builder(|_| None);
    window.build()?;
    Ok(())
}

/// The phone shows the window, where somebody asked for something in it.
pub fn show(_: &AppHandle, _: Option<String>) {}

/// Hands the interface something to do (what it hears as `event`).
pub fn deliver(app: &AppHandle, event: &'static str, payload: impl Serialize) {
    let payload = serde_json::to_value(payload).unwrap_or_default();
    match &mut *WAITING.lock() {
        Some(waiting) => waiting.push(Pending { event, payload }),
        None => {
            let _ = app.emit_to(LABEL, event, payload);
        }
    }
}

/// The interface has loaded, and gets what waited for it.
pub fn ready(_: &AppHandle) -> Vec<Pending> {
    WAITING.lock().take().unwrap_or_default()
}

/// A page shows before the interface has loaded, for somebody to sign in.
pub fn page_shown(_: &AppHandle) {
    WAITING.lock().get_or_insert_default();
}

/// Loads the page anew.
pub fn reload(app: &AppHandle) {
    WAITING.lock().get_or_insert_default();
    if let Some(window) = app.get_webview_window(LABEL)
        && let Err(e) = window.reload()
    {
        tracing::warn!("could not load the page anew: {e}");
    }
}
