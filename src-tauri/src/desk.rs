//! Commands that only a computer has: its windows, the tray, updates, the file
//! manager.

use std::path::Path;

use envelope_client::Failure;
use envelope_model::CallError;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::elsewhere::FoundAccount;
use crate::state::AppState;
use crate::system;
use crate::updates::{self, Look, Release};

type R<T> = Result<T, Failure>;

fn failed(e: impl Into<CallError>) -> Failure {
    e.into().into()
}

/// What the main window showed when the last one was let go of, for a new one to show again.
#[tauri::command]
pub fn main_restored() -> Option<serde_json::Value> {
    crate::main_window::restored()
}

/// The interface of the hidden main window answers `release`: it can go, and this is what it
/// showed. False when the window stays (shown again meanwhile).
#[tauri::command]
pub fn main_release(app: AppHandle, ask: u64, view: serde_json::Value) -> bool {
    crate::main_window::release(&app, ask, view)
}

#[tauri::command]
pub fn autostart_get() -> bool {
    system::autostart::is_enabled()
}

#[tauri::command]
pub async fn autostart_set(enabled: bool) -> R<()> {
    system::autostart::set(enabled).map_err(failed)
}

/// The latest version, when it is newer than this one.
#[tauri::command]
pub async fn newer_release(look: Look) -> R<Option<Release>> {
    updates::look(look).await.map_err(failed)
}

/// Puts it in the place of this one, from the next start on.
#[tauri::command]
pub async fn release_install(app: AppHandle, asked: bool) -> R<Release> {
    updates::install(&app, asked).await.map_err(failed)
}

/// Quits Envelope and starts it again, to show what the main window does (`view`).
#[tauri::command]
pub fn restart(app: AppHandle, view: Option<serde_json::Value>) {
    updates::restart(&app, view);
}

/// Accounts set up in other mail programs on this computer, not added yet.
#[tauri::command]
pub async fn accounts_elsewhere(state: State<'_, AppState>) -> R<Vec<FoundAccount>> {
    state.cloud().accounts_elsewhere().await
}

/// Shows a file in the file manager.
#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: String) -> R<()> {
    crate::desktop::reveal(&app, Path::new(&path))
        .await
        .map_err(failed)
}

// ----- windows --------------------------------------------------------------------

#[tauri::command]
pub fn set_decorations(app: AppHandle, native: bool) {
    for w in app.webview_windows().values() {
        system::set_frame(w, native);
    }
}

// ----- windows of their own -------------------------------------------------------

/// Opens a conversation or a draft (none: a new message) in a window of its own.
#[tauri::command]
pub async fn window_open(
    app: AppHandle,
    kind: crate::windows::Kind,
    id: Option<i64>,
    title: String,
) -> R<()> {
    crate::windows::open(&app, kind, id, &title).map_err(|e| failed(e.to_string()))
}

/// Brings forward the window of its own of a conversation or a draft; false without one.
#[tauri::command]
pub fn window_focus(app: AppHandle, kind: crate::windows::Kind, id: i64) -> bool {
    crate::windows::focus(&app, kind, id)
}

/// Gives the main window a toast for something done in a window of its own
/// that is closing (with what its button does); false when the main window is
/// not on screen to show it.
#[tauri::command]
pub fn window_hand_over(app: AppHandle, toast: serde_json::Value) -> bool {
    crate::windows::main_shown(&app) && app.emit_to("main", "hand-over", toast).is_ok()
}
