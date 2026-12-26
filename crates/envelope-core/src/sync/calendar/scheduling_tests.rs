//! Who tells the guests of an event on a CalDAV server: against one that does it itself
//! (RFC 6638), as the standard has it or not, and one that does not.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeZone, Utc};
use envelope_ical::events::cal_address;
use envelope_ical::{EventTime, PartStat};
use parking_lot::Mutex;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::calendar::{EditScope, EventInput};
use crate::db::calendar::{self as cdb, CalendarUpsert};
use crate::db::{mail, misc};
use crate::engine::{Engine, EventSink, Paths};
use crate::model::*;

const ALEX: &str = "alex@example.com";
const MAYA: &str = "maya@example.com";
const TOM: &str = "tom@example.com";
const INES: &str = "ines@example.com";

/// How a server tells people about events.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// As the standard says.
    Standard,
    /// It drops the word that somebody else does it, tells everybody, and does not say so.
    Deaf,
    /// It takes no event with that word.
    Strict,
    /// It has no way to send mail, and says so.
    Broken,
    /// Not at all.
    Never,
}

/// A calendar server.
struct Script {
    way: Way,
    /// The address by which it knows the owner of the calendar.
    knows: &'static str,
    /// Its objects, with their version.
    objects: BTreeMap<String, (String, u32)>,
    versions: u32,
    /// What it told whom.
    told: Vec<String>,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Script>>);

/// The guests of an event whom the server tells, for it says so somewhere in it.
fn of_the_server(ics: &str) -> BTreeSet<String> {
    let calendar = &envelope_ical::parse_components(ics)[0];
    let guests = calendar
        .children("VEVENT")
        .flat_map(|e| e.properties_named("ATTENDEE"))
        .filter(|guest| guest.param("SCHEDULE-AGENT").is_none());
    guests.filter_map(cal_address).collect()
}

impl Script {
    /// Tells people about a change of an object from `old` to `new` (empty: there is none).
    fn tell(&mut self, old: &str, new: &str) -> Vec<String> {
        if matches!(self.way, Way::Broken | Way::Never) {
            return Vec::new();
        }
        let calendar = &envelope_ical::parse_components(if new.is_empty() { old } else { new })[0];
        let event = calendar.children("VEVENT").next().unwrap();
        let organizer = event.property("ORGANIZER").unwrap();
        let people = |ics: &str| match ics {
            "" => BTreeSet::new(),
            ics => of_the_server(ics),
        };
        let (before, after) = (people(old), people(new));
        let mut told = Vec::new();
        if cal_address(organizer).as_deref() == Some(self.knows) {
            told.extend(after.iter().map(|guest| format!("REQUEST {guest}")));
            told.extend(before.difference(&after).map(|g| format!("CANCEL {g}")));
            told.retain(|t| !t.ends_with(self.knows));
        } else if organizer.param("SCHEDULE-AGENT").is_none() && !new.is_empty() {
            let answer = |ics: &str| {
                let events = envelope_ical::parse_calendar(ics).map(|c| c.events);
                let guests = events.ok()?.first()?.attendees.clone();
                let me = guests.into_iter().find(|a| a.email == self.knows)?;
                Some(me.partstat).filter(|answer| *answer != PartStat::NeedsAction)
            };
            if answer(new).is_some() && answer(new) != answer(old) {
                told.push(format!("REPLY {}", cal_address(organizer).unwrap()));
            }
        }
        self.told.extend(told.iter().cloned());
        told
    }

    /// Takes `ics`, as `Way` says, and returns what it keeps.
    fn keep(&mut self, old: &str, ics: &str) -> String {
        let mut parts = envelope_ical::parse_components(ics);
        if self.way == Way::Deaf {
            for event in &mut parts[0].components {
                for property in &mut event.properties {
                    property.remove_param("SCHEDULE-AGENT");
                }
            }
        }
        let text = envelope_ical::write_components(&parts);
        let told = self.tell(old, &text);
        let status = match self.way {
            Way::Standard => "1.1",
            Way::Broken => "5.1",
            _ => return text,
        };
        for event in &mut parts[0].components {
            let mine =
                event.property("ORGANIZER").and_then(cal_address).as_deref() == Some(self.knows);
            for property in event.properties.iter_mut().filter(|p| p.name == "ATTENDEE") {
                let guest = cal_address(property).unwrap();
                let tried = self.way == Way::Broken || told.contains(&format!("REQUEST {guest}"));
                if mine && tried && guest != self.knows && !property.has_param("SCHEDULE-AGENT") {
                    property.set_param("SCHEDULE-STATUS", status);
                }
            }
        }
        envelope_ical::write_components(&parts)
    }
}

impl Respond for Shared {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut script = self.0.lock();
        let path = request.url.path().to_string();
        let header = |name: &str| {
            let value = request.headers.get(name)?;
            Some(value.to_str().unwrap().trim_matches('"').to_string())
        };
        let old = script.objects.get(&path).cloned();
        match request.method.as_str() {
            "OPTIONS" => ResponseTemplate::new(200).insert_header(
                "DAV",
                match script.way {
                    Way::Never => "1, 2, access-control, calendar-access",
                    _ => "1, 2, calendar-access, calendar-schedule,Calendar-Auto-Schedule",
                },
            ),
            // The calendars are not looked for: the tests have the one they need.
            "PROPFIND" if path == "/alex/home/" => ResponseTemplate::new(404),
            "PROPFIND" => ResponseTemplate::new(207).set_body_string(format!(
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response>
                <d:href>{path}</d:href><d:propstat><d:prop>{}
                <d:current-user-principal><d:href>/alex/</d:href></d:current-user-principal>
                <c:calendar-home-set><d:href>/alex/home/</d:href></c:calendar-home-set>
                <c:calendar-user-address-set><d:href>mailto:{}</d:href></c:calendar-user-address-set>
                </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#,
                old.map(|(_, v)| format!("<d:getetag>\"{v}\"</d:getetag>"))
                    .unwrap_or_default(),
                script.knows
            )),
            "GET" => match old {
                Some((ics, version)) => ResponseTemplate::new(200)
                    .insert_header("ETag", format!("\"{version}\""))
                    .set_body_string(ics),
                None => ResponseTemplate::new(404),
            },
            "PUT" => {
                let ics = std::str::from_utf8(&request.body).unwrap();
                // Long lines go on in the next one.
                let word = ics.replace("\r\n ", "").contains("SCHEDULE-AGENT");
                if script.way == Way::Strict && word {
                    return ResponseTemplate::new(403);
                }
                let (old, version) = old.unwrap_or_default();
                let wanted = header("If-Match").is_none_or(|v| v == version.to_string());
                if !wanted || (header("If-None-Match").is_some() && version > 0) {
                    return ResponseTemplate::new(412);
                }
                let kept = script.keep(&old, ics);
                script.versions += 1;
                let version = script.versions;
                script.objects.insert(path, (kept, version));
                ResponseTemplate::new(201)
            }
            "DELETE" => {
                let (old, _) = script.objects.remove(&path).unwrap();
                script.tell(&old, "");
                ResponseTemplate::new(204)
            }
            _ => ResponseTemplate::new(405),
        }
    }
}

struct Fixture {
    engine: Engine,
    script: Arc<Mutex<Script>>,
    server: MockServer,
    calendar: i64,
    /// How much of the mail was looked at.
    seen: Cell<usize>,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _: EngineEvent) {}
}

/// 10:00 on a day in November 2026.
fn ms(day: u32) -> i64 {
    let at = Utc.with_ymd_and_hms(2026, 11, day, 10, 0, 0).unwrap();
    at.timestamp_millis()
}

impl Fixture {
    /// Alex's calendar on a server that tells people `way`.
    async fn new(way: Way) -> Fixture {
        let script = Arc::new(Mutex::new(Script {
            way,
            knows: ALEX,
            objects: BTreeMap::new(),
            versions: 0,
            told: Vec::new(),
        }));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(Shared(script.clone()))
            .mount(&server)
            .await;
        let dir = std::env::temp_dir().join(format!("envelope-guests-{}", uuid::Uuid::new_v4()));
        let paths = Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        };
        let engine = Engine::start(paths, NoEvents).unwrap();
        let url = server.uri();
        let work = CalendarUpsert {
            remote_id: format!("{url}/alex/work/"),
            name: "Work".into(),
            color: "#3e72d8".into(),
            read_only: false,
            is_default: true,
            timezone: None,
            sort_order: 0,
            visible_default: true,
        };
        let config = AccountConfig {
            caldav_url: Some(url),
            ..AccountConfig::default()
        };
        let (kind, name) = (AccountKind::Imap, "Alex Morgan");
        let (account, calendar) = engine
            .db
            .write(|tx| {
                let id = mail::insert_account(tx, kind, "generic", ALEX, name, "#000", &config)?;
                cdb::sync_calendars(tx, id, "caldav", &[work])?;
                Ok((id, cdb::account_calendars(tx, id)?[0].id))
            })
            .unwrap();
        let password = crate::secrets::password_key(account);
        engine.secrets.preload(&password, "secret");
        Fixture {
            engine,
            script,
            server,
            calendar,
            seen: Cell::new(0),
            dir,
        }
    }

    /// The form of a meeting on `day` with these guests.
    fn meeting(&self, day: u32, guests: &[&str]) -> EventInput {
        EventInput {
            calendar_id: self.calendar,
            summary: "Review".into(),
            description: None,
            location: None,
            all_day: false,
            start: ms(day),
            end: ms(day) + 1_800_000,
            start_date: None,
            end_date: None,
            timezone: Some("UTC".into()),
            rrule: None,
            attendees: guests.iter().map(|g| Address::new(None, *g)).collect(),
            alarms: Vec::new(),
            color: None,
            transparent: false,
            add_conference: false,
        }
    }

    /// Another program puts an event of `organizer` on the server, and Envelope syncs it.
    async fn made_elsewhere(&self, organizer: &str, guests: &[&str]) -> i64 {
        let href = format!("{}/alex/work/elsewhere.ics", self.server.uri());
        let guests: String = guests
            .iter()
            .map(|g| format!("ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:{g}\r\n"))
            .collect();
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Elsewhere//EN\r\nBEGIN:VEVENT\r\n\
             UID:elsewhere\r\nDTSTAMP:20261101T000000Z\r\nDTSTART:20261104T100000Z\r\n\
             DTEND:20261104T103000Z\r\nSUMMARY:Review\r\nORGANIZER:mailto:{organizer}\r\n{guests}\
             END:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let client = envelope_dav::DavClient::new(&href, envelope_dav::Auth::None).unwrap();
        let none = envelope_dav::Precondition::None;
        let etag = client.put(&href, &ics, none).await.unwrap();
        let there = client.get(&href).await.unwrap();
        let etag = etag.as_deref();
        super::store_ics(&self.engine, self.calendar, &href, etag, &there.data).unwrap();
        let rows = self.engine.db.read(|c| cdb::rows_by_uid(c, "elsewhere"));
        rows.unwrap()[0].id
    }

    /// What the server told people since the last look, sorted.
    fn told(&self) -> Vec<String> {
        let mut told = std::mem::take(&mut self.script.lock().told);
        told.sort();
        told
    }

    /// What Envelope mails people since the last look: `REQUEST maya@example.com …`.
    fn mail(&self) -> Vec<String> {
        let items = self.engine.db.read(misc::outbox_list).unwrap();
        let mut ids: Vec<i64> = items.iter().map(|item| item.id).collect();
        ids.sort();
        let new = ids.split_off(self.seen.replace(ids.len()));
        new.into_iter()
            .map(|id| {
                let row = self.engine.db.read(|c| misc::outbox_get(c, id));
                let row = row.unwrap().unwrap();
                let (_, body) = crate::mime::parse_full(&row.mime).unwrap();
                let (method, ics) = body.calendar.unwrap();
                assert!(!ics.contains("SCHEDULE-"), "{ics}");
                let mut to: Vec<&str> = row.meta.to.iter().map(|a| a.email.as_str()).collect();
                to.sort();
                format!("{method} {}", to.join(" "))
            })
            .collect()
    }

    /// The only object of the calendar.
    fn object(&self) -> String {
        let script = self.script.lock();
        assert_eq!(script.objects.len(), 1);
        let (ics, _) = script.objects.values().next().unwrap();
        ics.replace("\r\n ", "")
    }

    async fn change(&self, id: i64, day: Option<u32>, scope: EditScope, input: EventInput) {
        let day = day.map(|day| EventTime::Utc {
            at: Utc.timestamp_millis_opt(ms(day)).unwrap(),
        });
        let changed = self.engine.update_event(id, day, scope, input).await;
        changed.unwrap();
    }
}

#[tokio::test]
async fn guests_of_envelopes_events_hear_only_from_envelope() {
    let f = Fixture::new(Way::Standard).await;
    let made = f.engine.create_event(f.meeting(4, &[MAYA, TOM])).await;
    let id = made.unwrap();
    assert_eq!(f.mail(), ["REQUEST maya@example.com tom@example.com"]);
    let guests = |ics: &str| {
        ics.lines()
            .filter(|l| l.starts_with("ATTENDEE") && l.contains(";SCHEDULE-AGENT=CLIENT"))
            .count()
    };
    assert_eq!(guests(&f.object()), 2, "{}", f.object());

    // Moved, without Tom and with Ines.
    f.change(id, None, EditScope::All, f.meeting(5, &[MAYA, INES]))
        .await;
    let mail = f.mail();
    assert_eq!(
        mail,
        [
            "REQUEST ines@example.com maya@example.com",
            "CANCEL tom@example.com"
        ]
    );
    assert_eq!(guests(&f.object()), 2, "{}", f.object());

    let gone = f.engine.delete_event(id, None, EditScope::All).await;
    gone.unwrap();
    assert_eq!(f.mail(), ["CANCEL ines@example.com maya@example.com"]);
    assert!(f.script.lock().objects.is_empty());
    assert_eq!(f.told(), [""; 0], "the server kept out of it");
}

#[tokio::test]
async fn one_day_of_a_series_of_envelopes_is_envelopes_too() {
    let f = Fixture::new(Way::Standard).await;
    let mut weekly = f.meeting(4, &[MAYA]);
    weekly.rrule = Some("FREQ=WEEKLY;COUNT=4".into());
    let id = f.engine.create_event(weekly).await.unwrap();
    assert_eq!(f.mail(), ["REQUEST maya@example.com"]);
    f.change(id, Some(11), EditScope::This, f.meeting(12, &[MAYA, TOM]))
        .await;
    assert_eq!(f.mail(), ["REQUEST maya@example.com tom@example.com"]);
    let rid = |day| EventTime::Utc {
        at: Utc.timestamp_millis_opt(ms(day)).unwrap(),
    };
    for (day, guests) in [
        (18, "CANCEL maya@example.com"),
        (11, "CANCEL maya@example.com tom@example.com"),
    ] {
        let gone = f.engine.delete_event(id, Some(rid(day)), EditScope::This);
        gone.await.unwrap();
        assert_eq!(f.mail(), [guests]);
    }
    assert_eq!(f.told(), [""; 0]);
}

#[tokio::test]
async fn guests_whom_the_server_invited_stay_the_servers() {
    let f = Fixture::new(Way::Standard).await;
    let id = f.made_elsewhere(ALEX, &[ALEX, MAYA, TOM]).await;
    assert_eq!(
        f.told(),
        ["REQUEST maya@example.com", "REQUEST tom@example.com"]
    );

    let later = f.engine.mail_later(Duration::from_secs(60));
    let input = f.meeting(5, &[ALEX, MAYA, INES]);
    let changed = later.update_event(id, None, EditScope::All, input);
    changed.await.unwrap();
    assert_eq!(
        f.told(),
        [
            "CANCEL tom@example.com",
            "REQUEST ines@example.com",
            "REQUEST maya@example.com"
        ]
    );
    assert!(later.told_by_server() && later.mail_queued().is_empty());
    assert!(!f.engine.told_by_server());

    let gone = f.engine.delete_event(id, None, EditScope::All).await;
    gone.unwrap();
    assert_eq!(
        f.told(),
        ["CANCEL ines@example.com", "CANCEL maya@example.com"]
    );
    assert_eq!(f.mail(), [""; 0]);
}

#[tokio::test]
async fn servers_that_do_not_leave_it_to_envelope_do_it_alone() {
    for way in [Way::Deaf, Way::Strict] {
        let f = Fixture::new(way).await;
        let made = f.engine.create_event(f.meeting(4, &[MAYA])).await;
        let id = made.unwrap();
        assert_eq!(f.told(), ["REQUEST maya@example.com"], "{way:?}");
        f.change(id, None, EditScope::All, f.meeting(5, &[MAYA]))
            .await;
        assert_eq!(f.told(), ["REQUEST maya@example.com"], "{way:?}");
        let gone = f.engine.delete_event(id, None, EditScope::All).await;
        gone.unwrap();
        assert_eq!(f.told(), ["CANCEL maya@example.com"], "{way:?}");
        assert_eq!(f.mail(), [""; 0], "{way:?}");
    }
}

#[tokio::test]
async fn envelope_mails_whom_the_server_does_not_reach() {
    // It cannot send mail; it does not know Alex; it does not tell anybody.
    for (way, knows) in [
        (Way::Broken, ALEX),
        (Way::Deaf, "a.morgan@example.org"),
        (Way::Never, ALEX),
    ] {
        let f = Fixture::new(way).await;
        f.script.lock().knows = knows;
        let id = f.made_elsewhere(ALEX, &[MAYA]).await;
        f.change(id, None, EditScope::All, f.meeting(5, &[MAYA]))
            .await;
        assert_eq!(f.mail(), ["REQUEST maya@example.com"], "{way:?}");
        assert!(!f.object().contains("SCHEDULE-AGENT"), "{way:?}");
        let gone = f.engine.delete_event(id, None, EditScope::All).await;
        gone.unwrap();
        assert_eq!(f.mail(), ["CANCEL maya@example.com"], "{way:?}");
        assert_eq!(f.told(), [""; 0], "{way:?}");
    }
}

#[tokio::test]
async fn an_answer_goes_out_once() {
    let accept = async |f: &Fixture, id: i64| {
        let answered = f.engine.respond_event(id, PartStat::Accepted, None).await;
        answered.unwrap();
    };
    // An invitation that the server put there itself: it answers.
    let f = Fixture::new(Way::Standard).await;
    let id = f.made_elsewhere("priya@example.com", &[ALEX, MAYA]).await;
    accept(&f, id).await;
    assert_eq!(f.told(), ["REPLY priya@example.com"]);
    assert_eq!(f.mail(), [""; 0]);
    // For somebody it does not know it does not.
    let f = Fixture::new(Way::Standard).await;
    f.script.lock().knows = "a.morgan@example.org";
    let id = f.made_elsewhere("priya@example.com", &[ALEX, MAYA]).await;
    accept(&f, id).await;
    assert_eq!(f.mail(), ["REPLY priya@example.com"]);

    // One that Envelope put there, from a mail that it has answered already.
    let f = Fixture::new(Way::Standard).await;
    let mut event = f
        .engine
        .event_from_input(
            &f.meeting(4, &[ALEX, MAYA]),
            None,
            &f.engine
                .db
                .read(|c| cdb::get_calendar(c, f.calendar))
                .unwrap(),
        )
        .unwrap();
    event.organizer = Some(envelope_ical::Organizer {
        email: "priya@example.com".into(),
        name: None,
    });
    event.attendees[0].partstat = PartStat::Tentative;
    let calendar = f.engine.db.read(|c| cdb::get_calendar(c, f.calendar));
    let filed = super::write_create(&f.engine, &calendar.unwrap(), &event, false).await;
    let id = filed.unwrap();
    assert!(f.object().contains("ORGANIZER;SCHEDULE-AGENT=CLIENT:"));
    accept(&f, id).await;
    assert_eq!(f.mail(), ["REPLY priya@example.com"]);
    assert_eq!(f.told(), [""; 0]);
}
