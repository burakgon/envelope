//! Links and files: what the phone does with them, and which it hands over.

use std::path::Path;
#[cfg(target_os = "android")]
use std::path::PathBuf;

use envelope_client::Failure;
use envelope_phone::{Stopped, phone};
#[cfg(target_os = "android")]
use serde_json::json;
use tauri::AppHandle;
#[cfg(target_os = "android")]
use tauri::Manager;

use crate::main_window;
#[cfg(target_os = "android")]
use crate::state::AppState;

use super::windows;

/// Hands a link to the app for it.
pub async fn open(app: &AppHandle, url: &url::Url) -> Result<(), String> {
    let opened = phone(app).open(url.as_str()).await;
    opened.map_err(|e| e.to_string())
}

/// Shows a file, from where it can be sent on or kept too.
pub async fn show(app: &AppHandle, file: &Path) -> Result<(), String> {
    let shown = phone(app).show(file, None).await;
    shown.map_err(|e| e.to_string())
}

/// Shows a page in a browser, until that comes back to Envelope. Answers with
/// the address it came back to, once Envelope is in front again.
pub async fn visit(app: &AppHandle, page: &str) -> Result<String, Failure> {
    let visited = phone(app).visit(page, super::BACK).await;
    windows::until_in_front().await;
    visited.map_err(|e| match e {
        Stopped::Cancelled => Failure::new("cancelled", "Cancelled"),
        Stopped::Failed(why) => Failure::new("error", why),
    })
}

/// Shows a page in a browser, until the person has left it: it came back to
/// Envelope, or they closed it.
pub async fn show_page(app: &AppHandle, page: String) -> Result<(), Failure> {
    match visit(app, &page).await {
        Err(e) if e.kind != "cancelled" => Err(e),
        _ => Ok(()),
    }
}

/// iOS hands over a link, or a file.
#[cfg(target_os = "ios")]
pub fn opened(app: &AppHandle, url: &url::Url) {
    match url.to_file_path() {
        Ok(path) if url.scheme() == "file" => main_window::deliver(app, "open-file", path),
        _ => link(app, url.as_str()),
    }
}

/// A link that Envelope is there for.
pub fn link(app: &AppHandle, link: &str) {
    let scheme = link.split(':').next().unwrap_or_default();
    match scheme.to_ascii_lowercase().as_str() {
        "mailto" => main_window::deliver(app, "mailto", link),
        "webcal" | "webcals" => main_window::deliver(app, "webcal", link),
        // What a page came back with, which its sign-in hears by itself.
        _ => tracing::debug!(scheme, "a link that nobody waits for"),
    }
}

/// Another app has a file opened, which only the phone can read.
#[cfg(target_os = "android")]
pub fn file(app: &AppHandle, url: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match fetched(&app, &url).await {
            Some(path) => main_window::deliver(&app, "open-file", path),
            None => deliver_shared(&app, "mailto:", &[], 1),
        }
    });
}

/// Another app shares something: it becomes a new message.
#[cfg(target_os = "android")]
pub fn shared(app: &AppHandle, letter: String, files: Vec<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut paths = Vec::new();
        for url in &files {
            paths.extend(fetched(&app, url).await);
        }
        deliver_shared(&app, &letter, &paths, files.len() - paths.len());
    });
}

/// `missed`: how many files the other app did not let Envelope read.
#[cfg(target_os = "android")]
fn deliver_shared(app: &AppHandle, letter: &str, files: &[PathBuf], missed: usize) {
    let shared = json!({ "letter": letter, "files": files, "missed": missed });
    main_window::deliver(app, "share", shared);
}

/// Where a file is that another app hands over, once Envelope has it.
#[cfg(target_os = "android")]
async fn fetched(app: &AppHandle, url: &str) -> Option<PathBuf> {
    let room = super::files::room(&app.state::<AppState>().paths);
    let fetched = phone(app).fetch(url, &room).await;
    fetched
        .inspect_err(|e| tracing::warn!("could not read what was handed over: {e}"))
        .ok()
}
