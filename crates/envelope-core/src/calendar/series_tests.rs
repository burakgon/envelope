//! Series changed from one of their occurrences, on calendars kept on this computer.

use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use envelope_ical::EventTime;

use crate::calendar::{EditScope, EventInput};
use crate::db::calendar as cdb;
use crate::engine::{Engine, EventSink, Paths};
use crate::model::EngineEvent;

struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _: EngineEvent) {}
}

struct Fixture {
    engine: Engine,
    dir: PathBuf,
    /// Two calendars; the standup is in the first.
    home: i64,
    work: i64,
    /// Wednesdays from November 4 to December 2, 2026, 9:00 to 9:30 in Berlin; without the 11th.
    standup: i64,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A time in November 2026 in Berlin, an hour ahead of UTC.
fn ms(day: u32, hour: u32, minute: u32) -> i64 {
    let time = Utc.with_ymd_and_hms(2026, 11, day, hour - 1, minute, 0);
    time.unwrap().timestamp_millis()
}

fn rid(day: u32) -> Option<EventTime> {
    Some(EventTime::Utc {
        at: Utc.timestamp_millis_opt(ms(day, 9, 0)).unwrap(),
    })
}

impl Fixture {
    async fn new() -> Fixture {
        let dir = std::env::temp_dir().join(format!("envelope-series-{}", uuid::Uuid::new_v4()));
        let engine = Engine::start(
            Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            NoEvents,
        )
        .unwrap();
        let create = |name| {
            let create = engine
                .db
                .write(|tx| cdb::create_local_calendar(tx, name, "#0ea5e9"));
            create.unwrap()
        };
        let (home, work) = (create("Home"), create("Work"));
        let mut f = Fixture {
            engine,
            dir,
            home,
            work,
            standup: 0,
        };
        let mut standup = f.form(4);
        standup.rrule = Some("FREQ=WEEKLY;COUNT=5".into());
        f.standup = f.engine.create_event(standup).await.unwrap();
        let without = f.engine.delete_event(f.standup, rid(11), EditScope::This);
        without.await.unwrap();
        f
    }

    /// What the form of the standup on `day` has.
    fn form(&self, day: u32) -> EventInput {
        EventInput {
            calendar_id: self.home,
            summary: "Standup".into(),
            description: None,
            location: None,
            all_day: false,
            start: ms(day, 9, 0),
            end: ms(day, 9, 30),
            start_date: None,
            end_date: None,
            timezone: Some("Europe/Berlin".into()),
            rrule: Some("FREQ=WEEKLY;COUNT=5".into()),
            attendees: Vec::new(),
            alarms: Vec::new(),
            color: None,
            transparent: false,
            add_conference: false,
        }
    }

    /// Saves `form` for `scope` of the standup, opened on the 18th.
    async fn save(&self, scope: EditScope, form: EventInput) {
        let saved = self.engine.update_event(self.standup, rid(18), scope, form);
        saved.await.unwrap();
    }

    /// The events of a calendar: day, hour, minutes that they last, title.
    fn events(&self, calendar: i64) -> Vec<(String, i64, String)> {
        let all = self
            .engine
            .occurrences(ms(1, 1, 0), ms(1, 1, 0) + 60 * 86_400_000);
        let mut all = all.unwrap();
        all.sort_by_key(|o| o.start);
        all.into_iter()
            .filter(|o| o.calendar_id == calendar)
            .map(|o| {
                let start = Utc.timestamp_millis_opt(o.start + 3_600_000).unwrap();
                let at = match o.start_date {
                    Some(date) => date,
                    None => start.format("%m-%d %H:%M").to_string(),
                };
                (at, (o.end - o.start) / 60_000, o.title)
            })
            .collect()
    }
}

/// These days at that time.
fn at(days: &[&str], hour: &str, minutes: i64, title: &str) -> Vec<(String, i64, String)> {
    days.iter()
        .map(|day| (format!("{day} {hour}"), minutes, title.into()))
        .collect()
}

const ALL: [&str; 4] = ["11-04", "11-18", "11-25", "12-02"];

#[tokio::test]
async fn a_series_dragged_to_another_day_stays_there() {
    use EditScope::{All, Following};
    let f = Fixture::new().await;
    // To the 26th, though its end was named as the 25th at nine.
    let wednesdays = "FREQ=WEEKLY;BYDAY=WE;UNTIL=20261125T080000Z";
    let mut n = 0;
    for (rule, first, from, to, scope, days) in [
        (wednesdays, 4, 11, 12, All, "05 10, 12 10, 19 10, 26 10"),
        (
            wednesdays,
            4,
            18,
            17,
            Following,
            "04 09, 11 09, 17 10, 24 10",
        ),
        (wednesdays, 4, 4, 3, Following, "03 10, 10 10, 17 10, 24 10"),
        // Of two days a week one is moved.
        (
            "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4",
            2,
            11,
            12,
            All,
            "02 10, 05 10, 09 10, 12 10",
        ),
        (
            "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=5",
            2,
            11,
            12,
            Following,
            "02 09, 04 09, 09 09, 12 10, 16 10",
        ),
        // There is one on the 4th already: only the time changes.
        (
            "FREQ=WEEKLY;BYDAY=MO,TU,WE;COUNT=3",
            2,
            3,
            4,
            All,
            "02 10, 03 10, 04 10",
        ),
        ("FREQ=MONTHLY;BYDAY=1WE;COUNT=1", 4, 4, 5, All, "05 10"),
        ("FREQ=WEEKLY;COUNT=3", 4, 11, 12, All, "05 10, 12 10, 19 10"),
    ] {
        n += 1;
        let mut form = f.form(first);
        form.calendar_id = f.work;
        form.summary = format!("Series {n}");
        form.rrule = Some(rule.into());
        let title = form.summary.clone();
        let id = f.engine.create_event(form).await.unwrap();
        let (start, end) = (ms(to, 10, 0), ms(to, 10, 30));
        let moved = f.engine.move_event(id, rid(from), scope, start, end);
        moved.await.unwrap();
        let events = f.events(f.work).into_iter();
        let events = events.filter(|(_, _, t)| *t == title);
        let there: Vec<String> = events.map(|(at, _, _)| at[3..8].to_owned()).collect();
        assert_eq!(there.join(", "), days, "{rule} {from} to {to} {scope:?}");
    }
}

#[tokio::test]
async fn days_that_were_taken_out_of_a_series_stay_out_of_the_rest() {
    let f = Fixture::new().await;
    let without = f.engine.delete_event(f.standup, rid(25), EditScope::This);
    without.await.unwrap();
    let mut form = f.form(18);
    form.summary = "Daily".into();
    f.save(EditScope::Following, form).await;
    let mut events = at(&["11-04"], "09:00", 30, "Standup");
    events.extend(at(&["11-18", "12-02"], "09:00", 30, "Daily"));
    assert_eq!(f.events(f.home), events);
}

#[tokio::test]
async fn a_series_changed_from_a_later_day_keeps_its_beginning() {
    let f = Fixture::new().await;
    assert_eq!(f.events(f.home), at(&ALL, "09:00", 30, "Standup"));

    let mut form = f.form(18);
    form.summary = "Planning".into();
    f.save(EditScope::All, form).await;
    assert_eq!(f.events(f.home), at(&ALL, "09:00", 30, "Planning"));

    // An hour later and longer: the day that was taken out stays out.
    let mut form = f.form(18);
    (form.start, form.end) = (ms(18, 10, 0), ms(18, 10, 45));
    f.save(EditScope::All, form).await;
    assert_eq!(f.events(f.home), at(&ALL, "10:00", 45, "Standup"));

    // Without an occurrence the times are those of the series itself.
    let mut form = f.form(4);
    (form.start, form.end) = (ms(5, 12, 0), ms(5, 12, 30));
    let saved = f.engine.update_event(f.standup, None, EditScope::All, form);
    saved.await.unwrap();
    let days = ["11-05", "11-19", "11-26", "12-03"];
    assert_eq!(f.events(f.home), at(&days, "12:00", 30, "Standup"));
}

#[tokio::test]
async fn a_series_dragged_by_one_of_its_days_goes_along() {
    let f = Fixture::new().await;
    let (from, to) = (ms(19, 8, 0), ms(19, 8, 30));
    let moved = f
        .engine
        .move_event(f.standup, rid(18), EditScope::All, from, to);
    moved.await.unwrap();
    let days = ["11-05", "11-19", "11-26", "12-03"];
    assert_eq!(f.events(f.home), at(&days, "08:00", 30, "Standup"));
}

#[tokio::test]
async fn a_series_can_become_one_of_whole_days() {
    let f = Fixture::new().await;
    let mut form = f.form(18);
    form.all_day = true;
    form.start_date = Some("2026-11-18".into());
    form.end_date = Some("2026-11-19".into());
    f.save(EditScope::All, form).await;
    let days: Vec<String> = f.events(f.home).into_iter().map(|e| e.0).collect();
    assert_eq!(
        days,
        ["2026-11-04", "2026-11-18", "2026-11-25", "2026-12-02"]
    );
}

#[tokio::test]
async fn only_what_is_meant_goes_to_another_calendar() {
    for (scope, stays, goes) in [
        (
            EditScope::This,
            vec!["11-04", "11-25", "12-02"],
            vec!["11-18"],
        ),
        (
            EditScope::Following,
            vec!["11-04"],
            vec!["11-18", "11-25", "12-02"],
        ),
        (EditScope::All, vec![], ALL.to_vec()),
    ] {
        let f = Fixture::new().await;
        let mut form = f.form(18);
        form.calendar_id = f.work;
        form.start = ms(18, 11, 0);
        form.end = ms(18, 11, 30);
        f.save(scope, form).await;
        let (home, work) = (f.events(f.home), f.events(f.work));
        assert_eq!(home, at(&stays, "09:00", 30, "Standup"), "{scope:?}");
        assert_eq!(work, at(&goes, "11:00", 30, "Standup"), "{scope:?}");
    }
}
