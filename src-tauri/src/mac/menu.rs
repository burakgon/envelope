//! The menu at the top of the screen, in the language of the interface. What
//! the keys of it do here, they do on every Mac; copying and pasting would not
//! work without it.

use serde_json::{Value, json};
use tauri::menu::{
    AboutMetadata, HELP_SUBMENU_ID, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
    Submenu, WINDOW_SUBMENU_ID,
};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::{main_window, state, strings, windows};

/// What the interface hears when something is chosen that it does.
const ASKED: &str = "asked";

/// What stands in a menu, by the name of its text and in English.
enum Item {
    About(&'static str, &'static str),
    /// One that every app has.
    Usual(Usual, &'static str, &'static str),
    /// One that does something of Envelope's (`chosen`), with its keys.
    Own(&'static str, &'static str, &'static str, &'static str),
    Line,
}
type Usual = fn(&AppHandle, Option<&str>) -> tauri::Result<PredefinedMenuItem<Wry>>;

use Item::{About, Line, Own, Usual as Every};
use PredefinedMenuItem as P;

const ENVELOPE: &[Item] = &[
    About("native.menu.about", "About Envelope"),
    Own("updates", "", "native.menu.updates", "Check for Updates…"),
    Line,
    Own("settings", "Cmd+,", "native.menu.settings", "Settings…"),
    Line,
    Every(P::services, "native.menu.services", "Services"),
    Line,
    Every(P::hide, "native.menu.hide", "Hide Envelope"),
    Every(P::hide_others, "native.menu.hideOthers", "Hide Others"),
    Every(P::show_all, "native.menu.showAll", "Show All"),
    Line,
    Own("quit", "Cmd+Q", "native.menu.quit", "Quit Envelope"),
];
const FILE: &[Item] = &[
    Own("compose", "Cmd+N", "native.menu.compose", "New Message"),
    Own(
        "sync",
        "Shift+Cmd+N",
        "native.menu.sync",
        "Check for New Mail",
    ),
    Line,
    Every(P::close_window, "native.menu.close", "Close Window"),
    Line,
    Own("print", "Cmd+P", "native.menu.print", "Print…"),
];
const EDIT: &[Item] = &[
    Every(P::undo, "native.menu.undo", "Undo"),
    Every(P::redo, "native.menu.redo", "Redo"),
    Line,
    Every(P::cut, "native.menu.cut", "Cut"),
    Every(P::copy, "native.menu.copy", "Copy"),
    Every(P::paste, "native.menu.paste", "Paste"),
    Every(
        P::paste_and_match_style,
        "native.menu.pasteAsText",
        "Paste and Match Style",
    ),
    Every(P::delete, "native.menu.delete", "Delete"),
    Every(P::select_all, "native.menu.selectAll", "Select All"),
    Line,
    Own("find", "Cmd+F", "native.menu.find", "Search…"),
];
const VIEW: &[Item] = &[
    Own("mail", "Cmd+1", "native.menu.mail", "Mail"),
    Own("calendar", "Cmd+2", "native.menu.calendar", "Calendar"),
    Own("tasks", "Cmd+3", "native.menu.tasks", "To Do"),
    Own("contacts", "Cmd+4", "native.menu.contacts", "People"),
    Line,
    Own("zoom.0", "Cmd+0", "native.menu.actualSize", "Actual Size"),
    Own("zoom.1", "Cmd+NumpadAdd", "native.menu.zoomIn", "Zoom In"),
    Own("zoom.-1", "Cmd+-", "native.menu.zoomOut", "Zoom Out"),
    Line,
    Every(P::fullscreen, "native.menu.fullScreen", "Enter Full Screen"),
];
/// What one does with the letter one reads or has chosen. What throws it away
/// has no key here: in a field the same one deletes what was written.
const MESSAGE: &[Item] = &[
    Own("reply", "Cmd+R", "native.menu.reply", "Reply"),
    Own(
        "replyAll",
        "Shift+Cmd+R",
        "native.menu.replyAll",
        "Reply All",
    ),
    Own("forward", "Shift+Cmd+F", "native.menu.forward", "Forward"),
    Line,
    Own("archive", "Ctrl+Cmd+A", "native.menu.archive", "Archive"),
    Own("later", "", "native.menu.later", "Later…"),
    Own("move", "", "native.menu.move", "Move…"),
    Line,
    Own("star", "Shift+Cmd+L", "native.menu.star", "Star"),
    Own(
        "unread",
        "Shift+Cmd+U",
        "native.menu.unread",
        "Mark as Read or Unread",
    ),
    Line,
    Own("junk", "Shift+Cmd+J", "native.menu.junk", "Spam"),
    Own("trash", "", "native.menu.delete", "Delete"),
];
const WINDOW: &[Item] = &[
    Every(P::minimize, "native.menu.minimize", "Minimize"),
    Every(P::maximize, "native.menu.zoom", "Zoom"),
    Line,
    Every(
        P::bring_all_to_front,
        "native.menu.toFront",
        "Bring All to Front",
    ),
];
const HELP: &[Item] = &[
    Own("keys", "", "native.menu.keys", "Keyboard Shortcuts"),
    Own("news", "", "native.menu.news", "What’s New"),
    Line,
    Own("report", "", "native.menu.report", "Report a Problem…"),
];

/// Puts the menu there, in the language that is known by now.
pub fn put(app: &AppHandle) {
    let put = make(app).and_then(|menu| app.set_menu(menu));
    if let Err(e) = put {
        tracing::warn!("there is no menu: {e}");
    }
}

fn make(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let menu = |id: &str, name: &str, items: &[Item]| -> tauri::Result<Submenu<Wry>> {
        let menu = Submenu::with_id(app, id, name, true)?;
        for item in items {
            menu.append(&*made(app, item)?)?;
        }
        Ok(menu)
    };
    let name = strings::get;
    // macOS puts the windows that are open into the menu for them, and a field
    // to look for something in the menus into the one for help.
    let (window, help) = (WINDOW_SUBMENU_ID, HELP_SUBMENU_ID);
    Menu::with_items(
        app,
        &[
            &menu("menu.envelope", "Envelope", ENVELOPE)?,
            &menu("menu.file", &name("native.menu.file", "File"), FILE)?,
            &menu("menu.edit", &name("native.menu.edit", "Edit"), EDIT)?,
            &menu("menu.view", &name("native.menu.view", "View"), VIEW)?,
            &menu(
                "menu.message",
                &name("native.menu.message", "Message"),
                MESSAGE,
            )?,
            &menu(window, &name("native.menu.window", "Window"), WINDOW)?,
            &menu(help, &name("native.menu.help", "Help"), HELP)?,
        ],
    )
}

fn made(app: &AppHandle, item: &Item) -> tauri::Result<Box<dyn IsMenuItem<Wry>>> {
    Ok(match *item {
        About(key, english) => {
            let about = AboutMetadata {
                version: Some(env!("CARGO_PKG_VERSION").into()),
                // Else it stands there twice.
                short_version: Some(String::new()),
                copyright: Some("© Envelope contributors".into()),
                ..Default::default()
            };
            Box::new(P::about(
                app,
                Some(&strings::get(key, english)),
                Some(about),
            )?)
        }
        Every(make, key, english) => Box::new(make(app, Some(&strings::get(key, english)))?),
        Own(id, keys, key, english) => {
            let keys = (!keys.is_empty()).then_some(keys);
            let (id, name) = (format!("menu.{id}"), strings::get(key, english));
            Box::new(MenuItem::with_id(app, id, name, true, keys)?)
        }
        Line => Box::new(P::separator(app)?),
    })
}

/// Something of Envelope's was chosen, with the pointer or by its keys. (What
/// the page does with the keys itself never comes here.)
pub fn chosen(app: &AppHandle, event: MenuEvent) {
    let Some(what) = event.id().as_ref().strip_prefix("menu.") else {
        return;
    };
    match what {
        "quit" => windows::quit(app),
        "compose" => main_window::deliver(app, "mailto", "mailto:"),
        "sync" => state::run(app, "sync_now", json!({})),
        "report" => {
            let page = "https://github.com/burakgon/envelope/issues/new";
            if let Err(e) = crate::desktop::open_link(app, page) {
                tracing::warn!("the page to report a problem does not open: {e}");
            }
        }
        // For the window that is in front.
        "print" | "reply" | "replyAll" | "forward" | "archive" | "later" | "move" | "star"
        | "unread" | "junk" | "trash" => ask_the_front_one(app, json!({ "what": what })),
        zoom if zoom.starts_with("zoom.") => {
            let by: i32 = zoom.trim_start_matches("zoom.").parse().unwrap_or(0);
            ask_the_front_one(app, json!({ "what": "zoom", "by": by }));
        }
        // A place in the main window.
        place => main_window::deliver(app, ASKED, json!({ "what": place })),
    }
}

fn ask_the_front_one(app: &AppHandle, asked: Value) {
    let windows = app.webview_windows();
    let front = windows.values().find(|w| w.is_focused().unwrap_or(false));
    if let Some(front) = front {
        let _ = app.emit_to(front.label(), ASKED, asked);
    }
}
