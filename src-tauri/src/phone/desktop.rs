//! Links and files: what the phone does with them, and which it hands over.

use std::future::pending;
use std::path::Path;
#[cfg(target_os = "android")]
use std::path::PathBuf;
use std::time::Duration;

use envelope_client::Failure;
use envelope_phone::{Stopped, phone};
#[cfg(target_os = "android")]
use serde_json::json;
use tauri::AppHandle;
#[cfg(target_os = "android")]
use tauri::Manager;
use tokio::sync::oneshot;

use crate::main_window;
#[cfg(target_os = "android")]
use crate::state::AppState;

/// So long after the page was closed, what was done on it may still be heard.
const LATE: Duration = Duration::from_millis(1500);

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
/// the address it came back to.
pub async fn visit(app: &AppHandle, page: &str) -> Result<String, Failure> {
    let visited = phone(app).visit(page, super::BACK).await;
    visited.map_err(|e| match e {
        Stopped::Cancelled => Failure::new("cancelled", "Cancelled"),
        Stopped::Failed(why) => Failure::new("error", why),
    })
}

/// `work` has a page to show in a browser, and hears by itself how that ended.
/// Whoever closes the page before gives it up.
pub async fn visiting<T, W>(
    app: &AppHandle,
    work: impl FnOnce(Box<dyn FnOnce(&str) -> Result<(), String> + Send>) -> W,
) -> Result<T, Failure>
where
    W: Future<Output = Result<T, Failure>>,
{
    let (shows, shown) = oneshot::channel::<String>();
    let work = work(Box::new(move |page| {
        let _ = shows.send(page.to_owned());
        Ok(())
    }));
    let page = async {
        let Ok(page) = shown.await else {
            return pending().await;
        };
        if let Err(e) = visit(app, &page).await {
            tokio::time::sleep(LATE).await;
            return e;
        }
        pending().await
    };
    tokio::select! {
        done = work => done,
        gone = page => Err(gone),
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
