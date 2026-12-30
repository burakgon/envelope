//! Launch Services find the app for a link or a file, and the Finder shows
//! where a file is.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSBundle, NSError, NSFileManager, NSString, NSURL};
use tauri::AppHandle;

fn address(url: &url::Url) -> Result<Retained<NSURL>, String> {
    // A phone number may have spaces.
    let text = url.as_str().replace(' ', "%20");
    NSURL::URLWithString(&NSString::from_str(&text)).ok_or_else(|| format!("Not an address: {url}"))
}

/// Shows a file selected in its folder.
pub async fn show_in_folder(file: url::Url) -> Result<(), String> {
    let there = file.to_file_path().is_ok_and(|path| path.exists());
    if !there {
        return Err("it is not there any more".into());
    }
    let files = NSArray::from_retained_slice(&[address(&file)?]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&files);
    Ok(())
}

/// Starts the default app for an address. Where there is none, macOS asks
/// which one to take.
pub fn launch(_: &AppHandle, url: url::Url) -> Result<(), String> {
    let (tell, told) = mpsc::channel();
    let done = RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: an error, or null.
        let error = unsafe { error.as_ref() };
        let _ = tell.send(error.map(|e| e.localizedDescription().to_string()));
    });
    NSWorkspace::sharedWorkspace().openURL_configuration_completionHandler(
        &*address(&url)?,
        &NSWorkspaceOpenConfiguration::configuration(),
        Some(&done),
    );
    match told.recv_timeout(Duration::from_secs(10)) {
        Ok(Some(error)) => Err(error),
        // It may be waiting for the person: something from a letter is only
        // opened once they have said so.
        Ok(None) | Err(RecvTimeoutError::Timeout) => Ok(()),
        Err(RecvTimeoutError::Disconnected) => Err("macOS did not answer".into()),
    }
}

const MAIL: &str = "mailto";

/// Which app links to addresses open in. Only the apps themselves can ask for
/// that here: the system has no setting for it.
#[derive(serde::Serialize)]
pub struct MailLinks {
    ours: bool,
    /// The name of the app, when it is another one.
    app: Option<String>,
}

#[tauri::command]
pub async fn mail_links_get() -> MailLinks {
    let link = NSURL::URLWithString(&NSString::from_str(&format!("{MAIL}:")));
    let app =
        link.and_then(|link| NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&link));
    let which = app
        .as_ref()
        .and_then(|app| NSBundle::bundleWithURL(app)?.bundleIdentifier());
    if which.is_some_and(|which| which.to_string() == crate::here::ID) {
        return MailLinks {
            ours: true,
            app: None,
        };
    }
    let name = app.and_then(|app| app.path()).map(|path| {
        let name = NSFileManager::defaultManager().displayNameAtPath(&path);
        name.to_string().trim_end_matches(".app").to_owned()
    });
    MailLinks {
        ours: false,
        app: name,
    }
}

/// Has them open in Envelope. macOS asks the person, who may say no.
#[tauri::command]
pub async fn mail_links_take() -> Result<(), String> {
    let (tell, told) = tokio::sync::oneshot::channel();
    let tell = std::sync::Mutex::new(Some(tell));
    {
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: an error, or null.
            let error = unsafe { error.as_ref() };
            if let Some(tell) = tell.lock().ok().and_then(|mut tell| tell.take()) {
                let _ = tell.send(error.map(|e| e.localizedDescription().to_string()));
            }
        });
        NSWorkspace::sharedWorkspace()
            .setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
                &NSBundle::mainBundle().bundleURL(),
                &NSString::from_str(MAIL),
                Some(&done),
            );
    }
    match told.await {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err("macOS did not answer".into()),
    }
}

/// Has a program start as if Envelope had not started it. What launchd started
/// takes everything of its group with it as it ends.
pub fn outside(command: &mut Command) {
    command.process_group(0);
}

/// Has the next Envelope start as the Finder starts it, with nothing to read.
pub fn as_launched(command: &mut Command, _: Option<&str>) {
    command.stdin(Stdio::null());
}
