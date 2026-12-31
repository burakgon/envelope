//! What Envelope does on Linux in a way of its own: GTK, the session bus, and
//! the file it is released as. `mac/` has the same by the same names.

pub mod appimage;
pub mod autostart;
pub mod away;
pub mod badge;
pub mod desktop;
mod drawing;
mod frames;
mod icon;
pub mod instance;
pub mod notify;
pub mod place;
pub mod signals;

use tauri::menu::Menu;
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindow, WebviewWindowBuilder, Wry};
use tauri_plugin_window_state::StateFlags;

/// Closing the window ends Envelope, unless the person has said otherwise.
pub const STAYS_WHEN_CLOSED: bool = false;

/// Before anything else begins.
pub fn begin() {
    // The desktop finds the menu entry of a window, and with it the icon, by
    // this name.
    gtk::glib::set_prgname(Some(appimage::ID));
    gtk::glib::set_application_name("Envelope");
    drawing::choose(&crate::here::Paths::standard());
}

/// Where Envelope was started, for the files that are named from there.
pub fn started_in() -> std::path::PathBuf {
    appimage::started_in()
}

/// Whether it starts as it does at login: in the tray, without a window.
pub fn starts_hidden() -> bool {
    std::env::args().any(|a| a == "--minimized")
}

/// What an app has here beside its windows.
pub fn build(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    builder
}

/// Envelope starts, and has no window yet.
pub fn starting(_: &AppHandle) {}

/// It has started.
pub fn started(app: &AppHandle) {
    icon::follow(app);
    tauri::async_runtime::spawn_blocking(autostart::refresh);
}

/// The interface has loaded, with somebody signed in.
pub fn in_use(_: &AppHandle) {}

/// The page to sign in shows.
pub fn waits(_: &AppHandle) {}

/// The language of the interface is another one.
pub fn relabel(_: &AppHandle) {}

/// What only this system tells of.
pub fn heard(_: &AppHandle, _: &RunEvent) {}

/// Envelope ends, and nothing went wrong.
pub fn ended() {
    drawing::works();
}

/// It ends for another one to start: what was hidden is gone from the screen
/// only then.
pub fn makes_room() {
    if let Some(display) = gtk::gdk::Display::default() {
        display.flush();
    }
}

/// What is remembered of the main window. Its title bar follows the setting.
pub fn kept_of_the_window() -> StateFlags {
    StateFlags::all() - StateFlags::VISIBLE - StateFlags::DECORATIONS
}

/// The frame of a window: the system's (`native`), or the page's own.
pub fn frame<'a, M: Manager<Wry>>(
    window: WebviewWindowBuilder<'a, Wry, M>,
    native: bool,
) -> WebviewWindowBuilder<'a, Wry, M> {
    // Where the frame is ours, the page draws its round corners.
    window.decorations(native).transparent(true)
}

/// Whether the person can have the system's title bar instead of ours.
pub fn set_frame(window: &WebviewWindow, native: bool) {
    let _ = window.set_decorations(native);
}

/// A window was made, and is not shown yet.
pub fn window_made(window: &WebviewWindow) {
    drawing::window_made(window);
    frames::window_made(window);
    enable_spell_checking(window);
}

/// The main window comes on screen. `token` lets it take the focus.
pub fn window_shows(window: &WebviewWindow, token: Option<&str>) {
    if let (Some(token), Ok(window)) = (token, window.gtk_window()) {
        use gtk::prelude::GtkWindowExt;
        window.set_startup_id(token);
    }
    drawing::window_shown();
}

/// What the window with the focus can give away, for another to take it.
pub fn focus_token() -> Option<String> {
    use gtk::gio::prelude::AppLaunchContextExt;
    let context = gtk::gdk::Display::default()?.app_launch_context()?;
    let token = context.startup_notify_id(None::<&gtk::gio::AppInfo>, &[])?;
    Some(token.into())
}

/// Whether a tray icon can be shown: it needs an AppIndicator library at run
/// time. Without one, creating the icon would abort the app.
pub fn has_tray() -> bool {
    ["libayatana-appindicator3.so.1", "libappindicator3.so.1"]
        .into_iter()
        // SAFETY: only probes whether the library can be loaded; it is
        // unloaded again right away and no symbols are used.
        .any(|lib| unsafe { libloading::Library::new(lib) }.is_ok())
}

/// The icon in the tray, and what a click on it does: that brings the window,
/// the other button has the menu.
pub fn tray_icon(
    icon: TrayIconBuilder<Wry>,
    menu: &Menu<Wry>,
) -> tauri::Result<TrayIconBuilder<Wry>> {
    use tauri::image::Image;
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
    Ok(icon
        .icon(Image::from_bytes(include_bytes!("../../icons/64x64.png"))?)
        .tooltip("Envelope")
        .menu(menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::main_window::show(tray.app_handle(), None);
            }
        }))
}

/// The icon is in the tray.
pub fn in_tray(tray: &TrayIcon<Wry>) {
    icon::in_panel(tray);
}

/// WebKitGTK ships with spell checking off; turn it on for the user's languages.
fn enable_spell_checking(window: &WebviewWindow) {
    let languages = spell_languages();
    let _ = window.with_webview(move |webview| {
        use webkit2gtk::{WebContextExt, WebViewExt};
        if let Some(context) = webview.inner().context() {
            context.set_spell_checking_enabled(true);
            let refs: Vec<&str> = languages.iter().map(String::as_str).collect();
            context.set_spell_checking_languages(&refs);
        }
    });
}

/// Dictionary names (`tr_TR`, `en_US`, …) from the locale environment, English last.
fn spell_languages() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |tag: &str| {
        let tag = tag.split(['.', '@']).next().unwrap_or("").trim();
        if !tag.is_empty() && tag != "C" && tag != "POSIX" && !out.iter().any(|t| t == tag) {
            out.push(tag.to_string());
        }
    };
    if let Ok(list) = std::env::var("LANGUAGE") {
        list.split(':').for_each(&mut push);
    }
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            push(&v);
        }
    }
    push("en_US");
    out
}
