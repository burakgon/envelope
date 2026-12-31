//! Newer versions of Envelope on Android, where no shop has brought it. They
//! come from GitHub as on a computer (`release.rs`), and Android puts one in
//! the place of this one. The first time it asks the person. Once they have
//! let Envelope do that, a new version comes by itself, while nobody looks.
//!
//! Android lets Envelope on to the network only while somebody looks at it, so
//! that is when it looks for newer versions and fetches them.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use envelope_phone::{Stopped, phone};
use parking_lot::Mutex;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

use super::windows;
use crate::here::Paths;
use crate::release::{self, KEY, Latest, Look, RELEASES, Release, current, is_newer};
use crate::state;

/// The file of a release for phones.
const FILE: &str = "Envelope-Android.apk";
/// Where releases are. Whoever tries this builds it with another place, and
/// with a key of their own.
const PLACE: &str = match option_env!("ENVELOPE_RELEASES") {
    Some(place) => place,
    None => RELEASES,
};
/// From the start to the first look, and from one look to the next.
const FIRST: Duration = Duration::from_secs(5);
const EVERY: Duration = Duration::from_secs(60 * 60);

/// Which Android this is, where Envelope sees to newer versions itself.
static SYSTEM: OnceLock<String> = OnceLock::new();
/// What was found last.
static FOUND: Mutex<Option<Latest>> = Mutex::new(None);
/// When it was looked for, and nothing went wrong with it.
static LOOKED: Mutex<SystemTime> = Mutex::new(UNIX_EPOCH);
/// The version that is here, and waits to take the place of this one.
static READY: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);
/// One is fetched at a time.
static FETCHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Somebody looks at Envelope again, and it is time.
static AGAIN: Notify = Notify::const_new();

/// Whether newer versions can take the place of this one.
pub fn by_itself() -> bool {
    SYSTEM.get().is_some()
}

/// Keeps Envelope up to date from now on, unless the person has turned that
/// off, or a shop does it.
pub fn keep_up(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let may = phone(&app).may_update().await;
        if !may.itself {
            return;
        }
        let _ = SYSTEM.set(may.system.to_string());
        *READY.lock() = waiting();
        tokio::time::sleep(FIRST).await;
        loop {
            if is_wanted(&app) && is_time() && windows::in_front(&app) {
                match look(Look::Now).await {
                    Ok(Some(found)) => {
                        let _ = app.emit("newer-release", comes(&app, found).await);
                    }
                    Ok(None) => {}
                    Err(e) => tracing::info!("nothing is known of newer versions: {e}"),
                }
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = AGAIN.notified() => {}
            }
        }
    });
}

fn is_time() -> bool {
    LOOKED.lock().elapsed().is_ok_and(|since| since >= EVERY)
}

/// Fetches it without having been asked, where that costs the person nothing
/// and Android will not have to ask them.
async fn comes(app: &AppHandle, found: Release) -> Release {
    let may = phone(app).may_update().await;
    if found.installed || !may.quietly || !may.free {
        return found;
    }
    match install(app, false).await {
        Ok(here) => here,
        Err(e) => {
            // As when they have left before it was all there.
            tracing::warn!("the new version did not come: {e}");
            *LOOKED.lock() = UNIX_EPOCH;
            found
        }
    }
}

fn is_wanted(app: &AppHandle) -> bool {
    state::setting(app, "checkUpdates")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// Somebody looks at Envelope now, or not any more: then it is the time for
/// the version that waits.
pub fn front(app: &AppHandle, yes: bool) {
    if !by_itself() {
        return;
    }
    let ready = READY.lock().clone();
    match ready {
        Some((_, file)) if !yes && is_wanted(app) => phone(app).update_later(Some(&file)),
        Some(_) => phone(app).update_later(None),
        None => {}
    }
    if yes && is_time() {
        AGAIN.notify_one();
    }
}

/// The latest version, when it is newer than this one.
pub async fn look(look: Look) -> Result<Option<Release>, String> {
    if let (Look::Now, Some(system)) = (look, SYSTEM.get()) {
        let latest = release::latest(PLACE, Some(system)).await?;
        *FOUND.lock() = latest;
        *LOOKED.lock() = SystemTime::now();
    }
    Ok(told())
}

/// What there is to say of the latest release.
fn told() -> Option<Release> {
    let latest = FOUND.lock().clone()?;
    if !is_newer(&latest.version, current()) {
        return None;
    }
    let installed = matches!(&*READY.lock(), Some((version, _)) if *version == latest.version);
    Some(Release {
        url: format!("{RELEASES}/tag/v{}", latest.version),
        version: latest.version,
        installs: by_itself(),
        installed,
        fetching: !installed && FETCHING.try_lock().is_err(),
        refused: false,
    })
}

/// Fetches the version that was found, to take the place of this one while
/// nobody looks. How far it is goes to the interface. Somebody who `asked` for
/// it has it take that place at once ([`restart`]).
pub async fn install(app: &AppHandle, asked: bool) -> Result<Release, String> {
    let alone = FETCHING.lock().await;
    let found = FOUND.lock().clone();
    let (Some(latest), Some(now)) = (found, told()) else {
        return Err("Envelope is up to date".into());
    };
    if now.installed {
        return Ok(now);
    }
    let file = fetch(app, &latest).await?;
    tracing::info!("Envelope {} is here", latest.version);
    *READY.lock() = Some((latest.version, file));
    drop(alone);
    if !asked && !windows::in_front(app) {
        front(app, false);
    }
    told().ok_or_else(|| "Envelope is up to date".into())
}

/// What was fetched is kept here, by the names of the versions.
fn folder() -> PathBuf {
    Paths::standard().cache.join("newer")
}

/// The version that was fetched before this start and still waits. What is not
/// newer than this one goes.
fn waiting() -> Option<(String, PathBuf)> {
    let mut newest: Option<(String, PathBuf)> = None;
    for file in std::fs::read_dir(folder()).ok()?.flatten() {
        let path = file.path();
        let name = file.file_name().into_string().unwrap_or_default();
        let version = name.strip_suffix(".apk").unwrap_or_default();
        let before = newest.as_ref().map_or(current(), |(version, _)| version);
        if is_newer(version, before) {
            let it = (version.to_owned(), path);
            if let Some((_, older)) = newest.replace(it) {
                let _ = std::fs::remove_file(older);
            }
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
    newest
}

async fn fetch(app: &AppHandle, latest: &Latest) -> Result<PathBuf, String> {
    let folder = folder();
    // Whatever waited there is older.
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(release::not_stored)?;
    let part = folder.join("part");
    let url = format!("{PLACE}/download/v{}/{FILE}", latest.version);
    let progress = |percent| {
        let _ = app.emit("update-progress", percent);
    };
    let out = release::fetch(&part, &url, latest, progress).await?;
    let (latest, file) = (
        latest.clone(),
        folder.join(format!("{}.apk", latest.version)),
    );
    let seen = move || {
        out.sync_all().map_err(release::not_stored)?;
        drop(out);
        take(&part, &file, &latest, KEY)
    };
    tauri::async_runtime::spawn_blocking(seen)
        .await
        .map_err(|e| e.to_string())?
}

/// Has it wait as `file`, when it is what it is said to be.
fn take(part: &Path, file: &Path, latest: &Latest, key: &str) -> Result<PathBuf, String> {
    if let Err(e) = release::check(part, latest, key) {
        let _ = std::fs::remove_file(part);
        return Err(e);
    }
    std::fs::rename(part, file).map_err(release::not_stored)?;
    Ok(file.to_owned())
}

/// Has Android put the version that is here in the place of this one, which
/// ends then. False when the person thought better of it.
pub async fn restart(app: &AppHandle) -> Result<bool, String> {
    let ready = READY.lock().clone();
    let Some((_, file)) = ready else {
        return Err("Envelope is up to date".into());
    };
    match phone(app).update(&file).await {
        Stopped::Cancelled => Ok(false),
        Stopped::Failed(why) => Err(why),
    }
}
