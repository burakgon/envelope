//! Data made to use up the time, the memory or the stack of whoever reads it.
//! On a server that is the time and memory of everybody's mailbox.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;

use common::utc;
use envelope_ical::conference::find_meeting_url;
use envelope_ical::vcard::{parse_vcard, parse_vcards};
use envelope_ical::{
    Budget, Event, EventTime, ExpandOptions, PartStat, build_reply, expand_events, expand_within,
    parse_calendar, parse_events, parse_itip, parse_todos, upsert_contact, upsert_event,
};

/// Counts what each thread has allocated, and the most it had at once.
struct Counting;

thread_local! {
    static NOW: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(change: isize) {
    let now = NOW.get() + change;
    NOW.set(now);
    PEAK.set(PEAK.get().max(now));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Runs `work` as the server would, on a thread with 2 MB of stack, and
/// returns what it says and the most memory it took, in megabytes. Honest
/// data of these sizes takes well under a second.
#[track_caller]
fn cost<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> (T, isize) {
    let (done, result) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let before = NOW.get();
            PEAK.set(before);
            let out = work();
            let _ = done.send((out, (PEAK.get() - before) >> 20));
        })
        .expect("a thread");
    result
        .recv_timeout(Duration::from_secs(30))
        .expect("it takes too long")
}

fn calendar(inner: &str) -> String {
    format!("BEGIN:VCALENDAR\r\n{inner}\r\nEND:VCALENDAR\r\n")
}

fn event(inner: &str) -> String {
    calendar(&format!("BEGIN:VEVENT\r\nUID:u\r\n{inner}\r\nEND:VEVENT"))
}

fn first_event(inner: &str) -> Event {
    let events = parse_calendar(&event(inner)).expect("a calendar").events;
    events.into_iter().next().expect("an event")
}

fn numbers(below: u32) -> String {
    let all: Vec<_> = (0..below).map(|n| n.to_string()).collect();
    all.join(",")
}

/// A few hundred bytes that name every second of every year. All of them
/// together do not fit into memory; the first hour must come at once.
#[test]
fn instances_are_not_all_worked_out_at_once() {
    let rule = format!(
        "DTSTART:20240101T000000Z\r\nDTEND:20240101T000001Z\r\nRRULE:FREQ=YEARLY;BYDAY=MO,TU,WE,TH,FR,SA,SU;BYHOUR={};BYMINUTE={minutes};BYSECOND={minutes}",
        numbers(24),
        minutes = numbers(60),
    );
    let (starts, megabytes) = cost(move || {
        let data = parse_calendar(&event(&rule)).expect("a calendar");
        let found = expand_events(
            &data.events,
            utc("2024-01-01 00:00"),
            utc("2024-01-01 01:00"),
            &data.tz,
            &ExpandOptions::default(),
        );
        let starts: Vec<_> = found
            .occurrences
            .iter()
            .map(|o| o.occurrence.start)
            .collect();
        starts
    });
    assert_eq!(starts.len(), 3_600);
    assert!(starts.is_sorted());
    assert!(megabytes < 50, "{megabytes} MB");
}

/// Every occurrence is compared with the excluded ones.
#[test]
fn many_exceptions() {
    let excluded: Vec<_> = (0..9_000)
        .map(|n| format!("{:04}0101T000000Z", 1000 + n % 1000))
        .collect();
    let text = event(&format!(
        "DTSTART:20200101T000000Z\r\nDTEND:20200101T000001Z\r\nRRULE:FREQ=SECONDLY;COUNT=150000\r\nEXDATE:{},20200101T000001Z",
        excluded.join(",")
    ));
    let (found, _) = cost(move || {
        let data = parse_calendar(&text).expect("a calendar");
        expand_events(
            &data.events,
            utc("2020-01-01 00:00"),
            utc("2020-01-01 01:00"),
            &data.tz,
            &ExpandOptions::default(),
        )
    });
    assert_eq!(found.occurrences.len(), 3_599);
}

/// Calendars that take all the time there is leave some for the next one.
#[test]
fn calendars_share_the_time() {
    let start = "DTSTART:20200101T000000Z\r\nDURATION:PT1S\r\nRRULE:FREQ=";
    let never = first_event(&format!("{start}SECONDLY;BYMONTH=2;BYMONTHDAY=30"));
    let weekly = first_event(&format!("{start}WEEKLY"));
    let (found, _) = cost(move || {
        let mut budget = Budget::default();
        let mut starts = |events: &[&Event]| {
            budget.share(|budget| {
                let found = events.iter().map(|event| {
                    let (from, to) = (utc("2020-01-01 00:00"), utc("2020-02-01 00:00"));
                    expand_within(
                        budget,
                        event,
                        &[],
                        from,
                        to,
                        &Default::default(),
                        &Default::default(),
                    )
                });
                found.map(|found| found.occurrences.len()).sum::<usize>()
            })
        };
        for _ in 0..3 {
            // Each begins once and is never seen again.
            assert!(starts(&vec![&never; 500]) <= 500);
        }
        starts(&[&weekly])
    });
    assert_eq!(found, 5);
}

/// Each time has the name of its zone, which nobody keeps short for us.
#[test]
fn long_zone_names_are_left_out() {
    let zone = "z".repeat(1_000_000);
    let times = vec!["20240101T000000"; 9_000].join(",");
    let text = format!("DTSTART:20240101T000000Z\r\nRDATE;TZID={zone}:{times}");
    let (rdates, megabytes) = cost(move || first_event(&text).rdates);
    assert_eq!(rdates.len(), 9_000);
    assert!(matches!(rdates[0], EventTime::Floating { .. }));
    assert!(megabytes < 50, "{megabytes} MB");
}

#[test]
fn an_event_names_only_so_many_times() {
    let times = vec!["20240101T000000Z"; 5_000].join(",");
    let text = format!(
        "DTSTART:20240101T000000Z\r\n{}",
        format!("EXDATE:{times}\r\n").repeat(10)
    );
    let (exdates, _) = cost(move || first_event(&text).exdates);
    assert_eq!(exdates.len(), 10_000);
}

/// Zones no database knows are worked out rule by rule.
#[test]
fn zones_that_never_change() {
    let observances: String = (0..2_000)
        .map(|n| format!("BEGIN:STANDARD\r\nDTSTART:19000101T00{:02}{:02}\r\nRRULE:FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30\r\nTZOFFSETTO:+0123\r\nEND:STANDARD\r\n", n / 60, n % 60))
        .collect();
    let zones: String = (0..60)
        .map(|n| format!("BEGIN:VTIMEZONE\r\nTZID:Mars {n}\r\n{observances}END:VTIMEZONE\r\n"))
        .collect();
    let text = calendar(&format!(
        "{zones}BEGIN:VEVENT\r\nUID:u\r\nDTSTART;TZID=Mars 0:20240101T000000\r\nEND:VEVENT"
    ));
    let (start, _) = cost(move || {
        let data = parse_calendar(&text).expect("a calendar");
        data.tz.to_utc(&data.events[0].start, chrono_tz::UTC)
    });
    assert_eq!(start, utc("2023-12-31 22:37"));
}

/// Lists in which every entry was looked for among all before it.
#[test]
fn long_lists() {
    let words: String = (0..150_000).map(|n| format!("{n:x},")).collect();
    let text = format!("DTSTART:20240101\r\nCATEGORIES:{words}{words}");
    let (categories, _) = cost(move || first_event(&text).categories.len());
    assert_eq!(categories, 150_000);

    let members: String = (0..150_000).map(|n| format!("MEMBER:{n}\r\n")).collect();
    let card = format!(
        "BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:All\r\n{members}{members}END:VCARD\r\n"
    );
    let (updated, _) = cost(move || {
        let mut group = parse_vcards(&card).remove(0);
        assert_eq!(group.members.len(), 150_000);
        group.members.push("new".into());
        upsert_contact(&card, &group).expect("a card")
    });
    assert!(updated.contains("MEMBER:new\r\n"));

    let tasks: String = (0..60_000)
        .map(|n| format!("BEGIN:VTODO\r\nUID:{n}\r\nEND:VTODO\r\n"))
        .collect();
    let (tasks, _) = cost(move || parse_todos(&calendar(&tasks)).expect("tasks").len());
    assert_eq!(tasks, 60_000);
}

/// Answering an invitation sent to very many people, and changing it.
#[test]
fn many_guests() {
    let guests: String = (0..40_000)
        .map(|n| format!("ATTENDEE:mailto:{n}@example.com\r\n"))
        .collect();
    let text = event(&format!(
        "DTSTART:20240101T100000Z\r\nORGANIZER:mailto:boss@example.com\r\n{guests}"
    ));
    let (kept, _) = cost(move || {
        let mut event = parse_itip(&text).expect("an invitation").events.remove(0);
        event.attendees[39_999].partstat = PartStat::Accepted;
        upsert_event(&text, &event).expect("the changed event")
    });
    assert!(kept.contains("ATTENDEE;PARTSTAT=ACCEPTED:mailto:39999@example.com\r\n"));
}

/// A prefix makes any number of names for a zone that is known, and an
/// answer to an invitation defines the zones it names.
#[test]
fn many_names_for_a_zone() {
    let times: String = (0..20_000)
        .map(|n| format!("EXDATE;TZID=/x{n}/Europe/Berlin:20240101T000000\r\n"))
        .collect();
    let text = event(&format!(
        "DTSTART:20240101T100000Z\r\nORGANIZER:mailto:boss@example.com\r\nATTENDEE:mailto:me@example.com\r\n{times}"
    ));
    let (reply, _) = cost(move || {
        build_reply(&text, "me@example.com", PartStat::Accepted, None).expect("a reply")
    });
    assert_eq!(reply.matches("BEGIN:VTIMEZONE").count(), 100);
}

/// Text in which every place could be the start of a link.
#[test]
fn links_inside_links() {
    let (found, _) = cost(|| {
        let nothing = [
            "https://".repeat(200_000),
            format!("https://a{}", ")".repeat(1_000_000)),
            format!("https://a{}", "].".repeat(500_000)),
        ];
        nothing.iter().any(|text| find_meeting_url(text).is_some())
    });
    assert!(!found);
    let wrapped = "https://example.com/open?https://zoom.us/j/123).";
    assert_eq!(
        find_meeting_url(wrapped).as_deref(),
        Some("https://zoom.us/j/123")
    );
}

/// Lines of old cards that go on in the next one, and never end.
#[test]
fn lines_that_go_on() {
    for start in ["NOTE;ENCODING=QUOTED-PRINTABLE:", "QUOTED-PRINTABLE", "A"] {
        let text = format!(
            "BEGIN:VCARD\r\nFN:x\r\n{start}=\r\n{}END:VCARD\r\n",
            "aaaaaaa=\r\n aa=\r\n".repeat(100_000)
        );
        let (names, _) = cost(move || {
            parse_vcards(&text)
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        });
        // A line without a colon goes on with the one before.
        assert!(names.len() == 1 && names[0].starts_with('x'), "{start}");
    }
}

/// Millions of parameters in one line took 37 times its size.
#[test]
fn a_property_has_so_many_parameters() {
    let line = |params: &str| {
        let text = format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260101T100000Z\r\n\
             SUMMARY;LANGUAGE=en{params}:Lunch: at one\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let calendar = envelope_ical::parse_calendar(&text).unwrap();
        assert_eq!(calendar.events[0].summary, "Lunch: at one");
        let event = &calendar.components[0].components[0];
        let summary = event.properties.iter().find(|p| p.name == "SUMMARY");
        summary.unwrap().params.clone()
    };
    assert_eq!(line(&";B=".repeat(100_000)).len(), 100);
    assert_eq!(line(&";B".repeat(100_000)).len(), 100);
    let values = line(&format!(";B={}", ",".repeat(100_000)));
    assert_eq!((values.len(), values[1].values.len()), (2, 1_000));
}

/// Somebody else's address book can have cards like these, and one edit writes
/// them back.
#[test]
fn a_changed_card_does_not_grow() {
    let member = "MEMBER:mailto:a@example.com\r\n".repeat(20_000);
    let group =
        format!("BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:G\r\n{member}END:VCARD\r\n");
    let (sizes, megabytes) = cost(move || {
        let mut contact = parse_vcard(&group).expect("a card");
        contact.name = "H".into();
        contact.members.push("mailto:b@example.com".into());
        let written = upsert_contact(&group, &contact).expect("a card");
        assert!(written.contains("FN:H\r\n") && written.contains("MEMBER:mailto:b@example.com"));
        (group.len(), written.len())
    });
    assert!(sizes.1 < 2 * sizes.0, "{sizes:?}");
    assert!(megabytes < 100, "{megabytes} MB");

    let emails: String = (0..50_000)
        .map(|n| format!("item18446744073709551615.EMAIL:{n}@example.com\r\n"))
        .collect();
    let card = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:A\r\n{emails}END:VCARD\r\n");
    let (written, _) = cost(move || {
        let mut contact = parse_vcard(&card).expect("a card");
        contact.emails[0].kind = Some("Boat".into());
        upsert_contact(&card, &contact).expect("a card")
    });
    assert!(written.contains("item1.EMAIL") && written.contains(":Boat"));
}

/// An event with a rule that no program writes is shown without one. It can be
/// moved, and its rule stays in the file.
#[test]
fn a_repeat_rule_has_an_end() {
    let file = |rule: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20240101T100000Z\r\n\
             RRULE:{rule}\r\nSUMMARY:Old\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    };
    let days: Vec<String> = (1..=366).map(|day| day.to_string()).collect();
    let every_day = format!("FREQ=YEARLY;BYYEARDAY={};COUNT=9", days.join(","));
    let events = parse_events(&file(&every_day)).expect("a calendar");
    assert_eq!(events[0].rrule, Some(every_day));

    let endless = format!("FREQ=WEEKLY;BYDAY={}TU", "MO,".repeat(100_000));
    let text = file(&endless);
    let mut event = parse_events(&text).expect("a calendar").remove(0);
    assert_eq!((event.summary.as_str(), &event.rrule), ("Old", &None));
    event.start = EventTime::Utc {
        at: utc("2024-02-02 10:00"),
    };
    let written = upsert_event(&text, &event).expect("a calendar");
    assert!(written.contains("DTSTART:20240202T100000Z\r\n"));
    assert!(written.replace("\r\n ", "").contains(&endless));
}
