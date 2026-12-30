//! System tray icon and running in the background.

use std::sync::OnceLock;

use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};

use crate::{state, strings, system};

const TRAY_ID: &str = "main";

/// Menu entries: id, translation key, English text.
const LABELS: &[(&str, &str, &str)] = &[
    ("open", "native.tray.open", "Open Envelope"),
    ("compose", "native.tray.compose", "New Message"),
    ("sync", "native.tray.sync", "Check for New Mail"),
    ("quit", "native.tray.quit", "Quit Envelope"),
];

/// The menu entries, relabeled when the interface language is known.
static ITEMS: OnceLock<Vec<MenuItem<tauri::Wry>>> = OnceLock::new();

/// Puts the current translations on the tray menu and its tooltip.
pub fn relabel(app: &AppHandle) {
    for item in ITEMS.get().into_iter().flatten() {
        if let Some((_, key, english)) = LABELS.iter().find(|(id, _, _)| *id == item.id().as_ref())
        {
            let _ = item.set_text(strings::get(key, english));
        }
    }
    // The tooltip says the unread count in words.
    if let Some(count) = crate::badge::shown() {
        set_unread(app, count);
    }
}

/// Whether a tray icon can be shown.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(system::has_tray)
}

/// Adds the tray icon with its menu.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    if !available() {
        tracing::info!("no AppIndicator library found; running without a tray icon");
        return Ok(());
    }
    let item = |id: &str| -> tauri::Result<MenuItem<tauri::Wry>> {
        let (key, english) = LABELS
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, k, e)| (*k, *e))
            .unwrap_or(("", id));
        MenuItem::with_id(app, id, strings::get(key, english), true, None::<&str>)
    };
    let (open, compose, sync, quit) = (
        item("open")?,
        item("compose")?,
        item("sync")?,
        item("quit")?,
    );
    let _ = ITEMS.set(vec![
        open.clone(),
        compose.clone(),
        sync.clone(),
        quit.clone(),
    ]);
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &compose, &sync, &separator, &quit])?;
    let tray = system::tray_icon(TrayIconBuilder::with_id(TRAY_ID), &menu)?
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => crate::main_window::show(app, None),
            "compose" => crate::main_window::deliver(app, "mailto", "mailto:"),
            "sync" => state::run(app, "sync_now", serde_json::json!({})),
            "quit" => crate::windows::quit(app),
            _ => {}
        })
        .build(app)?;
    system::in_tray(&tray);
    Ok(())
}

/// The icon, where there is one.
pub fn icon(app: &AppHandle) -> Option<TrayIcon> {
    app.tray_by_id(TRAY_ID)
}

/// Takes the icon away, for another Envelope to show its own.
pub fn hide(app: &AppHandle) {
    if let Some(tray) = icon(app) {
        let _ = tray.set_visible(false);
    }
}

/// Shows the unread count on the tray icon.
pub fn set_unread(app: &AppHandle, count: i64) {
    let Some(tray) = icon(app) else {
        return;
    };
    let tooltip = match count {
        0 => "Envelope".to_string(),
        1 => strings::get("native.tray.unreadOne", "Envelope — 1 unread message"),
        n => strings::fill(
            "native.tray.unreadMany",
            "Envelope — {count} unread messages",
            &[("count", &n.to_string())],
        ),
    };
    let _ = tray.set_tooltip(Some(tooltip));
    // Panels that support it show this label next to the icon.
    let _ = tray.set_title((count > 0).then(|| count.to_string()));
}

/// Whether closing the window should keep Envelope running in the tray.
pub fn close_to_tray(app: &AppHandle) -> bool {
    available()
        && state::setting(app, "closeToTray")
            .and_then(|v| v.as_bool())
            .unwrap_or(system::STAYS_WHEN_CLOSED)
}
