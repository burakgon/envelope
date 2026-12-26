//! Who tells the people in an event about it. A CalDAV server with automatic
//! scheduling (RFC 6638) mails the guests of an event as it is stored, and the
//! organizer when a guest answers. The `SCHEDULE-AGENT` of a person in the
//! event says so if the calendar program does that instead, or nobody.

use std::collections::HashMap;

use crate::component::{Component, Property};
use crate::error::Result;
use crate::events::cal_address;
use crate::mutate::{Document, uid_of};

/// Who tells somebody in an event about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScheduleAgent {
    /// The server of the calendar, which is so when nothing is said.
    #[default]
    Server,
    /// The calendar program.
    Client,
    /// Nobody.
    Nobody,
}

/// How somebody in an event hears of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Told {
    /// By whom.
    pub by: ScheduleAgent,
    /// Whether the server could tell them the last time, when it says so
    /// (`SCHEDULE-STATUS`).
    pub reached: Option<bool>,
}

/// What an event in a calendar says about who tells its people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scheduling {
    /// How the organizer hears of the answer of a guest.
    pub organizer: Told,
    /// How each guest hears of the event, by their address in lower case.
    pub guests: HashMap<String, Told>,
}

/// Parameters between a calendar program and its server, which no mail may
/// have (RFC 6638 §7).
const OF_THE_SERVER: [&str; 3] = ["SCHEDULE-AGENT", "SCHEDULE-STATUS", "SCHEDULE-FORCE-SEND"];

/// `property` as other people get it.
pub(crate) fn for_others(mut property: Property) -> Property {
    for name in OF_THE_SERVER {
        property.remove_param(name);
    }
    property
}

/// What `property` says about the person in it. The status is a list of codes
/// like `1.2`; those that begin with 1 or 2 are good news.
fn told(property: &Property) -> Told {
    let codes = property.param_values("SCHEDULE-STATUS");
    let mut codes = codes.iter().flat_map(|c| c.split(',')).map(str::trim);
    Told {
        by: agent(property),
        reached: property
            .has_param("SCHEDULE-STATUS")
            .then(|| codes.any(|c| c.starts_with("1.") || c.starts_with("2."))),
    }
}

fn agent(property: &Property) -> ScheduleAgent {
    match property.param("SCHEDULE-AGENT").map(str::trim) {
        None | Some("") => ScheduleAgent::Server,
        Some(agent) if agent.eq_ignore_ascii_case("SERVER") => ScheduleAgent::Server,
        Some(agent) if agent.eq_ignore_ascii_case("CLIENT") => ScheduleAgent::Client,
        // A value nobody knows means the same as `NONE`.
        Some(_) => ScheduleAgent::Nobody,
    }
}

fn is_event(component: &Component, uid: &str) -> bool {
    component.is("VEVENT") && uid_of(component) == Some(uid.trim())
}

/// Who tells the people in the event `uid` of `existing` about it. Each has to
/// be the same in the whole series; if it is not, what the series itself says
/// counts, not one of its occurrences.
pub fn scheduling(existing: &str, uid: &str) -> Result<Scheduling> {
    let mut document = Document::load(existing, Some(uid))?;
    let mut events: Vec<&Component> = document
        .calendar()
        .components
        .iter()
        .filter(|c| is_event(c, uid))
        .collect();
    events.sort_by_key(|e| e.property("RECURRENCE-ID").is_some());
    let mut said = Scheduling::default();
    if let Some(organizer) = events.iter().find_map(|e| e.property("ORGANIZER")) {
        said.organizer = told(organizer);
    }
    for guest in events.iter().flat_map(|e| e.properties_named("ATTENDEE")) {
        if let Some(address) = cal_address(guest) {
            said.guests.entry(address).or_insert(told(guest));
        }
    }
    Ok(said)
}

/// Writes who tells the people in the event `uid` into `existing`. Those whom
/// the server tells are left as they are: that needs no word.
pub fn set_scheduling(existing: &str, uid: &str, wanted: &Scheduling) -> Result<String> {
    let mut document = Document::load(existing, Some(uid))?;
    let events = document.calendar().components.iter_mut();
    for event in events.filter(|c| is_event(c, uid)) {
        for property in &mut event.properties {
            let wanted = match property.name.as_str() {
                "ORGANIZER" => Some(wanted.organizer.by),
                "ATTENDEE" => cal_address(property)
                    .and_then(|address| wanted.guests.get(&address))
                    .map(|guest| guest.by),
                _ => None,
            };
            let value = match wanted {
                Some(ScheduleAgent::Client) => "CLIENT",
                Some(ScheduleAgent::Nobody) => "NONE",
                Some(ScheduleAgent::Server) | None => continue,
            };
            if Some(agent(property)) != wanted {
                property.set_param("SCHEDULE-AGENT", value);
            }
        }
    }
    Ok(document.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A weekly meeting of Alex with Maya and Sofia, and one day of it on its own.
    const MEETING: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//y//EN\r\n\
        BEGIN:VEVENT\r\nUID:m@example.com\r\nRECURRENCE-ID:20261111T090000Z\r\nDTSTART:20261111T100000Z\r\n\
        ORGANIZER:mailto:alex@example.com\r\nATTENDEE:mailto:maya@example.com\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:m@example.com\r\nDTSTART:20261104T090000Z\r\nRRULE:FREQ=WEEKLY\r\n\
        ORGANIZER;CN=Alex:mailto:alex@example.com\r\n\
        ATTENDEE;SCHEDULE-AGENT=client;CN=Maya:MAILTO:Maya@example.com\r\n\
        ATTENDEE;SCHEDULE-STATUS=\"1.2\";X-NUM-GUESTS=0:mailto:sofia@example.com\r\n\
        ATTENDEE;SCHEDULE-AGENT=X-FAX:mailto:tom@example.com\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nUID:other@example.com\r\nDTSTART:20261104T090000Z\r\n\
        ATTENDEE:mailto:maya@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn who_tells_whom_is_read_and_written() {
        use ScheduleAgent::{Client, Nobody, Server};
        let mut said = scheduling(MEETING, "m@example.com").expect("scheduling");
        assert_eq!(said.organizer.by, Server);
        let guest = |name: &str| said.guests[&format!("{name}@example.com")];
        // The series counts, and not the day before it in the text.
        let of = |by, reached| Told { by, reached };
        assert_eq!(guest("maya"), of(Client, None));
        assert_eq!(guest("sofia"), of(Server, Some(true)));
        assert_eq!(guest("tom"), of(Nobody, None));

        said.organizer.by = Client;
        let text = set_scheduling(MEETING, "m@example.com", &said).expect("written");
        let text = text.replace("\r\n ", "");
        assert_eq!(scheduling(&text, "m@example.com").expect("again"), said);
        let lines = |start: &str| {
            text.lines()
                .filter(|l| l.starts_with(start))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            lines("ORGANIZER"),
            [
                "ORGANIZER;SCHEDULE-AGENT=CLIENT:mailto:alex@example.com",
                "ORGANIZER;CN=Alex;SCHEDULE-AGENT=CLIENT:mailto:alex@example.com",
            ]
        );
        // Each day says the same as the series; what was right stays as it was, and so does the
        // other event.
        assert_eq!(
            lines("ATTENDEE"),
            [
                "ATTENDEE;SCHEDULE-AGENT=CLIENT:mailto:maya@example.com",
                "ATTENDEE;SCHEDULE-AGENT=client;CN=Maya:MAILTO:Maya@example.com",
                "ATTENDEE;SCHEDULE-STATUS=1.2;X-NUM-GUESTS=0:mailto:sofia@example.com",
                "ATTENDEE;SCHEDULE-AGENT=X-FAX:mailto:tom@example.com",
                "ATTENDEE:mailto:maya@example.com",
            ]
        );
    }

    #[test]
    fn mail_has_no_word_about_the_server() {
        let invitation = MEETING.replace("VERSION:2.0", "VERSION:2.0\r\nMETHOD:REQUEST");
        let accepted = crate::PartStat::Accepted;
        let reply = crate::build_reply(&invitation, "maya@example.com", accepted, None);
        let (start, end) = (
            crate::EventTime::Utc {
                at: crate::mutate::fixed_now(),
            },
            crate::EventTime::Utc {
                at: crate::mutate::fixed_now() + chrono::TimeDelta::hours(1),
            },
        );
        let counter = crate::build_counter(
            &invitation.replace("ORGANIZER;", "ORGANIZER;SCHEDULE-AGENT=CLIENT;"),
            "sofia@example.com",
            crate::PartStat::Tentative,
            &start,
            &end,
            None,
        );
        for text in [reply.expect("reply"), counter.expect("counter")] {
            assert!(!text.contains("SCHEDULE-"), "{text}");
        }
    }
}
