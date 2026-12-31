//! Notifications with click-to-open.

use std::time::Instant;

use envelope_model::ThreadSummary;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::AppHandle;

use crate::{main_window, state, strings, system, windows};

/// One to show.
pub struct Note {
    pub title: String,
    /// The first line, where a system has one of its own for it.
    pub line: Option<String>,
    pub text: String,
    /// A sound of the desktop's sound theme.
    pub sound: Option<&'static str>,
    pub about: About,
}

/// What a notification is about: a click leads there. Some systems keep it
/// with the notification, and tell of the click when Envelope runs again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum About {
    /// A conversation, or none in particular.
    Mail(Option<i64>),
    /// A conversation that nobody answers.
    FollowUp(i64),
    Event {
        id: i64,
        start: i64,
    },
    Task(i64),
    Envelope,
}

/// A button on a notification: its action, the key of its text, and that in
/// English.
pub type Button = (&'static str, &'static str, &'static str);
/// What can be done with one new message.
pub const WITH_MAIL: &[Button] = &[
    ("archive", "native.notify.archive", "Archive"),
    ("read", "native.notify.markRead", "Mark as Read"),
];
/// And with a task.
pub const WITH_TASK: &[Button] = &[("complete", "native.task.complete", "Mark as Done")];

impl About {
    /// What sort of thing that is.
    #[cfg(mobile)]
    pub fn sort(self) -> &'static str {
        match self {
            About::Mail(_) | About::FollowUp(_) => "mail",
            About::Event { .. } => "calendar",
            About::Task(_) => "tasks",
            About::Envelope => "envelope",
        }
    }

    /// The buttons it has. They act without opening the window.
    pub fn buttons(self) -> &'static [Button] {
        match self {
            About::Mail(Some(_)) => WITH_MAIL,
            About::Task(_) => WITH_TASK,
            _ => &[],
        }
    }
}

/// What a click does: on one of the buttons, or on the notification itself,
/// which brings the window up.
pub fn act(app: &AppHandle, about: About, action: &str) {
    match (about, action) {
        (About::Mail(Some(id)), "archive") => {
            state::run(app, "archive_from_inbox", json!({ "threadIds": [id] }));
        }
        (About::Mail(Some(id)), "read") => {
            let read = json!({ "threadIds": [id], "messageIds": [], "change": { "seen": true } });
            state::run(app, "set_flags", read);
        }
        (About::Task(id), "complete") => {
            state::run(app, "task_complete", json!({ "id": id, "completed": true }));
        }
        _ => {
            main_window::show(app, None);
            match about {
                About::Mail(id) => main_window::deliver(app, "open-thread", id),
                About::FollowUp(id) => main_window::deliver(app, "open-thread", Some(id)),
                About::Event { id, start } => {
                    main_window::deliver(app, "open-event", json!({ "id": id, "start": start }));
                }
                About::Task(id) => main_window::deliver(app, "open-task", id),
                About::Envelope => {}
            }
        }
    }
}

/// When the last one was shown.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether none was shown for this long.
#[cfg(desktop)]
pub fn silent_for(time: std::time::Duration) -> bool {
    LAST.lock().is_none_or(|last| last.elapsed() >= time)
}

fn enabled(app: &AppHandle, key: &str) -> bool {
    state::setting(app, key)
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// A phone hears of what happens in the mailbox from the server, too, whether
/// Envelope runs or not.
fn from_server(app: &AppHandle) -> bool {
    #[cfg(mobile)]
    return system::push::tells(app);
    #[cfg(desktop)]
    {
        let _ = app;
        false
    }
}

/// Whether to tell of something in the mailbox.
fn wanted(app: &AppHandle, key: &str) -> bool {
    !from_server(app) && enabled(app, key)
}

/// Shows one, as the system does it.
fn show(app: &AppHandle, note: Note) {
    *LAST.lock() = Some(Instant::now());
    let line = note.line.as_deref().map(straight);
    system::notify::show(
        app,
        Note {
            title: straight(&note.title),
            line,
            text: straight(&note.text),
            ..note
        },
    );
}

/// A sound of the desktop's sound theme, unless sounds are turned off in Settings.
fn sound(app: &AppHandle, name: &'static str) -> Option<&'static str> {
    enabled(app, "notificationSound").then_some(name)
}

pub fn new_mail(app: &AppHandle, account_id: i64, threads: &[ThreadSummary]) {
    let focused = windows::main_in_front(app);
    tracing::debug!(account_id, threads = threads.len(), focused, "new mail");
    if !wanted(app, "notifications") || focused || threads.is_empty() {
        return;
    }
    let (title, line, text, thread) = if let [t] = threads {
        let from = t
            .participants
            .last()
            .map(|p| p.name.clone().unwrap_or_else(|| p.email.clone()))
            .unwrap_or_default();
        (from, Some(t.subject.clone()), t.snippet.clone(), Some(t.id))
    } else {
        (
            strings::fill(
                "native.notify.newMessages",
                "{count} new messages",
                &[("count", &threads.len().to_string())],
            ),
            None,
            threads
                .iter()
                .take(4)
                .map(|t| format!("• {}", t.subject))
                .collect::<Vec<_>>()
                .join("\n"),
            None,
        )
    };
    let note = Note {
        title,
        line,
        text,
        sound: sound(app, "message-new-email"),
        about: About::Mail(thread),
    };
    show(app, note);
}

/// A sent message got no reply before its follow-up reminder.
pub fn follow_up(app: &AppHandle, thread_id: i64, subject: &str) {
    if !wanted(app, "notifications") {
        return;
    }
    let note = Note {
        title: strings::get("native.notify.noReply", "No reply yet"),
        line: Some(subject.to_owned()),
        text: strings::get("native.notify.followUp", "Follow up on this conversation?"),
        sound: None,
        about: About::FollowUp(thread_id),
    };
    show(app, note);
}

/// A task is due at this time of day. Clicking opens it; the button
/// completes it without opening the window.
pub fn task_due(app: &AppHandle, task_id: i64, title: &str, due_at: i64) {
    if !wanted(app, "taskNotifications") {
        return;
    }
    let late = (now_ms() - due_at) / 60_000;
    let text = if late < 1 {
        strings::get("native.task.dueNow", "Due now")
    } else {
        strings::fill(
            "native.task.overdue",
            "Overdue by {minutes} min",
            &[("minutes", &late.to_string())],
        )
    };
    let note = Note {
        title: title.to_string(),
        line: None,
        text,
        sound: sound(app, "alarm-clock-elapsed"),
        about: About::Task(task_id),
    };
    show(app, note);
}

pub fn reminder(app: &AppHandle, event_id: i64, title: &str, start: i64, location: Option<&str>) {
    if !wanted(app, "calendarNotifications") {
        return;
    }
    let when = chrono_like(start);
    let text = match location {
        Some(l) if !l.is_empty() => format!("{when} · {l}"),
        _ => when,
    };
    let note = Note {
        title: title.to_string(),
        line: None,
        text,
        sound: sound(app, "alarm-clock-elapsed"),
        about: About::Event {
            id: event_id,
            start,
        },
    };
    show(app, note);
}

/// Something about Envelope itself. The interface says it where it is on
/// screen; otherwise nobody would know.
fn say(app: &AppHandle, title: String, line: Option<String>, text: String) {
    if windows::main_shown(app) || !enabled(app, "notifications") {
        return;
    }
    let note = Note {
        title,
        line,
        text,
        sound: None,
        about: About::Envelope,
    };
    show(app, note);
}

/// A message could not be sent, for good.
pub fn send_failed(app: &AppHandle, error: &str) {
    if from_server(app) {
        return;
    }
    let title = strings::get("native.notify.notSent", "Message not sent");
    say(app, title, None, error.to_string());
}

/// A message may have gone out or not, and Envelope could not find out. It is
/// not sent again unless the person says so.
pub fn send_unclear(app: &AppHandle, subject: &str) {
    if from_server(app) {
        return;
    }
    let title = strings::get("native.notify.unclear", "Message may not have been sent");
    let subject = Some(subject.trim()).filter(|s| !s.is_empty());
    let advice = strings::get(
        "native.notify.unclearText",
        "Look in Sent before you send it again.",
    );
    say(app, title, subject.map(str::to_owned), advice);
}

/// The server has ended the session of this computer. Without a word, nobody
/// would know why no mail comes any more.
pub fn signed_out(app: &AppHandle) {
    let title = strings::get("native.notify.signedOut", "Signed out of Envelope");
    let text = strings::get(
        "native.notify.signedOutText",
        "Sign in again to get your mail on this computer.",
    );
    say(app, title, None, text);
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
    // It was on its way for a moment: of ten minutes, nine and a bit are left.
    let mins = ((start_ms - now_ms()) as f64 / 60_000.0).round() as i64;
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
    fn what_it_is_about_can_be_kept_with_it() {
        for about in [
            About::Mail(Some(7)),
            About::Mail(None),
            About::FollowUp(7),
            About::Event { id: 3, start: 9 },
            About::Task(5),
            About::Envelope,
        ] {
            let kept = serde_json::to_string(&about).unwrap();
            assert_eq!(
                serde_json::from_str::<About>(&kept).unwrap(),
                about,
                "{kept}"
            );
        }
        assert_eq!(About::Mail(Some(7)).buttons().len(), 2);
        assert!(About::Mail(None).buttons().is_empty());
    }

    #[test]
    fn a_line_reads_as_it_is_written() {
        assert_eq!(straight("Invoice\u{202e}fdp.exe\u{2069}"), "Invoicefdp.exe");
        assert_eq!(straight("שלום, Dana"), "שלום, Dana");
    }
}
