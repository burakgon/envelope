//! Engines on a server: several in one process, with the same account ids.
//! Nothing of one person reaches another, each lives in its own time zone,
//! and a closed one leaves nothing behind.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use chrono_tz::Tz;
use parking_lot::Mutex;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::calendar::EventInput;
use crate::db::{DbKey, now_ms};
use crate::sync::ews::EwsMail;
use crate::tasks::{TaskInput, TaskView};

/// The engine's events, kept for the test to look at.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<EngineEvent>>>);

impl EventSink for Events {
    fn emit(&self, event: EngineEvent) {
        self.0.lock().push(event);
    }
}

impl Events {
    fn reminders(&self) -> Vec<String> {
        self.0
            .lock()
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Reminder { title, .. } => Some(title.clone()),
                _ => None,
            })
            .collect()
    }

    fn due(&self) -> Vec<String> {
        self.0
            .lock()
            .iter()
            .filter_map(|e| match e {
                EngineEvent::TaskDue { title, .. } => Some(title.clone()),
                _ => None,
            })
            .collect()
    }
}

/// Somebody whose mailbox is on this server.
struct Person {
    engine: Engine,
    events: Events,
    dir: PathBuf,
    options: Options,
}

impl Drop for Person {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Person {
    fn new(number: u8, time_zone: Tz) -> Person {
        envelope_net::set_reach(envelope_net::Reach::Anywhere);
        let dir = std::env::temp_dir().join(format!("envelope-hosted-{}", uuid::Uuid::new_v4()));
        let mut db = DbOptions::hosted(DbKey::new([number; 32]));
        if !cfg!(feature = "cipher") {
            db.key = None;
        }
        let options = Options {
            paths: Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            db,
            secrets: SecretsAt::Sealed([number; 32]),
            hosted: true,
            time_zone: Some(time_zone),
        };
        let events = Events::default();
        let engine = Engine::start_with(options.clone(), events.clone()).unwrap();
        Person {
            engine,
            events,
            dir,
            options,
        }
    }

    /// Their only account, on the Exchange server at `url`. It is switched
    /// off, so that only the test connects.
    async fn exchange(&self, url: &str, auth: ExchangeAuth, password: &str) -> AccountRow {
        let config = AccountConfig {
            exchange: Some(ExchangeConfig {
                ews_url: url.into(),
                username: "CORP\\me".into(),
                auth,
                version: None,
            }),
            ..AccountConfig::default()
        };
        let id = self
            .engine
            .db
            .write(|tx| {
                let id = mail::insert_account(
                    tx,
                    AccountKind::Exchange,
                    "exchange",
                    "me@example.com",
                    "Me",
                    "#000",
                    &config,
                )?;
                tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [id])?;
                Ok(id)
            })
            .unwrap();
        self.engine
            .secrets
            .set(&secrets::password_key(id), password)
            .await
            .unwrap();
        self.engine.account_row(id).unwrap()
    }

    /// An event of an hour with a reminder `minutes` before it.
    async fn event(&self, title: &str, start: i64, minutes: i64) -> i64 {
        let calendar = self.engine.calendars().unwrap()[0].id;
        let input = EventInput {
            start,
            end: start + 3_600_000,
            alarms: vec![minutes],
            ..blank(calendar, title)
        };
        self.engine.create_event(input).await.unwrap()
    }

    /// Someone sends a file to their engine.
    fn upload(&self, name: &str, data: &[u8]) -> String {
        let (file, path) = self.engine.new_file(name).unwrap();
        std::fs::write(path, data).unwrap();
        format!("upload:{file}")
    }
}

fn blank(calendar_id: i64, title: &str) -> EventInput {
    serde_json::from_value(serde_json::json!({
        "calendarId": calendar_id,
        "summary": title,
        "allDay": false,
    }))
    .unwrap()
}

fn attached(account_id: i64, path: &str) -> DraftInput {
    DraftInput {
        account_id,
        to: vec![Address::new(None, "sam@example.com".to_string())],
        subject: "Plans".into(),
        html: "<p>Here</p>".into(),
        attachments: vec![DraftAttachment {
            filename: "plan.txt".into(),
            mime_type: "text/plain".into(),
            size: 4,
            path: Some(path.into()),
            attachment_id: None,
            message_id: None,
            content_id: None,
            inline: false,
        }],
        ..DraftInput::default()
    }
}

/// How much later than due something may come on a busy computer. The looks
/// that catch what was missed are half a minute apart at least.
const LATE: i64 = 10_000;

/// Waits until `done`, but not for the next look by the clock.
async fn until(what: &str, done: impl Fn() -> bool) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed() < Duration::from_secs(20), "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_and_credentials_stay_apart() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).insert_header("www-authenticate", "Basic"))
        .mount(&server)
        .await;
    let maya = Person::new(1, Tz::Asia__Tokyo);
    let sam = Person::new(2, Tz::America__New_York);
    let url = format!("{}/EWS/Exchange.asmx", server.uri());
    // The same account id, server and user name; only the passwords differ.
    let hers = maya.exchange(&url, ExchangeAuth::Basic, "one").await;
    let his = sam.exchange(&url, ExchangeAuth::Basic, "two").await;
    assert_eq!(hers.id, his.id);

    // By turns, so that whoever comes second meets what the first one left.
    for (person, account) in [(&maya, &hers), (&sam, &his), (&maya, &hers)] {
        let ews = EwsMail::for_account(&person.engine, account).await.unwrap();
        assert!(ews.client().folder_tree().await.is_err());
    }
    let mut seen: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| {
            let header = r.headers["authorization"].to_str().unwrap();
            let token = header.strip_prefix("Basic ").unwrap();
            let token = base64::engine::general_purpose::STANDARD
                .decode(token)
                .unwrap();
            String::from_utf8(token).unwrap()
        })
        .collect();
    seen.dedup();
    assert_eq!(seen, ["CORP\\me:one", "CORP\\me:two", "CORP\\me:one"]);

    // That one server turned out to take only Basic says nothing about the
    // other person's account of the same number.
    let auto = AccountRow {
        config: AccountConfig {
            exchange: Some(ExchangeConfig {
                auth: ExchangeAuth::Auto,
                ..hers.config.exchange.clone().unwrap()
            }),
            ..hers.config.clone()
        },
        ..hers.clone()
    };
    maya.engine
        .ews
        .basic_only
        .lock()
        .insert((auto.id, url.clone()));
    server.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).insert_header("www-authenticate", "Basic"))
        .mount(&server)
        .await;
    for person in [&maya, &sam] {
        let ews = EwsMail::for_account(&person.engine, &auto).await.unwrap();
        let _ = ews.client().folder_tree().await;
    }
    let schemes: Vec<bool> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| {
            r.headers
                .get("authorization")
                .is_some_and(|h| h.to_str().unwrap().starts_with("Basic "))
        })
        .collect();
    assert_eq!(schemes.first(), Some(&true), "she signs in with Basic");
    assert!(
        schemes[1..].iter().all(|basic| !basic) && schemes.len() > 1,
        "his password is not sent in the clear: {schemes:?}"
    );

    // One waiting for its calendars does not hold up the other.
    let lock = maya.engine.ews.calendar_lock(hers.id);
    let _held = lock.lock().await;
    assert!(sam.engine.ews.calendar_lock(his.id).try_lock().is_ok());

    // Each secret opens only with its owner's key.
    let key = secrets::password_key(hers.id);
    assert_eq!(
        maya.engine.secrets.get(&key).await.unwrap().as_deref(),
        Some("one")
    );
    assert_eq!(
        sam.engine.secrets.get(&key).await.unwrap().as_deref(),
        Some("two")
    );
    let sealed: Vec<u8> = maya
        .engine
        .db
        .read(|c| {
            Ok(
                c.query_row("SELECT value FROM secrets WHERE name = ?", [&key], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    sam.engine
        .db
        .write(|tx| {
            tx.execute(
                "INSERT INTO secrets (name, value) VALUES ('copied', ?1)
                 ON CONFLICT (name) DO UPDATE SET value = ?1",
                [&sealed],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(sam.engine.secrets.get("copied").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn reminders_reach_their_own_person_on_time_and_once() {
    let maya = Person::new(3, Tz::Asia__Tokyo);
    let sam = Person::new(4, Tz::America__New_York);
    let now = now_ms();
    // The same event id in both, due at different moments.
    let first = now + 3_000;
    let second = now + 4_000;
    let a = maya.event("Dentist", first + 600_000, 10).await;
    let b = sam.event("Stand-up", second + 600_000, 10).await;
    assert_eq!(a, b);
    let task = |title: &str, at: i64| TaskInput {
        list_id: 1,
        title: title.into(),
        due_at: Some(Some(at)),
        ..TaskInput::default()
    };
    maya.engine.ensure_local_task_list().unwrap();
    sam.engine.ensure_local_task_list().unwrap();
    sam.engine
        .create_task(task("Water the plants", second))
        .await
        .unwrap();

    until("her reminder", || !maya.events.reminders().is_empty()).await;
    assert!((0..LATE).contains(&(now_ms() - first)));
    until("his reminder", || !sam.events.reminders().is_empty()).await;
    assert!((0..LATE).contains(&(now_ms() - second)));
    until("his task", || !sam.events.due().is_empty()).await;
    // Changes make both look again, and nothing is said twice.
    maya.event("Lunch", now + 86_400_000, 10).await;
    sam.event("Lunch", now + 86_400_000, 10).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(maya.events.reminders(), ["Dentist"]);
    assert_eq!(sam.events.reminders(), ["Stand-up"]);
    assert_eq!(sam.events.due(), ["Water the plants"]);
    assert!(maya.events.due().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_due_while_the_server_restarts_still_goes_out() {
    let maya = Person::new(5, Tz::Asia__Tokyo);
    let due = now_ms() + 3_000;
    maya.event("Dentist", due + 600_000, 10).await;
    maya.engine.close().await;
    assert!(maya.events.reminders().is_empty());
    let left = (due - now_ms()).max(0) as u64;
    tokio::time::sleep(Duration::from_millis(left + 100)).await;
    let events = Events::default();
    let again = Engine::start_with(maya.options.clone(), events.clone()).unwrap();
    until("the reminder", || events.reminders() == ["Dentist"]).await;
    again.close().await;
    // It is not said again by the next one.
    let events = Events::default();
    let third = Engine::start_with(maya.options.clone(), events.clone()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(events.reminders().is_empty());
    third.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_stay_with_their_person_and_nothing_else_is_read() {
    let maya = Person::new(6, Tz::Asia__Tokyo);
    let sam = Person::new(7, Tz::America__New_York);
    let hers = maya.upload("plan.txt", b"hers");
    assert_eq!(
        std::fs::read(maya.engine.local_file(&hers).unwrap()).unwrap(),
        b"hers"
    );
    assert!(sam.engine.local_file(&hers).is_err(), "not his upload");

    let id = hers["upload:".len()..].split_once('/').unwrap().0;
    let outside = maya.dir.join("outside.txt");
    std::fs::write(&outside, b"the server's own").unwrap();
    for path in [
        "/etc/passwd",
        "etc/passwd",
        "../../data/envelope.db",
        "file:///etc/passwd",
        "upload:",
        "upload:/etc/passwd",
        "upload:../../data/envelope.db",
        "upload:not-an-id/plan.txt",
        "UPLOAD:x/plan.txt",
        outside.to_str().unwrap(),
        &format!("upload:{id}"),
        &format!("upload:{id}/"),
        &format!("upload:{id}/."),
        &format!("upload:{id}/.."),
        &format!("upload:{id}/../{id}/plan.txt"),
        &format!("upload:{id}//plan.txt"),
        &format!("upload:{id}/./plan.txt"),
        &format!("upload:{id}/plan.txt\0"),
        &format!("upload:{id}/plan.txt\n"),
        &format!("upload:{id}/..\\plan.txt"),
        &format!("upload:{id}/..\u{2215}plan.txt"),
        &format!("upload:{id}/..\u{2044}plan.txt"),
        &format!("upload:{id}/..\u{ff0f}plan.txt"),
        &format!("upload:{id}/..\u{ff3c}plan.txt"),
        &format!("upload:{id}/plan\u{2028}.txt"),
        &format!("upload:{id}/\u{202e}txt.nalp"),
        &format!("upload:{id}/{}", "a".repeat(300)),
        &format!("upload:{}/plan.txt", uuid::Uuid::new_v4()),
    ] {
        assert!(maya.engine.local_file(path).is_err(), "{path:?}");
    }

    // Links among the files do not lead out.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = maya.upload("link.txt", b"");
        let at = maya.engine.local_file(&link).unwrap();
        std::fs::remove_file(&at).unwrap();
        symlink(&outside, &at).unwrap();
        assert!(maya.engine.local_file(&link).is_err());
        let folder = uuid::Uuid::new_v4().simple().to_string();
        symlink(&maya.dir, maya.engine.files_dir().join(&folder)).unwrap();
        assert!(
            maya.engine
                .local_file(&format!("upload:{folder}/outside.txt"))
                .is_err()
        );
    }

    // The same through what takes paths from the interface.
    let account = maya.exchange("http://127.0.0.1:9/", ExchangeAuth::Basic, "x");
    let account = account.await.id;
    let his = sam.exchange("http://127.0.0.1:9/", ExchangeAuth::Basic, "x");
    assert_eq!(account, his.await.id);
    for path in ["/etc/passwd", outside.to_str().unwrap()] {
        let draft = attached(account, path);
        let sent = maya.engine.send(None, &draft, 60_000, None, None).await;
        assert!(sent.is_err(), "{path} was attached");
        assert!(maya.engine.open_file(path.as_ref()).await.is_err());
        assert!(
            maya.engine
                .import_contacts_file(path.as_ref(), 1, None)
                .await
                .is_err()
        );
        assert!(
            maya.engine
                .import_calendar_file(path.as_ref(), 1, None)
                .await
                .is_err()
        );
        assert!(maya.engine.file_part(path.as_ref(), "mp:1").await.is_err());
    }
    // A draft that names somebody else's file does not get at it.
    let stolen = attached(account, &hers);
    sam.engine.save_draft(None, &stolen, false).unwrap();
    assert!(
        sam.engine
            .send(None, &stolen, 60_000, None, None)
            .await
            .is_err()
    );
    let kept: i64 = sam
        .engine
        .db
        .read(|c| Ok(c.query_row("SELECT count(*) FROM uploads", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(kept, 0);

    // Where a file is on disk (envelope-api looks it up first) is as good as
    // its name, but only among their own.
    let card = b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada\r\nEMAIL:ada@example.org\r\nEND:VCARD\r\n";
    let card = maya.upload("ada.vcf", card);
    let on_disk = maya.engine.local_file(&card).unwrap();
    assert!(maya.engine.open_file(card.as_ref()).await.is_ok());
    assert!(maya.engine.open_file(&on_disk).await.is_ok());
    assert!(sam.engine.open_file(&on_disk).await.is_err());
    let around = maya.engine.files_dir().join("../../outside.txt");
    assert!(maya.engine.open_file(&around).await.is_err());
    let missing = maya.engine.open_file("/srv/none.vcf".as_ref()).await;
    assert!(!missing.unwrap_err().to_string().contains("srv"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_lives_in_their_own_time_zone() {
    // Neither is likely to be the zone of the computer the test runs on, and
    // they are a day apart.
    let home = Tz::Pacific__Kiritimati;
    let away = Tz::Pacific__Pago_Pago;
    let maya = Person::new(8, home);
    let engine = &maya.engine;
    let calendar = engine.calendars().unwrap()[0].id;
    let day = EventInput {
        all_day: true,
        start_date: Some("2026-11-05".into()),
        end_date: Some("2026-11-06".into()),
        alarms: vec![0],
        ..blank(calendar, "Holiday")
    };
    engine.create_event(day).await.unwrap();
    // 2026-11-05T00:00 in Kiritimati (UTC+14) and in Pago Pago (UTC-11).
    let there = 1_793_786_400_000;
    let here = there + 25 * 3_600_000;
    let start = |engine: &Engine| {
        engine
            .occurrences(there - 86_400_000, there + 3 * 86_400_000)
            .unwrap()[0]
            .start
    };
    assert_eq!(start(engine), there);

    // Days in searches are theirs too.
    let after = |engine: &Engine| {
        crate::search::compile_in("after:2026-11-05", engine.time_zone())
            .unwrap()
            .1
    };
    assert_eq!(after(engine), [rusqlite::types::Value::Integer(there)]);

    // Due at a time that is still today there, and tomorrow elsewhere.
    let now = chrono::Utc::now().with_timezone(&home);
    let noon = now.date_naive().and_hms_opt(12, 0, 0).unwrap();
    let noon = chrono::TimeZone::from_local_datetime(&home, &noon)
        .unwrap()
        .timestamp_millis();
    let list = engine.ensure_local_task_list().unwrap();
    engine
        .create_task(TaskInput {
            list_id: list,
            title: "Call Sam".into(),
            due_at: Some(Some(noon)),
            ..TaskInput::default()
        })
        .await
        .unwrap();
    let today = engine.tasks_query(TaskView::Today, false).await.unwrap();
    assert_eq!(
        today[0].due_date.as_deref(),
        Some(now.format("%Y-%m-%d").to_string().as_str())
    );

    // The reminder of the holiday follows its morning when they travel.
    let next = |engine: &Engine| engine.hosted_reminders(there - 60_000).unwrap();
    *engine.reminded.lock() = there - 120_000;
    assert_eq!(next(engine), Some(there));
    maya.events.0.lock().clear();
    engine.set_time_zone(away).unwrap();
    assert_eq!(engine.time_zone(), away);
    assert_eq!(start(engine), here);
    assert_eq!(after(engine), [rusqlite::types::Value::Integer(here)]);
    *engine.reminded.lock() = there - 120_000;
    assert_eq!(next(engine), Some(here));
    let task = engine.tasks_query(TaskView::All, false).await.unwrap();
    let day = chrono::DateTime::from_timestamp_millis(noon)
        .unwrap()
        .with_timezone(&away)
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(task[0].due_date, Some(day));
    let told = maya.events.0.lock().clone();
    assert!(
        told.iter()
            .any(|e| matches!(e, EngineEvent::CalendarChanged { .. }))
            && told
                .iter()
                .any(|e| matches!(e, EngineEvent::TasksChanged { .. })),
        "the interface hears of it: {told:?}"
    );

    // Kept for the next start, whatever the options say.
    engine.close().await;
    let again = Engine::start_with(maya.options.clone(), Events::default()).unwrap();
    assert_eq!(again.time_zone(), away);
    assert_eq!(start(&again), here);
    again.close().await;
}

/// One conversation of somebody with hundreds of long mails must not take the memory of all.
#[tokio::test]
async fn a_long_conversation_leaves_its_oldest_texts_out_on_a_server() {
    let hosted = Person::new(9, Tz::UTC);
    let dir = std::env::temp_dir().join(format!("envelope-long-{}", uuid::Uuid::new_v4()));
    let paths = Paths {
        data: dir.join("data"),
        cache: dir.join("cache"),
    };
    let local = Engine::start(paths, Events::default()).unwrap();
    // Four mails of six megabytes each, the oldest first.
    let texts = |engine: &Engine| {
        let fill = |tx: &rusqlite::Transaction<'_>| {
            let (kind, config) = (AccountKind::Imap, AccountConfig::default());
            let me = "sofia@example.com";
            let account = mail::insert_account(tx, kind, "generic", me, "Sofia", "#000", &config)?;
            tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [account])?;
            let inbox = mail::FolderUpsert {
                remote_id: "INBOX".into(),
                name: "INBOX".into(),
                path: "INBOX".into(),
                parent_remote_id: None,
                role: Some(FolderRole::Inbox),
                kind: "folder".into(),
                delimiter: None,
                selectable: true,
                sort_order: 0,
                color: None,
            };
            let inbox = mail::sync_folders(tx, account, &[inbox])?["INBOX"];
            let text = "x".repeat(6 << 20);
            let mut thread = 0;
            for n in 1..=4u32 {
                let meta = mail::MessageMeta {
                    message_id: Some(format!("{n}@example.com")),
                    in_reply_to: (n > 1).then(|| "1@example.com".into()),
                    subject: "Minutes".into(),
                    date: i64::from(n) * 1_000,
                    ..Default::default()
                };
                let stored = mail::upsert_message(tx, account, inbox, Some(n), &meta)?;
                mail::store_body(tx, stored.message_id, None, Some(&text), "", None)?;
                thread = stored.thread_id;
            }
            mail::refresh_threads(tx, &std::collections::BTreeSet::from([thread]))?;
            Ok(thread)
        };
        let thread = engine.db.write(fill).unwrap();
        let messages = engine.thread(thread).unwrap().messages;
        messages
            .iter()
            .map(|m| m.body.is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(&hosted.engine), [false, true, true, true]);
    assert_eq!(texts(&local), [true; 4]);
    local.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that takes connections and never says a word.
fn silent_server() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_engine_leaves_nothing_behind() {
    let maya = Person::new(9, Tz::Asia__Tokyo);
    let (_silent, port) = silent_server();
    let server = |port| ServerConfig {
        host: "127.0.0.1".into(),
        port,
        security: Security::None,
        username: String::new(),
    };
    let config = AccountConfig {
        imap: Some(server(port)),
        smtp: Some(server(port)),
        caldav_url: Some(format!("http://127.0.0.1:{port}/")),
        carddav_url: Some(format!("http://127.0.0.1:{port}/")),
        ..AccountConfig::default()
    };
    let engine = maya.engine.clone();
    let id = engine
        .db
        .write(|tx| {
            mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "me@example.com",
                "Me",
                "#000",
                &config,
            )
        })
        .unwrap();
    engine
        .secrets
        .set(&secrets::password_key(id), "x")
        .await
        .unwrap();
    // The mail worker, calendars, contacts and tasks all wait for an answer.
    engine.start_worker(id);
    engine.sync_now(None);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let read = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (begun, begins) = std::sync::mpsc::channel();
    let slow = (engine.clone(), read.clone());
    let reading = std::thread::spawn(move || {
        slow.0.db.read(|_| {
            begun.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(800));
            slow.1.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
    });
    begins.recv().unwrap();

    let from = Instant::now();
    engine.close().await;
    assert!(from.elapsed() < CLOSE_PATIENCE + 2 * CLOSE_LIMIT);
    assert!(
        read.load(std::sync::atomic::Ordering::SeqCst),
        "a read outlived the engine"
    );
    reading.join().unwrap().unwrap();
    assert!(engine.background.is_empty(), "a task outlived the engine");
    assert!(matches!(engine.accounts(), Err(Error::Closed)));
    assert!(matches!(engine.db.write(|_| Ok(())), Err(Error::Closed)));
    // What was written last can still be copied.
    assert!(engine.db.with_writer(|c| c.is_autocommit()));
    // Nothing starts any more.
    engine.start_worker(id);
    engine.spawn(async { panic!("started after the end") });
    assert!(engine.background.is_empty());

    let db = engine.db.clone();
    let weak = Arc::downgrade(&engine.inner);
    drop(engine);
    // Another one can take its place while the test still has the first.
    let dir = maya.dir.clone();
    let options = maya.options.clone();
    let again = Engine::start_with(options, Events::default()).unwrap();
    assert_eq!(again.accounts().unwrap().len(), 1);
    again.close().await;
    drop(again);
    drop(maya);
    assert!(weak.upgrade().is_none(), "something keeps the engine");
    assert_eq!(db.handles(), 1, "something keeps the database");
    assert!(!dir.exists());
}

/// An engine nobody uses has nothing to do: hundreds of them must cost
/// nothing. Time is the test's own here, and passes at once.
#[tokio::test(start_paused = true)]
async fn an_idle_mailbox_sleeps() {
    let maya = Person::new(10, Tz::Asia__Tokyo);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let before = maya.engine.db.entries();
    tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    let looks = maya.engine.db.entries() - before;
    // Once an hour each: reminders, snoozes, files.
    assert!(looks < 400, "{looks} looks at the database in a day");
    println!("{looks} looks at the database in a day");
}

/// Gmail that was added with an app password has mail and nothing else.
/// Signing in at Google opens the rest, and what is here stays.
#[tokio::test]
async fn an_app_password_gives_way_to_googles_sign_in() {
    use crate::oauth::{Authorized, Provider, TokenSet};

    let me = Person::new(9, chrono_tz::Europe::Istanbul);
    let engine = &me.engine;
    let add = async |email: &str, host: &str| {
        let config = AccountConfig {
            imap: Some(ServerConfig {
                host: host.into(),
                port: 993,
                security: Security::Tls,
                username: "somebody".into(),
            }),
            body_sync_days: Some(30),
            caldav_url: Some("https://dav.example.com".into()),
            ..AccountConfig::default()
        };
        let id = engine
            .db
            .write(|tx| {
                let kind = AccountKind::Imap;
                let id = mail::insert_account(tx, kind, "generic", email, "Me", "#000", &config)?;
                // Nothing connects.
                tx.execute("UPDATE accounts SET enabled = 0", [])?;
                Ok(id)
            })
            .unwrap();
        let key = secrets::password_key(id);
        engine.secrets.set(&key, "made up").await.unwrap();
        id
    };
    let password = async |id: i64| {
        let key = secrets::password_key(id);
        engine.secrets.get(&key).await.unwrap()
    };
    let tokens = TokenSet {
        provider: Provider::Google,
        access_token: "a token".into(),
        refresh_token: None,
        expires_at: 4_000_000_000,
        scope: Some(Provider::Google.scopes().into()),
        client: Default::default(),
    };
    let signs_in = |email: &str| Authorized {
        tokens: tokens.clone(),
        email: email.into(),
        name: Some("Somebody".into()),
    };
    let is_googles = |account: &Account| {
        assert_eq!(account.kind, AccountKind::Gmail);
        assert_eq!(account.provider, "gmail");
        assert_eq!(account.config.auth, AuthMethod::OAuthGoogle);
        assert_eq!(account.config.imap.as_ref().unwrap().username, "");
        assert_eq!(account.config.smtp.as_ref().unwrap().host, "smtp.gmail.com");
        assert_eq!(account.config.caldav_url, None);
        // What was chosen for it stays.
        assert_eq!(account.config.body_sync_days, Some(30));
        assert_eq!(account.name, "Me");
        assert!(account.has_calendar && account.has_contacts);
    };

    let mine = add("me@gmail.com", "imap.gmail.com").await;
    me.events.0.lock().clear();
    let account = engine
        .add_authorized(signs_in("Me@Gmail.com"))
        .await
        .unwrap();
    assert_eq!(account.id, mine);
    is_googles(&account);
    assert_eq!(engine.accounts().unwrap().len(), 1);
    assert_eq!(password(mine).await, None);
    let told = |what: fn(&EngineEvent) -> bool| me.events.0.lock().iter().any(what);
    assert!(told(|e| matches!(e, EngineEvent::AccountsChanged)));
    // Once more: only the tokens are new.
    let again = engine.add_authorized(signs_in("me@gmail.com")).await;
    is_googles(&again.unwrap());

    // Mail that is elsewhere, at the address of a Google account.
    let elsewhere = add("me@example.org", "imap.example.org").await;
    let refused = engine.add_authorized(signs_in("me@example.org")).await;
    assert!(matches!(refused, Err(Error::Invalid(_))));
    let account = engine.account(elsewhere).unwrap();
    assert_eq!(account.kind, AccountKind::Imap);
    assert_eq!(account.config.auth, AuthMethod::Password);
    assert_eq!(password(elsewhere).await.as_deref(), Some("made up"));

    // Signed in when it changed nothing yet.
    let other = add("other@gmail.com", "IMAP.googlemail.com").await;
    let row = || engine.account_row(other).unwrap();
    assert!(!engine.signed_in_since(&row()).await.unwrap());
    engine.tokens.store(other, &tokens).await.unwrap();
    assert!(engine.signed_in_since(&row()).await.unwrap());
    is_googles(&engine.account(other).unwrap());
    assert!(!engine.signed_in_since(&row()).await.unwrap());
}
