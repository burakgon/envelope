//! What tells that the connection to the server needs a look. A phone lets
//! nobody run whom nobody looks at, so the connection has to be looked at each
//! time that Envelope comes to the front.

use std::time::Duration;

use envelope_phone::phone;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

use super::{push, windows};

/// The phone says it by itself (`Said::Network`).
pub fn watch(_: &AppHandle) {}

/// Somebody looks at Envelope now, or not any more.
pub fn front(app: &AppHandle, yes: bool) {
    windows::looked_at(yes);
    if yes {
        crate::signals::woke(app);
        crate::badge::refresh(app);
        push::again(app);
    } else if let Some(state) = app.try_state::<AppState>() {
        // The phone may end Envelope from here on, without a word.
        state.cloud().keep();
    }
    crate::signals::focus_changed(app);
    #[cfg(target_os = "android")]
    super::updates::front(app, yes);
}

/// The phone lets Envelope look for mail while nobody looks at it: what the
/// server has to say comes with the events, and is told of a moment later.
pub fn look(app: &AppHandle, turn: u32) {
    crate::signals::woke(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(12)).await;
        if let Some(state) = app.try_state::<AppState>() {
            state.cloud().keep();
        }
        phone(&app).looked(turn);
    });
}
