//! IPC commands called by the UI. The engine's go through one of them, `call`;
//! the others need the shell: its windows, the desktop, the tray.

use std::path::{Path, PathBuf};

use envelope_api::{CallError, FileInfo};
use envelope_client::Failure;
use envelope_core::import::FoundAccount;
use envelope_core::oauth::Provider;
use serde::Deserialize;
use serde_json::value::RawValue;
use tauri::ipc::{Channel, Invoke, InvokeBody, InvokeError, Response};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::AppState;

type R<T> = Result<T, Failure>;

fn failed(e: impl Into<CallError>) -> Failure {
    e.into().into()
}

/// `call(command, args, key)`: everything the engine does on the server, by
/// its name in `envelope-api`. `args` is JSON, and so is the answer, passed on
/// as it is. `key` is what the server knows a change by that the interface may
/// ask for again.
///
/// Not a `#[tauri::command]`: an async one begins when a thread is free for
/// it. Here Tauri hands over one message after the other, on the main thread,
/// and each takes its turn.
pub fn call(invoke: Invoke) {
    #[derive(Deserialize)]
    struct Call {
        command: String,
        args: String,
        key: Option<String>,
    }
    let Invoke {
        message, resolver, ..
    } = invoke;
    let call = match message.payload() {
        InvokeBody::Json(body) => Call::deserialize(body).map_err(|e| e.to_string()),
        InvokeBody::Raw(_) => Err("not JSON".to_string()),
    };
    let Call { command, args, key } = match call {
        Ok(call) => call,
        Err(e) => return resolver.reject(CallError::from(format!("not a call: {e}"))),
    };
    let answer = message
        .webview_ref()
        .state::<AppState>()
        .call(command, args, key);
    resolver.respond_async(async move {
        match answer.await {
            Ok(json) => Ok(Response::new(json)),
            Err(e) => Err(InvokeError::from(e)),
        }
    });
}

/// The interface of a window has loaded. A window of its own (a conversation, a message being
/// written) shows; the main window shows when it was asked to, and its interface gets what was
/// asked of it meanwhile (see main_window.rs).
#[tauri::command]
pub fn app_ready(app: AppHandle, window: tauri::WebviewWindow) -> Vec<crate::main_window::Pending> {
    tracing::debug!("interface ready");
    if window.label() != "main" {
        let _ = window.show();
        let _ = window.set_focus();
        return Vec::new();
    }
    crate::main_window::ready(&app)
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
    crate::autostart::is_enabled()
}

#[tauri::command]
pub async fn autostart_set(enabled: bool) -> R<()> {
    crate::autostart::set(enabled).map_err(failed)
}

/// Translations for notifications and the tray menu, in the interface language.
#[tauri::command]
pub fn set_native_strings(app: AppHandle, strings: std::collections::HashMap<String, String>) {
    crate::strings::remember(strings);
    crate::tray::relabel(&app);
}

#[tauri::command]
pub fn app_info() -> serde_json::Value {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "trayAvailable": crate::tray::available(),
    })
}

/// How to answer for the latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Ask GitHub now (the person asked).
    Now,
    /// What was found within the last half day, else ask: a main window made anew looks as it
    /// starts, which needs no new answer.
    Kept,
    /// Only what was found, without asking.
    Known,
}

/// The latest release when it is newer than this build.
#[tauri::command]
pub async fn newer_release(look: Look) -> R<Option<envelope_core::updates::Release>> {
    type Found = Option<(std::time::Instant, Option<envelope_core::updates::Release>)>;
    static FOUND: parking_lot::Mutex<Found> = parking_lot::Mutex::new(None);
    const KEPT: std::time::Duration = std::time::Duration::from_secs(12 * 60 * 60);
    match (&*FOUND.lock(), look) {
        (Some((_, release)), Look::Known) => return Ok(release.clone()),
        (None, Look::Known) => return Ok(None),
        (Some((at, release)), Look::Kept) if at.elapsed() < KEPT => return Ok(release.clone()),
        _ => {}
    }
    let release = envelope_core::updates::newer_release(env!("CARGO_PKG_VERSION"))
        .await
        .map_err(failed)?;
    *FOUND.lock() = Some((std::time::Instant::now(), release.clone()));
    Ok(release)
}

/// Accounts set up in other mail programs on this computer, not added yet.
#[tauri::command]
pub async fn accounts_elsewhere(state: State<'_, AppState>) -> R<Vec<FoundAccount>> {
    state.cloud().accounts_elsewhere().await
}

/// Adds a Google or Microsoft account: the person signs in in the browser.
/// Answers with the account.
#[tauri::command]
pub async fn account_add_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: Provider,
    login_hint: Option<String>,
) -> R<Box<RawValue>> {
    let open = |page: &str| crate::desktop::open_link(&app, page);
    let cloud = state.cloud();
    let connect = cloud.connect(provider, login_hint, open);
    let account = state.in_browser(connect).await?;
    crate::account::bring_back(&app);
    Ok(account)
}

// ----- files and links -----------------------------------------------------------

/// Sends the server clipboard/drag image data as a file, so it can be attached.
#[tauri::command]
pub async fn stash_file(
    state: State<'_, AppState>,
    filename: String,
    data: Vec<u8>,
) -> R<FileInfo> {
    state.cloud().stash(&filename, data).await
}

/// Opens an attachment with the desktop's app for it. `version` says which one
/// the number means, as numbers are used again.
#[tauri::command]
pub async fn attachment_open(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    version: Option<String>,
) -> R<()> {
    let cloud = state.cloud();
    let file = cloud.attachment(id, version.as_deref()).await?;
    crate::desktop::open_path(&app, &file.path).map_err(failed)
}

/// Opens an attachment of a message that was opened from a file.
#[tauri::command]
pub async fn file_part_open(
    app: AppHandle,
    state: State<'_, AppState>,
    path: PathBuf,
    part_id: String,
    filename: String,
) -> R<()> {
    let cloud = state.cloud();
    let file = cloud.file_part(&path, &part_id, &filename).await?;
    crate::desktop::open_path(&app, &file).map_err(failed)
}

/// Shows a file in the file manager.
#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: String) -> R<()> {
    crate::desktop::reveal(&app, Path::new(&path))
        .await
        .map_err(failed)
}

/// Opens a link from the interface (one in a message, an event, a release
/// note) with the desktop's app for it: only web, mail and phone links.
#[tauri::command]
pub async fn open_url(app: AppHandle, url: String) -> R<()> {
    crate::desktop::open_link(&app, &url).map_err(failed)
}

// ----- windows --------------------------------------------------------------------

#[tauri::command]
pub fn set_decorations(app: AppHandle, native: bool) {
    for w in app.webview_windows().values() {
        let _ = w.set_decorations(native);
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

// ----- AI -------------------------------------------------------------------------

/// Runs an AI task (`AiTask`); `on_event` hears how it goes (`AiEvent`).
#[tauri::command]
pub async fn ai_run(
    state: State<'_, AppState>,
    run_id: String,
    task: serde_json::Value,
    on_event: Channel<Box<RawValue>>,
) -> R<String> {
    let run = state.ai_run(task, move |e| {
        let _ = on_event.send(e);
    });
    let handle = tauri::async_runtime::spawn(run);
    state
        .ai_runs
        .lock()
        .insert(run_id.clone(), handle.inner().abort_handle());
    let result = handle.await;
    state.ai_runs.lock().remove(&run_id);
    result.unwrap_or_else(|_| Err(Failure::new("cancelled", "Cancelled")))
}

#[tauri::command]
pub fn ai_cancel(state: State<'_, AppState>, run_id: String) {
    if let Some(h) = state.ai_runs.lock().remove(&run_id) {
        h.abort();
    }
}
