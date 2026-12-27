//! Desktop notifications (freedesktop.org) with click-to-open.

use std::time::{Duration, Instant};

use envelope_model::ThreadSummary;
use parking_lot::Mutex;
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::{main_window, state, strings};

/// When the last one was shown.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether none was shown for this long.
pub fn silent_for(time: Duration) -> bool {
    LAST.lock().is_none_or(|last| last.elapsed() >= time)
}

fn enabled(app: &AppHandle, key: &str) -> bool {
    state::setting(app, key)
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// Whether the user is looking at the main window. A window hidden in the
/// tray or minimized can still report focus, depending on the window
/// manager, so those count as not looked at.
fn main_focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| {
        w.is_visible().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false)
            && w.is_focused().unwrap_or(false)
    })
}

fn show(
    app: &AppHandle,
    summary: String,
    body: String,
    sound: Option<&'static str>,
    on_click: impl FnOnce(&AppHandle) + Send + 'static,
) {
    show_with(app, summary, body, Vec::new(), sound, move |app, _| {
        on_click(app)
    });
}

/// A sound of the desktop's sound theme, unless sounds are turned off in Settings.
fn sound(app: &AppHandle, name: &'static str) -> Option<&'static str> {
    enabled(app, "notificationSound").then_some(name)
}

/// Shows a notification with extra buttons (`(action id, label)`) and, if
/// given, a sound of the desktop's sound theme. Clicking the notification
/// itself brings the window up and reports `"default"`; the buttons act
/// without opening the window.
fn show_with(
    app: &AppHandle,
    summary: String,
    body: String,
    buttons: Vec<(&'static str, String)>,
    sound: Option<&'static str>,
    on_action: impl FnOnce(&AppHandle, &str) + Send + 'static,
) {
    let app = app.clone();
    *LAST.lock() = Some(Instant::now());
    std::thread::spawn(move || {
        // Many desktops take the text for markup, with links and pictures.
        let markup = notify_rust::get_capabilities()
            .map_or(true, |all| all.iter().any(|c| c == "body-markup"));
        let body = straight(&body);
        let body = if markup { plain(&body) } else { body };
        let mut n = notify_rust::Notification::new();
        n.appname("Envelope")
            .summary(&straight(&summary))
            .body(&body)
            .icon("io.github.burakgon.Envelope")
            .hint(notify_rust::Hint::DesktopEntry(
                "io.github.burakgon.Envelope".into(),
            ))
            .action("default", &strings::get("native.notify.open", "Open"));
        if let Some(sound) = sound {
            n.sound_name(sound);
        }
        for (id, label) in &buttons {
            n.action(id, label);
        }
        if let Ok(handle) = n.show() {
            handle.wait_for_action(|action| {
                if action == "default" {
                    main_window::show(&app, None);
                    on_action(&app, action);
                } else if buttons.iter().any(|(id, _)| *id == action) {
                    on_action(&app, action);
                }
            });
        }
    });
}

pub fn new_mail(app: &AppHandle, account_id: i64, threads: &[ThreadSummary]) {
    let focused = main_focused(app);
    tracing::debug!(account_id, threads = threads.len(), focused, "new mail");
    if !enabled(app, "notifications") || focused || threads.is_empty() {
        return;
    }
    let (summary, body, thread) = if threads.len() == 1 {
        let t = &threads[0];
        let from = t
            .participants
            .last()
            .map(|p| p.name.clone().unwrap_or_else(|| p.email.clone()))
            .unwrap_or_default();
        let body = if t.snippet.trim().is_empty() {
            t.subject.clone()
        } else {
            format!("{}\n{}", t.subject, t.snippet)
        };
        (from, body, Some(t.id))
    } else {
        (
            strings::fill(
                "native.notify.newMessages",
                "{count} new messages",
                &[("count", &threads.len().to_string())],
            ),
            threads
                .iter()
                .take(4)
                .map(|t| format!("• {}", t.subject))
                .collect::<Vec<_>>()
                .join("\n"),
            None,
        )
    };
    let buttons = if thread.is_some() {
        vec![
            ("archive", strings::get("native.notify.archive", "Archive")),
            (
                "read",
                strings::get("native.notify.markRead", "Mark as Read"),
            ),
        ]
    } else {
        Vec::new()
    };
    let sound = sound(app, "message-new-email");
    show_with(
        app,
        summary,
        body,
        buttons,
        sound,
        move |app, action| match (action, thread) {
            ("archive", Some(id)) => {
                state::run(app, "archive_from_inbox", json!({ "threadIds": [id] }));
            }
            ("read", Some(id)) => {
                let read =
                    json!({ "threadIds": [id], "messageIds": [], "change": { "seen": true } });
                state::run(app, "set_flags", read);
            }
            _ => main_window::deliver(app, "open-thread", thread),
        },
    );
}

/// A sent message got no reply before its follow-up reminder.
pub fn follow_up(app: &AppHandle, thread_id: i64, subject: &str) {
    if !enabled(app, "notifications") {
        return;
    }
    show(
        app,
        strings::get("native.notify.noReply", "No reply yet"),
        format!(
            "{subject}\n{}",
            strings::get("native.notify.followUp", "Follow up on this conversation?")
        ),
        None,
        move |app| main_window::deliver(app, "open-thread", Some(thread_id)),
    );
}

/// A task is due at this time of day. Clicking opens it; the button
/// completes it without opening the window.
pub fn task_due(app: &AppHandle, task_id: i64, title: &str, due_at: i64) {
    if !enabled(app, "taskNotifications") {
        return;
    }
    let late = (now_ms() - due_at) / 60_000;
    let body = if late < 1 {
        strings::get("native.task.dueNow", "Due now")
    } else {
        strings::fill(
            "native.task.overdue",
            "Overdue by {minutes} min",
            &[("minutes", &late.to_string())],
        )
    };
    let buttons = vec![(
        "complete",
        strings::get("native.task.complete", "Mark as Done"),
    )];
    show_with(
        app,
        title.to_string(),
        body,
        buttons,
        sound(app, "alarm-clock-elapsed"),
        move |app, action| {
            if action == "complete" {
                let done = json!({ "id": task_id, "completed": true });
                state::run(app, "task_complete", done);
            } else {
                main_window::deliver(app, "open-task", task_id);
            }
        },
    );
}

pub fn reminder(app: &AppHandle, event_id: i64, title: &str, start: i64, location: Option<&str>) {
    if !enabled(app, "calendarNotifications") {
        return;
    }
    let when = chrono_like(start);
    let body = match location {
        Some(l) if !l.is_empty() => format!("{when} · {l}"),
        _ => when,
    };
    let sound = sound(app, "alarm-clock-elapsed");
    show(app, title.to_string(), body, sound, move |app| {
        main_window::deliver(app, "open-event", json!({ "id": event_id, "start": start }));
    });
}

/// A message could not be sent, for good. The interface says so where it is
/// on screen; otherwise nobody would know.
pub fn send_failed(app: &AppHandle, error: &str) {
    if crate::windows::main_shown(app) || !enabled(app, "notifications") {
        return;
    }
    show(
        app,
        strings::get("native.notify.notSent", "Message not sent"),
        error.to_string(),
        None,
        |_| {},
    );
}

/// A message may have gone out or not, and Envelope could not find out. It is
/// not sent again unless the person says so.
pub fn send_unclear(app: &AppHandle, subject: &str) {
    if crate::windows::main_shown(app) || !enabled(app, "notifications") {
        return;
    }
    let advice = strings::get(
        "native.notify.unclearText",
        "Look in Sent before you send it again.",
    );
    let body = match subject.trim() {
        "" => advice,
        subject => format!("{subject}\n{advice}"),
    };
    show(
        app,
        strings::get("native.notify.unclear", "Message may not have been sent"),
        body,
        None,
        |_| {},
    );
}

/// The server has ended the session of this computer. Without a word, nobody
/// would know why no mail comes any more.
pub fn signed_out(app: &AppHandle) {
    if crate::windows::main_shown(app) || !enabled(app, "notifications") {
        return;
    }
    show(
        app,
        strings::get("native.notify.signedOut", "Signed out of Envelope"),
        strings::get(
            "native.notify.signedOutText",
            "Sign in again to get your mail on this computer.",
        ),
        None,
        |_| {},
    );
}

/// Text as markup that says just that: what a stranger wrote in a message must
/// not become a link or fetch a picture.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Without the marks that turn the direction of text around, with which one
/// line can be made to read like another. Letters have a direction of their
/// own.
fn straight(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn chrono_like(start_ms: i64) -> String {
    let mins = (start_ms - now_ms()) / 60_000;
    match mins {
        m if m <= 0 => strings::get("native.reminder.now", "Starting now"),
        1 => strings::get("native.reminder.inOneMinute", "In 1 minute"),
        m if m < 60 => strings::fill(
            "native.reminder.inMinutes",
            "In {minutes} minutes",
            &[("minutes", &m.to_string())],
        ),
        m if m % 60 == 0 => strings::fill(
            "native.reminder.inWholeHours",
            "In {hours} h",
            &[("hours", &(m / 60).to_string())],
        ),
        m => strings::fill(
            "native.reminder.inHours",
            "In {hours} h {minutes} min",
            &[
                ("hours", &(m / 60).to_string()),
                ("minutes", &(m % 60).to_string()),
            ],
        ),
    }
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
    fn a_line_reads_as_it_is_written() {
        assert_eq!(straight("Invoice\u{202e}fdp.exe\u{2069}"), "Invoicefdp.exe");
        assert_eq!(straight("שלום, Dana"), "שלום, Dana");
    }
}
