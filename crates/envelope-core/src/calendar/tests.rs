//! What other people's calendars may cost.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::engine::{Options, Paths};
use crate::model::{AccountConfig, AccountKind, AuthMethod};

/// A hosted engine without accounts.
pub(crate) fn engine(dir: &std::path::Path) -> Engine {
    struct Nobody;
    impl crate::engine::EventSink for Nobody {
        fn emit(&self, _: EngineEvent) {}
    }
    envelope_net::set_reach(envelope_net::Reach::Anywhere);
    let mut db = crate::db::DbOptions::hosted(crate::db::DbKey::new([1; 32]));
    if !cfg!(feature = "cipher") {
        db.key = None;
    }
    let options = Options {
        paths: Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        },
        db,
        secrets: crate::secrets::SecretsAt::Sealed([1; 32]),
        hosted: true,
        time_zone: Some(Tz::Europe__Istanbul),
    };
    Engine::start_with(options, Nobody).unwrap()
}

/// The events of a calendar file: `count` times the same lines.
fn feed(lines: &str, count: usize) -> Vec<Event> {
    let events: String = (0..count)
        .map(|i| format!("BEGIN:VEVENT\r\nUID:{i}\r\n{lines}\r\nEND:VEVENT\r\n"))
        .collect();
    let text = format!("BEGIN:VCALENDAR\r\n{events}END:VCALENDAR\r\n");
    envelope_ical::parse_calendar(&text).unwrap().events
}

fn subscribe(engine: &Engine, events: &[Event]) -> i64 {
    let address = format!("https://example.com/{}", uuid::Uuid::new_v4());
    let id = engine
        .db
        .write(|tx| cdb::create_subscription(tx, &address, "Feed", "#000000"))
        .unwrap();
    engine.replace_events(id, events).unwrap();
    id
}

/// Subscribed calendars full of series that never end or never begin, beside
/// the person's own: 65 KB of them took 1.6 GB, at every start again.
#[tokio::test(flavor = "multi_thread")]
async fn calendars_without_end_leave_the_others_alone() {
    let dir = std::env::temp_dir().join(format!("envelope-calendar-{}", uuid::Uuid::new_v4()));
    let engine = engine(&dir);
    let own = engine.calendars().unwrap()[0].id;
    let long = "x".repeat(100_000);
    let start = "DTSTART:20200101T000000Z\r\nDURATION:PT1S\r\n";
    let mine = format!(
        "{start}RRULE:FREQ=WEEKLY\r\nSUMMARY:Mine\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\n\
         TRIGGER:-PT10M\r\nEND:VALARM"
    );
    engine.replace_events(own, &feed(&mine, 1)).unwrap();
    for (rule, count) in [
        ("RRULE:FREQ=SECONDLY", 500),
        ("RRULE:FREQ=SECONDLY;BYMONTH=2;BYMONTHDAY=30", 500),
        ("RRULE:FREQ=DAILY;BYMONTH=2;BYMONTHDAY=31", 500),
        (&format!("RRULE:FREQ=SECONDLY\r\nSUMMARY:{long}"), 20),
    ] {
        subscribe(&engine, &feed(&format!("{start}{rule}"), count));
    }
    let begun = Instant::now();
    let day = 86_400_000;
    let from = 1_577_836_800_000; // 2020-01-01
    let found = engine.occurrences(from, from + 31 * day).unwrap();
    assert!(found.len() <= MAX_ALL_OCCURRENCES, "{}", found.len());
    assert!(found.iter().all(|o| o.title.len() <= MAX_SHOWN));
    let mine: Vec<i64> = (found.iter().filter(|o| o.calendar_id == own))
        .map(|o| (o.start - from) / day)
        .collect();
    assert_eq!(mine, [0, 7, 14, 21, 28]);
    // Only events with reminders are looked at for them.
    let ringing = engine.occurrences_in(from, from + 31 * day, true).unwrap();
    assert_eq!(ringing.len(), 5);
    let next = engine.fire_reminders(from + day, 14 * day).unwrap();
    assert_eq!(next, Some(from + 7 * day - 600_000));
    assert!(
        begun.elapsed() < Duration::from_secs(120),
        "{:?}",
        begun.elapsed()
    );
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each event of a CalDAV resource keeps all of it, for writing it back.
#[tokio::test(flavor = "multi_thread")]
async fn a_resource_is_kept_so_often() {
    let dir = std::env::temp_dir().join(format!("envelope-calendar-{}", uuid::Uuid::new_v4()));
    let engine = engine(&dir);
    let own = engine.calendars().unwrap()[0].id;
    let changed: String = (0..1_000)
        .map(|i| {
            let at = format!("20260101T00{:02}{:02}Z", i / 60, i % 60);
            format!("BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:{at}\r\nDTSTART:{at}\r\nEND:VEVENT\r\n")
        })
        .collect();
    let resource = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260101T000000Z\r\n\
         RRULE:FREQ=SECONDLY;COUNT=1000\r\nDESCRIPTION:{}\r\nEND:VEVENT\r\n{changed}\
         END:VCALENDAR\r\n",
        "x".repeat(2 << 20)
    );
    let address = "https://example.com/a.ics";
    crate::sync::calendar::store_ics(&engine, own, address, None, &resource).unwrap();
    let rows = engine.db.read(|c| cdb::rows_by_uid(c, "a")).unwrap();
    assert!((10..=32).contains(&rows.len()), "{}", rows.len());
    assert!(rows[0].recurrence_id.is_none());
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// An event with a rule longer than any program writes is there with its first
/// date. It can be moved and deleted like others.
#[tokio::test(flavor = "multi_thread")]
async fn an_event_with_an_endless_rule_stays() {
    let dir = std::env::temp_dir().join(format!("envelope-calendar-{}", uuid::Uuid::new_v4()));
    let engine = engine(&dir);
    let own = engine.calendars().unwrap()[0].id;
    let rule = format!("FREQ=WEEKLY;BYDAY={}WE", "WE,".repeat(2_000));
    let resource = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Class\r\nDTSTART:20260107T100000Z\r\n\
         DTEND:20260107T110000Z\r\nRRULE:{rule}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let address = "https://example.com/a.ics";
    crate::sync::calendar::store_ics(&engine, own, address, None, &resource).unwrap();
    let hour = 3_600_000;
    let from = 1_767_225_600_000; // 2026-01-01
    let shown = || {
        let found = engine.occurrences(from, from + 90 * 24 * hour).unwrap();
        let about = |o: &Occurrence| (o.event_id, o.title.clone(), (o.start - from) / hour);
        found.iter().map(about).collect::<Vec<_>>()
    };
    let id = shown()[0].0;
    assert_eq!(shown(), [(id, "Class".to_owned(), 6 * 24 + 10)]);

    let start = from + 8 * 24 * hour;
    let all = EditScope::All;
    let moved = engine.move_event(id, None, all, start, start + hour).await;
    moved.unwrap();
    assert_eq!(shown(), [(id, "Class".to_owned(), 8 * 24)]);

    engine.delete_event(id, None, all).await.unwrap();
    assert!(shown().is_empty());
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// An occurrence that was moved or cancelled, and one with a reminder of its
/// own, as they were before.
#[tokio::test(flavor = "multi_thread")]
async fn changed_occurrences_take_the_place_of_the_planned_ones() {
    let dir = std::env::temp_dir().join(format!("envelope-calendar-{}", uuid::Uuid::new_v4()));
    let engine = engine(&dir);
    subscribe(
        &engine,
        &envelope_ical::parse_calendar(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Class\r\n\
             DTSTART:20200101T100000Z\r\nDTEND:20200101T110000Z\r\nRRULE:FREQ=DAILY;COUNT=4\r\n\
             END:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20200102T100000Z\r\n\
             SUMMARY:Later\r\nDTSTART:20200102T120000Z\r\nDTEND:20200102T130000Z\r\n\
             END:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20200103T100000Z\r\n\
             STATUS:CANCELLED\r\nDTSTART:20200103T100000Z\r\nDTEND:20200103T110000Z\r\n\
             END:VEVENT\r\nEND:VCALENDAR\r\n",
        )
        .unwrap()
        .events,
    );
    let hour = 3_600_000;
    let from = 1_577_836_800_000; // 2020-01-01
    let found = engine.occurrences(from, from + 31 * 24 * hour).unwrap();
    let found: Vec<(i64, &str, bool)> = (found.iter())
        .map(|o| ((o.start - from) / hour, o.title.as_str(), o.is_recurring))
        .collect();
    assert_eq!(
        found,
        [
            (10, "Class", true),
            (36, "Later", true),
            (82, "Class", true)
        ]
    );
    assert!(
        engine
            .occurrences_in(from, from + 31 * 24 * hour, true)
            .unwrap()
            .is_empty()
    );
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The events of a server are stored part by part as they come: it can answer
/// with more than fits into memory.
#[tokio::test(flavor = "multi_thread")]
async fn events_of_a_server_are_stored_as_they_come() {
    use wiremock::matchers::{body_string_contains, method};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    let answer = |entries: &[String]| {
        let entries = entries.concat();
        let body = format!(
            r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">{entries}</d:multistatus>"#
        );
        ResponseTemplate::new(207).set_body_raw(body, "application/xml")
    };
    let entry = |href: &str, prop: &str| {
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{prop}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    };
    let dir = std::env::temp_dir().join(format!("envelope-parts-{}", uuid::Uuid::new_v4()));
    let engine = engine(&dir);
    let stored = |engine: &Engine| {
        let count = |c: &rusqlite::Connection| {
            Ok(c.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?)
        };
        engine.db.read(count).unwrap()
    };
    let server = MockServer::start().await;
    let calendar = r#"<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:sync-token>1</d:sync-token>"#;
    Mock::given(method("PROPFIND"))
        .respond_with(answer(&[entry("/home/work/", calendar)]))
        .mount(&server)
        .await;
    let etag = "<d:getetag>\"1\"</d:getetag>";
    let all: Vec<_> = (0..250)
        .map(|n| entry(&format!("/home/work/{n}.ics"), etag))
        .collect();
    Mock::given(method("REPORT"))
        .and(body_string_contains("sync-collection"))
        .respond_with(answer(&all))
        .mount(&server)
        .await;
    // What was asked for before each request, and what was stored by then.
    let seen = Arc::new(parking_lot::Mutex::new((0, Vec::new())));
    let (log, watched) = (seen.clone(), engine.clone());
    let objects = move |request: &Request| {
        let body = String::from_utf8_lossy(&request.body).into_owned();
        let names = body
            .split("/home/work/")
            .filter_map(|r| r.split_once(".ics"));
        let objects: Vec<_> = names
            .map(|(n, _)| {
                let event = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:{n}\r\nSUMMARY:{n}\r\nDTSTART:20260105T090000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
                let data = format!("{etag}<c:calendar-data>{event}</c:calendar-data>");
                entry(&format!("/home/work/{n}.ics"), &data)
            })
            .collect();
        let mut log = log.lock();
        let asked = log.0;
        log.1.push((asked, stored(&watched)));
        log.0 += objects.len() as i64;
        answer(&objects)
    };
    Mock::given(method("REPORT"))
        .and(body_string_contains("calendar-multiget"))
        .respond_with(objects)
        .mount(&server)
        .await;

    let config = AccountConfig {
        auth: AuthMethod::Password,
        caldav_url: Some(server.uri()),
        ..AccountConfig::default()
    };
    let home = format!("{}/home/", server.uri());
    let id = engine
        .db
        .write(|tx| {
            let (kind, email) = (AccountKind::Imap, "alex@example.com");
            let id = mail::insert_account(tx, kind, "imap", email, "Alex", "#0ea5e9", &config)?;
            tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [id])?;
            let home = home.as_str().into();
            crate::db::contacts::set_account_state_value(tx, id, "caldavHome", &home)?;
            Ok(id)
        })
        .unwrap();
    let password = crate::secrets::password_key(id);
    engine.secrets.preload(&password, "secret");
    let account = engine.account_row(id).unwrap();
    let synced = crate::sync::calendar::sync_account(&engine, &account).await;
    synced.unwrap();
    assert_eq!(stored(&engine), 250);
    let seen = seen.lock();
    assert!(seen.1.len() >= 3, "{seen:?}");
    assert!(
        seen.1.iter().all(|(asked, stored)| asked - stored <= 100),
        "{seen:?}"
    );
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
