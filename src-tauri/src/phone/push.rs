//! Notifications where Envelope does not run: the server sends them to the
//! phone, which shows them by itself. What Envelope hears of while it runs it
//! need not tell of a second time then.

use std::sync::atomic::{AtomicBool, Ordering};

use envelope_client::Failure;
use envelope_model::ThreadPage;
use envelope_phone::{May, PushTo, phone};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::account::R;
use crate::cloud::Cloud;
use crate::notify::About;
use crate::state::{self, AppState};

use super::windows;

/// The person wants none on this phone. Kept here: another one of theirs is
/// asked by itself.
const OFF: &str = "noticesOff";
/// The server knows where to send them. Kept, too: at the next start they have
/// come already.
const COMES: &str = "noticesCome";

/// The server tells what happened since Envelope last listened.
static BEHIND: AtomicBool = AtomicBool::new(false);
/// Nothing on this phone would bring them.
static NOBODY: AtomicBool = AtomicBool::new(false);
/// What the server knows this phone by.
static ENDPOINT: Mutex<Option<String>> = Mutex::new(None);

/// Whether the server tells of what happens. It leaves that to Envelope while
/// somebody looks at it, but not what happened before.
pub fn tells(app: &AppHandle) -> bool {
    comes(app) && (BEHIND.load(Ordering::SeqCst) || !windows::in_front(app))
}

/// Envelope listens to the server again, and hears first what it missed.
pub fn catches_up(yes: bool) {
    BEHIND.store(yes, Ordering::SeqCst);
}

pub fn is_off(app: &AppHandle) -> bool {
    is_set(app, OFF)
}

fn comes(app: &AppHandle) -> bool {
    is_set(app, COMES)
}

fn is_set(app: &AppHandle, key: &str) -> bool {
    state::setting(app, key).is_some_and(|value| value == true)
}

fn set(app: &AppHandle, key: &str, value: bool) -> R<()> {
    if is_set(app, key) != value {
        cloud(app).set_here(key, &json!(value))?;
    }
    Ok(())
}

/// Somebody is signed in and has mail to be told of: asks whether Envelope
/// may, unless it did before, and tells the server where they are.
pub async fn begin(app: &AppHandle) {
    if is_off(app) || !phone(app).ask_to_notify(false).await {
        return;
    }
    if let Err(e) = connect(app).await {
        // It is tried again when Envelope comes to the front.
        tracing::info!("no notifications from the server yet: {e}");
    }
}

/// Envelope is in front again: the network may be, too.
pub fn again(app: &AppHandle) {
    let knows = ENDPOINT.lock().is_some();
    if knows || NOBODY.load(Ordering::SeqCst) || is_off(app) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if phone(&app).may_notify().await == May::Yes && cloud(&app).has_mailbox().await {
            let _ = connect(&app).await;
        }
    });
}

async fn connect(app: &AppHandle) -> R<()> {
    #[derive(Deserialize)]
    struct Key {
        key: Option<String>,
        /// Whether it reaches iPhones, which only Apple does.
        #[serde(default)]
        apple: bool,
    }
    let cloud = cloud(app);
    let answer = cloud.client().request("GET", "/api/push/key", None).await?;
    let Key { key, apple } = serde_json::from_str(&answer).map_err(crate::account::failed)?;
    match key.filter(|_| apple || cfg!(not(target_os = "ios"))) {
        Some(key) => phone(app).push(Some(&key), cloud.server().as_str()),
        // This server sends none here. Envelope tells of what it finds itself.
        None => set(app, COMES, false)?,
    }
    Ok(())
}

/// The phone says where the server can send them, or why nowhere.
pub fn came(app: &AppHandle, to: Option<PushTo>, why: Option<String>) {
    let Some(to) = to else {
        NOBODY.store(why.as_deref() == Some("nobody"), Ordering::SeqCst);
        // Without a network, for one, what the server knew before holds.
        if NOBODY.load(Ordering::SeqCst) || why.as_deref() == Some("ended") {
            let _ = set(app, COMES, false);
        }
        return tracing::info!(why, "no notifications from the server");
    };
    NOBODY.store(false, Ordering::SeqCst);
    if is_off(app) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let keys = json!({ "p256dh": to.p256dh, "auth": to.auth });
        let body = json!({ "endpoint": to.endpoint, "keys": keys }).to_string();
        let told = cloud(&app)
            .client()
            .request("POST", "/api/push", Some(&body))
            .await;
        match told {
            Ok(_) => {
                *ENDPOINT.lock() = Some(to.endpoint);
                let _ = set(&app, COMES, true);
            }
            Err(e) => tracing::warn!("the server does not know where this phone is: {e}"),
        }
    });
}

/// Nobody is signed in here any more. The server forgot the phone with that.
pub fn end(app: &AppHandle) {
    let _ = set(app, COMES, false);
    *ENDPOINT.lock() = None;
    phone(app).push(None, "");
}

/// Takes back those about messages that somebody has read or put away
/// meanwhile, on whatever device.
pub async fn clear(app: &AppHandle) {
    let shown = phone(app).notified().await;
    let mail: Vec<(String, Option<i64>)> = shown
        .into_iter()
        .filter_map(|about| match serde_json::from_str(&about) {
            Ok(About::Mail(thread)) => Some((about, thread)),
            _ => None,
        })
        .collect();
    if mail.is_empty() {
        return;
    }
    let query = json!({ "query": {
        "mailbox": { "kind": "unified", "role": "inbox" },
        "filter": { "unread": true },
        "sort": "newest", "messages": false, "offset": 0, "limit": 200,
    } });
    let Ok(unread) = cloud(app).ask::<ThreadPage>("threads", &query).await else {
        return;
    };
    let is_unread = |id: i64| {
        let mut all = unread.items.iter();
        all.any(|t| t.id == id || t.thread_id == Some(id))
    };
    let done: Vec<String> = mail
        .into_iter()
        .filter(|(_, thread)| match thread {
            Some(id) => !is_unread(*id),
            // Of several at once: who looks at the list has seen them.
            None => unread.items.is_empty() || windows::in_front(app),
        })
        .map(|(about, _)| about)
        .collect();
    if !done.is_empty() {
        phone(app).unnotify(&done);
    }
}

fn cloud(app: &AppHandle) -> Cloud {
    app.state::<AppState>().cloud()
}

// ----- what the interface asks ---------------------------------------------------

/// Whether this phone shows any: `on`, `off`, `denied` by the phone, or
/// `unsupported` where nothing would bring them.
#[tauri::command]
pub async fn push_state(app: AppHandle) -> R<&'static str> {
    Ok(match phone(&app).may_notify().await {
        May::No => "denied",
        _ if NOBODY.load(Ordering::SeqCst) => "unsupported",
        May::Yes if !is_off(&app) => "on",
        May::Yes | May::Unasked => "off",
    })
}

/// The person wants them. Where the phone does not let Envelope ask any more,
/// it shows them where they can say it.
#[tauri::command]
pub async fn push_enable(app: AppHandle) -> R<()> {
    let phone = phone(&app);
    if phone.may_notify().await == May::No {
        phone.notify_settings();
        return Ok(());
    }
    if !phone.ask_to_notify(true).await {
        return Ok(());
    }
    set(&app, OFF, false)?;
    connect(&app).await
}

#[tauri::command]
pub async fn push_disable(app: AppHandle) -> R<()> {
    set(&app, OFF, true)?;
    set(&app, COMES, false)?;
    phone(&app).push(None, "");
    let known = ENDPOINT.lock().take();
    if let Some(endpoint) = known {
        let body = json!({ "endpoint": endpoint }).to_string();
        let client = cloud(&app).client().clone();
        // Without a network the phone's own answer to the next one ends them.
        let told: Result<_, Failure> = client.request("DELETE", "/api/push", Some(&body)).await;
        if let Err(e) = told {
            tracing::info!("the server still knows this phone: {e}");
        }
    }
    Ok(())
}
