//! IPC commands called by the UI. The engine's go through one of them, `call`;
//! the others need the shell. Those that only a computer has are in `desk.rs`.

use std::path::PathBuf;

use envelope_client::Failure;
use envelope_model::CallError;
#[cfg(desktop)]
use envelope_model::FileInfo;
use serde::Deserialize;
use serde_json::value::RawValue;
use tauri::ipc::{Channel, Invoke, InvokeBody, InvokeError, Response};
use tauri::{AppHandle, Manager, State};

use crate::cloud::Provider;
use crate::state::AppState;
use crate::system;

type R<T> = Result<T, Failure>;

fn failed(e: impl Into<CallError>) -> Failure {
    e.into().into()
}

/// Waits for what a phone does by and by, and a computer at once.
macro_rules! done {
    ($doing:expr) => {{
        #[cfg(desktop)]
        let done = $doing;
        #[cfg(mobile)]
        let done = $doing.await;
        done.map_err(failed)
    }};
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
    #[cfg(desktop)]
    {
        if window.label() != "main" {
            let _ = window.show();
            let _ = window.set_focus();
            return Vec::new();
        }
        crate::updates::loaded();
    }
    #[cfg(mobile)]
    let _ = window;
    system::in_use(&app);
    crate::main_window::ready(&app)
}

/// Translations for notifications and the tray menu, in the interface language.
#[tauri::command]
pub fn set_native_strings(app: AppHandle, strings: std::collections::HashMap<String, String>) {
    crate::strings::remember(strings);
    #[cfg(desktop)]
    crate::tray::relabel(&app);
    system::relabel(&app);
}

#[tauri::command]
pub fn app_info() -> serde_json::Value {
    #[cfg(desktop)]
    let tray = crate::tray::available();
    #[cfg(mobile)]
    let tray = false;
    #[cfg(not(target_os = "ios"))]
    let updates = crate::updates::by_itself();
    #[cfg(target_os = "ios")]
    let updates = false;
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "trayAvailable": tray,
        "updatesItself": updates,
    })
}

/// The latest version, when it is newer than this one.
#[cfg(not(target_os = "ios"))]
#[tauri::command]
pub async fn newer_release(look: crate::release::Look) -> R<Option<crate::release::Release>> {
    crate::updates::look(look).await.map_err(failed)
}

/// Fetches it, to take the place of this one.
#[cfg(not(target_os = "ios"))]
#[tauri::command]
pub async fn release_install(app: AppHandle, asked: bool) -> R<crate::release::Release> {
    crate::updates::install(&app, asked).await.map_err(failed)
}

/// Has it take that place now. False when the person thought better of it.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn restart(app: AppHandle) -> R<bool> {
    crate::updates::restart(&app).await.map_err(failed)
}

/// Adds a Google or Microsoft account, or the `mailbox` that is shared with one:
/// the person signs in in the browser. Answers with the account.
#[tauri::command]
pub async fn account_add_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: Provider,
    login_hint: Option<String>,
    mailbox: Option<serde_json::Value>,
) -> R<Box<RawValue>> {
    let cloud = state.cloud();
    #[cfg(desktop)]
    let connect = cloud.connect(provider, login_hint, mailbox, |page: &str| {
        crate::desktop::open_link(&app, page)
    });
    #[cfg(mobile)]
    let connect = system::desktop::visiting(&app, |open| {
        cloud.connect(provider, login_hint, mailbox, open)
    });
    let account = state.in_browser(connect).await?;
    crate::windows::to_front(&app);
    Ok(account)
}

// ----- files and links -----------------------------------------------------------

/// Sends the server clipboard/drag image data as a file, so it can be attached.
/// (On a phone: phone/files.rs.)
#[cfg(desktop)]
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
    done!(crate::desktop::open_path(&app, &file.path))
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
    done!(crate::desktop::open_path(&app, &file))
}

/// Opens a link from the interface (one in a message, an event, a release
/// note) with the desktop's app for it: only web, mail and phone links.
#[tauri::command]
pub async fn open_url(app: AppHandle, url: String) -> R<()> {
    done!(crate::desktop::open_link(&app, &url))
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
