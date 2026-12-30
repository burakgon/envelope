//! Notifications of the desktop (freedesktop.org).

use tauri::AppHandle;

use crate::notify::{Note, act};
use crate::strings;

/// Shows one with its buttons and, if given, a sound of the desktop's sound
/// theme.
pub fn show(app: &AppHandle, note: Note) {
    let app = app.clone();
    std::thread::spawn(move || {
        // Many desktops take the text for markup, with links and pictures.
        let markup = notify_rust::get_capabilities()
            .map_or(true, |all| all.iter().any(|c| c == "body-markup"));
        let body = body(&note);
        let body = if markup { plain(&body) } else { body };
        let mut n = notify_rust::Notification::new();
        n.appname("Envelope")
            .summary(&note.title)
            .body(&body)
            .icon("io.github.burakgon.Envelope")
            .hint(notify_rust::Hint::DesktopEntry(
                "io.github.burakgon.Envelope".into(),
            ))
            .action("default", &strings::get("native.notify.open", "Open"));
        if let Some(sound) = note.sound {
            n.sound_name(sound);
        }
        let buttons = note.about.buttons();
        for (id, key, english) in buttons {
            n.action(id, &strings::get(key, english));
        }
        if let Ok(handle) = n.show() {
            handle.wait_for_action(|action| {
                if action == "default" || buttons.iter().any(|(id, ..)| *id == action) {
                    act(&app, note.about, action);
                }
            });
        }
    });
}

/// There is one text, which begins with the line.
fn body(note: &Note) -> String {
    match &note.line {
        Some(line) if note.text.trim().is_empty() => line.clone(),
        Some(line) => format!("{line}\n{}", note.text),
        None => note.text.clone(),
    }
}

/// Text as markup that says just that: what a stranger wrote in a message must
/// not become a link or fetch a picture.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_is_not_markup() {
        assert_eq!(
            plain("Sale & <a href=\"https://example.org\">more</a> &lt;3"),
            "Sale &amp; &lt;a href=\"https://example.org\"&gt;more&lt;/a&gt; &amp;lt;3"
        );
    }

    #[test]
    fn the_text_begins_with_the_line() {
        let with = |line: Option<&str>, text: &str| {
            body(&Note {
                title: "Ada".into(),
                line: line.map(str::to_owned),
                text: text.into(),
                sound: None,
                about: crate::notify::About::Envelope,
            })
        };
        assert_eq!(with(Some("Lunch"), "At noon?"), "Lunch\nAt noon?");
        assert_eq!(with(Some("Lunch"), " "), "Lunch");
        assert_eq!(with(None, "Due now"), "Due now");
    }
}
