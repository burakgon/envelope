//! Notifications as the phone shows them.

use envelope_phone::{Button, Note as Shown, phone};
use tauri::AppHandle;

use crate::notify::{About, Note, act};
use crate::strings;

use super::push;

pub fn show(app: &AppHandle, note: Note) {
    if push::is_off(app) {
        return;
    }
    let Ok(about) = serde_json::to_string(&note.about) else {
        return;
    };
    let texts: Vec<_> = note
        .about
        .buttons()
        .iter()
        .map(|(action, key, english)| (*action, strings::get(key, english)))
        .collect();
    phone(app).notify(&Shown {
        title: &note.title,
        line: note.line.as_deref(),
        text: &note.text,
        sound: note.sound.is_some(),
        about: &about,
        sort: note.about.sort(),
        buttons: texts
            .iter()
            .map(|(action, text)| Button { action, text })
            .collect(),
    });
}

/// One was pressed, or a button of it (`action`).
pub fn pressed(app: &AppHandle, about: &str, action: &str) {
    let about = serde_json::from_str(about).unwrap_or(About::Envelope);
    act(app, about, action);
}
