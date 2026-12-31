//! What Envelope does on macOS in a way of its own: AppKit, and the app bundle
//! it is released as. `linux/` has the same by the same names.

pub mod autostart;
pub mod away;
pub mod badge;
pub mod desktop;
#[cfg(debug_assertions)]
mod driver;
mod frames;
pub mod instance;
mod menu;
mod moving;
pub mod notify;
pub mod place;
mod print;
pub mod signals;
mod window;

use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::NSApplication;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSString, NSUserDefaults, ns_string,
};
use parking_lot::Mutex;
use tauri::menu::Menu;
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindow, WebviewWindowBuilder, Wry};
use tauri_plugin_window_state::StateFlags;

use crate::{launch, main_window};

/// Closing the window leaves Envelope running, as with other apps here, unless
/// the person has said otherwise.
pub const STAYS_WHEN_CLOSED: bool = true;

/// Before anything else begins.
pub fn begin() {
    // Where it is now. Once a newer version has taken its place, the name leads
    // to that.
    place::file();
    // What one writes is checked for spelling, unless that was turned off with
    // a right click.
    let defaults = NSUserDefaults::standardUserDefaults();
    let spelling = ns_string!("WebContinuousSpellCheckingEnabled");
    if defaults.objectForKey(spelling).is_none() {
        defaults.setBool_forKey(true, spelling);
    }
}

/// Where Envelope was started, for the files that are named from there.
pub fn started_in() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_else(|_| "/".into())
}

/// Whether it starts in the menu bar, without a window: at login, or in the
/// place of one that had none.
pub fn starts_hidden() -> bool {
    std::env::args().any(|a| a == "--minimized") || at_login()
}

/// What starts Envelope says so: the event it begins with has a note when that
/// is the login.
fn at_login() -> bool {
    const OPENS: u32 = u32::from_be_bytes(*b"oapp");
    const NOTE: u32 = u32::from_be_bytes(*b"prdt");
    const LOGIN: u32 = u32::from_be_bytes(*b"lgit");
    let manager = NSAppleEventManager::sharedAppleEventManager();
    let Some(event) = manager.currentAppleEvent() else {
        return false;
    };
    // SAFETY: of the types that Foundation declares for them; the bindings
    // have them only together with those for all of Core Services.
    let (which, note): (u32, Option<Retained<NSAppleEventDescriptor>>) = unsafe {
        (
            msg_send![&event, eventID],
            msg_send![&event, paramDescriptorForKeyword: NOTE],
        )
    };
    which == OPENS && note.is_some_and(|note| note.enumCodeValue() == LOGIN)
}

/// What an app has here beside its windows.
pub fn build(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    builder
        // Its own menu comes once its language is known.
        .enable_macos_default_menu(false)
        .on_menu_event(menu::chosen)
        // One that takes the place of another in the menu bar stays there.
        .activate_ignoring_other_apps(false)
}

/// Envelope starts, and has no window yet.
pub fn starting(app: &AppHandle) {
    menu::put(app);
    window::waits_to_quit(app);
    window::stay_in_sight();
    notify::listen(app);
    signals::stay_awake();
    #[cfg(debug_assertions)]
    driver::listen(app);
}

/// It has started.
pub fn started(app: &AppHandle) {
    let opened = OPENED.lock().take().unwrap_or_default();
    for address in opened {
        open(app, &address);
    }
}

/// The interface has loaded, with somebody signed in.
pub fn in_use(app: &AppHandle) {
    if !moving::offer(app) {
        notify::ask(app);
    }
}

/// The page to sign in shows.
pub fn waits(app: &AppHandle) {
    moving::offer(app);
}

/// The language of the interface is another one.
pub fn relabel(app: &AppHandle) {
    menu::put(app);
    notify::put_buttons();
}

/// What Envelope was opened with before it had started; nothing once it has.
static OPENED: Mutex<Option<Vec<url::Url>>> = Mutex::new(Some(Vec::new()));

/// What only this system tells of.
pub fn heard(app: &AppHandle, event: &RunEvent) {
    match event {
        RunEvent::Opened { urls } => {
            // It may come before anything else.
            if let Some(waiting) = OPENED.lock().as_mut() {
                waiting.extend(urls.iter().cloned());
                return;
            }
            urls.iter().for_each(|address| open(app, address));
        }
        // A click on the icon in the Dock, or Envelope opened once more.
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => main_window::show(app, None),
        _ => {}
    }
}

/// Opens a link, or a message or calendar file.
fn open(app: &AppHandle, address: &url::Url) {
    if launch::link(app, address.as_str()) {
        return;
    }
    match address.to_file_path() {
        Ok(file) if file.is_file() => {
            main_window::deliver(app, "open-file", file.to_string_lossy());
        }
        _ => tracing::warn!("Envelope cannot open a {}: address", address.scheme()),
    }
}

/// Envelope ends, and nothing went wrong.
pub fn ended() {}

/// It ends for another one to start. What it has on the screen goes with it.
pub fn makes_room() {}

/// What is remembered of the main window here: nothing. macOS does that itself
/// (`window::keeps_its_place`), and in full screen what the plugin would note is
/// the corner of the display, where nobody can reach a window.
pub fn kept_of_the_window() -> StateFlags {
    StateFlags::empty()
}

/// The frame of a window: the system's, with nothing of it but the three
/// lights over the strip that the page has at its top.
pub fn frame<'a, M: Manager<Wry>>(
    builder: WebviewWindowBuilder<'a, Wry, M>,
    _: bool,
) -> WebviewWindowBuilder<'a, Wry, M> {
    window::frame(builder)
}

/// Whether the person can have the system's title bar instead of ours. This
/// one is both.
pub fn set_frame(_: &WebviewWindow, _: bool) {}

/// A window was made, and is not shown yet.
pub fn window_made(window: &WebviewWindow) {
    if window.label() == main_window::LABEL {
        window::keeps_its_place(window);
    }
    window::strip_takes_the_first_click(window);
    print::from(window);
    frames::window_made(window);
}

/// The main window comes on screen.
pub fn window_shows(_: &WebviewWindow, _: Option<&str>) {}

/// What the window with the focus can give away, for another to take it. Here
/// that is said to the system instead.
pub fn focus_token() -> Option<String> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    // macOS 14 asks for it.
    if objc2::available!(macos = 14.0) {
        let name = NSString::from_str(crate::here::ID);
        app.yieldActivationToApplicationWithBundleIdentifier(&name);
    }
    None
}

/// Whether there can be an icon in the menu bar.
pub fn has_tray() -> bool {
    true
}

/// The icon in the menu bar, and what a click on it does: here every one opens
/// the menu.
pub fn tray_icon(
    icon: TrayIconBuilder<Wry>,
    menu: &Menu<Wry>,
) -> tauri::Result<TrayIconBuilder<Wry>> {
    use tauri::image::Image;
    // Black, which the system draws in the colour of the menu bar.
    let image = Image::from_bytes(include_bytes!("../../icons/menu-bar.png"))?;
    Ok(icon
        .icon_templated(image)
        .tooltip("Envelope")
        .menu(menu)
        .show_menu_on_left_click(true))
}

/// It is there. The system colours it already.
pub fn in_tray(_: &TrayIcon<Wry>) {}

/// Envelope itself, for what the system calls.
static APP: OnceLock<AppHandle> = OnceLock::new();
