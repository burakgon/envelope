//! Commands about the Envelope account.

use envelope_client::{Failure, Server};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

use crate::cloud::Cloud;
#[cfg(desktop)]
use crate::desktop;
use crate::state::AppState;
use crate::{main_window, system, windows};

pub type R<T> = Result<T, Failure>;

pub fn failed(e: impl ToString) -> Failure {
    Failure::new("error", e.to_string())
}

/// Who is signed in, and on which server.
#[tauri::command]
pub async fn account_state(state: State<'_, AppState>) -> R<Value> {
    let cloud = state.cloud();
    let mut answer = cloud.state().await?;
    let server = cloud.server();
    answer["server"] = json!(server.as_str());
    // Somebody's own.
    answer["ownServer"] = json!(*server != Server::default());
    #[cfg(target_os = "android")]
    {
        answer["cameBack"] = json!(system::begun::is_back());
    }
    Ok(answer)
}

/// Signs in to an Envelope account in the browser, on another `server` than
/// the one used last if one is named. Answers with who it is.
#[tauri::command]
pub async fn account_sign_in(
    app: AppHandle,
    state: State<'_, AppState>,
    server: Option<String>,
) -> R<Box<RawValue>> {
    let server = server.map(|address| Server::parse(&address)).transpose()?;
    let sign_in = async |cloud: &Cloud| in_browser(&app, &state, cloud).await;
    on(server, &app, &state, sign_in).await
}

/// Finishes the sign-in that the browser came back from when nobody waited for
/// it. `None`: there is none.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn account_came_back(
    app: AppHandle,
    state: State<'_, AppState>,
) -> R<Option<Box<RawValue>>> {
    let Some((server, begun, address)) = system::begun::take() else {
        return Ok(None);
    };
    system::windows::until_in_front().await;
    let sign_in = async |cloud: &Cloud| cloud.sign_in_begun(begun, &address).await;
    on(Some(server), &app, &state, sign_in).await.map(Some)
}

/// Has somebody sign in on `server`, which is the one from then on, or else on
/// the one used last.
async fn on(
    server: Option<Server>,
    app: &AppHandle,
    state: &AppState,
    sign_in: impl AsyncFnOnce(&Cloud) -> R<Box<RawValue>>,
) -> R<Box<RawValue>> {
    let cloud = state.cloud();
    let Some(server) = server.filter(|s| s != cloud.server()) else {
        return sign_in(&cloud).await;
    };
    let (computer, device) = (state.computer.clone(), state.device.clone());
    let cloud = Cloud::open(app, server, &state.paths, computer, device)?;
    let session = sign_in(&cloud).await?;
    state.computer.set_server(cloud.server()).map_err(failed)?;
    cloud.listen();
    state.switch(cloud).await;
    Ok(session)
}

/// Signs in to `cloud` in the browser, until that is given up.
async fn in_browser(app: &AppHandle, state: &AppState, cloud: &Cloud) -> R<Box<RawValue>> {
    #[cfg(desktop)]
    let sign_in = cloud.sign_in(|page| desktop::open_link(app, page));
    #[cfg(mobile)]
    let sign_in = cloud.sign_in(async |page| system::desktop::visit(app, page).await);
    let session = state.in_browser(sign_in).await?;
    windows::to_front(app);
    Ok(session)
}

/// Gives up signing in, or connecting a mailbox, in the browser.
#[tauri::command]
pub fn account_sign_in_cancel(state: State<'_, AppState>) {
    state.leave_browser();
}

/// Signs out. False when the server could not be told: this computer stays in
/// its list of devices.
#[tauri::command]
pub async fn account_sign_out(app: AppHandle, state: State<'_, AppState>) -> R<bool> {
    windows::close_others(&app).await;
    state.cloud().sign_out().await
}

/// Something about the account itself, on the server's routes for it
/// (crates/envelope-accounts/ROUTES.md).
#[tauri::command]
pub async fn account_request(
    state: State<'_, AppState>,
    method: String,
    path: String,
    body: Option<Value>,
) -> R<Response> {
    let body = body.map(|b| b.to_string());
    let cloud = state.cloud();
    let answer = cloud.request(&method, &path, body.as_deref()).await?;
    Ok(Response::new(answer))
}

/// Keeps a setting that belongs to this computer, and tells every window.
/// False for one that belongs to the person: that goes to the server.
#[tauri::command]
pub fn setting_here(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: Value,
) -> R<bool> {
    let here = state.cloud().set_here(&key, &value)?;
    if here {
        let _ = app.emit("setting", json!({ "key": key, "value": value }));
    }
    Ok(here)
}

/// Gives up a file on its way to the server.
#[tauri::command]
pub fn upload_cancel(state: State<'_, AppState>, path: String) {
    state.cloud().give_up(path);
}

/// The page to sign in shows, where there is no interface yet.
#[tauri::command]
pub fn page_shown(app: AppHandle, window: tauri::WebviewWindow) {
    if window.label() == "main" {
        tracing::debug!("the page to sign in shows");
        #[cfg(desktop)]
        crate::updates::loaded();
        main_window::page_shown(&app);
        system::waits(&app);
    } else {
        // Nobody is signed in any more to show it something.
        #[cfg(desktop)]
        let _ = window.destroy();
    }
}

/// Loads the main window's interface anew: somebody else is signed in, or
/// nobody any more.
#[tauri::command]
pub fn page_reload(app: AppHandle) {
    main_window::reload(&app);
}
