//! Notifications for people who are not looking: web push (RFC 8030), sealed
//! for the browser (RFC 8291) and signed as ours (RFC 8292), or by Apple
//! (apple.rs). What is notified of, and when not, is as on the desktop
//! (`src-tauri/src/notify.rs`); the words are those of who shows it, which
//! knows the person's language.

use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use envelope_cloud::{Error, PushTarget, Result};
use envelope_core::Engine;
use envelope_core::model::{EngineEvent, FolderRole, ThreadSummary};
use futures::{StreamExt, stream};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::Instant;
use url::Url;
use uuid::Uuid;
use web_push_native::WebPushBuilder;
use web_push_native::jwt_simple::algorithms::{ECDSAP256KeyPairLike, ES256KeyPair};
use web_push_native::p256::PublicKey;

use crate::apple::{self, Apple, Letter, Took};
use crate::room::{Room, blocking};
use crate::rooms::Inner;
use crate::slip::{About, Pen};
use crate::told::{By, Found, Note, Of};

/// Conversations told of in one notification.
const THREADS: usize = 4;
/// Characters of a line, and fewer where all of it would not fit.
const LINE: usize = 140;
const SNIPPET: usize = 240;
/// Bytes that push services take of one message, sealed.
const MOST: usize = 4096;
/// Push services answer quickly or not at all.
const PATIENCE: Duration = Duration::from_secs(20);

pub(crate) struct Pusher {
    key: ES256KeyPair,
    /// `applicationServerKey` of browsers.
    pub public: String,
    /// Writes what the buttons of a notification need.
    pub pen: Pen,
    /// Where push services complain.
    contact: String,
    /// For iPhones, where this server has a key of Apple's.
    apple: Option<Apple>,
    http: OnceLock<Option<reqwest::Client>>,
    /// Tests push to a server of their own, which has no certificate.
    plain: bool,
}

/// How a push service took a message.
#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Yes,
    /// The browser does not want any more: forget it.
    Gone,
    No(String),
}

impl Pusher {
    pub fn new(private_key: &str, public_url: &Url) -> Result<Pusher> {
        let wrong = |why: String| Error::Internal(format!("ENVELOPE_VAPID_PRIVATE_KEY: {why}"));
        let bytes = decode(private_key).ok_or_else(|| wrong("not base64url".into()))?;
        let key = ES256KeyPair::from_bytes(&bytes).map_err(|e| wrong(e.to_string()))?;
        let public = key.key_pair().public_key().to_bytes_uncompressed();
        Ok(Pusher {
            public: BASE64_URL_SAFE_NO_PAD.encode(public),
            pen: Pen::new(&bytes),
            key,
            contact: public_url.as_str().trim_end_matches('/').to_owned(),
            apple: None,
            http: OnceLock::new(),
            plain: false,
        })
    }

    /// Sends to iPhones as well.
    pub fn with_apple(mut self, apple: Apple) -> Pusher {
        self.apple = Some(apple);
        self
    }

    /// Whether iPhones can be sent to.
    pub fn reaches_apple(&self) -> bool {
        self.apple.is_some()
    }

    #[cfg(test)]
    pub fn plain(mut self) -> Pusher {
        self.plain = true;
        self
    }

    /// Addresses come from browsers, that is, from anybody: the shared client
    /// keeps to the public internet, and nothing is followed elsewhere.
    fn http(&self) -> Option<&reqwest::Client> {
        self.http
            .get_or_init(|| {
                envelope_net::http()
                    .https_only(!self.plain)
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(PATIENCE)
                    .build()
                    .inspect_err(|e| tracing::error!("no push notifications: {e}"))
                    .ok()
            })
            .as_ref()
    }

    /// Whether a browser's subscription is one that can be sent to.
    pub fn check(&self, target: &PushTarget) -> Result<()> {
        let wrong = || Error::Invalid("This browser's subscription cannot be used.".into());
        if target.endpoint.len() > 2048 {
            return Err(wrong());
        }
        let url: Url = target.endpoint.parse().map_err(|_| wrong())?;
        let https = url.scheme() == "https" || self.plain;
        // Names are looked at as they are connected to; an address that says
        // by itself that it is not for us need not be kept.
        if !https
            || envelope_net::check(&url).is_err()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(wrong());
        }
        if Apple::is_for(&url) {
            if self.apple.is_none() {
                return Err(Error::Invalid("This server cannot send to iPhones.".into()));
            }
            if !Apple::names_a_device(&url) {
                return Err(wrong());
            }
        }
        keys(target).map(|_| ()).ok_or_else(wrong)
    }

    /// Bytes that a message to this one may have before it is sealed.
    fn room(target: &PushTarget) -> usize {
        match target.endpoint.parse() {
            Ok(url) if Apple::is_for(&url) => Apple::room(),
            _ => MOST - apple::SEAL,
        }
    }

    async fn send(&self, target: &PushTarget, text: &str, message: &Message) -> Sent {
        let (Some((public, auth)), Ok(url)) = (keys(target), target.endpoint.parse::<Url>()) else {
            return Sent::Gone;
        };
        let Some(http) = self.http() else {
            return Sent::No("no client".into());
        };
        if Apple::is_for(&url) {
            return match &self.apple {
                Some(apple) => self.by_apple(apple, http, target, text, message).await,
                None => Sent::No("no key of Apple's".into()),
            };
        }
        let Ok(endpoint) = target.endpoint.parse() else {
            return Sent::Gone;
        };
        let sealed = WebPushBuilder::new(endpoint, public, auth)
            .with_valid_duration(message.lasts)
            .with_vapid(&self.key, &self.contact)
            .build(text.as_bytes());
        let request = match sealed {
            Ok(request) => request,
            Err(e) => return Sent::No(e.to_string()),
        };
        let (parts, body) = request.into_parts();
        for last in [false, true] {
            let answer = http
                .post(&target.endpoint)
                .headers(parts.headers.clone())
                .headers(message.haste())
                .body(body.clone())
                .send()
                .await;
            let wait = match answer {
                Ok(r) if r.status().is_success() => return Sent::Yes,
                Ok(r) => match r.status() {
                    StatusCode::NOT_FOUND | StatusCode::GONE => return Sent::Gone,
                    s if s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS => {
                        if last {
                            return Sent::No(s.to_string());
                        }
                        r.headers()
                            .get(http::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok()?.parse().ok())
                            .unwrap_or(5)
                    }
                    s => return Sent::No(s.to_string()),
                },
                Err(e) if last => return Sent::No(e.without_url().to_string()),
                Err(_) => 5,
            };
            tokio::time::sleep(Duration::from_secs(wait.min(60))).await;
        }
        Sent::No("no answer".into())
    }

    async fn by_apple(
        &self,
        apple: &Apple,
        http: &reqwest::Client,
        target: &PushTarget,
        text: &str,
        message: &Message,
    ) -> Sent {
        let Some((public, auth)) = keys(target) else {
            return Sent::Gone;
        };
        let sealed = match web_push_native::encrypt(text.into(), &public, &auth) {
            Ok(sealed) => sealed,
            Err(e) => return Sent::No(e.to_string()),
        };
        let letter = Letter {
            sealed: &sealed,
            about: &message.known_by(),
            silent: message.body["silent"] == true,
            shows: !message.quiet,
            lasts: message.lasts,
        };
        for last in [false, true] {
            let request = match apple.letter(http, &target.endpoint, &letter) {
                Ok(request) => request,
                Err(why) => return Sent::No(why),
            };
            match request.send().await {
                Ok(answer) => match apple::took(answer).await {
                    Took::Yes => return Sent::Yes,
                    Took::Gone => return Sent::Gone,
                    Took::No(why) => return Sent::No(why),
                    Took::Renew if !last => {
                        apple.renew();
                        continue;
                    }
                    Took::Renew => return Sent::No("no signature is new enough".into()),
                    Took::Later if last => return Sent::No("Apple is busy".into()),
                    Took::Later => {}
                },
                Err(e) if last => return Sent::No(e.without_url().to_string()),
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Sent::No("no answer".into())
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    BASE64_URL_SAFE_NO_PAD
        .decode(text.trim().trim_end_matches('='))
        .ok()
}

/// A browser's public key and shared secret.
fn keys(target: &PushTarget) -> Option<(PublicKey, [u8; 16])> {
    let public = PublicKey::from_sec1_bytes(&decode(&target.p256dh)?).ok()?;
    let auth = decode(&target.auth)?.try_into().ok()?;
    Some((public, auth))
}

/// What to tell, and for how long it is worth telling.
struct Message {
    body: Value,
    lasts: Duration,
    /// The one thing that its buttons are about, if it has some.
    about: Option<About>,
    /// It shows nothing: only what is gone.
    quiet: bool,
}

impl Message {
    /// As one of the person's devices gets it.
    fn text(&self, pen: &Pen, user: Uuid, target: &PushTarget) -> String {
        let mut body = self.body.clone();
        if let Some(about) = self.about {
            let now = envelope_core::db::now_ms();
            body["slip"] = pen.write(user, about, target, now).into();
        }
        let room = Pusher::room(target);
        let mut text = body.to_string();
        let mut most = SNIPPET;
        while text.len() > room && most > 8 {
            most /= 2;
            shorten(&mut body, most);
            text = body.to_string();
        }
        text
    }

    /// How a push service is to go about it.
    fn haste(&self) -> HeaderMap {
        let headers: &[(&str, &str)] = match self.quiet {
            false => &[("urgency", "high")],
            // A phone need not wake up for it, and the newest says it all.
            true => &[("urgency", "normal"), ("topic", "gone")],
        };
        let headers = headers.iter().map(|(name, value)| {
            let name = HeaderName::from_static(name);
            (name, HeaderValue::from_static(value))
        });
        headers.collect()
    }

    /// What nobody needs any more goes with it.
    fn takes(&mut self, found: Found) {
        if !found.gone.is_empty() {
            self.body["gone"] = found.gone.into();
        }
    }

    /// What it is about, as the shell writes it (`About` in notify.rs): a
    /// newer one about the same takes its place.
    fn known_by(&self) -> String {
        let of = |key: &str| &self.body[key];
        match of("type").as_str() {
            Some("newMail") if *of("count") == 1 => {
                json!({ "mail": self.body["threads"][0]["id"] })
            }
            Some("newMail") => json!({ "mail": null }),
            Some("followUp") => json!({ "followUp": of("threadId") }),
            Some("taskDue") => json!({ "task": of("taskId") }),
            Some("reminder") => {
                json!({ "event": { "id": of("eventId"), "start": of("start") } })
            }
            _ => "envelope".into(),
        }
        .to_string()
    }
}

/// Cuts everything that people wrote.
fn shorten(value: &mut Value, most: usize) {
    match value {
        Value::Object(all) => {
            for (key, value) in all {
                if !matches!(key.as_str(), "type" | "slip" | "email" | "gone") {
                    shorten(value, most);
                }
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|value| shorten(value, most)),
        Value::String(text) => *text = cut(text, most),
        _ => {}
    }
}

/// Whether an event may notify at all; the settings come later.
pub(crate) fn may_notify(event: &EngineEvent) -> bool {
    matches!(
        event,
        EngineEvent::NewMail { .. }
            | EngineEvent::Reminder { .. }
            | EngineEvent::TaskDue { .. }
            | EngineEvent::FollowUpDue { .. }
            | EngineEvent::SendFailed { .. }
            | EngineEvent::SendUnclear { .. }
    )
}

/// Tells the person's browsers of an event, unless a window of theirs is in
/// front, which shows it.
pub(crate) async fn notify(inner: &Inner, room: &Arc<Room>, event: &EngineEvent) {
    let Some(pusher) = &inner.pusher else {
        return;
    };
    if room.in_front() || room.is_lost() {
        return;
    }
    let person = inner.person(room.user);
    let Ok(_sending) = person.limits.notification() else {
        tracing::warn!(user = %room.user, "too many notifications at once: one is left out");
        return;
    };
    // Cheapest first: most people have no browser that wants to know.
    let targets = match inner.directory.push_targets(room.user).await {
        Ok(targets) if targets.is_empty() => return,
        Ok(targets) => targets,
        Err(e) => {
            tracing::warn!(user = %room.user, error = ?e, "cannot tell whom to notify");
            return;
        }
    };
    let message = blocking({
        let (room, event) = (room.clone(), event.clone());
        move || {
            let message = message(&room.engine, &event);
            Ok(message.map(|mut message| {
                let found = room.told.look(&room.engine, note(&event, &message));
                room.told.all_know(found.last);
                message.takes(found);
                message
            }))
        }
    })
    .await;
    if let Ok(Some(message)) = message {
        send_all(inner, room, pusher, targets, &message).await;
    }
}

/// Something changed that devices may have been told of. In a moment those that
/// can hear it quietly are told what nobody needs any more.
pub(crate) fn changed(inner: &Arc<Inner>, room: &Arc<Room>, event: &EngineEvent, on: &Handle) {
    if let Some(at) = room.told.changed(event, inner.timing.quietly) {
        // The mailbox may close meanwhile.
        on.spawn(take_back(Arc::downgrade(inner), Arc::downgrade(room), at));
    }
}

async fn take_back(inner: Weak<Inner>, room: Weak<Room>, at: Instant) {
    let mut next = Some(at);
    while let Some(at) = next {
        tokio::time::sleep_until(at).await;
        let (Some(inner), Some(room)) = (inner.upgrade(), room.upgrade()) else {
            return;
        };
        if !room.told.is_time(at) {
            return;
        }
        next = tell_gone(&inner, &room).await;
    }
}

/// Says when to look again, for those that have to wait.
async fn tell_gone(inner: &Inner, room: &Arc<Room>) -> Option<Instant> {
    let pusher = inner.pusher.as_ref()?;
    if room.is_lost() || room.closing.is_cancelled() {
        return None;
    }
    let found = blocking({
        let room = room.clone();
        move || Ok(room.told.look(&room.engine, None))
    });
    let found = found.await.ok().filter(|found| !found.gone.is_empty())?;
    let person = inner.person(room.user);
    let _sending = person.limits.notification().ok()?;
    let mut targets = inner.directory.push_targets(room.user).await.ok()?;
    // An app that somebody looks at takes them back by itself.
    targets.retain(|t| t.app.is_some_and(|app| !room.is_in_front(app)));
    let mut wait: Option<Duration> = None;
    for by in [By::Apple, By::Others] {
        if !targets.iter().any(|t| service(t) == by) {
            continue;
        }
        let hear = room.told.hear(by, found.last);
        if hear.is_none_or(|wait| !wait.is_zero()) {
            targets.retain(|t| service(t) != by);
            wait = wait.into_iter().chain(hear).min();
        }
    }
    if !targets.is_empty() {
        let mailbox = room.clone();
        let unread = blocking(move || Ok(unread(&mailbox.engine))).await.ok()?;
        let (gone, at) = (found.gone, found.at);
        let message = Message {
            body: json!({ "type": "gone", "gone": gone, "unread": unread, "at": at }),
            lasts: Duration::from_secs(12 * 60 * 60),
            about: None,
            quiet: true,
        };
        send_all(inner, room, pusher, targets, &message).await;
    }
    room.told.looks_in(wait?)
}

fn service(target: &PushTarget) -> By {
    let is_apple = |url: Url| Apple::is_for(&url);
    match target.endpoint.parse().is_ok_and(is_apple) {
        true => By::Apple,
        false => By::Others,
    }
}

/// What a device may show of an event until nobody needs it any more.
fn note(event: &EngineEvent, message: &Message) -> Option<Note> {
    let of = match event {
        EngineEvent::NewMail { threads, .. } => Of::Mail(
            threads
                .iter()
                .map(|t| t.thread_id.unwrap_or(t.id))
                .collect(),
        ),
        EngineEvent::TaskDue { task_id, .. } => Of::Task(*task_id),
        EngineEvent::FollowUpDue { thread_id, .. } => Of::FollowUp(*thread_id),
        _ => return None,
    };
    Some(Note {
        about: message.known_by(),
        of,
        at: message.body["at"].as_i64()?,
    })
}

async fn send_all(
    inner: &Inner,
    room: &Room,
    pusher: &Pusher,
    targets: Vec<PushTarget>,
    message: &Message,
) {
    stream::iter(targets)
        .for_each_concurrent(4, |target| {
            async move {
                let text = message.text(&pusher.pen, room.user, &target);
                // Not the address: whoever has it can send to it.
                let host = target.endpoint.parse::<Url>().ok();
                let host = host.as_ref().and_then(|u| u.host_str());
                match pusher.send(&target, &text, message).await {
                    Sent::Yes => {
                        let what = message.body["type"].as_str();
                        tracing::debug!(user = %room.user, host, what, "told a device");
                    }
                    Sent::Gone => {
                        let gone = inner
                            .directory
                            .remove_push_target(room.user, &target.endpoint);
                        if let Err(e) = gone.await {
                            tracing::warn!(user = %room.user, error = ?e, "a push target stays");
                        }
                    }
                    Sent::No(why) => {
                        tracing::warn!(user = %room.user, host, why, "a notification was not sent");
                    }
                }
            }
        })
        .await;
}

fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(most - 1).collect();
    out.push('…');
    out
}

/// The unread mail of the inboxes, which the icon on a phone shows.
fn unread(engine: &Engine) -> Option<i64> {
    let folders = engine.folders().ok()?;
    let inboxes = folders.iter().filter(|f| f.role == Some(FolderRole::Inbox));
    Some(inboxes.map(|f| f.unread_count).sum())
}

/// What to tell of an event, by the settings of the person.
fn message(engine: &Engine, event: &EngineEvent) -> Option<Message> {
    let setting = |key: &str| engine.get_setting(key).ok().flatten();
    let on = |key: &str| setting(key).and_then(|v| v.as_bool()).unwrap_or(true);
    let silent = || !on("notificationSound");
    let at = envelope_core::db::now_ms();
    // Push services refuse a signature that is good for more than a day.
    let hours = |n: u64| Duration::from_secs(n * 60 * 60);
    let about = match event {
        EngineEvent::NewMail { threads, .. } => match threads.as_slice() {
            [t] => Some(About::Mail(t.thread_id.unwrap_or(t.id))),
            _ => None,
        },
        EngineEvent::TaskDue { task_id, .. } => Some(About::Task(*task_id)),
        _ => None,
    };
    let (body, lasts) = match event {
        EngineEvent::NewMail {
            account_id,
            threads,
        } if on("notifications") && !threads.is_empty() => {
            // Previews are off in the list: then they are nowhere.
            let snippets = setting("previewLines").and_then(|v| v.as_i64()) != Some(0);
            let one = |t: &ThreadSummary| {
                let from = t.participants.last();
                let name = from.map(|p| match &p.name {
                    Some(name) if !name.trim().is_empty() => name.as_str(),
                    _ => p.email.as_str(),
                });
                let mut thread = json!({
                    "id": t.thread_id.unwrap_or(t.id),
                    "from": cut(name.unwrap_or_default(), LINE),
                    "email": cut(from.map_or("", |p| &p.email), LINE),
                    "subject": cut(&t.subject, LINE),
                });
                // A person has a colour of their own, and a machine has none.
                if t.category.as_deref().is_some_and(|c| c != "people") {
                    thread["machine"] = true.into();
                }
                if snippets {
                    thread["snippet"] = cut(&t.snippet, SNIPPET).into();
                }
                thread
            };
            let body = json!({
                "type": "newMail",
                "accountId": account_id,
                "count": threads.len(),
                "threads": threads.iter().take(THREADS).map(one).collect::<Vec<Value>>(),
                "unread": unread(engine),
                "silent": silent(),
                "at": at,
            });
            (body, hours(12))
        }
        EngineEvent::FollowUpDue { thread_id, subject }
            if !subject.is_empty() && on("notifications") =>
        {
            let body = json!({
                "type": "followUp",
                "threadId": thread_id,
                "subject": cut(subject, LINE),
                "silent": true,
                "at": at,
            });
            (body, hours(12))
        }
        EngineEvent::TaskDue {
            task_id,
            title,
            due_at,
        } if on("taskNotifications") => {
            let body = json!({
                "type": "taskDue",
                "taskId": task_id,
                "title": cut(title, LINE),
                "dueAt": due_at,
                "silent": silent(),
                "at": at,
            });
            (body, hours(12))
        }
        EngineEvent::Reminder {
            event_id,
            title,
            start,
            location,
        } if on("calendarNotifications") => {
            let body = json!({
                "type": "reminder",
                "eventId": event_id,
                "title": cut(title, LINE),
                "start": start,
                "location": location.as_deref().filter(|l| !l.trim().is_empty()).map(|l| cut(l, LINE)),
                "silent": silent(),
                "at": at,
            });
            // Of no use once it is over; the phone may have been off.
            let left = (start - at).max(0) as u64 / 1000 + 30 * 60;
            (body, Duration::from_secs(left).min(hours(12)))
        }
        EngineEvent::SendFailed {
            outbox_id,
            error,
            retrying: false,
        } if on("notifications") => {
            let body = json!({
                "type": "sendFailed",
                "outboxId": outbox_id,
                "error": cut(error, LINE),
                "silent": true,
                "at": at,
            });
            (body, hours(12))
        }
        EngineEvent::SendUnclear { outbox_id, subject } if on("notifications") => {
            let body = json!({
                "type": "sendUnclear",
                "outboxId": outbox_id,
                "subject": cut(subject, LINE),
                "silent": true,
                "at": at,
            });
            (body, hours(12))
        }
        _ => return None,
    };
    Some(Message {
        body,
        lasts,
        about,
        quiet: false,
    })
}

#[cfg(test)]
mod tests {
    use envelope_net::testing::{Trap, run_alone};
    use web_push_native::p256::SecretKey;

    use super::*;

    #[test]
    fn nothing_is_sent_into_the_servers_own_network() {
        run_alone("push::tests::as_on_a_server", &[]);
    }

    #[tokio::test(start_paused = true)]
    #[ignore = "its process reaches nothing but the internet; the test above runs it"]
    async fn as_on_a_server() {
        envelope_net::set_reach(envelope_net::Reach::Public);
        let trap = Trap::set();
        let key = BASE64_URL_SAFE_NO_PAD.encode([9; 32]);
        let pusher = Pusher::new(&key, &"https://mail.example.net".parse().unwrap()).unwrap();
        // Without this only half of them would get as far as the guard.
        let pusher = pusher.plain();
        let browser = SecretKey::from_slice(&[7; 32]).unwrap().public_key();
        for origin in [trap.origins("http"), trap.origins("https")].concat() {
            let target = PushTarget {
                endpoint: format!("{origin}/push"),
                p256dh: BASE64_URL_SAFE_NO_PAD.encode(browser.to_sec1_bytes()),
                auth: BASE64_URL_SAFE_NO_PAD.encode([5; 16]),
                app: None,
            };
            // A name is only found out as it is connected to.
            let named = origin.contains("localhost");
            assert_eq!(pusher.check(&target).is_ok(), named, "{origin}");
            let message = Message {
                body: json!({}),
                lasts: Duration::from_secs(60),
                about: None,
                quiet: false,
            };
            let sent = pusher.send(&target, "{}", &message).await;
            assert!(matches!(sent, Sent::No(_)), "{origin}: {sent:?}");
        }
        trap.assert_untouched();
    }
}
