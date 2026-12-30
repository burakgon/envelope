//! Envelope in a disk image, or where macOS starts what was unpacked and never
//! moved, cannot replace itself, and is not there tomorrow. It offers to move
//! to where apps are.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2_foundation::{NSBundle, NSString};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use super::place;
use crate::state::AppState;
use crate::{strings, updates};

/// Where it is kept that somebody was asked: by the version, as another one is
/// another download.
const ASKED: &str = "askedToMove";

/// Asks the person, once. Whether they are being asked.
pub fn offer(app: &AppHandle) -> bool {
    static OFFERED: AtomicBool = AtomicBool::new(false);
    let Some(from) = place::file().filter(|from| place::is_on_loan(from)) else {
        return false;
    };
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    let version = env!("CARGO_PKG_VERSION");
    if state.computer.setting(ASKED).is_some_and(|v| v == version)
        || OFFERED.swap(true, Ordering::Relaxed)
    {
        return false;
    }
    let dialog = app
        .dialog()
        .message(strings::get(
            "native.move.text",
            "There it stays, and can keep itself up to date.",
        ))
        .title(strings::get(
            "native.move.title",
            "Move Envelope to the Applications folder?",
        ))
        .buttons(MessageDialogButtons::OkCancelCustom(
            strings::get("native.move.move", "Move to Applications"),
            strings::get("native.move.later", "Not Now"),
        ));
    let dialog = match app.get_webview_window("main") {
        Some(window) => dialog.parent(&window),
        None => dialog,
    };
    let app = app.clone();
    dialog.show(move |yes| {
        if !yes {
            let state = app.state::<AppState>();
            if let Err(e) = state.computer.set(ASKED, version.into()) {
                tracing::debug!("the person will be asked again: {e}");
            }
            return;
        }
        tauri::async_runtime::spawn_blocking(move || match bring(&from) {
            Ok(there) => {
                place::moved_to(there);
                updates::restart(&app, None);
            }
            Err(e) => {
                tracing::warn!("Envelope could not be moved: {e}");
                app.dialog()
                    .message(e)
                    .title(strings::get(
                        "native.move.failed",
                        "Envelope could not be moved",
                    ))
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
        });
    });
    true
}

/// Copies the app to where apps are, and gives its new place. One that is
/// there already and as new stays.
fn bring(from: &Path) -> Result<PathBuf, String> {
    let to = folders()
        .into_iter()
        .map(|folder| folder.join("Envelope.app"))
        .find(|to| is_free_for(from, to))
        .ok_or("There is no folder for apps that you may write to.")?;
    if let (Some(there), Some(here)) = (about(&to, VERSION), about(from, VERSION))
        && !updates::is_newer(&here, &there)
    {
        // It may be the one that runs: put there by a program, it still has
        // the mark of a download, and is started from elsewhere every time.
        place::is_ours(&to);
        return Ok(to);
    }
    let failed = |e: std::io::Error| e.to_string();
    let next = updates::beside(&to, "next");
    let _ = std::fs::remove_dir_all(&next);
    // It takes along whatever belongs to an app.
    let copied = Command::new("/usr/bin/ditto").arg(from).arg(&next).output();
    let copied = copied.map_err(failed)?;
    if !copied.status.success() {
        let _ = std::fs::remove_dir_all(&next);
        return Err(String::from_utf8_lossy(&copied.stderr).trim().to_owned());
    }
    // The person has opened it, and has just said where it goes.
    place::is_ours(&next);
    if to.exists() {
        place::exchange(&next, &to).map_err(failed)?;
        let _ = std::fs::remove_dir_all(&next);
    } else {
        std::fs::rename(&next, &to).map_err(failed)?;
    }
    Ok(to)
}

/// Where apps are: everybody's, or the person's own.
fn folders() -> Vec<PathBuf> {
    let own = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
    [Some("/Applications".into()), own]
        .into_iter()
        .flatten()
        .collect()
}

/// Whether the app may go there, in the place of another Envelope if need be.
fn is_free_for(from: &Path, to: &Path) -> bool {
    let Some(folder) = to.parent() else {
        return false;
    };
    if to.exists() {
        let the_same = about(to, NAME).is_some_and(|name| Some(name) == about(from, NAME));
        return the_same && place::may_write(folder) && place::may_write(&to.join("Contents"));
    }
    std::fs::create_dir_all(folder).is_ok() && place::may_write(folder)
}

const NAME: &str = "CFBundleIdentifier";
const VERSION: &str = "CFBundleShortVersionString";

/// What an app says of itself.
fn about(app: &Path, what: &str) -> Option<String> {
    let app = NSBundle::bundleWithPath(&NSString::from_str(app.to_str()?))?;
    let said = app.objectForInfoDictionaryKey(&NSString::from_str(what))?;
    Some(said.downcast::<NSString>().ok()?.to_string())
}
