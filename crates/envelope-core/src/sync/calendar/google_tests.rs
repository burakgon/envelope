//! Google mails the guests of an event only when it is told to: also about
//! one occurrence that is changed or called off, against a mock server.

use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use envelope_ical::{Attendee, Event, EventTime};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::calendar::{EditScope, EventInput};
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
    /// The weekly standup, on Wednesdays at 9:00 UTC.
    series: i64,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn at(day: u32) -> EventTime {
    EventTime::Utc {
        at: Utc.with_ymd_and_hms(2026, 11, day, 9, 0, 0).unwrap(),
    }
}

/// The occurrence on `day` as Google has it.
fn instance(day: u32, guests: &[&str]) -> Value {
    json!({
        "id": format!("standup_202611{day:02}T090000Z"),
        "recurringEventId": "standup",
        "originalStartTime": {"dateTime": format!("2026-11-{day:02}T09:00:00Z")},
        "iCalUID": "standup@google.com",
        "status": "confirmed",
        "summary": "Standup",
        "start": {"dateTime": format!("2026-11-{day:02}T09:00:00Z")},
        "end": {"dateTime": format!("2026-11-{day:02}T09:30:00Z")},
        "attendees": guests.iter().map(|g| json!({"email": g})).collect::<Vec<_>>(),
    })
}

impl Fixture {
    async fn new(guests: &[&str]) -> Fixture {
        let server = MockServer::start().await;
        let one = || ResponseTemplate::new(200).set_body_json(instance(11, guests));
        let both = json!({"items": [instance(11, guests), instance(18, guests)]});
        for (verb, event, answer) in [
            (
                "GET",
                "standup/instances$",
                ResponseTemplate::new(200).set_body_json(both),
            ),
            ("GET", "standup_", one()),
            ("PUT", "standup_", one()),
            ("DELETE", "standup_", ResponseTemplate::new(204)),
        ] {
            let at = format!("^/calendar/v3/calendars/work/events/{event}");
            Mock::given(method(verb))
                .and(path_regex(at))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        Mock::given(path("/calendar/v3/colors"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        Mock::given(path("/calendar/v3/users/me/calendarList/work"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"id": "work", "summary": "Work"})),
            )
            .mount(&server)
            .await;
        let dir =
            std::env::temp_dir().join(format!("envelope-google-cal-{}", uuid::Uuid::new_v4()));
        let engine = Engine::start(
            Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            NoEvents,
        )
        .unwrap();
        *engine.api_base.lock() = Some(server.uri());
        let calendar = engine
            .db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Gmail,
                    "gmail",
                    "alex@example.com",
                    "Alex Morgan",
                    "#0ea5e9",
                    &AccountConfig {
                        auth: AuthMethod::OAuthGoogle,
                        ..AccountConfig::default()
                    },
                )?;
                // No sync of its own: only what the test stores.
                tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [account])?;
                let ids = cdb::sync_calendars(
                    tx,
                    account,
                    "google",
                    &[CalendarUpsert {
                        remote_id: "work".into(),
                        name: "Work".into(),
                        color: "#0ea5e9".into(),
                        read_only: false,
                        is_default: true,
                        timezone: None,
                        sort_order: 0,
                        visible_default: true,
                    }],
                )?;
                assert!(ids.len() <= 1);
                Ok(cdb::account_calendars(tx, account)?[0].id)
            })
            .unwrap();
        let mut standup = Event::new("standup@google.com", at(4), at(4));
        standup.end = EventTime::Utc {
            at: Utc.with_ymd_and_hms(2026, 11, 4, 9, 30, 0).unwrap(),
        };
        standup.summary = "Standup".into();
        standup.rrule = Some("FREQ=WEEKLY".into());
        standup.attendees = guests
            .iter()
            .map(|g| Attendee {
                email: (*g).into(),
                ..Attendee::default()
            })
            .collect();
        let id = json!({"id": "standup"});
        let series = engine
            .store_event(
                calendar,
                &standup,
                Some("standup"),
                None,
                None,
                Some(&id),
                false,
            )
            .unwrap();
        Fixture {
            engine,
            server,
            dir,
            calendar,
            series,
        }
    }

    /// Moves the standup of the 11th by an hour, with `guests`.
    async fn move_one(&self, guests: &[&str]) {
        let ms = |hour, minute| {
            let time = Utc.with_ymd_and_hms(2026, 11, 11, hour, minute, 0);
            time.unwrap().timestamp_millis()
        };
        let input = EventInput {
            calendar_id: self.calendar,
            summary: "Standup".into(),
            description: None,
            location: None,
            all_day: false,
            start: ms(10, 0),
            end: ms(10, 30),
            start_date: None,
            end_date: None,
            timezone: Some("UTC".into()),
            rrule: None,
            attendees: guests.iter().map(|g| Address::new(None, *g)).collect(),
            alarms: Vec::new(),
            color: None,
            transparent: false,
            add_conference: false,
        };
        self.engine
            .update_event(self.series, Some(at(11)), EditScope::This, input)
            .await
            .unwrap();
    }

    /// What the writes said about telling the guests.
    async fn told(&self) -> Vec<(String, String)> {
        let requests = self.server.received_requests().await.unwrap_or_default();
        requests
            .iter()
            .filter(|r| r.method.as_str() != "GET")
            .map(|r| {
                let told = r.url.query_pairs().find(|(k, _)| k == "sendUpdates");
                let told = told.map(|(_, v)| v.into_owned()).unwrap_or_default();
                (r.method.to_string(), told)
            })
            .collect()
    }
}

#[tokio::test]
async fn google_tells_the_guests_of_one_occurrence() {
    let guests = ["alex@example.com", "maya@example.com"];
    let f = Fixture::new(&guests).await;
    f.move_one(&guests).await;
    // Nobody is left: the last guest hears of it all the same.
    f.move_one(&[]).await;
    f.engine
        .delete_event(f.series, Some(at(18)), EditScope::This)
        .await
        .unwrap();
    let all = |verb: &str| (verb.to_owned(), "all".to_owned());
    assert_eq!(f.told().await, [all("PUT"), all("PUT"), all("DELETE")]);

    let alone = Fixture::new(&[]).await;
    alone.move_one(&[]).await;
    assert_eq!(alone.told().await, [("PUT".into(), "none".into())]);
}

#[tokio::test]
async fn an_event_that_is_there_gets_a_call() {
    let guests = ["alex@example.com", "maya@example.com"];
    let f = Fixture::new(&guests).await;
    let planned = json!({
        "id": "plans", "iCalUID": "plans@google.com", "status": "confirmed", "summary": "Plans",
        "start": {"dateTime": "2026-11-12T09:00:00Z"}, "end": {"dateTime": "2026-11-12T09:30:00Z"},
    });
    for verb in ["PATCH", "PUT"] {
        Mock::given(method(verb))
            .and(path("/calendar/v3/calendars/work/events/plans"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&planned))
            .mount(&f.server)
            .await;
    }
    let ms = |minute| {
        let time = Utc.with_ymd_and_hms(2026, 11, 12, 9, minute, 0);
        time.unwrap().timestamp_millis()
    };
    let mut plans = Event::new("plans@google.com", at(12), at(12));
    plans.summary = "Plans".into();
    let id = json!({"id": "plans"});
    let event = f
        .engine
        .store_event(
            f.calendar,
            &plans,
            Some("plans"),
            None,
            None,
            Some(&id),
            false,
        )
        .unwrap();
    let input = EventInput {
        calendar_id: f.calendar,
        summary: "Plans".into(),
        description: None,
        location: None,
        all_day: false,
        start: ms(0),
        end: ms(30),
        start_date: None,
        end_date: None,
        timezone: Some("UTC".into()),
        rrule: None,
        attendees: guests.iter().map(|g| Address::new(None, *g)).collect(),
        alarms: Vec::new(),
        color: None,
        transparent: false,
        add_conference: true,
    };
    f.engine
        .update_event(event, None, EditScope::All, input)
        .await
        .unwrap();
    // The call is made first, and the guests hear of it with everything else.
    let told = |verb: &str, whom: &str| (verb.to_owned(), whom.to_owned());
    assert_eq!(f.told().await, [told("PATCH", "none"), told("PUT", "all")]);
    let requests = f.server.received_requests().await.unwrap();
    let call = requests.iter().find(|r| r.method.as_str() == "PATCH");
    let body: Value = serde_json::from_slice(&call.unwrap().body).unwrap();
    let made = &body["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"];
    assert_eq!(made, "hangoutsMeet");
}

#[tokio::test]
async fn a_calendar_without_changes_is_not_written() {
    let f = Fixture::new(&[]).await;
    let round = async |token: &str, events: Vec<Value>, next: &str| {
        Mock::given(method("GET"))
            .and(path("/calendar/v3/calendars/work/events"))
            .and(query_param("syncToken", token))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": events, "nextSyncToken": next
            })))
            .up_to_n_times(1)
            .mount(&f.server)
            .await;
        let calendar = f.engine.db.read(|c| cdb::get_calendar(c, f.calendar));
        let calendar = calendar.unwrap();
        let client = super::google_client(&f.engine, 1).unwrap();
        let round = super::google_sync_calendar(&f.engine, &client, &calendar);
        round.await.unwrap()
    };
    let notes = || f.engine.db.notes();
    f.engine
        .db
        .write(|tx| {
            let state = cdb::CalendarSyncState {
                cursor: Some("one".into()),
                last_sync: Some(crate::db::now_ms()),
                ..Default::default()
            };
            cdb::set_calendar_sync_state(tx, f.calendar, &state)
        })
        .unwrap();
    let before = notes();
    // Google has a new token each time; the one from before is as good.
    assert!(!round("one", vec![], "two").await);
    assert!(!round("one", vec![], "three").await);
    assert_eq!(notes(), before);
    assert!(round("one", vec![instance(11, &[])], "four").await);
    assert_ne!(notes(), before);
    // For a day: tokens do not live forever.
    f.engine.db.age(25 * 3_600_000);
    assert!(!round("four", vec![], "five").await);
    let before = notes();
    assert!(!round("five", vec![], "six").await);
    assert_eq!(notes(), before);
}
