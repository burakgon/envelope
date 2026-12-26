//! CalDAV end-to-end test against the development server (Radicale).
//! Run: ENVELOPE_TEST_IMAP=1 cargo test -p envelope-core --test live_calendar -- --nocapture

use std::sync::Arc;
use std::time::{Duration, Instant};

use envelope_core::calendar::{EditScope, EventInput};
use envelope_core::model::*;
use envelope_core::{AccountPatch, Engine, Error, EventSink, Paths};
use parking_lot::Mutex;

#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<EngineEvent>>>);
impl EventSink for Events {
    fn emit(&self, e: EngineEvent) {
        self.0.lock().push(e);
    }
}

fn week() -> (i64, i64) {
    use chrono::{Datelike, Local, TimeZone};
    let today = Local::now().date_naive();
    let monday = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);
    let start = Local
        .from_local_datetime(&monday.and_hms_opt(0, 0, 0).unwrap())
        .unwrap()
        .timestamp_millis();
    (start, start + 7 * 86_400_000)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn caldav_round_trip() {
    if std::env::var("ENVELOPE_TEST_IMAP").is_err() {
        return;
    }
    unsafe { std::env::set_var("ENVELOPE_SECRETS", "file") };
    let _ = tracing_subscriber::fmt()
        .with_env_filter("debug,hyper=info,reqwest=info,rustls=info,h2=info")
        .try_init();
    let reset =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/devserver/reset.sh");
    assert!(
        std::process::Command::new(reset)
            .status()
            .unwrap()
            .success()
    );
    let dir = std::env::temp_dir().join(format!("envelope-cal-{}", uuid::Uuid::new_v4()));
    let engine = Engine::start(
        Paths {
            data: dir.join("d"),
            cache: dir.join("c"),
        },
        Events::default(),
    )
    .unwrap();
    engine
        .add_password_account(NewAccount {
            email: "alex@envelope.test".into(),
            name: "Alex Morgan".into(),
            provider: "generic".into(),
            password: "password".into(),
            dav_password: None,
            config: AccountConfig {
                imap: Some(ServerConfig {
                    host: "127.0.0.1".into(),
                    port: 1993,
                    security: Security::Tls,
                    username: String::new(),
                }),
                smtp: Some(ServerConfig {
                    host: "127.0.0.1".into(),
                    port: 1587,
                    security: Security::None,
                    username: String::new(),
                }),
                caldav_url: Some("http://127.0.0.1:5232/".into()),
                accept_invalid_certs: true,
                ..Default::default()
            },
        })
        .await
        .unwrap();

    let t0 = Instant::now();
    let mut cals = Vec::new();
    while t0.elapsed() < Duration::from_secs(20) {
        cals = engine.calendars().unwrap();
        if cals.len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    println!(
        "calendars after {:?}: {:?}",
        t0.elapsed(),
        cals.iter().map(|c| (&c.name, &c.kind)).collect::<Vec<_>>()
    );
    assert!(cals.iter().any(|c| c.name == "Work" && c.kind == "caldav"));
    assert!(
        !cals.iter().any(|c| c.kind == "local"),
        "no local calendar when CalDAV exists"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (from, to) = week();
    let occ = engine.occurrences(from, to).unwrap();
    for o in &occ {
        println!(
            "{} {} {}",
            chrono::DateTime::from_timestamp_millis(o.start)
                .unwrap()
                .with_timezone(&chrono::Local)
                .format("%a %H:%M"),
            o.title,
            if o.is_recurring { "(series)" } else { "" }
        );
    }
    let standups: Vec<_> = occ.iter().filter(|o| o.title == "Daily standup").collect();
    assert_eq!(standups.len(), 5, "weekday standups expanded");

    // Create, move, and delete an event.
    let work = cals.iter().find(|c| c.name == "Work").unwrap().id;
    let start = from + 2 * 86_400_000 + 17 * 3_600_000;
    let id = engine
        .create_event(EventInput {
            calendar_id: work,
            summary: "Envelope demo".into(),
            description: Some("Created by the test".into()),
            location: Some("Online".into()),
            all_day: false,
            start,
            end: start + 3_600_000,
            start_date: None,
            end_date: None,
            timezone: None,
            rrule: None,
            attendees: vec![],
            alarms: vec![10],
            color: None,
            transparent: false,
            add_conference: false,
        })
        .await
        .unwrap();
    assert!(
        engine
            .occurrences(from, to)
            .unwrap()
            .iter()
            .any(|o| o.title == "Envelope demo")
    );
    engine
        .move_event(
            id,
            None,
            EditScope::All,
            start + 3_600_000,
            start + 2 * 3_600_000,
        )
        .await
        .unwrap();
    let moved = engine
        .occurrences(from, to)
        .unwrap()
        .into_iter()
        .find(|o| o.title == "Envelope demo")
        .unwrap();
    assert_eq!(moved.start, start + 3_600_000);

    // Delete one occurrence of the standup series.
    let one = standups[1];
    engine
        .delete_event(one.event_id, one.recurrence_id.clone(), EditScope::This)
        .await
        .unwrap();
    let after = engine.occurrences(from, to).unwrap();
    assert_eq!(
        after.iter().filter(|o| o.title == "Daily standup").count(),
        4,
        "one occurrence removed"
    );

    // A fresh engine (new database) sees the same server state.
    engine
        .delete_event(moved.event_id, None, EditScope::All)
        .await
        .unwrap();
    engine.shutdown();
    let engine2 = Engine::start(
        Paths {
            data: dir.join("d2"),
            cache: dir.join("c2"),
        },
        Events::default(),
    )
    .unwrap();
    engine2
        .add_password_account(NewAccount {
            email: "alex@envelope.test".into(),
            name: "Alex".into(),
            provider: "generic".into(),
            password: "password".into(),
            dav_password: None,
            config: AccountConfig {
                imap: Some(ServerConfig {
                    host: "127.0.0.1".into(),
                    port: 1993,
                    security: Security::Tls,
                    username: String::new(),
                }),
                caldav_url: Some("http://127.0.0.1:5232/".into()),
                accept_invalid_certs: true,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    let t1 = Instant::now();
    let mut n = 0;
    while t1.elapsed() < Duration::from_secs(20) {
        n = engine2
            .occurrences(from, to)
            .unwrap()
            .iter()
            .filter(|o| o.title == "Daily standup")
            .count();
        if n > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(n, 4, "EXDATE persisted on the server");
    assert!(
        !engine2
            .occurrences(from, to)
            .unwrap()
            .iter()
            .any(|o| o.title == "Envelope demo"),
        "deleted on server"
    );
    engine2.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// Calendars and contacts with another user name and password than the mail,
/// as at Infomaniak.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calendars_with_a_sign_in_of_their_own() {
    if std::env::var("ENVELOPE_TEST_IMAP").is_err() {
        return;
    }
    unsafe { std::env::set_var("ENVELOPE_SECRETS", "file") };
    let dav = "http://127.0.0.1:5232/";
    let signed_in = envelope_dav::Auth::basic("AB12345", "calendar");
    let client = envelope_dav::DavClient::new(dav, signed_in).unwrap();
    let home = format!("{dav}AB12345/");
    if client.list_calendars(&home).await.unwrap().is_empty() {
        let calendar = envelope_dav::NewCalendar::new("Kept apart");
        client.create_calendar(&home, &calendar).await.unwrap();
    }

    let dir = std::env::temp_dir().join(format!("envelope-own-{}", uuid::Uuid::new_v4()));
    let paths = Paths {
        data: dir.join("d"),
        cache: dir.join("c"),
    };
    let engine = Engine::start(paths, Events::default()).unwrap();
    let account = |dav_username: Option<&str>, dav_password: Option<&str>| NewAccount {
        email: "sam@envelope.test".into(),
        name: "Sam Lee".into(),
        provider: "generic".into(),
        password: "password".into(),
        dav_password: dav_password.map(str::to_owned),
        config: AccountConfig {
            imap: Some(ServerConfig {
                host: "127.0.0.1".into(),
                port: 1993,
                security: Security::Tls,
                username: String::new(),
            }),
            caldav_url: dav_username.map(|_| dav.into()),
            carddav_url: dav_username.map(|_| dav.into()),
            dav_username: dav_username.map(str::to_owned),
            accept_invalid_certs: true,
            ..Default::default()
        },
    };
    let names = async |wanted: &str| {
        for _ in 0..100 {
            let calendars = engine.calendars().unwrap();
            if calendars.iter().any(|c| c.name == wanted) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    };
    // The mail is fine, and it is not said that it is not.
    for password in [None, Some("password")] {
        let wrong = account(Some("AB12345"), password);
        let error = engine.add_password_account(wrong).await.unwrap_err();
        assert!(matches!(error, Error::CalendarAuth(_)), "{error:?}");
        assert!(engine.accounts().unwrap().is_empty());
    }
    let right = account(Some("AB12345"), Some("calendar"));
    let added = engine.add_password_account(right).await.unwrap();
    assert!(names("Kept apart").await, "its calendars came");

    // The settings are tried with what is stored, or with what was typed.
    let verify = async |password: Option<&str>| {
        let password = password.map(str::to_owned);
        let config = &added.config;
        let tried = engine.verify_account_settings(added.id, config, None, password);
        tried.await
    };
    verify(None).await.unwrap();
    verify(Some("calendar")).await.unwrap();
    let error = verify(Some("password")).await.unwrap_err();
    assert!(matches!(error, Error::CalendarAuth(_)), "{error:?}");

    // One that has only its mail gets them later.
    engine.remove_account(added.id).await.unwrap();
    let mail = engine.add_password_account(account(None, None)).await;
    let mail = mail.unwrap();
    assert!(!mail.has_calendar && !mail.has_contacts);
    let config = AccountConfig {
        caldav_url: Some(dav.into()),
        carddav_url: Some(dav.into()),
        dav_username: Some("AB12345".into()),
        ..mail.config
    };
    let patch = AccountPatch {
        config: Some(config),
        dav_password: Some("calendar".into()),
        ..Default::default()
    };
    let account = engine.update_account(mail.id, patch).await.unwrap();
    assert!(account.has_calendar && account.has_contacts && !account.dav_refused);
    assert!(names("Kept apart").await, "its calendars came later");
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
