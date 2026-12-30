//! Newer versions of Envelope. GitHub is asked what the latest release is;
//! nothing about the person or their mail goes out.
//!
//! An AppImage is one file, and an app for macOS one folder, so Envelope
//! replaces itself. What takes its place was signed with the project's key, as
//! the version it is said to be: whoever gets hold of the downloads can neither
//! slip in a program of their own nor an old Envelope with a hole in it.
//!
//! It runs from the next start on, and that comes by itself when nobody would
//! notice: while Envelope is in the tray, or is what the person has left the
//! computer with (`linux/away.rs`, `mac/away.rs`). Until it has shown that it
//! runs, the one before is kept (`trial.rs`).

#[cfg(any(target_os = "macos", test))]
mod bundle;
mod trial;

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use minisign_verify::{PublicKey, Signature};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter};

use self::trial::Trials;
#[cfg(target_os = "macos")]
pub use self::trial::beside;
use crate::system::{self, away, place as here};
use crate::{main_window, notify, state, tray, windows};

const RELEASES: &str = "https://github.com/burakgon/envelope/releases";
/// The public half of the key releases are signed with. Whoever makes releases
/// of their own has another.
const KEY: &str = match option_env!("ENVELOPE_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSbhcoj5+8lnFlLY77vkF9oGsiXA9VgvlnmpE1DjNn6isXfTir8xW+Y",
};
/// No Envelope is larger than this.
const LARGEST: u64 = 400 * 1024 * 1024;
/// A download that brings nothing for this long has broken off.
const STALLED: Duration = Duration::from_secs(60);
/// A version runs once its interface has been there for this long. By then the
/// graphics card has shown whether it works, too (`drawing.rs`).
const RUNS_AFTER: Duration = Duration::from_secs(10);
/// How long the one that starts the next is there to help it.
const WATCHED: Duration = Duration::from_secs(120);
/// Whoever clicks a notification wants the Envelope that has shown it.
const SILENT: Duration = Duration::from_secs(10 * 60);

/// This version. The compiler puts it nowhere else, as a test makes newer
/// versions by writing another number over it (scripts/update-e2e.mjs).
fn current() -> &'static str {
    std::hint::black_box(env!("CARGO_PKG_VERSION"))
}

/// How the time goes by.
struct Pace {
    /// From the start to the first look, and from one look to the next.
    first: Duration,
    every: Duration,
    /// How often it is seen whether a version that waits can take over.
    again: Duration,
    /// When nobody has touched the computer for so long, nobody is there.
    away: Duration,
}

const PACE: Pace = Pace {
    first: Duration::from_secs(20),
    every: Duration::from_secs(60 * 60),
    again: Duration::from_secs(60),
    away: Duration::from_secs(30 * 60),
};
const PACE_OF_TESTS: Pace = Pace {
    first: Duration::from_secs(2),
    every: Duration::from_secs(3),
    again: Duration::from_secs(1),
    away: Duration::from_secs(4),
};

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
    /// It is on its way.
    pub fetching: bool,
    /// It was here, and did not run on this computer.
    pub refused: bool,
}

/// The latest release, and the file of it for this system.
#[derive(Debug, Clone)]
struct Latest {
    version: String,
    size: u64,
    /// minisign's, as its tools write it.
    signature: String,
}

/// What a release says of itself (`latest.json`, made in
/// .github/workflows/release.yml).
#[derive(Debug, Deserialize)]
struct Said {
    version: String,
    /// The AppImage. It has no name of its own: Envelopes up to 0.10 look for
    /// it here.
    #[serde(flatten)]
    appimage: Option<Signed>,
    macos: Option<Signed>,
}

/// One of its files.
#[derive(Debug, Deserialize)]
struct Signed {
    size: u64,
    signature: String,
    /// The oldest version of the system that it runs on.
    needs: Option<String>,
}

impl Said {
    /// What there is for a system: nothing, too, where this computer's is
    /// older than the file needs.
    fn of(self, mac: bool, system: Option<&str>) -> Option<Latest> {
        let file = if mac { self.macos } else { self.appimage }?;
        let older = |needs: &str| system.is_some_and(|system| is_newer(needs, system));
        if file.needs.as_deref().is_some_and(older) {
            tracing::info!("Envelope {} needs a newer system", self.version);
            return None;
        }
        Some(Latest {
            version: self.version,
            size: file.size,
            signature: file.signature,
        })
    }
}

/// How to answer for the latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Ask GitHub now.
    Now,
    /// Only what was found, without asking.
    Known,
}

/// What was found last.
static FOUND: Mutex<Option<Latest>> = Mutex::new(None);
/// The version that took this one's place in the file.
static INSTALLED: Mutex<Option<String>> = Mutex::new(None);
/// One is fetched at a time.
static FETCHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// How the next Envelope starts, once this one has ended.
static AGAIN: Mutex<Option<main_window::Next>> = Mutex::new(None);
/// The interface of this version has loaded.
static LOADED: AtomicBool = AtomicBool::new(false);
/// The screen is locked, and was when Envelope was in front.
static BEHIND_LOCK: AtomicBool = AtomicBool::new(false);

/// Where releases are, and how the time goes by. Another place is for tests:
/// whatever comes from there has to be signed all the same.
fn releases() -> (String, Pace) {
    match std::env::var("ENVELOPE_RELEASES") {
        Ok(place) => (place, PACE_OF_TESTS),
        Err(_) => (RELEASES.into(), PACE),
    }
}

/// Keeps Envelope up to date from now on, unless the person has turned that
/// off: newer versions are looked for and fetched, and take over.
pub fn keep_up(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (_, pace) = releases();
        tokio::time::sleep(pace.first).await;
        loop {
            if is_wanted(&app) {
                match look(Look::Now).await {
                    Ok(found) => {
                        if found.is_some_and(|r| r.installs && !r.installed && !r.refused)
                            && let Err(e) = install(&app, false).await
                        {
                            tracing::warn!("the new version did not come: {e}");
                        }
                        let _ = app.emit("newer-release", told(FOUND.lock().clone()));
                    }
                    Err(e) => tracing::debug!("nothing is known of newer versions: {e}"),
                }
            }
            tokio::time::sleep(pace.every).await;
        }
    });
}

fn is_wanted(app: &AppHandle) -> bool {
    state::setting(app, "checkUpdates")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// The focus came to a window of Envelope, or left it.
pub fn focus_changed(focused: bool) {
    static CHANGES: AtomicU32 = AtomicU32::new(0);
    let change = CHANGES.fetch_add(1, Ordering::Relaxed) + 1;
    BEHIND_LOCK.store(false, Ordering::Relaxed);
    if focused {
        return;
    }
    tauri::async_runtime::spawn(async move {
        if away::is_being_locked().await && CHANGES.load(Ordering::Relaxed) == change {
            BEHIND_LOCK.store(true, Ordering::Relaxed);
        }
    });
}

/// Starts the version that waits when nobody would notice. A window that comes
/// takes the focus, and has no place but the one that the desktop gives it. So
/// one that the person sees goes by itself only when it is in front and they
/// are not there: they find it as they left it.
async fn take_over(app: AppHandle) {
    // In the tray, with nothing on screen that leads to this one.
    let unseen =
        || main_window::is_gone() && windows::others(&app).is_empty() && notify::silent_for(SILENT);
    let (_, pace) = releases();
    loop {
        let mut idle = std::pin::pin!(away::for_long(pace.away));
        let left = loop {
            tokio::select! {
                () = &mut idle => break windows::in_front(&app),
                () = tokio::time::sleep(pace.again) => {
                    if unseen() && is_wanted(&app) {
                        tracing::info!("the new version takes over, as nobody looks");
                        return restart(&app, None);
                    }
                    if BEHIND_LOCK.load(Ordering::Relaxed) {
                        break true;
                    }
                }
            }
        };
        // The interface knows whether something would be lost, and restarts.
        if left && is_wanted(&app) && windows::others(&app).is_empty() && notify::silent_for(SILENT)
        {
            tracing::info!("the new version could take over, as nobody is here");
            let _ = app.emit_to("main", "restart-asked", ());
        }
    }
}

/// The latest version, when it is newer than this one.
pub async fn look(look: Look) -> Result<Option<Release>, String> {
    if look == Look::Known {
        return Ok(told(FOUND.lock().clone()));
    }
    let latest = latest(&releases().0).await?;
    FOUND.lock().clone_from(&latest);
    Ok(told(latest))
}

/// What there is to say of the latest release.
fn told(latest: Option<Latest>) -> Option<Release> {
    let installed = INSTALLED.lock().clone();
    let newest = installed.as_deref().unwrap_or(current());
    let release = |version: String, installs, installed| Release {
        url: format!("{RELEASES}/tag/v{version}"),
        installs,
        installed,
        fetching: !installed && FETCHING.try_lock().is_err(),
        refused: Trials::standard().refused().as_ref() == Some(&version),
        version,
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
    let said: Said = serde_json::from_slice(&text)
        .map_err(|e| format!("GitHub's answer makes no sense: {e}"))?;
    Ok(said.of(cfg!(target_os = "macos"), here::system().as_deref()))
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

/// The file to replace: where Envelope is one, in a folder it may write to.
fn place() -> Option<PathBuf> {
    let file = here::to_replace()?;
    let probe = file.with_file_name(format!(".envelope-{}", std::process::id()));
    File::create(&probe).ok()?;
    let _ = std::fs::remove_file(probe);
    Some(file)
}

/// Whether newer versions can take the place of this one.
pub fn by_itself() -> bool {
    place().is_some()
}

/// Puts the version that was found in the place of this one. A download that
/// nobody `asked` for waits for a connection that costs nothing. How far it is
/// goes to the interface.
pub async fn install(app: &AppHandle, asked: bool) -> Result<Release, String> {
    static TAKES_OVER: AtomicBool = AtomicBool::new(false);
    let alone = FETCHING.lock().await;
    let latest = FOUND.lock().clone();
    let waits = |latest| {
        let waits = told(latest).ok_or("Envelope is up to date")?;
        Ok(Release {
            fetching: false,
            ..waits
        })
    };
    let (
        Some(latest),
        Release {
            installed: false, ..
        },
    ) = (latest.clone(), waits(latest)?)
    else {
        return waits(FOUND.lock().clone());
    };
    if !asked && away::is_metered().await {
        return waits(Some(latest));
    }
    let file = place().ok_or("Envelope cannot replace itself here")?;
    let url = format!(
        "{}/download/v{}/{}",
        releases().0,
        latest.version,
        here::FILE
    );
    let part = fetch(&file, &url, &latest, KEY, |percent| {
        let _ = app.emit("update-progress", percent);
    })
    .await?;
    part.says_its_version(&latest.version).await?;
    Trials::standard().begin(&file, &latest.version);
    part.take_place(file).await?;
    tracing::info!("Envelope {} runs from the next start on", latest.version);
    *INSTALLED.lock() = Some(latest.version.clone());
    drop(alone);
    if !TAKES_OVER.swap(true, Ordering::Relaxed) {
        tauri::async_runtime::spawn(take_over(app.clone()));
    }
    waits(Some(latest))
}

/// A new version beside the old one, which goes unless it takes its place.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = trial::remove(&self.0);
    }
}

/// What is started to have Envelope run, of the file it is or of the folder.
fn program(file: &Path) -> PathBuf {
    match file.is_dir() {
        true => file.join("Contents/MacOS/envelope"),
        false => file.to_owned(),
    }
}

fn not_stored(e: io::Error) -> String {
    format!("the new version could not be stored: {e}")
}

/// Fetches what is at `url` to beside `file`, when it is what `latest` says.
async fn fetch(
    file: &Path,
    url: &str,
    latest: &Latest,
    key: &str,
    progress: impl Fn(u64),
) -> Result<Part, String> {
    if latest.size > LARGEST {
        return Err("the new version is too large to be one".into());
    }
    // One from a computer that stopped meanwhile is written over.
    let part = Part(trial::beside(
        file,
        if file.is_dir() { "part" } else { "next" },
    ));
    let mut out = File::create(&part.0).map_err(not_stored)?;
    let mut answer = http()?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(shown)?;
    let (mut size, mut percent) = (0, 0);
    progress(percent);
    while let Some(bytes) = answer.chunk().await.map_err(shown)? {
        size += bytes.len() as u64;
        if size > latest.size {
            break;
        }
        // Short, and written behind by the system.
        out.write_all(&bytes).map_err(not_stored)?;
        let now = size * 100 / latest.size;
        if now > percent {
            percent = now;
            progress(percent);
        }
    }
    if size != latest.size {
        return Err("the new version did not come as it was announced".into());
    }
    let (file, latest, key) = (file.to_owned(), latest.clone(), key.to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        out.sync_all().map_err(not_stored)?;
        drop(out);
        check(&part.0, &latest, &key)?;
        #[cfg(any(target_os = "macos", test))]
        if file.is_dir() {
            let next = Part(trial::beside(&file, "next"));
            bundle::unpack(&part.0, &next.0).map_err(not_stored)?;
            here::is_ours(&next.0);
            return Ok(next);
        }
        let as_before = std::fs::metadata(file).map_err(not_stored)?.permissions();
        std::fs::set_permissions(&part.0, as_before).map_err(not_stored)?;
        Ok(part)
    })
    .await
    .map_err(|e| e.to_string())?
}

impl Part {
    /// Has it say what it is. One that cannot do even that (something of the
    /// computer is too old for it) would not start here.
    async fn says_its_version(&self, version: &str) -> Result<(), String> {
        let mut ask = std::process::Command::new(program(&self.0));
        system::desktop::outside(&mut ask);
        ask.arg("--version").stdin(std::process::Stdio::null());
        let mut ask = tokio::process::Command::from(ask);
        let answer = tokio::time::timeout(STALLED, ask.kill_on_drop(true).output()).await;
        let said = match answer {
            Ok(Ok(said)) => said,
            Ok(Err(e)) => return Err(format!("the new version does not start here: {e}")),
            Err(_) => return Err("the new version does not start here".into()),
        };
        // The runtime of an AppImage may have something to say, too.
        let answer = format!("Envelope {version}");
        if String::from_utf8_lossy(&said.stdout)
            .lines()
            .any(|line| line.trim() == answer)
        {
            return Ok(());
        }
        let why = String::from_utf8_lossy(&said.stderr);
        let why = why.lines().rfind(|line| !line.trim().is_empty());
        Err(format!(
            "the new version does not start here: {}",
            why.unwrap_or("it does not say what it is")
        ))
    }

    /// Puts it in the place of `file`, at once: until then the file stays as
    /// it is, also when the computer stops in the middle.
    async fn take_place(self, file: PathBuf) -> Result<(), String> {
        tauri::async_runtime::spawn_blocking(move || {
            trial::replace(&self.0, &file).map_err(not_stored)?;
            // The name is on the disk only then.
            if let Some(dir) = file.parent().and_then(|dir| File::open(dir).ok()) {
                let _ = dir.sync_all();
            }
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }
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

/// Ends Envelope as quitting does, and starts it from its file again. The next
/// one shows what this one does: `view`, as its interface knows it, or what
/// the main window showed when it was let go of.
pub fn restart(app: &AppHandle, view: Option<Value>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        windows::close_others(&app).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            *AGAIN.lock() = Some(main_window::leave(&handle, view));
            tray::hide(&handle);
            handle.exit(0);
        });
    });
}

/// Called as Envelope ends. Somebody stays until the next has shown that it
/// runs, as there may be nobody to start it a second time.
pub fn start_again() {
    let Some(next) = AGAIN.lock().take() else {
        return;
    };
    let Some(file) = here::file().or_else(|| std::env::current_exe().ok()) else {
        return;
    };
    // Else it would find this one, and leave it to it.
    tauri::async_runtime::block_on(system::instance::step_down());
    system::makes_room();
    #[cfg(target_os = "macos")]
    if Trials::standard().is_on() && watcher::begin(&file, &next) {
        return;
    }
    see_to_it(&file, &next);
}

/// Starts the next Envelope, once more if need be, and at last the one before.
fn see_to_it(file: &Path, next: &main_window::Next) {
    let trials = Trials::standard();
    for _ in 0..trial::STARTS {
        match begin(file, next) {
            Ok(it) => {
                if !ended_badly(it, &trials) {
                    return;
                }
            }
            Err(e) => {
                tracing::error!("{} does not start: {e}", file.display());
                break;
            }
        }
    }
    if let Some(before) = trials.go_back()
        && let Err(e) = begin(&before, next)
    {
        tracing::error!("{} does not start: {e}", before.display());
    }
}

/// On a Mac an app is in the way for as long as its process is there: with its
/// icons, and as the one that a click in the Dock goes to. So the program of
/// the version before stays in a process of its own, which is no app.
#[cfg(target_os = "macos")]
pub mod watcher {
    use super::{Path, PathBuf, main_window, program, see_to_it, system, trial};

    const SAYS: &str = "--sees-to-the-next";

    pub(super) fn begin(file: &Path, next: &main_window::Next) -> bool {
        let before = program(&trial::beside(file, "before"));
        let mut command = std::process::Command::new(before);
        system::desktop::outside(&mut command);
        system::desktop::as_launched(&mut command, None);
        command.arg(SAYS).arg(file);
        if !next.shown {
            command.arg("--minimized");
        }
        command
            .spawn()
            .inspect_err(|e| tracing::warn!("nobody sees to the new version: {e}"))
            .is_ok()
    }

    /// Whether this process is there for that alone; then it has done it.
    pub fn is_it() -> bool {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_none_or(|arg| arg != SAYS) {
            return false;
        }
        if let Some(file) = args.next().map(PathBuf::from) {
            let next = main_window::Next {
                shown: args.all(|arg| arg != "--minimized"),
                token: None,
            };
            see_to_it(&file, &next);
        }
        true
    }
}

fn begin(file: &Path, next: &main_window::Next) -> io::Result<std::process::Child> {
    let mut command = std::process::Command::new(program(file));
    system::desktop::outside(&mut command);
    if !next.shown {
        command.arg("--minimized");
    }
    system::desktop::as_launched(&mut command, next.token.as_deref());
    command.spawn()
}

/// Whether a version on trial ends before it has shown that it runs. One that
/// the person quits has not failed.
fn ended_badly(mut it: std::process::Child, trials: &Trials) -> bool {
    let since = Instant::now();
    while trials.is_on() && since.elapsed() < WATCHED {
        match it.try_wait() {
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Ok(Some(status)) => {
                tracing::warn!("the new version has ended: {status}");
                return !status.success();
            }
            Err(_) => return false,
        }
    }
    false
}

/// Called as Envelope starts. A version that was started before and never came
/// to run makes place for the one before and starts it: then this one ends.
pub fn makes_place() -> bool {
    if here::file().is_none() {
        return false;
    }
    let Some(before) = Trials::standard().started(current()) else {
        return false;
    };
    tauri::async_runtime::block_on(system::instance::step_down());
    let mut command = std::process::Command::new(program(&before));
    system::desktop::outside(&mut command);
    match command.args(std::env::args_os().skip(1)).spawn() {
        Ok(_) => true,
        Err(e) => {
            tracing::error!("{} does not start: {e}", before.display());
            false
        }
    }
}

/// Whether this version has yet to show that it runs here, with a window.
pub fn on_trial() -> bool {
    Trials::standard().is_on()
}

/// The interface has loaded: this version runs here, unless it ends right
/// after.
pub fn loaded() {
    if !LOADED.swap(true, Ordering::Relaxed) {
        tauri::async_runtime::spawn(async {
            tokio::time::sleep(RUNS_AFTER).await;
            runs();
        });
    }
}

/// Nothing has gone wrong: some time has passed, or Envelope is being quit.
pub fn runs() {
    if LOADED.load(Ordering::Relaxed) {
        Trials::standard().works(current());
    }
}

/// Whether version `a` comes after `b` (`major.minor.patch`; a missing part
/// counts as 0, and anything after a `-` or `+` is ignored).
pub fn is_newer(a: &str, b: &str) -> bool {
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
