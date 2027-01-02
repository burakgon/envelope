//! Links and files: what the phone does with them, and which it hands over.

use std::path::{Path, PathBuf};

use envelope_client::Failure;
use envelope_phone::{Stopped, phone};
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::main_window;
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

/// iOS hands over links, and copies of files. It does not say what for: a
/// letter, an invitation or a card is there to be read, and anything else goes
/// into a new message.
#[cfg(target_os = "ios")]
pub fn opened(app: &AppHandle, urls: Vec<url::Url>) {
    let (mut send, mut missed) = (Vec::new(), 0);
    for url in urls {
        if url.scheme() != "file" {
            link(app, url.as_str());
            continue;
        }
        match super::files::take(&app.state::<AppState>().paths, &url) {
            Some(path) if is_read(&path) => main_window::deliver(app, "open-file", path),
            Some(path) => send.push(path),
            None => missed += 1,
        }
    }
    if !send.is_empty() || missed > 0 {
        deliver_shared(app, "mailto:", &send, missed);
    }
}

#[cfg(target_os = "ios")]
fn is_read(file: &Path) -> bool {
    let kind = file.extension().map(|kind| kind.to_ascii_lowercase());
    let kind = kind.as_ref().and_then(|kind| kind.to_str());
    matches!(kind, Some("eml" | "ics" | "ical" | "vcf" | "vcard"))
}

/// A link that Envelope is there for.
pub fn link(app: &AppHandle, link: &str) {
    let scheme = link.split(':').next().unwrap_or_default();
    match scheme.to_ascii_lowercase().as_str() {
        "mailto" => main_window::deliver(app, "mailto", link),
        "webcal" | "webcals" => main_window::deliver(app, "webcal", link),
        // What the browser came back with, which a sign-in under way hears by
        // itself.
        #[cfg(target_os = "android")]
        _ => super::begun::came_back(app, link),
        #[cfg(target_os = "ios")]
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
