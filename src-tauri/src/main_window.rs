//! The main window comes and goes. Envelope can run in the tray all day, and a
//! hidden window costs as much memory as one on screen: its web view keeps the
//! interface, its lists and the pictures of the mail read. So a window hidden
//! for a while is let go of, once its interface says nothing would be lost,
//! and made anew when it is asked for: from the tray, a notification or another
//! launch. Started at login, Envelope makes none until then.
//!
//! What the window is asked to do while it is being made (a `mailto:` link, a
//! conversation to open) waits for its interface, which takes it with
//! `app_ready`; so does what it showed when it was let go of (`main_restored`).
//! Everything here runs on the main thread, where windows come and go (`show`
//! and `deliver` go there from any thread), so that a window is never let go
//! of between being asked for and being shown.

use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

const LABEL: &str = "main";
/// How long the window stays hidden before it is let go of. Coming back
/// sooner finds it as it was, at once.
const RELEASE_AFTER: Duration = Duration::from_secs(5 * 60);
/// How soon to ask again when the interface had something under way.
const ASK_AGAIN: Duration = Duration::from_secs(60);
/// How long the interface may take to load before a window asked for shows as
/// it is (an error, or nothing), so that it can at least be seen and closed.
const LOAD_WAIT: Duration = Duration::from_secs(15);

/// `RELEASE_AFTER`, or in a debug build the seconds of `ENVELOPE_RELEASE_AFTER`
/// (for tests, which also ask again as soon).
fn release_after() -> (Duration, Duration) {
    #[cfg(debug_assertions)]
    if let Some(secs) = std::env::var("ENVELOPE_RELEASE_AFTER")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        return (Duration::from_secs(secs), Duration::from_secs(secs));
    }
    (RELEASE_AFTER, ASK_AGAIN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// None made yet (started in the tray), or let go of.
    Absent,
    /// Made; its interface is loading.
    Loading,
    /// Its interface has loaded.
    Ready,
    /// Let go of; on its way out.
    Releasing,
    /// Closed by the person: Envelope ends with it.
    Closed,
}

/// Something for the interface to do once it has loaded: what it would have
/// heard as the event `event`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pending {
    pub event: &'static str,
    pub payload: serde_json::Value,
}

struct Main {
    phase: Phase,
    /// To show once the interface has loaded, with the activation token of the
    /// launch that asked, if any.
    show: Option<Option<String>>,
    pending: Vec<Pending>,
    /// What the window showed when it was let go of, for the next one.
    view: Option<serde_json::Value>,
    /// Counts the times the window was hidden, shown or let go of: a release
    /// asked for before then is not acted on.
    hidings: u64,
    /// Counts the windows made, to tell whose load is late.
    loads: u64,
    /// The interface of the window being made did not load in time.
    late: bool,
}

/// What an Envelope leaves to the one that starts in its place
/// (`again.json`).
#[derive(Serialize, Deserialize)]
struct Left {
    /// What the main window showed.
    view: Option<serde_json::Value>,
}

impl Left {
    fn file() -> std::path::PathBuf {
        crate::here::Paths::standard().data.join("again.json")
    }

    /// Once.
    fn take() -> Option<Left> {
        let text = std::fs::read(Left::file()).ok()?;
        let _ = std::fs::remove_file(Left::file());
        serde_json::from_slice(&text).ok()
    }
}

/// How the Envelope that comes after this one starts.
pub struct Next {
    /// With its main window, not in the tray.
    pub shown: bool,
    /// Lets the window take the focus.
    pub token: Option<String>,
}

static MAIN: Mutex<Main> = Mutex::new(Main {
    phase: Phase::Absent,
    show: None,
    pending: Vec::new(),
    view: None,
    hidings: 0,
    loads: 0,
    late: false,
});

/// Makes the main window as Envelope starts, shown once its interface has
/// loaded; started in the tray (`in_tray`), none, unless this version has yet
/// to show that it runs, or the texts of the tray menu and the notifications
/// are not its own yet (both after an update): then one is made hidden, and let
/// go of like any hidden window.
pub fn start(app: &AppHandle, in_tray: bool) -> tauri::Result<()> {
    if let Some(left) = Left::take() {
        MAIN.lock().view = left.view;
    }
    if !in_tray {
        MAIN.lock().show = Some(None);
    } else if crate::strings::known() && !crate::updates::on_trial() {
        return Ok(());
    }
    make(app)
}

/// Shows the main window, made first if there is none. `token` is the
/// activation token of a launch, with which the compositor lets the window
/// take the focus.
pub fn show(app: &AppHandle, token: Option<String>) {
    let handle = app.clone();
    // At once on the main thread.
    let _ = app.run_on_main_thread(move || show_now(&handle, token));
}

fn show_now(app: &AppHandle, token: Option<String>) {
    let (phase, late) = {
        let mut main = MAIN.lock();
        if main.phase == Phase::Ready {
            main.hidings += 1;
        } else if token.is_some() || main.show.is_none() {
            main.show = Some(token.clone());
        }
        (main.phase, main.late)
    };
    match phase {
        Phase::Ready => present(app, token.as_deref()),
        Phase::Loading if late => present(app, token.as_deref()),
        Phase::Absent | Phase::Closed => {
            if let Err(e) = make(app) {
                tracing::warn!("could not make the main window: {e}");
            }
        }
        // It shows once loaded, or is made anew once gone.
        Phase::Loading | Phase::Releasing => {}
    }
}

/// Hands the interface of the main window something to do (what it hears as
/// `event`), and shows the window, made first if there is none.
pub fn deliver(app: &AppHandle, event: &'static str, payload: impl Serialize) {
    let payload = serde_json::to_value(payload).unwrap_or_default();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || deliver_now(&handle, event, payload));
}

fn deliver_now(app: &AppHandle, event: &'static str, payload: serde_json::Value) {
    let ready = {
        let mut main = MAIN.lock();
        let ready = main.phase == Phase::Ready;
        if !ready {
            main.pending.push(Pending {
                event,
                payload: payload.clone(),
            });
        }
        ready
    };
    if ready {
        let _ = app.emit_to(LABEL, event, payload);
    }
    show_now(app, None);
}

/// The interface of the main window has loaded: the window shows if it was
/// asked to (else it is let go of later), and the interface gets what waited
/// for it.
pub fn ready(app: &AppHandle) -> Vec<Pending> {
    let (show, pending) = {
        let mut main = MAIN.lock();
        // Not a window on its way out.
        if !matches!(main.phase, Phase::Loading | Phase::Ready) {
            return Vec::new();
        }
        main.phase = Phase::Ready;
        main.late = false;
        (main.show.take(), std::mem::take(&mut main.pending))
    };
    match show {
        Some(token) => present(app, token.as_deref()),
        // Loaded again on screen (a reload) is not hidden.
        None if !visible(app) => hidden(app),
        None => {}
    }
    pending
}

/// A page shows before the interface has loaded, for somebody to sign in: the
/// window shows if it was asked to, and what it was asked to do waits for the
/// interface.
pub fn page_shown(app: &AppHandle) {
    let show = {
        let mut main = MAIN.lock();
        if !matches!(main.phase, Phase::Loading | Phase::Ready) {
            return;
        }
        wait_for_interface(&mut main);
        main.show.take()
    };
    match show {
        Some(token) => present(app, token.as_deref()),
        // Made only for its texts, which it has given by now.
        None if !visible(app) => {
            if let Some(window) = app.get_webview_window(LABEL) {
                MAIN.lock().phase = Phase::Releasing;
                if let Err(e) = window.destroy() {
                    tracing::warn!("could not let go of the main window: {e}");
                    MAIN.lock().phase = Phase::Loading;
                }
            }
        }
        None => {}
    }
}

/// Loads the page of the main window anew, on screen as it is.
pub fn reload(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_webview_window(LABEL) else {
            return;
        };
        {
            let mut main = MAIN.lock();
            if !matches!(main.phase, Phase::Loading | Phase::Ready) {
                return;
            }
            wait_for_interface(&mut main);
        }
        if let Err(e) = window.reload() {
            tracing::warn!("could not load the main window anew: {e}");
        }
    });
}

/// The window is there without its interface: asked for, it shows as it is.
fn wait_for_interface(main: &mut Main) {
    main.phase = Phase::Loading;
    main.late = true;
    // Whoever waited for this load has seen something of it.
    main.loads += 1;
    main.hidings += 1;
}

/// What the main window showed when it was let go of, once.
pub fn restored() -> Option<serde_json::Value> {
    MAIN.lock().view.take()
}

/// Whether there is no main window, and nobody has asked for one.
pub fn is_gone() -> bool {
    let main = MAIN.lock();
    main.phase == Phase::Absent && main.show.is_none() && main.pending.is_empty()
}

/// Puts the main window away for the Envelope that starts in this one's place,
/// and leaves to it what the window shows (`view`), or showed when it was let
/// go of. On the main thread.
pub fn leave(app: &AppHandle, view: Option<serde_json::Value>) -> Next {
    let shown = visible(app) || MAIN.lock().show.is_some();
    let left = Left {
        view: view.or_else(|| MAIN.lock().view.take()),
    };
    let kept = serde_json::to_vec(&left).map_err(std::io::Error::other);
    if let Err(e) = kept.and_then(|text| crate::here::write(&Left::file(), &text)) {
        tracing::warn!("the next Envelope will not know where this one was: {e}");
    }
    let token = crate::windows::in_front(app).then(token).flatten();
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    Next { shown, token }
}

/// What the window with the focus can give away, for another to take it.
#[cfg(target_os = "linux")]
fn token() -> Option<String> {
    use gtk::gio::prelude::AppLaunchContextExt;
    let context = gtk::gdk::Display::default()?.app_launch_context()?;
    let token = context.startup_notify_id(None::<&gtk::gio::AppInfo>, &[])?;
    Some(token.into())
}

#[cfg(not(target_os = "linux"))]
fn token() -> Option<String> {
    None
}

/// The main window was hidden: it is let go of if it stays so.
pub fn hidden(app: &AppHandle) {
    let ask = {
        let mut main = MAIN.lock();
        main.hidings += 1;
        main.hidings
    };
    ask_later(app, ask, release_after().0);
}

fn ask_later(app: &AppHandle, ask: u64, after: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(after).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || ask_now(&handle, ask));
    });
}

/// Asks the interface of the hidden main window whether it can go now (it
/// answers with `release`), and again a little later until it is gone or
/// shown.
fn ask_now(app: &AppHandle, ask: u64) {
    {
        let main = MAIN.lock();
        if main.hidings != ask || main.phase != Phase::Ready {
            return;
        }
    }
    if visible(app) {
        return;
    }
    let _ = app.emit_to(LABEL, "release", ask);
    ask_later(app, ask, release_after().1);
}

/// Lets go of the main window, which its interface says can go (answering
/// `ask`), keeping what it showed (`view`) for the next one. Not when it was
/// shown or hidden again since it was asked, or is on screen.
pub fn release(app: &AppHandle, ask: u64, view: serde_json::Value) -> bool {
    {
        let main = MAIN.lock();
        if main.hidings != ask || main.phase != Phase::Ready {
            return false;
        }
    }
    let Some(window) = app.get_webview_window(LABEL) else {
        return false;
    };
    if window.is_visible().unwrap_or(true) {
        return false;
    }
    {
        let mut main = MAIN.lock();
        main.phase = Phase::Releasing;
        main.view = Some(view);
        main.hidings += 1;
    }
    tracing::debug!("letting go of the hidden main window");
    if let Err(e) = window.destroy() {
        tracing::warn!("could not let go of the main window: {e}");
        let mut main = MAIN.lock();
        main.phase = Phase::Ready;
        main.view = None;
        return false;
    }
    true
}

/// The main window is gone. Let go of, it is made anew if it was asked for
/// meanwhile; closed by the person, Envelope ends, and the windows of their
/// own close with it (each saving what is being written in it).
pub fn destroyed(app: &AppHandle) {
    let (released, wanted) = {
        let mut main = MAIN.lock();
        let released = main.phase == Phase::Releasing;
        main.phase = if released {
            Phase::Absent
        } else {
            Phase::Closed
        };
        (released, main.show.is_some())
    };
    if !released {
        crate::windows::close_all(app);
    } else if wanted {
        // Not while the window that went is still being put away: from another
        // thread, the task waits for the main thread to be done with it.
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if MAIN.lock().phase == Phase::Absent
                    && let Err(e) = make(&handle)
                {
                    tracing::warn!("could not make the main window: {e}");
                }
            });
        });
    }
}

/// Whether Envelope keeps running as its last window closes: when the main
/// window was let go of or not made (started in the tray). Quitting (`code`)
/// always ends it.
pub fn keeps_running(code: Option<i32>) -> bool {
    code.is_none() && matches!(MAIN.lock().phase, Phase::Absent | Phase::Releasing)
}

/// Makes the main window as configured, hidden until its interface has
/// loaded.
fn make(app: &AppHandle) -> tauri::Result<()> {
    let load = {
        let mut main = MAIN.lock();
        main.phase = Phase::Loading;
        main.loads += 1;
        main.late = false;
        main.loads
    };
    let made = (|| {
        let config = app
            .config()
            .app
            .windows
            .iter()
            .find(|w| w.label == LABEL)
            .cloned()
            .unwrap_or_default();
        // The title bar as chosen (the window-state plugin keeps size and place only).
        let native = crate::state::setting(app, "nativeTitlebar")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        WebviewWindowBuilder::from_config(app, &config)?
            .decorations(native)
            // Where the frame is ours, the page draws its round corners.
            .transparent(true)
            .visible(false)
            .build()
    })();
    match made {
        Ok(_window) => {
            #[cfg(target_os = "linux")]
            {
                crate::drawing::window_made(&_window);
                crate::enable_spell_checking(&_window);
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(LOAD_WAIT).await;
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || late(&handle, load));
            });
            Ok(())
        }
        Err(e) => {
            MAIN.lock().phase = Phase::Absent;
            Err(e)
        }
    }
}

/// The interface of the window made as `load` has not loaded in time: asked
/// for, the window shows as it is, now and whenever it is asked for again.
fn late(app: &AppHandle, load: u64) {
    let show = {
        let mut main = MAIN.lock();
        if main.loads != load || main.phase != Phase::Loading {
            return;
        }
        main.late = true;
        main.show.take()
    };
    tracing::warn!("the interface of the main window has not loaded");
    if let Some(token) = show {
        present(app, token.as_deref());
    }
}

/// Brings the main window forward.
fn present(app: &AppHandle, token: Option<&str>) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    #[cfg(target_os = "linux")]
    if let (Some(token), Ok(window)) = (token, w.gtk_window()) {
        use gtk::prelude::GtkWindowExt;
        window.set_startup_id(token);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = token;
    #[cfg(target_os = "linux")]
    crate::drawing::window_shown();
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

fn visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false))
}
