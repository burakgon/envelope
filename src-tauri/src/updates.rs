//! Newer versions of Envelope. GitHub is asked what the latest release is;
//! nothing about the person or their mail goes out.
//!
//! An AppImage is one file, so Envelope replaces it by itself. What takes its
//! place was signed with the project's key, as the version it is said to be:
//! whoever gets hold of the downloads can neither slip in a program of their
//! own nor an old Envelope with a hole in it. It runs from the next start on.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use minisign_verify::{PublicKey, Signature};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::{appimage, windows};

const RELEASES: &str = "https://github.com/burakgon/envelope/releases";
/// The same name in every release, so that a link to the latest one lasts.
const FILE: &str = "Envelope-x86_64.AppImage";
/// The public half of the key releases are signed with. Whoever makes releases
/// of their own has another.
const KEY: &str = match option_env!("ENVELOPE_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSbhcoj5+8lnFlLY77vkF9oGsiXA9VgvlnmpE1DjNn6isXfTir8xW+Y",
};
const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// What was found is good for this long.
const KEPT: Duration = Duration::from_secs(12 * 60 * 60);
/// No Envelope is larger than this.
const LARGEST: u64 = 400 * 1024 * 1024;
/// A download that brings nothing for this long has broken off.
const STALLED: Duration = Duration::from_secs(60);

/// A version newer than the one that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// Without the `v`: `0.5.0`.
    pub version: String,
    /// Its page, with the notes and the download.
    pub url: String,
    /// Envelope can put it in the place of this one ([`install`]).
    pub installs: bool,
    /// It is there, and runs from the next start on.
    pub installed: bool,
}

/// What a release says of itself (`latest.json`, made in
/// .github/workflows/release.yml).
#[derive(Debug, Clone, Deserialize)]
struct Latest {
    version: String,
    size: u64,
    /// minisign's, as its tools write it.
    signature: String,
}

/// How to answer for the latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Ask GitHub now (the person asked).
    Now,
    /// What was found within the last half day, else ask: a main window made
    /// anew looks as it starts, which needs no new answer.
    Kept,
    /// Only what was found, without asking.
    Known,
}

/// What was found, and when.
static FOUND: Mutex<Option<(Instant, Option<Latest>)>> = Mutex::new(None);
/// The version that took this one's place in the file.
static INSTALLED: Mutex<Option<String>> = Mutex::new(None);
/// One is fetched at a time.
static FETCHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Where releases are. Another place is for tests: whatever comes from there
/// has to be signed all the same.
fn releases() -> String {
    std::env::var("ENVELOPE_RELEASES").unwrap_or_else(|_| RELEASES.into())
}

/// The latest version, when it is newer than this one.
pub async fn look(look: Look) -> Result<Option<Release>, String> {
    let known = FOUND.lock().clone();
    match (known, look) {
        (None, Look::Known) => return Ok(told(None)),
        (Some((_, latest)), Look::Known) => return Ok(told(latest)),
        (Some((at, latest)), Look::Kept) if at.elapsed() < KEPT => return Ok(told(latest)),
        _ => {}
    }
    let latest = latest(&releases()).await?;
    *FOUND.lock() = Some((Instant::now(), latest.clone()));
    Ok(told(latest))
}

/// What there is to say of the latest release.
fn told(latest: Option<Latest>) -> Option<Release> {
    let installed = INSTALLED.lock().clone();
    let newest = installed.as_deref().unwrap_or(CURRENT);
    let release = |version: String, installs, installed| Release {
        url: format!("{RELEASES}/tag/v{version}"),
        version,
        installs,
        installed,
    };
    match latest {
        Some(latest) if is_newer(&latest.version, newest) => {
            Some(release(latest.version, place().is_some(), false))
        }
        _ => installed.map(|version| release(version, true, true)),
    }
}

async fn latest(releases: &str) -> Result<Option<Latest>, String> {
    let answer = http()?
        .get(format!("{releases}/latest/download/latest.json"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(shown)?;
    // Releases from before there were AppImages that replace themselves.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let answer = answer.error_for_status().map_err(shown)?;
    let text = envelope_net::read_limited(answer, 64 * 1024)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&text)
        .map(Some)
        .map_err(|e| format!("GitHub's answer makes no sense: {e}"))
}

fn http() -> Result<reqwest::Client, String> {
    envelope_net::http()
        .user_agent(concat!("Envelope/", env!("CARGO_PKG_VERSION")))
        .read_timeout(STALLED)
        .build()
        .map_err(shown)
}

/// Without the address, which is long and says nothing.
fn shown(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut last: &dyn std::error::Error = &e;
    while let Some(cause) = last.source() {
        last = cause;
    }
    last.to_string()
}

/// The file to replace: where Envelope is an AppImage in a folder it may
/// write to.
fn place() -> Option<PathBuf> {
    let file = appimage::file()?;
    let probe = file.with_file_name(format!(".envelope-{}", std::process::id()));
    File::create(&probe).ok()?;
    let _ = std::fs::remove_file(probe);
    Some(file)
}

/// Whether newer versions can take the place of this one.
pub fn by_itself() -> bool {
    place().is_some()
}

/// Whether the person pays for what goes over the connection, as with a
/// phone's.
async fn is_metered() -> bool {
    use gtk::gio::prelude::NetworkMonitorExt;
    // Asking takes a word with the network's manager.
    let ask = || gtk::gio::NetworkMonitor::default().is_network_metered();
    tauri::async_runtime::spawn_blocking(ask)
        .await
        .unwrap_or(false)
}

/// Puts the version that was found in the place of this one. A download that
/// nobody `asked` for waits for a connection that costs nothing.
pub async fn install(asked: bool) -> Result<Release, String> {
    let _alone = FETCHING.lock().await;
    let latest = FOUND.lock().clone().and_then(|(_, latest)| latest);
    let waits = told(latest.clone()).ok_or("Envelope is up to date")?;
    let (Some(latest), false) = (latest, waits.installed) else {
        return Ok(waits);
    };
    if !asked && is_metered().await {
        return Ok(waits);
    }
    let file = place().ok_or("Envelope cannot replace itself here")?;
    let url = format!("{}/download/v{}/{FILE}", releases(), latest.version);
    replace(&file, &url, &latest, KEY).await?;
    tracing::info!("Envelope {} runs from the next start on", latest.version);
    *INSTALLED.lock() = Some(latest.version.clone());
    Ok(told(Some(latest)).expect("one is installed"))
}

/// A download, which goes unless it is needed.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Fetches what is at `url` beside `file`, and puts it there when it is what
/// `latest` says. Until then the file stays as it is, and so it does when the
/// computer stops in the middle.
async fn replace(file: &Path, url: &str, latest: &Latest, key: &str) -> Result<(), String> {
    if latest.size > LARGEST {
        return Err("the new version is too large to be one".into());
    }
    let failed = |e: io::Error| format!("the new version could not be stored: {e}");
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    // One from a computer that stopped meanwhile is written over.
    let part = Part(file.with_file_name(format!(".{name}.next")));
    let mut out = File::create(&part.0).map_err(failed)?;
    let mut answer = http()?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(shown)?;
    let mut size = 0;
    while let Some(bytes) = answer.chunk().await.map_err(shown)? {
        size += bytes.len() as u64;
        if size > latest.size {
            break;
        }
        // Short, and written behind by the system.
        out.write_all(&bytes).map_err(failed)?;
    }
    if size != latest.size {
        return Err("the new version did not come as it was announced".into());
    }
    let (file, latest, key) = (file.to_owned(), latest.clone(), key.to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        out.sync_all().map_err(failed)?;
        drop(out);
        check(&part.0, &latest, &key)?;
        let as_before = std::fs::metadata(&file).map_err(failed)?.permissions();
        std::fs::set_permissions(&part.0, as_before).map_err(failed)?;
        std::fs::rename(&part.0, &file).map_err(failed)?;
        // The name is on the disk only then.
        if let Some(dir) = file.parent().and_then(|dir| File::open(dir).ok()) {
            let _ = dir.sync_all();
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether the file is the version it is said to be, by our word.
fn check(file: &Path, latest: &Latest, key: &str) -> Result<(), String> {
    let wrong = |_| "the new version is not signed by Envelope's makers".to_owned();
    let key = PublicKey::from_base64(key).map_err(wrong)?;
    let signature = Signature::decode(&latest.signature).map_err(wrong)?;
    let mut verifier = key.verify_stream(&signature).map_err(wrong)?;
    let mut data = File::open(file).map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match data.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => verifier.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    verifier.finalize().map_err(wrong)?;
    // The signature is over this line too (`tauri signer sign --app-version`).
    let version = format!("version:{}", latest.version);
    let named = signature
        .trusted_comment()
        .split('\t')
        .any(|w| w == version);
    if !named {
        return Err("what was signed is another version of Envelope".into());
    }
    Ok(())
}

/// Ends Envelope as quitting does, and starts it from its file again.
pub fn restart(app: &AppHandle) {
    AGAIN.store(true, Ordering::SeqCst);
    windows::quit(app);
}

/// Called as Envelope ends.
pub fn start_again() {
    if !AGAIN.load(Ordering::SeqCst) {
        return;
    }
    let Some(file) = appimage::file().or_else(|| std::env::current_exe().ok()) else {
        return;
    };
    // Else it would find this one, and leave it to it.
    tauri::async_runtime::block_on(crate::single_instance::step_down());
    let mut next = std::process::Command::new(&file);
    crate::desktop::outside(&mut next);
    if let Err(e) = next.spawn() {
        tracing::error!("{} does not start: {e}", file.display());
    }
}

/// Whether version `a` comes after `b` (`major.minor.patch`; a missing part
/// counts as 0, and anything after a `-` or `+` is ignored).
fn is_newer(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> Option<[u64; 3]> {
        let core = v.trim().trim_start_matches('v').split(['-', '+']).next()?;
        let mut out = [0; 3];
        for (i, p) in core.split('.').enumerate() {
            *out.get_mut(i)? = p.parse().ok()?;
        }
        Some(out)
    }
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests;
