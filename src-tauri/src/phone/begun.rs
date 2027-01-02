//! Android ends an app that nobody looks at, also while its person is at the
//! server's page in the browser. So the sign-in that was begun is kept here:
//! what the browser comes back with starts Envelope again, and finds it. The
//! same where somebody came back before they were done with that page, and then
//! went on with it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use envelope_client::{Begun, Server};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::here::{self, Paths};

/// For how long an answer to it is still taken.
const LASTS: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Deserialize)]
struct Kept {
    server: String,
    /// In seconds since 1970.
    at: u64,
    begun: Begun,
}

/// What the browser came back with when nobody waited for it.
static LATE: Mutex<Option<String>> = Mutex::new(None);

fn file() -> PathBuf {
    Paths::standard().data.join("sign-in.json")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Keeps one that begins now, in the place of the one before.
pub fn keep(server: &Server, begun: Begun) {
    let kept = Kept {
        server: server.as_str().to_owned(),
        at: now(),
        begun,
    };
    let written = serde_json::to_vec(&kept).map_err(std::io::Error::other);
    if let Err(e) = written.and_then(|text| here::write(&file(), &text)) {
        tracing::warn!("a sign-in that is not finished before Envelope ends is lost: {e}");
    }
}

/// Somebody is signed in.
pub fn forget() {
    let _ = std::fs::remove_file(file());
}

/// The one that `link` answers.
fn answered_by(link: &str, file: &Path, now: u64) -> Option<Kept> {
    let text = std::fs::read(file).ok()?;
    let kept: Kept = serde_json::from_slice(&text).ok()?;
    let lasts = now.saturating_sub(kept.at) < LASTS.as_secs();
    (lasts && kept.begun.is_answered_by(link)).then_some(kept)
}

/// The browser came back with `link`, and nobody waits for it: it is for the
/// page to sign in, now or once that is there.
pub fn came_back(app: &AppHandle, link: &str) {
    if answered_by(link, &file(), now()).is_none() {
        return tracing::debug!("a page came back that nobody asked for");
    }
    *LATE.lock() = Some(link.to_owned());
    let _ = app.emit("came-back", ());
}

/// Whether there is something for that page.
pub fn is_back() -> bool {
    LATE.lock().is_some()
}

/// It takes it: where somebody signs in, what was begun, and the answer to it.
pub fn take() -> Option<(Server, Begun, String)> {
    let link = LATE.lock().take()?;
    let kept = answered_by(&link, &file(), now())?;
    Some((Server::parse(&kept.server).ok()?, kept.begun, link))
}
