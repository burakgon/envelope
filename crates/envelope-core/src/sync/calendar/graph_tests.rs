//! Occurrences of Microsoft 365 series, which Microsoft 365 keeps as events
//! of their own: moved one at a time, and the whole series with them,
//! against a mock Graph server.

use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use envelope_ical::{Event, EventTime};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::calendar::EditScope;
use crate::db::calendar::{self as cdb, CalendarUpsert};
use crate::db::mail;
use crate::engine::{Engine, EventSink, Paths};
use crate::model::*;

struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _: EngineEvent) {}
}

struct Fixture {
    engine: Engine,
    server: MockServer,
    dir: PathBuf,
    calendar: i64,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn at(day: u32, hour: u32) -> EventTime {
    EventTime::Utc {
        at: Utc.with_ymd_and_hms(2026, 11, day, hour, 0, 0).unwrap(),
    }
}

fn ms(day: u32, hour: u32, minute: u32) -> i64 {
    Utc.with_ymd_and_hms(2026, 11, day, hour, minute, 0)
        .unwrap()
        .timestamp_millis()
}

/// The weekly standup on Wednesdays at 9:00 UTC, as Graph sends its master.
fn master() -> Value {
    json!({
        "id": "master-1",
        "iCalUId": "standup-uid",
        "type": "seriesMaster",
        "subject": "Standup",
        "start": {"dateTime": "2026-11-04T09:00:00.0000000", "timeZone": "UTC"},
        "end": {"dateTime": "2026-11-04T09:30:00.0000000", "timeZone": "UTC"},
        "originalStartTimeZone": "UTC",
        "originalEndTimeZone": "UTC",
        "isOrganizer": true,
        "recurrence": {
            "pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["wednesday"], "firstDayOfWeek": "monday"},
            "range": {"type": "noEnd", "startDate": "2026-11-04", "recurrenceTimeZone": "UTC"}
        }
    })
}

impl Fixture {
    async fn new() -> Fixture {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/events/master-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(master()))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path_regex("^/v1.0/me/events/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(master()))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path_regex("^/v1.0/me/events/"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path_regex("/events$"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "id": "master-2", "type": "seriesMaster", "subject": "Standup",
                "start": {"dateTime": "2026-11-11T10:00:00.0000000", "timeZone": "UTC"},
                "end": {"dateTime": "2026-11-11T10:30:00.0000000", "timeZone": "UTC"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex("calendarView$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": []})))
            .mount(&server)
            .await;
        let dir = std::env::temp_dir().join(format!("envelope-graph-cal-{}", uuid::Uuid::new_v4()));
        let engine = Engine::start(
            Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            NoEvents,
        )
        .unwrap();
        *engine.api_base.lock() = Some(format!("{}/v1.0", server.uri()));
        let calendar = engine
            .db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Microsoft,
                    "outlook",
                    "megan@contoso.com",
                    "Megan Bowen",
                    "#0ea5e9",
                    &AccountConfig::default(),
                )?;
                // No sync of its own: only what the test stores.
                tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [account])?;
                cdb::sync_calendars(
                    tx,
                    account,
                    "graph",
                    &[CalendarUpsert {
                        remote_id: "cal-1".into(),
                        name: "Calendar".into(),
                        color: "#0ea5e9".into(),
                        read_only: false,
                        is_default: true,
                        timezone: None,
                        sort_order: 0,
                        visible_default: true,
                    }],
                )?;
                Ok(cdb::account_calendars(tx, account)?[0].id)
            })
            .unwrap();
        Fixture {
            engine,
            server,
            dir,
            calendar,
        }
    }

    /// The occurrence of November 11, stored as Graph sync stores it.
    fn occurrence(&self) -> (i64, EventTime) {
        self.occurrence_on(11)
    }

    fn occurrence_on(&self, day: u32) -> (i64, EventTime) {
        let mut event = Event::new("standup-uid", at(day, 9), at(day, 9));
        event.summary = "Standup".into();
        event.end = EventTime::Utc {
            at: Utc.with_ymd_and_hms(2026, 11, day, 9, 30, 0).unwrap(),
        };
        event.recurrence_id = Some(at(day, 9));
        let pd = json!({ "id": "occ-1", "seriesMasterId": "master-1", "isOrganizer": true });
        (self.store(&event, "occ-1", &pd), at(day, 9))
    }

    fn store(&self, event: &Event, id: &str, provider_data: &Value) -> i64 {
        let calendar = self.calendar;
        self.engine
            .store_event(
                calendar,
                event,
                Some(id),
                None,
                None,
                Some(provider_data),
                true,
            )
            .unwrap()
    }

    /// The bodies of the PATCH requests to an event.
    async fn patched(&self, id: &str) -> Vec<Value> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                r.method.as_str() == "PATCH" && r.url.path() == format!("/v1.0/me/events/{id}")
            })
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect()
    }
}

/// An instant of a Graph `dateTimeTimeZone` (in whatever zone it was written), in UTC.
fn instant(time: &Value) -> String {
    let local = chrono::NaiveDateTime::parse_from_str(
        &time["dateTime"].as_str().unwrap()[..19],
        "%Y-%m-%dT%H:%M:%S",
    )
    .unwrap();
    let zone =
        envelope_ical::resolve_tzid(time["timeZone"].as_str().unwrap()).unwrap_or(chrono_tz::UTC);
    zone.from_local_datetime(&local)
        .unwrap()
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M")
        .to_string()
}

#[tokio::test]
async fn one_occurrence_moves_by_its_own_id() {
    let f = Fixture::new().await;
    let (id, rid) = f.occurrence();
    f.engine
        .move_event(
            id,
            Some(rid),
            EditScope::This,
            ms(11, 10, 0),
            ms(11, 10, 30),
        )
        .await
        .unwrap();
    let bodies = f.patched("occ-1").await;
    assert_eq!(bodies.len(), 1, "one change to the occurrence");
    assert_eq!(instant(&bodies[0]["start"]), "2026-11-11T10:00");
    assert_eq!(instant(&bodies[0]["end"]), "2026-11-11T10:30");
    assert!(
        f.patched("master-1").await.is_empty(),
        "the series is left alone"
    );
}

#[tokio::test]
async fn the_whole_series_moves_as_far_as_its_occurrence() {
    let f = Fixture::new().await;
    let (id, rid) = f.occurrence();
    // An hour later and fifteen minutes longer.
    f.engine
        .move_event(id, Some(rid), EditScope::All, ms(11, 10, 0), ms(11, 10, 45))
        .await
        .unwrap();
    let bodies = f.patched("master-1").await;
    assert_eq!(bodies.len(), 1, "one change to the series");
    assert_eq!(instant(&bodies[0]["start"]), "2026-11-04T10:00");
    assert_eq!(instant(&bodies[0]["end"]), "2026-11-04T10:45");
    assert!(f.patched("occ-1").await.is_empty());
}

#[tokio::test]
async fn this_and_following_ends_the_series_and_starts_another() {
    let f = Fixture::new().await;
    let (id, rid) = f.occurrence();
    f.engine
        .move_event(
            id,
            Some(rid),
            EditScope::Following,
            ms(11, 10, 0),
            ms(11, 10, 30),
        )
        .await
        .unwrap();
    let ended = f.patched("master-1").await;
    assert_eq!(ended.len(), 1, "the series ends");
    assert_eq!(
        ended[0]["recurrence"]["range"]["type"], "endDate",
        "{}",
        ended[0]
    );
    assert_eq!(ended[0]["recurrence"]["range"]["endDate"], "2026-11-10");
    let created: Vec<Value> = f
        .server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect();
    assert_eq!(created.len(), 1, "a new series starts");
    assert_eq!(instant(&created[0]["start"]), "2026-11-11T10:00");
    assert_eq!(
        created[0]["recurrence"]["pattern"]["type"], "weekly",
        "{}",
        created[0]
    );
}

#[tokio::test]
async fn a_series_dragged_to_another_day_repeats_on_it() {
    // From Wednesday, November 11, to Thursday.
    let drag = async |scope| {
        let f = Fixture::new().await;
        let (id, rid) = f.occurrence();
        let moved = f
            .engine
            .move_event(id, Some(rid), scope, ms(12, 9, 0), ms(12, 9, 30));
        moved.await.unwrap();
        f
    };
    let repeats = |event: &Value, start: &str| {
        assert_eq!(instant(&event["start"]), format!("{start}T09:00"));
        let recurrence = &event["recurrence"];
        assert_eq!(recurrence["pattern"]["daysOfWeek"], json!(["thursday"]));
        assert_eq!(recurrence["range"]["startDate"], start);
    };
    let f = drag(EditScope::All).await;
    let changed = f.patched("master-1").await;
    assert_eq!(changed.len(), 1);
    repeats(&changed[0], "2026-11-05");

    let f = drag(EditScope::Following).await;
    let requests = f.server.received_requests().await.unwrap_or_default();
    let created = requests.iter().find(|r| r.method.as_str() == "POST");
    let created: Value = serde_json::from_slice(&created.unwrap().body).unwrap();
    repeats(&created, "2026-11-12");
    let ended = &f.patched("master-1").await[0]["recurrence"];
    assert_eq!(ended["pattern"]["daysOfWeek"], json!(["wednesday"]));
    assert_eq!(ended["range"]["endDate"], "2026-11-10");
}

/// What is asked of the server when the occurrence of `day` is deleted.
async fn deleting(day: u32, scope: EditScope) -> Vec<(String, Value)> {
    let f = Fixture::new().await;
    let (id, rid) = f.occurrence_on(day);
    f.engine.delete_event(id, Some(rid), scope).await.unwrap();
    let requests = f.server.received_requests().await.unwrap_or_default();
    requests
        .iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| {
            let what = format!("{} {}", r.method, r.url.path());
            (what, serde_json::from_slice(&r.body).unwrap_or_default())
        })
        .collect()
}

#[tokio::test]
async fn deleting_one_occurrence_leaves_the_series() {
    let one = deleting(11, EditScope::This).await;
    assert_eq!(one, [("DELETE /v1.0/me/events/occ-1".into(), Value::Null)]);

    let all = [("DELETE /v1.0/me/events/master-1".into(), Value::Null)];
    assert_eq!(deleting(11, EditScope::All).await, all);

    // This and following: the series ends the day before.
    let following = deleting(11, EditScope::Following).await;
    assert_eq!(following.len(), 1);
    assert_eq!(following[0].0, "PATCH /v1.0/me/events/master-1");
    let range = &following[0].1["recurrence"]["range"];
    assert_eq!(range["type"], "endDate");
    assert_eq!(range["endDate"], "2026-11-10");
    // From its first day on, nothing of it is left.
    assert_eq!(deleting(4, EditScope::Following).await, all);
}

#[tokio::test]
async fn an_event_of_its_own_is_deleted_by_its_id() {
    for scope in [EditScope::This, EditScope::Following, EditScope::All] {
        let f = Fixture::new().await;
        let mut lunch = Event::new("lunch-uid", at(12, 12), at(12, 13));
        lunch.summary = "Lunch".into();
        let pd = json!({ "id": "lunch-1", "seriesMasterId": null, "isOrganizer": true });
        let lunch = f.store(&lunch, "lunch-1", &pd);
        f.engine.delete_event(lunch, None, scope).await.unwrap();
        let requests = f.server.received_requests().await.unwrap_or_default();
        let deleted: Vec<&str> = requests
            .iter()
            .filter(|r| r.method.as_str() == "DELETE")
            .map(|r| r.url.path())
            .collect();
        assert_eq!(deleted, ["/v1.0/me/events/lunch-1"]);
    }
}

#[tokio::test]
async fn a_calendar_that_is_read_again_is_written_only_where_it_differs() {
    let f = Fixture::new().await;
    let occurrence = |day: u32, subject: &str| {
        json!({
            "id": format!("occ-{day}"),
            "iCalUId": format!("standup-{day}"),
            "type": "occurrence",
            "seriesMasterId": "master-1",
            "changeKey": subject,
            "subject": subject,
            "start": {"dateTime": format!("2026-11-{day:02}T09:00:00.0000000"), "timeZone": "UTC"},
            "end": {"dateTime": format!("2026-11-{day:02}T09:30:00.0000000"), "timeZone": "UTC"},
        })
    };
    let list = async |items: Vec<Value>| {
        Mock::given(method("GET"))
            .and(path_regex("calendarView$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": items })))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&f.server)
            .await;
        let calendar = f.engine.db.read(|c| cdb::get_calendar(c, f.calendar));
        let client = super::graph_client(&f.engine, 1).unwrap();
        let changed = super::graph_sync_calendar(&f.engine, &client, &calendar.unwrap()).await;
        let rows = f.engine.db.read(|c| {
            let mut st =
                c.prepare("SELECT id, remote_id, summary FROM events ORDER BY remote_id")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<Vec<(i64, String, String)>>>()?)
        });
        (changed.unwrap(), rows.unwrap())
    };
    let both = || vec![occurrence(11, "Standup"), occurrence(18, "Standup")];
    let (changed, first) = list(both()).await;
    assert!(changed && first.len() == 2);
    let notes = f.engine.db.notes();
    assert_eq!(list(both()).await, (false, first.clone()));
    assert_eq!(f.engine.db.notes(), notes);

    let (changed, second) = list(vec![occurrence(18, "Planning")]).await;
    assert!(changed);
    assert_eq!(second, [(first[1].0, "occ-18".into(), "Planning".into())]);

    // Once a day it is noted that the calendar was read.
    f.engine.db.age(25 * 3_600_000);
    let notes = f.engine.db.notes();
    assert_eq!(
        list(vec![occurrence(18, "Planning")]).await,
        (false, second)
    );
    assert_ne!(f.engine.db.notes(), notes);
}

#[tokio::test]
async fn a_new_series_answers_with_its_first_event() {
    let f = Fixture::new().await;
    let occurrence = |day: u32| {
        json!({
            "id": format!("new-{day}"),
            "iCalUId": format!("review-{day}"),
            "type": "occurrence",
            "seriesMasterId": "master-2",
            "subject": "Review",
            "start": {"dateTime": format!("2026-11-{day:02}T10:00:00.0000000"), "timeZone": "UTC"},
            "end": {"dateTime": format!("2026-11-{day:02}T10:30:00.0000000"), "timeZone": "UTC"},
        })
    };
    Mock::given(method("GET"))
        .and(path_regex("calendarView$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "value": [occurrence(18), occurrence(11), occurrence(25)]
        })))
        .with_priority(1)
        .mount(&f.server)
        .await;
    let input = crate::calendar::EventInput {
        calendar_id: f.calendar,
        summary: "Review".into(),
        description: None,
        location: None,
        all_day: false,
        start: ms(11, 10, 0),
        end: ms(11, 10, 30),
        start_date: None,
        end_date: None,
        timezone: Some("UTC".into()),
        rrule: Some("FREQ=WEEKLY;COUNT=3".into()),
        attendees: Vec::new(),
        alarms: Vec::new(),
        color: None,
        transparent: false,
        add_conference: false,
    };
    let id = f.engine.create_event(input).await.unwrap();
    let row = f.engine.db.read(|c| cdb::get_event(c, id)).unwrap();
    assert_eq!(row.remote_id.as_deref(), Some("new-11"));
}
