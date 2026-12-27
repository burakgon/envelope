//! The person's calendars: what is on, when they are free, and changes.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use chrono_tz::Tz;
use envelope_cloud::Scope;
use envelope_core::calendar::{CalendarView, EditScope, EventDetail, EventInput, Occurrence};
use envelope_core::db::calendar::{self as cdb, EventRow};
use envelope_core::envelope_ical::{EventStatus, EventTime, PartStat, TzContext, to_utc};
use envelope_core::model::{AccountKind, Address};
use envelope_core::{Engine, Error as CoreError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::Access;
use crate::confirm::confirm;
use crate::drafts::{Waiting, addresses};
use crate::fail::{Fail, Result, told};
use crate::ids::Kind;
use crate::mail;
use crate::server::{Cx, Does, Needs, Tool, tool};
use crate::show::{self, Clock, OTHERS_WORDS};
use crate::text::{self, Style, line, quoted};
use crate::when::{self, When};

const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
const PAGE: usize = 50;
const MOST: usize = 200;
/// The longest range listed at once.
const RANGE: i64 = 400 * DAY;
/// People an event may invite.
const PEOPLE: usize = 50;
/// Mail about events waits as long as other mail.
const MAIL_WAITS: Duration = Duration::from_secs(60);

const LIST: &str = "Lists events between two times, repeated ones as each occurrence, in order. Without `from` and `to`: \
the next seven days. `query` keeps events with these words in the title, place, notes or people. \
Results name the current time and the person's time zone; use them for “tomorrow” or “next week”.";

const CREATE: &str = "Puts an event on the person's calendar. `start` and `end` are 2026-12-28T09:00 on the person's clock \
(or that of `time_zone`), or days such as 2026-12-28 for an event of whole days, `end` being its last day. \
With `attendees` everybody listed gets an invitation by mail, which needs the right to send mail: ask the person first.";

const UPDATE: &str = "Changes an event: what you give, the rest stays. For an event that repeats, `which` says whether \
this occurrence, this and the following ones, or all change. When only `start` is given the event keeps its length. \
If the person invited others, they are all told, which needs the right to send mail: ask the person first.";

const DELETE: &str = "Deletes an event, or some occurrences of one that repeats. This can't be undone. People the person \
invited get a cancellation, and the organizer of somebody else's event may hear that the person is not coming; both need \
the right to send mail. Ask the person first.";

const RESPOND: &str = "Accepts, declines or tentatively accepts an invitation, by its event (evt_…) or the message it came \
in (msg_…). The organizer gets the answer by mail: ask the person first.";

const FREE: &str = "Finds times when the person, and others if you name them, have nothing on. Looks at the person's \
calendars and asks other people's calendar servers for their busy times (people whose times can't be seen are listed). \
Returns free stretches at least `minutes` long, within the hours of the day you give.";

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            ("list_events", "List events", LIST),
            Needs::All(&[Scope::CalendarRead]),
            Does::Reads,
            list,
        ),
        tool(
            (
                "read_event",
                "Read an event",
                "Shows one event in full: notes, people with their answers, reminders, how it repeats and the meeting link.",
            ),
            Needs::All(&[Scope::CalendarRead]),
            Does::Reads,
            read,
        ),
        tool(
            ("create_event", "Create an event", CREATE),
            Needs::All(&[Scope::CalendarWrite]),
            Does::Sends,
            create,
        ),
        tool(
            ("update_event", "Change an event", UPDATE),
            Needs::All(&[Scope::CalendarWrite, Scope::CalendarRead]),
            Does::Sends,
            update,
        ),
        tool(
            ("delete_event", "Delete an event", DELETE),
            Needs::All(&[Scope::CalendarWrite, Scope::CalendarRead]),
            Does::Sends,
            delete,
        ),
        tool(
            ("respond_to_event", "Answer an invitation", RESPOND),
            Needs::All(&[Scope::CalendarWrite, Scope::MailSend]),
            Does::Sends,
            respond,
        ),
        tool(
            ("find_free_time", "Find free time", FREE),
            Needs::All(&[Scope::CalendarRead]),
            Does::Asks,
            free,
        ),
    ]
}

pub fn attendee(a: &Address) -> String {
    show::person(a)
}

pub fn answer_name(status: PartStat) -> &'static str {
    match status {
        PartStat::Accepted => "accepted",
        PartStat::Declined => "declined",
        PartStat::Tentative => "tentative",
        PartStat::Delegated => "delegated",
        _ => "not answered",
    }
}

fn millis(t: &EventTime) -> i64 {
    // Names a day or moment; the zone only matters for floating ones.
    to_utc(t, &TzContext::new(), chrono_tz::UTC).timestamp_millis()
}

/// An event's id, with the occurrence it means when the event repeats.
fn id_of(event: i64, rid: Option<&EventTime>) -> String {
    let id = Kind::Event.id(event);
    match rid {
        None => id,
        Some(EventTime::Date { date }) => format!("{id}@{date}"),
        Some(EventTime::Utc { at }) => {
            format!("{id}@{}", at.format("%Y-%m-%dT%H:%M:%SZ"))
        }
        Some(EventTime::Floating { local }) => {
            format!("{id}@{}", local.format("%Y-%m-%dT%H:%M:%S"))
        }
        Some(EventTime::Zoned { local, tzid }) => {
            format!("{id}@{}[{tzid}]", local.format("%Y-%m-%dT%H:%M:%S"))
        }
    }
}

fn read_id(text: &str) -> Result<(i64, Option<EventTime>)> {
    let (id, occurrence) = match text.trim().split_once('@') {
        Some((id, o)) => (id, Some(o)),
        None => (text.trim(), None),
    };
    let id = Kind::Event.parse(id)?;
    let Some(o) = occurrence else {
        return Ok((id, None));
    };
    let local = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok();
    let rid = if let Ok(date) = NaiveDate::parse_from_str(o, "%Y-%m-%d") {
        Some(EventTime::Date { date })
    } else if let Some((at, zone)) = o.strip_suffix(']').and_then(|o| o.split_once('[')) {
        local(at).map(|local| EventTime::Zoned {
            local,
            tzid: zone.to_string(),
        })
    } else if let Some(at) = o.strip_suffix('Z') {
        local(at).map(|at| EventTime::Utc { at: at.and_utc() })
    } else {
        local(o).map(|local| EventTime::Floating { local })
    };
    match rid {
        Some(rid) => Ok((id, Some(rid))),
        None => told(format!(
            "{} is not the id of an event. Use ids as `list_events` gives them.",
            quoted(text, 80)
        )),
    }
}

/// When an occurrence is, on the person's clock: whole days are the
/// calendar's days, wherever the server is.
struct Times {
    start: i64,
    end: i64,
    /// First and last day of an event of whole days.
    days: Option<(NaiveDate, NaiveDate)>,
}

fn times(o: &Occurrence, tz: Tz) -> Times {
    let day = |d: &Option<String>| {
        d.as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    };
    if o.all_day
        && let Some(first) = day(&o.start_date)
    {
        let last = day(&o.end_date)
            .and_then(|end| end.pred_opt())
            .filter(|last| *last >= first)
            .unwrap_or(first);
        return Times {
            start: when::day_start(first, tz),
            end: when::day_start(when::next_day(last), tz),
            days: Some((first, last)),
        };
    }
    Times {
        start: o.start,
        end: o.end,
        days: None,
    }
}

impl Times {
    fn words(&self, tz: Tz) -> String {
        match self.days {
            Some((first, last)) => when::days(first, last),
            None => when::span(self.start, self.end, tz),
        }
    }

    fn start(&self, tz: Tz) -> String {
        match self.days {
            Some((first, _)) => first.to_string(),
            None => when::rfc3339(self.start, tz),
        }
    }

    fn end(&self, tz: Tz) -> String {
        match self.days {
            Some((_, last)) => last.to_string(),
            None => when::rfc3339(self.end, tz),
        }
    }
}

/// An event in a list.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Listed {
    pub id: String,
    pub title: String,
    /// In words.
    pub when: String,
    pub start: String,
    /// The last day, for whole days.
    pub end: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// repeats, others invited, cancelled, tentative, free (blocks no time), online
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<&'static str>,
    /// The person's answer to an invitation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<&'static str>,
    /// The time of this task: change the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

fn listed(o: &Occurrence, calendar: Option<&CalendarView>, tz: Tz) -> Listed {
    let t = times(o, tz);
    let mut marks = Vec::new();
    for (is, mark) in [
        (o.is_recurring, "repeats"),
        (o.has_attendees, "others invited"),
        (o.status == EventStatus::Cancelled, "cancelled"),
        (o.status == EventStatus::Tentative, "tentative"),
        (o.transparent, "free"),
        (o.conference_url.is_some(), "online"),
    ] {
        if is {
            marks.push(mark);
        }
    }
    Listed {
        id: id_of(o.event_id, o.recurrence_id.as_ref()),
        title: line(&o.title, 200),
        when: t.words(tz),
        start: t.start(tz),
        end: t.end(tz),
        calendar: calendar.map(|c| line(&c.name, 80)),
        location: o
            .location
            .as_deref()
            .map(|l| line(l, 200))
            .filter(|l| !l.is_empty()),
        marks,
        answer: o.my_status.map(answer_name),
        task: o.task_id.map(|id| Kind::Task.id(id)),
    }
}

/// Occurrences the grant covers that overlap `[from, to)`, in order.
pub fn occurrences(access: &Access, from: i64, to: i64, tz: Tz) -> Result<Vec<Occurrence>> {
    let allowed: HashSet<i64> = access.calendars()?.iter().map(|c| c.id).collect();
    // Whole days start at another moment here than where the server is.
    let mut all = access.engine().occurrences(from - DAY, to + DAY)?;
    all.retain(|o| {
        let t = times(o, tz);
        let overlaps = t.start < to && (t.end > from || (t.end == t.start && t.start >= from));
        allowed.contains(&o.calendar_id) && overlaps
    });
    all.sort_by_key(|o| {
        let t = times(o, tz);
        (t.start, -(t.end - t.start), o.event_id)
    });
    Ok(all)
}

/// Occurrences as they are listed, of these calendars.
pub fn listed_all(access: &Access, all: &[Occurrence], tz: Tz) -> Result<Vec<Listed>> {
    let calendars = access.calendars()?;
    let several = calendars.len() > 1;
    Ok(all
        .iter()
        .map(|o| {
            let calendar = calendars.iter().find(|c| several && c.id == o.calendar_id);
            listed(o, calendar, tz)
        })
        .collect())
}

/// A calendar by id or name.
fn calendar_named(access: &Access, name: &str) -> Result<CalendarView> {
    let all = access.calendars()?;
    show::named(&all, Kind::Calendar, name, |c| c.id, |c| &c.name)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// From this day or time: 2026-12-28 or 2026-12-28T09:00. Now unless given.
    from: Option<String>,
    /// Until this day (included) or time. Seven days after `from` unless given.
    to: Option<String>,
    /// Words to find.
    query: Option<String>,
    /// Only these calendars, by id or name.
    #[serde(default)]
    calendars: Vec<String>,
    /// Events per page: 50 unless given, 200 at most.
    limit: Option<u32>,
    /// `next_cursor` of the page before, with the same other arguments.
    cursor: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Events {
    note: &'static str,
    #[serde(flatten)]
    clock: Clock,
    from: String,
    to: String,
    events: Vec<Listed>,
    /// How many more.
    more: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

async fn list(cx: Arc<Cx>, args: ListArgs) -> Result<Events> {
    let tz = cx.tz;
    let from = match &args.from {
        Some(from) => when::moment(from, tz)?,
        // What runs now, too.
        None => cx.now,
    };
    let to = match &args.to {
        Some(to) => when::until(to, tz)?,
        None => when::day_start(
            when::local(from, tz).date_naive() + chrono::Days::new(7),
            tz,
        ),
    };
    if to <= from {
        return told("`to` is before `from`.");
    }
    if to - from > RANGE {
        return told("That is a long time: list a year at most at once.");
    }
    let at = match args.cursor.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(c) => c
            .strip_prefix('p')
            .and_then(|c| c.parse::<usize>().ok())
            .ok_or_else(|| Fail::Told("That cursor is not one of `next_cursor`.".into()))?,
    };
    let limit = args.limit.map_or(PAGE, |l| l as usize).clamp(1, MOST);
    cx.note(format!(
        "{} {}",
        when::span(from, from, tz),
        args.query.as_deref().unwrap_or_default()
    ));
    let clock = Clock::of(&cx);
    cx.run(move |access| {
        let mut all = occurrences(access, from, to, tz)?;
        if !args.calendars.is_empty() {
            let wanted: Vec<i64> = args
                .calendars
                .iter()
                .map(|name| calendar_named(access, name).map(|c| c.id))
                .collect::<Result<_>>()?;
            all.retain(|o| wanted.contains(&o.calendar_id));
        }
        let words = crate::query::words(args.query.as_deref().unwrap_or_default())?;
        if !words.is_empty() {
            let mut texts = std::collections::HashMap::new();
            for o in &all {
                if let std::collections::hash_map::Entry::Vacant(e) = texts.entry(o.event_id) {
                    let row = access.engine().db.read(|c| cdb::get_event(c, o.event_id))?;
                    let people = row.event.attendees.iter();
                    let mut text = people
                        .flat_map(|a| [a.name.clone().unwrap_or_default(), a.email.clone()])
                        .collect::<Vec<_>>()
                        .join(" ");
                    text.push(' ');
                    text.push_str(row.event.description.as_deref().unwrap_or_default());
                    e.insert(text.to_lowercase());
                }
            }
            all.retain(|o| {
                let own = format!("{} {}", o.title, o.location.as_deref().unwrap_or_default())
                    .to_lowercase();
                let rest = texts.get(&o.event_id).map_or("", String::as_str);
                words.iter().all(|w| own.contains(w) || rest.contains(w))
            });
        }
        let total = all.len();
        let page: Vec<Occurrence> = all.into_iter().skip(at).take(limit).collect();
        let after = at + page.len();
        Ok(Events {
            note: OTHERS_WORDS,
            clock,
            from: when::rfc3339(from, tz),
            to: when::rfc3339(to, tz),
            events: listed_all(access, &page, tz)?,
            more: total.saturating_sub(after),
            next_cursor: (after < total && !page.is_empty()).then(|| format!("p{after}")),
        })
    })
    .await
}

/// An event an agent named, looked up.
struct Target {
    id: i64,
    rid: Option<EventTime>,
    row: EventRow,
    detail: EventDetail,
    /// The id means one occurrence of an event that repeats.
    one_of_many: bool,
}

fn target(access: &Access, text: &str, tz: Tz) -> Result<Target> {
    let (mut id, mut rid) = read_id(text)?;
    access.event(id)?;
    let engine = access.engine();
    let mut row = engine.db.read(|c| cdb::get_event(c, id))?;
    if let Some(day) = row.recurrence_id.clone().filter(|_| !row.is_recurring) {
        // A day of a series with a row of its own: all of them are stored so
        // for Microsoft and Exchange, the changed ones for others. Those are
        // reached through their series.
        let series = engine
            .db
            .read(|c| cdb::series_rows(c, row.calendar_id, &row.uid))?;
        if let Some(master) = series.into_iter().find(|r| r.is_recurring) {
            id = master.id;
            row = master;
        }
        rid = Some(day);
    } else if !row.is_recurring {
        rid = None;
    } else if let Some(rid) = &rid {
        // The engine makes up an occurrence for any time it is given.
        let moved = engine
            .db
            .read(|c| cdb::series_rows(c, row.calendar_id, &row.uid))?
            .iter()
            .any(|r| r.recurrence_id.as_ref().map(millis) == Some(millis(rid)));
        let there = moved || {
            let at = millis(rid);
            occurrences(access, at - DAY, at + DAY, tz)?
                .iter()
                // The same moment, however the server of the calendar writes it.
                .any(|o| {
                    o.event_id == id && o.recurrence_id.as_ref().map(millis) == Some(millis(rid))
                })
        };
        if !there {
            return told(format!(
                "The event does not take place then: there is no {}. `list_events` lists its occurrences.",
                line(text, 80)
            ));
        }
    }
    let detail = engine.event_detail(id, rid.clone())?;
    Ok(Target {
        id,
        one_of_many: rid.is_some(),
        rid,
        row,
        detail,
    })
}

impl Target {
    fn title(&self) -> String {
        quoted(&self.detail.occurrence.title, 200)
    }

    /// What a call without `which` is about.
    fn which(&self, asked: Option<Which>) -> Which {
        asked.unwrap_or(if self.one_of_many {
            Which::This
        } else {
            Which::All
        })
    }

    /// The people other than the person who are in what changes. Some days of
    /// a series can have other guests than the rest.
    fn others(&self, access: &Access, which: Which) -> Result<Vec<String>> {
        let (mine, _) = access.my_addresses()?;
        let series = if which == Which::This {
            Vec::new()
        } else {
            access
                .engine()
                .db
                .read(|c| cdb::series_rows(c, self.row.calendar_id, &self.row.uid))?
        };
        let mut others: Vec<String> = Vec::new();
        for event in series.iter().map(|r| &r.event).chain([&self.detail.event]) {
            for a in &event.attendees {
                let email = a.email.to_lowercase();
                if !mine.contains(&email) && !others.contains(&email) {
                    others.push(email);
                }
            }
        }
        Ok(others)
    }

    /// How much of an event that repeats changes, for the person to read.
    fn extent(&self, which: Which) -> &'static str {
        match which {
            _ if !self.one_of_many && self.detail.event.rrule.is_none() => "",
            Which::This => ", this time only",
            Which::Following => ", this time and all after it",
            Which::All => ", every time it repeats",
        }
    }
}

/// Who lets the other people in an event know of a change to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Post {
    /// Envelope, by a mail that waits in the outbox first.
    Envelope,
    /// The server of the calendar, as soon as it has the change.
    Server(&'static str),
    /// Nobody: the calendar is only here.
    Nobody,
}

fn post(calendar: &CalendarView) -> Post {
    match calendar.kind.as_str() {
        "google" => Post::Server("Google"),
        "graph" => Post::Server("Microsoft"),
        "ews" => Post::Server("Exchange"),
        "caldav" => Post::Envelope,
        _ => Post::Nobody,
    }
}

/// Guests need a calendar that tells them.
fn can_invite(access: &Access, calendar: &CalendarView) -> Result<()> {
    if post(calendar) != Post::Nobody {
        return Ok(());
    }
    let able: Vec<String> = access
        .calendars()?
        .iter()
        .filter(|c| !c.read_only && post(c) != Post::Nobody)
        .take(20)
        .map(|c| format!("{} ({})", quoted(&c.name, 60), Kind::Calendar.id(c.id)))
        .collect();
    told(format!(
        "The calendar {} is only in Envelope and can't invite anybody.{} Without `attendees` the event can go there, and you can write to them with `create_draft`.",
        quoted(&calendar.name, 60),
        if able.is_empty() {
            String::new()
        } else {
            format!(" These can: {}.", able.join(", "))
        }
    ))
}

/// Says how `whom` hears of `what`, now that the engine did its part: `later`
/// knows what it mailed.
async fn goes_out(
    cx: &Arc<Cx>,
    later: &Engine,
    post: Post,
    what: &str,
    whom: &str,
) -> Result<(String, Vec<Waiting>)> {
    let queued = later.mail_queued();
    // Some servers of CalDAV calendars tell people as an event is stored.
    let by_server = later.told_by_server();
    if !queued.is_empty() {
        cx.queued(queued.clone()).await?;
        let tz = cx.tz;
        let waiting = cx
            .run(move |access| {
                let all = access.outbox()?;
                Ok(all
                    .iter()
                    .filter(|o| queued.contains(&o.id))
                    .map(|o| Waiting::of(o, tz))
                    .collect())
            })
            .await?;
        let mut says = format!(
            "In the outbox: {what} to {whom}. It goes out in a minute; until then `cancel_send` or the person in Envelope can stop it."
        );
        if by_server {
            says.push_str(
                " Some of them the calendar's server told itself: that is on its way already.",
            );
        }
        return Ok((says, waiting));
    }
    let says = match post {
        Post::Server(who) => {
            format!("{who} mails {what} to {whom} right away; that can't be stopped.")
        }
        Post::Envelope if by_server => format!(
            "The calendar's server sends {what} to {whom} itself, right away; that can't be stopped."
        ),
        Post::Envelope => {
            // Nothing was sent after all.
            cx.unsent();
            format!("No mail about this goes to {whom}: write to them if they should know.")
        }
        Post::Nobody => format!(
            "Nobody tells {whom}: this calendar is only in Envelope. Write to them if they should know."
        ),
    };
    Ok((says, Vec::new()))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadArgs {
    /// The event (evt_…), as `list_events` gives it.
    id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Person {
    who: String,
    answer: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Shown {
    note: &'static str,
    #[serde(flatten)]
    event: Event,
}

/// An event in full.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Event {
    #[serde(flatten)]
    event: Listed,
    #[serde(skip_serializing_if = "Option::is_none")]
    organizer: Option<String>,
    /// The person can change it; otherwise somebody else organizes it.
    yours: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    people: Vec<Person>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meeting_link: Option<String>,
    /// How it repeats, as an iCalendar rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    repeats: Option<String>,
    /// Minutes before the start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reminders: Vec<i64>,
    /// The zone it is planned in, where it is not the person's.
    #[serde(skip_serializing_if = "Option::is_none")]
    planned_in: Option<String>,
    time_zone: String,
}

fn shown(t: &Target, tz: Tz) -> Event {
    let e = &t.detail.event;
    let style = Style {
        fold_quotes: false,
        full_links: true,
    };
    let notes = match (&e.description_html, &e.description) {
        (Some(html), _) if !html.trim().is_empty() => text::from_html(html, style).text,
        // Google keeps HTML in the plain field.
        (_, Some(d)) if d.contains("</") || d.contains("<br") => text::from_html(d, style).text,
        (_, Some(d)) => text::from_text(d, style).text,
        _ => String::new(),
    };
    let (notes, more) = text::piece(&notes, 0, 8000);
    Event {
        event: listed(&t.detail.occurrence, Some(&t.detail.calendar), tz),
        organizer: e
            .organizer
            .as_ref()
            .map(|o| show::person(&Address::new(o.name.clone(), o.email.clone()))),
        yours: t.detail.organizer_is_me && !t.detail.calendar.read_only,
        people: e
            .attendees
            .iter()
            .take(60)
            .map(|a| Person {
                who: show::person(&Address::new(a.name.clone(), a.email.clone())),
                answer: answer_name(a.partstat),
            })
            .collect(),
        notes: (!notes.is_empty()).then(|| {
            if more.is_some() {
                format!("{notes}…")
            } else {
                notes.to_string()
            }
        }),
        meeting_link: e.conference_url.as_deref().map(|u| line(u, 500)),
        repeats: t.row.event.rrule.as_deref().map(|r| line(r, 200)),
        reminders: e.alarms.iter().map(|a| a.minutes_before).collect(),
        planned_in: t
            .detail
            .timezone
            .clone()
            .filter(|z| z != tz.name())
            .map(|z| line(&z, 60)),
        time_zone: tz.name().to_string(),
    }
}

async fn read(cx: Arc<Cx>, args: ReadArgs) -> Result<Shown> {
    let tz = cx.tz;
    let shared = cx.clone();
    cx.run(move |access| {
        let t = target(access, &args.id, tz)?;
        shared.note(&t.detail.occurrence.title);
        Ok(Shown {
            note: OTHERS_WORDS,
            event: shown(&t, tz),
        })
    })
    .await
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Saved {
    note: &'static str,
    result: String,
    /// The event as it is now. Missing when it got a new id.
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<Event>,
    /// Mail about it in the outbox: `cancel_send` takes these ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_to_go_out: Vec<Waiting>,
}

/// What was done to an event that is not shown.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Did {
    note: &'static str,
    result: String,
    /// Mail about it in the outbox: `cancel_send` takes these ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_to_go_out: Vec<Waiting>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    title: String,
    /// 2026-12-28T09:00, or 2026-12-28 for whole days.
    start: String,
    /// When it ends; the last day for whole days. Half an hour, or one day, unless given.
    end: Option<String>,
    /// The zone `start` and `end` are in, such as Europe/Istanbul, when it is not the person's.
    time_zone: Option<String>,
    /// A calendar by id or name; the person's usual one unless given.
    calendar: Option<String>,
    location: Option<String>,
    notes: Option<String>,
    /// People to invite: ana@example.com or Ana Doe <ana@example.com>.
    #[serde(default)]
    attendees: Vec<String>,
    /// Minutes before the start, such as [10].
    #[serde(default)]
    reminders: Vec<i64>,
    /// An iCalendar rule, such as FREQ=WEEKLY;BYDAY=MO;COUNT=10.
    repeats: Option<String>,
    /// Add an online meeting, where the calendar offers one.
    #[serde(default)]
    online_meeting: bool,
    /// Does not block the time.
    #[serde(default)]
    free: bool,
}

/// A repeat rule that says something the calendar understands.
fn rule(text: &str) -> Result<Option<String>> {
    let r = line(text, 500).to_uppercase();
    let r = r.strip_prefix("RRULE:").unwrap_or(&r).trim().to_string();
    if r.is_empty() {
        return Ok(None);
    }
    let good = r.split(';').all(|part| {
        part.split_once('=').is_some_and(|(k, v)| {
            !v.is_empty()
                && k.chars().all(|c| c.is_ascii_uppercase())
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ',' | '-' | '+'))
        })
    });
    let often = ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"]
        .iter()
        .any(|f| r.split(';').any(|p| p == format!("FREQ={f}")));
    if good && often {
        Ok(Some(r))
    } else {
        told(format!(
            "{} is not a rule for repeating. Write FREQ=DAILY, WEEKLY, MONTHLY or YEARLY with INTERVAL, BYDAY, COUNT or UNTIL, such as FREQ=WEEKLY;BYDAY=MO,WE;COUNT=10.",
            quoted(text, 100)
        ))
    }
}

fn reminders(all: &[i64]) -> Result<Vec<i64>> {
    if all.len() > 5 || all.iter().any(|m| !(0..=40_320).contains(m)) {
        return told("Reminders are minutes before the start: at most five, and up to four weeks.");
    }
    Ok(all.to_vec())
}

/// Start and end of an event: moments, or first and last day.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    Time(i64, i64),
    Days(NaiveDate, NaiveDate),
}

fn span(start: When, end: Option<When>) -> Result<Span> {
    match (start, end) {
        (When::At(s), None) => Ok(Span::Time(s, s + 30 * MINUTE)),
        (When::At(s), Some(When::At(e))) if e >= s => Ok(Span::Time(s, e)),
        (When::Day(s), None) => Ok(Span::Days(s, s)),
        (When::Day(s), Some(When::Day(e))) if e >= s => Ok(Span::Days(s, e)),
        (When::At(_), Some(When::Day(_))) | (When::Day(_), Some(When::At(_))) => {
            told("Give both `start` and `end` with a time of day, or both as days.")
        }
        _ => told("The event ends before it starts."),
    }
}

impl Span {
    fn into_input(self, input: &mut EventInput) {
        match self {
            Span::Time(s, e) => {
                input.all_day = false;
                (input.start, input.end) = (s, e);
                (input.start_date, input.end_date) = (None, None);
            }
            Span::Days(s, e) => {
                input.all_day = true;
                input.start_date = Some(s.to_string());
                input.end_date = Some(when::next_day(e).to_string());
            }
        }
    }
}

/// Where new events go: the default calendar, among those the grant covers
/// and, for an event with guests, among those that invite them.
fn usual(access: &Access, invites: bool) -> Result<CalendarView> {
    let all = access.calendars()?;
    let able = invites && all.iter().any(|c| !c.read_only && post(c) != Post::Nobody);
    let writable = || {
        all.iter()
            .filter(|c| !c.read_only && (!able || post(c) != Post::Nobody))
    };
    writable()
        .find(|c| c.is_default)
        .or_else(|| writable().next())
        .cloned()
        .ok_or_else(|| {
            Fail::Told("This connection covers no calendar that can be written to.".into())
        })
}

fn few_enough(n: usize) -> Result<()> {
    if n > PEOPLE {
        return told(format!(
            "{n} people are too many for an event of an agent; {PEOPLE} is the limit."
        ));
    }
    Ok(())
}

/// What other people will hear about: needs the right to send, counts as
/// something sent, and is put to the person where that is possible.
async fn announce(cx: &Arc<Cx>, question: &str, about: &impl Serialize) -> Result<()> {
    cx.need(&[Scope::MailSend])?;
    confirm(cx, question, about)?;
    cx.sends().await
}

/// Why a change to a calendar did not go through. Without an answer of its
/// server nobody knows: a second try could invite everybody twice.
async fn failed(cx: &Cx, later: &Engine, e: CoreError, sends: bool) -> Fail {
    let queued = later.mail_queued();
    if !queued.is_empty() {
        // The server has the change, and those it concerns are to hear of it.
        tracing::error!("a change to a calendar was not finished: {e}");
        let ids: Vec<String> = queued.iter().map(|id| Kind::Sending.id(*id)).collect();
        if let Err(e) = cx.queued(queued).await {
            return e;
        }
        return Fail::Told(format!(
            "Envelope could not finish this, but the calendar's server has it, and mail about it waits in the outbox ({}). Look with `list_events` before you try again.",
            ids.join(", ")
        ));
    }
    if later.told_by_server() {
        tracing::error!("a change to a calendar was not finished: {e}");
        return Fail::Told(
            "Envelope could not finish this, but the calendar's server has part of it and has told people about that. Look with `list_events` before you try again, or they hear of it twice."
                .into(),
        );
    }
    if e.is_transient() && !e.is_auth() {
        tracing::info!("a calendar's server did not answer: {e}");
        return Fail::Told(
            "The calendar's server did not answer, so it may be done or not. Look with `list_events` before you try again."
                .into(),
        );
    }
    if sends {
        cx.unsent();
    }
    e.into()
}

async fn create(cx: Arc<Cx>, args: CreateArgs) -> Result<Saved> {
    let title = line(&args.title, 500);
    if title.is_empty() {
        return told("Give the event a `title`.");
    }
    let zone = args.time_zone.as_deref().map(when::zone).transpose()?;
    let tz = zone.unwrap_or(cx.tz);
    let end = args
        .end
        .as_deref()
        .map(|e| when::parse(e, tz, zone.is_some()))
        .transpose()?;
    let span = span(when::parse(&args.start, tz, zone.is_some())?, end)?;
    let attendees = addresses(&args.attendees)?;
    few_enough(attendees.len())?;
    let repeats = args.repeats.as_deref().map(rule).transpose()?.flatten();
    let mut input = EventInput {
        calendar_id: 0,
        summary: title.clone(),
        description: args.notes.as_deref().map(text::clean),
        location: args.location.as_deref().map(|l| line(l, 500)),
        all_day: false,
        start: 0,
        end: 0,
        start_date: None,
        end_date: None,
        timezone: Some(tz.name().to_string()),
        rrule: repeats,
        attendees,
        alarms: reminders(&args.reminders)?,
        color: None,
        transparent: args.free,
        add_conference: args.online_meeting,
    };
    span.into_input(&mut input);
    let (calendar, guests) = (args.calendar.clone(), input.attendees.clone());
    let (calendar, guests) = cx
        .run(move |access| {
            let (mine, _) = access.my_addresses()?;
            let guests: Vec<String> = guests
                .iter()
                .filter(|a| !mine.contains(&a.email.to_lowercase()))
                .map(show::person)
                .collect();
            let calendar = match calendar {
                Some(name) => calendar_named(access, &name)?,
                None => usual(access, !guests.is_empty())?,
            };
            if !guests.is_empty() {
                can_invite(access, &calendar)?;
            }
            Ok((calendar, guests))
        })
        .await?;
    if calendar.read_only {
        return told(format!(
            "The calendar {} is read-only.",
            quoted(&calendar.name, 80)
        ));
    }
    input.calendar_id = calendar.id;
    let words = match span {
        Span::Time(s, e) => when::span(s, e, cx.tz),
        Span::Days(s, e) => when::days(s, e),
    };
    let invites = !guests.is_empty();
    cx.note(format!("{title} · {words}"));
    if invites {
        let mut question = format!(
            "Create {}, {words}, and invite {}?",
            quoted(&title, 200),
            guests.join(", ")
        );
        // It is in the invitation, too.
        for (name, text) in [
            ("Place", &input.location),
            ("Repeats", &input.rrule),
            ("Notes", &input.description),
        ] {
            if let Some(text) = text.as_deref().filter(|t| !t.trim().is_empty()) {
                let mut text = text.to_string();
                text::shorten(&mut text, 1000);
                question.push_str(&format!("\n\n{name}: {text}"));
            }
        }
        let about = (
            ("create_event", &title, &words, &guests, calendar.id),
            (&input.location, &input.rrule, &input.description),
        );
        announce(&cx, &question, &about).await?;
    }
    cx.makes().await?;
    let later = cx.engine().mail_later(MAIL_WAITS);
    let id = match later.create_event(input).await {
        Ok(id) => id,
        Err(e) => return Err(failed(&cx, &later, e, invites).await),
    };
    let tz = cx.tz;
    let event = cx
        .run(move |access| {
            // Made it is, also where it can't be shown: a series at Microsoft
            // is stored as its days, and what is far away not at all.
            Ok(target(access, &Kind::Event.id(id), tz)
                .ok()
                .map(|t| shown(&t, tz)))
        })
        .await?;
    let mut result = String::from("The event is on the calendar.");
    if event.is_none() {
        result.push_str(" Don't create it again: `list_events` lists it with its id.");
    }
    let mut waiting_to_go_out = Vec::new();
    if invites {
        let (says, waiting) = goes_out(
            &cx,
            &later,
            post(&calendar),
            "an invitation",
            "everybody invited",
        )
        .await?;
        result = format!("{result} {says}");
        waiting_to_go_out = waiting;
    }
    Ok(Saved {
        note: OTHERS_WORDS,
        result,
        event,
        waiting_to_go_out,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Which {
    /// The occurrence the id names.
    This,
    /// That one and all after it.
    Following,
    All,
}

impl From<Which> for EditScope {
    fn from(which: Which) -> EditScope {
        match which {
            Which::This => EditScope::This,
            Which::Following => EditScope::Following,
            Which::All => EditScope::All,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// The event (evt_…), as `list_events` gives it.
    id: String,
    /// For events that repeat: this (unless given), following or all.
    which: Option<Which>,
    title: Option<String>,
    /// The new start: 2026-12-28T09:00, or 2026-12-28 for whole days.
    start: Option<String>,
    /// The new end; the last day for whole days.
    end: Option<String>,
    /// The zone `start` and `end` are in, when it is not the person's.
    time_zone: Option<String>,
    location: Option<String>,
    notes: Option<String>,
    #[serde(default)]
    add_attendees: Vec<String>,
    /// Addresses to take off the event.
    #[serde(default)]
    remove_attendees: Vec<String>,
    /// Minutes before the start, instead of those before.
    reminders: Option<Vec<i64>>,
    /// An iCalendar rule instead of the one before (with `which: all`), or empty to stop repeating.
    repeats: Option<String>,
    /// Move the event to this calendar.
    calendar: Option<String>,
}

/// The event as the engine takes it, unchanged.
fn as_input(d: &EventDetail, tz: Tz) -> EventInput {
    let e = &d.event;
    let t = times(&d.occurrence, tz);
    let mut input = EventInput {
        calendar_id: d.calendar.id,
        summary: e.summary.clone(),
        description: e.description.clone(),
        location: e.location.clone(),
        all_day: false,
        start: 0,
        end: 0,
        start_date: None,
        end_date: None,
        timezone: d.timezone.clone().or_else(|| Some(tz.name().to_string())),
        rrule: e.rrule.clone(),
        attendees: e
            .attendees
            .iter()
            .map(|a| Address::new(a.name.clone(), a.email.clone()))
            .collect(),
        alarms: e.alarms.iter().map(|a| a.minutes_before).collect(),
        color: e.color.clone(),
        transparent: d.occurrence.transparent,
        add_conference: false,
    };
    match t.days {
        Some((first, last)) => Span::Days(first, last),
        None => Span::Time(t.start, t.end),
    }
    .into_input(&mut input);
    input
}

/// Moves the first occurrence of a series as far as the agent moved the one
/// it named, on the clock of the zone the series is planned in: summer time
/// must not shift it by an hour.
fn shifted(first: Span, was: Span, new: Span, tz: Tz) -> Span {
    match (first, was, new) {
        (Span::Time(fs, _), Span::Time(ws, _), Span::Time(ns, ne)) => {
            let clock = |ms: i64| when::local(ms, tz).naive_local();
            let start = clock(fs) + (clock(ns) - clock(ws));
            let end = start + (clock(ne) - clock(ns));
            let back = |at: chrono::NaiveDateTime| {
                use chrono::TimeZone;
                tz.from_local_datetime(&at)
                    .earliest()
                    .or_else(|| {
                        tz.from_local_datetime(&(at + chrono::TimeDelta::hours(1)))
                            .earliest()
                    })
                    .map_or(at.and_utc().timestamp_millis(), |t| t.timestamp_millis())
            };
            Span::Time(back(start), back(end))
        }
        (Span::Days(fs, _), Span::Days(ws, _), Span::Days(ns, ne)) => {
            let start = fs + (ns - ws);
            Span::Days(start, start + (ne - ns))
        }
        // From a time to whole days or back: from the first day on.
        (first, _, Span::Days(ns, ne)) => {
            let day = match first {
                Span::Time(s, _) => when::local(s, tz).date_naive(),
                Span::Days(s, _) => s,
            };
            Span::Days(day, day + (ne - ns))
        }
        (first, _, Span::Time(ns, ne)) => {
            let day = match first {
                Span::Time(s, _) => when::local(s, tz).date_naive(),
                Span::Days(s, _) => s,
            };
            let at = when::day_start(day, tz)
                + (ns - when::day_start(when::local(ns, tz).date_naive(), tz));
            Span::Time(at, at + (ne - ns))
        }
    }
}

fn span_of(d: &EventDetail, tz: Tz) -> Span {
    let t = times(&d.occurrence, tz);
    match t.days {
        Some((first, last)) => Span::Days(first, last),
        None => Span::Time(t.start, t.end),
    }
}

/// An update worked out: what the engine is told, and who hears of it.
struct Change {
    target: Target,
    scope: EditScope,
    input: EventInput,
    /// Others are told, with this question to the person first.
    tells: Option<String>,
    /// Others are in it, whether or not they are told.
    others: bool,
    post: Post,
}

fn work_out(access: &Access, args: &UpdateArgs, mine: Tz) -> Result<Change> {
    let t = target(access, &args.id, mine)?;
    let d = &t.detail;
    let title = t.title();
    can_write(&t)?;
    let only_reminders = args.title.is_none()
        && args.start.is_none()
        && args.end.is_none()
        && args.location.is_none()
        && args.notes.is_none()
        && args.add_attendees.is_empty()
        && args.remove_attendees.is_empty()
        && args.repeats.is_none()
        && args.calendar.is_none();
    if only_reminders && args.reminders.is_none() {
        return told("Say what to change.");
    }
    if !d.organizer_is_me && !only_reminders {
        let who = d
            .event
            .organizer
            .as_ref()
            .map(|o| show::person(&Address::new(o.name.clone(), o.email.clone())))
            .unwrap_or_default();
        return told(format!(
            "{who} organizes {title}: only they can change it. The person can answer it with `respond_to_event`, or write to them."
        ));
    }
    let which = t.which(args.which);
    // A whole series, named by one of its occurrences or by itself.
    let whole = which == Which::All && (t.one_of_many || d.event.rrule.is_some());
    if which != Which::All && !t.one_of_many && d.event.rrule.is_some() {
        return told(
            "That id means the whole series. For one occurrence use its id from `list_events`, or `which: all`.",
        );
    }
    let base = if whole {
        access.engine().event_detail(t.id, None)?
    } else {
        d.clone()
    };
    let planned = base
        .timezone
        .as_deref()
        .and_then(|z| when::zone(z).ok())
        .unwrap_or(mine);
    let mut input = as_input(&base, mine);
    if let Some(title) = &args.title {
        input.summary = line(title, 500);
        if input.summary.is_empty() {
            return told("An event needs a title.");
        }
    }
    if let Some(location) = &args.location {
        input.location = Some(line(location, 500));
    }
    if let Some(notes) = &args.notes {
        input.description = Some(text::clean(notes));
    }
    if let Some(all) = &args.reminders {
        input.alarms = reminders(all)?;
    }
    if args.start.is_some() || args.end.is_some() {
        let zone = args.time_zone.as_deref().map(when::zone).transpose()?;
        let tz = zone.unwrap_or(mine);
        let read = |t: &Option<String>| {
            t.as_deref()
                .map(|t| when::parse(t, tz, zone.is_some()))
                .transpose()
        };
        let was = span_of(d, mine);
        let new = match (read(&args.start)?, read(&args.end)?, was) {
            (Some(When::At(s)), None, Span::Time(ws, we)) => Span::Time(s, s + (we - ws)),
            (Some(When::Day(s)), None, Span::Days(ws, we)) => Span::Days(s, s + (we - ws)),
            (Some(start), end, _) => span(start, end)?,
            (None, end, Span::Time(ws, _)) => span(When::At(ws), end)?,
            (None, end, Span::Days(ws, _)) => span(When::Day(ws), end)?,
        };
        let new = if whole {
            shifted(span_of(&base, mine), was, new, zone.unwrap_or(planned))
        } else {
            new
        };
        new.into_input(&mut input);
        if let Some(zone) = zone {
            input.timezone = Some(zone.name().to_string());
        }
    }
    if let Some(repeats) = &args.repeats {
        if !whole && (t.one_of_many || which != Which::All) {
            return told("How an event repeats can only change for all of it: `which: all`.");
        }
        input.rrule = rule(repeats)?;
    }
    for email in &args.remove_attendees {
        let email = crate::drafts::address(email)?.email.to_lowercase();
        let before = input.attendees.len();
        input.attendees.retain(|a| a.email.to_lowercase() != email);
        if input.attendees.len() == before {
            return told(format!("{} is not on the event.", line(&email, 100)));
        }
    }
    for new in addresses(&args.add_attendees)? {
        if !input
            .attendees
            .iter()
            .any(|a| a.email.eq_ignore_ascii_case(&new.email))
        {
            input.attendees.push(new);
        }
    }
    few_enough(input.attendees.len())?;
    let mut to = d.calendar.clone();
    if let Some(name) = &args.calendar {
        to = calendar_named(access, name)?;
        if to.read_only {
            return told(format!(
                "The calendar {} is read-only.",
                quoted(&to.name, 80)
            ));
        }
        input.calendar_id = to.id;
    }
    let moves = to.id != d.calendar.id;
    let (me, _) = access.my_addresses()?;
    let mut others = t.others(access, which)?;
    let mut guests = false;
    for a in &input.attendees {
        let email = a.email.to_lowercase();
        if !me.contains(&email) {
            guests = true;
            if !others.contains(&email) {
                others.push(email);
            }
        }
    }
    if guests && (moves || !args.add_attendees.is_empty()) {
        can_invite(access, &to)?;
    }
    // Of a move, the calendar it leaves tells people as well.
    let post = match post(&to) {
        Post::Nobody => post(&d.calendar),
        post => post,
    };
    let tells = !others.is_empty() && post != Post::Nobody && d.organizer_is_me;
    let question = tells.then(|| {
        let when = if input.all_day {
            input.start_date.clone().unwrap_or_default()
        } else {
            when::span(input.start, input.end, mine)
        };
        let mut question = format!(
            "Change {title} ({when}{}) and tell the {} other {} in it?",
            t.extent(which),
            others.len(),
            if others.len() == 1 {
                "person"
            } else {
                "people"
            }
        );
        let mut new = |name: &str, text: &str| {
            let mut text = text.to_string();
            text::shorten(&mut text, 1000);
            question.push_str(&format!("\n\n{name}: {text}"));
        };
        if args.title.is_some() {
            new("New title", &input.summary);
        }
        if args.location.is_some() {
            new("New place", input.location.as_deref().unwrap_or_default());
        }
        if args.notes.is_some() {
            new(
                "New notes",
                input.description.as_deref().unwrap_or_default(),
            );
        }
        if !args.add_attendees.is_empty() {
            new("Invited", &args.add_attendees.join(", "));
        }
        if !args.remove_attendees.is_empty() {
            new("No longer invited", &args.remove_attendees.join(", "));
        }
        if moves {
            new("Goes to the calendar", &to.name);
        }
        question
    });
    Ok(Change {
        scope: which.into(),
        target: t,
        input,
        tells: question,
        others: !others.is_empty() && !only_reminders,
        post,
    })
}

/// Refuses when the event is on a calendar that can only be read.
fn can_write(t: &Target) -> Result<()> {
    if t.detail.calendar.read_only {
        return told(format!(
            "{} is on {}, a calendar that can only be read.",
            t.title(),
            quoted(&t.detail.calendar.name, 80)
        ));
    }
    Ok(())
}

async fn update(cx: Arc<Cx>, args: UpdateArgs) -> Result<Saved> {
    let tz = cx.tz;
    let args = Arc::new(args);
    let change = {
        let args = args.clone();
        cx.run(move |access| work_out(access, &args, tz)).await?
    };
    cx.note(&change.target.detail.occurrence.title);
    if let Some(question) = &change.tells {
        let i = &change.input;
        let about = (
            ("update_event", &args.id, question),
            (i.start, i.end, &i.start_date, &i.end_date, &i.rrule),
            (&i.summary, &i.location, &i.description),
            i.attendees
                .iter()
                .map(|a| a.email.as_str())
                .collect::<Vec<_>>(),
        );
        announce(&cx, question, &about).await?;
    }
    let (tells, others, post) = (change.tells.is_some(), change.others, change.post);
    let Target { id, rid, .. } = change.target;
    let moves = change.input.calendar_id != change.target.detail.calendar.id;
    let later = cx.engine().mail_later(MAIL_WAITS);
    // For a whole series `input` has when the series itself takes place, not
    // when the occurrence does that the agent named.
    let named = rid.clone().filter(|_| change.scope != EditScope::All);
    let done = later
        .update_event(id, named, change.scope, change.input)
        .await;
    if let Err(e) = done {
        return Err(failed(&cx, &later, e, tells).await);
    }
    let mut result = String::from("Changed.");
    let mut waiting_to_go_out = Vec::new();
    if tells || (others && post == Post::Nobody) {
        let (says, waiting) = goes_out(&cx, &later, post, "an update", "the others in it").await?;
        result = format!("{result} {says}");
        waiting_to_go_out = waiting;
    }
    let event = cx
        .run(move |access| {
            if moves {
                return Ok(None);
            }
            // A change to following ones, or to when it repeats, can leave
            // no such occurrence.
            let one = target(access, &id_of(id, rid.as_ref()), tz)
                .or_else(|_| target(access, &Kind::Event.id(id), tz));
            match one {
                Ok(t) => Ok(Some(shown(&t, tz))),
                Err(_) => Ok(None),
            }
        })
        .await?;
    if event.is_none() {
        result.push_str(" The event has a new id now: find it with `list_events`.");
    }
    Ok(Saved {
        note: OTHERS_WORDS,
        result,
        event,
        waiting_to_go_out,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteArgs {
    /// The event (evt_…), as `list_events` gives it.
    id: String,
    /// For events that repeat: this (unless given), following or all.
    which: Option<Which>,
}

async fn delete(cx: Arc<Cx>, args: DeleteArgs) -> Result<Did> {
    let tz = cx.tz;
    let (id, asked) = (args.id.clone(), args.which);
    let (t, which, others) = cx
        .run(move |access| {
            let t = target(access, &id, tz)?;
            can_write(&t)?;
            if t.detail.event.rrule.is_some() && !t.one_of_many && asked != Some(Which::All) {
                return told(
                    "That id means the whole series. To delete all of it say `which: all`; for one occurrence use its id from `list_events`.",
                );
            }
            let which = t.which(asked);
            let others = t.others(access, which)?;
            Ok((t, which, others))
        })
        .await?;
    let d = &t.detail;
    let title = t.title();
    let words = format!("{}{}", times(&d.occurrence, tz).words(tz), t.extent(which));
    cx.note(format!("{} · {words}", d.occurrence.title));
    let post = post(&d.calendar);
    // Taking somebody else's event away declines it, and servers may say so
    // to its organizer, who need not be among the guests. What was called off
    // is over for everybody.
    let mine = d.organizer_is_me;
    let concerns = if mine {
        !others.is_empty()
    } else {
        d.event.organizer.is_some() && d.occurrence.status != EventStatus::Cancelled
    };
    let tells = concerns && post != Post::Nobody;
    if tells {
        let question = if mine {
            format!(
                "Delete {title} ({words}) and send {} {} a cancellation?",
                others.len(),
                if others.len() == 1 {
                    "person"
                } else {
                    "people"
                }
            )
        } else {
            format!("Delete {title} ({words})? Its organizer may be told that you are not coming.")
        };
        let about = ("delete_event", &args.id, &words, &others);
        announce(&cx, &question, &about).await?;
    }
    let later = cx.engine().mail_later(MAIL_WAITS);
    if let Err(e) = later.delete_event(t.id, t.rid, which.into()).await {
        return Err(failed(&cx, &later, e, tells).await);
    }
    let mut result = format!("Deleted {title} ({words}).");
    let mut waiting_to_go_out = Vec::new();
    if tells && !mine {
        result.push_str(" Its organizer may be told that the person is not coming.");
    } else if concerns {
        let whom = if mine {
            "the others in it"
        } else {
            "its organizer"
        };
        let (says, waiting) = goes_out(&cx, &later, post, "a cancellation", whom).await?;
        result = format!("{result} {says}");
        waiting_to_go_out = waiting;
    }
    Ok(Did {
        note: OTHERS_WORDS,
        result,
        waiting_to_go_out,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Accept,
    Decline,
    Tentative,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespondArgs {
    /// The event (evt_…) or the message with the invitation (msg_…).
    id: String,
    answer: Answer,
    /// A line to the organizer.
    comment: Option<String>,
}

/// An invitation to answer.
struct Invited {
    title: String,
    /// What the title is within a sentence, with the time.
    about: String,
    organizer: String,
    post: Post,
    /// The answer is for every occurrence.
    all: bool,
}

/// The invitation an event on a calendar is.
fn invited_by_event(access: &Access, id: &str, tz: Tz) -> Result<(i64, Invited)> {
    let t = target(access, id, tz)?;
    let d = &t.detail;
    let organizer = d
        .event
        .organizer
        .as_ref()
        .filter(|_| !d.organizer_is_me && d.occurrence.my_status.is_some());
    let Some(organizer) = organizer else {
        return told(format!(
            "The person was not invited to {} by somebody else: there is nothing to answer.",
            t.title()
        ));
    };
    if d.occurrence.status == EventStatus::Cancelled {
        return told(format!(
            "{} was called off: there is nothing to answer.",
            t.title()
        ));
    }
    let invited = Invited {
        title: line(&d.occurrence.title, 200),
        about: format!("{} ({})", t.title(), times(&d.occurrence, tz).words(tz)),
        organizer: show::person(&Address::new(
            organizer.name.clone(),
            organizer.email.clone(),
        )),
        post: answers_by(&d.calendar),
        all: t.row.is_recurring,
    };
    Ok((t.id, invited))
}

/// Who sends the answer to an invitation on a calendar: Envelope, where the
/// server of the calendar does not.
fn answers_by(calendar: &CalendarView) -> Post {
    match post(calendar) {
        Post::Nobody => Post::Envelope,
        post => post,
    }
}

/// The invitation in a message.
async fn invited_by_mail(cx: &Arc<Cx>, message: i64) -> Result<Invited> {
    let account = cx.run(move |access| access.message(message)).await?;
    let info = match cx.engine().invite_info(message).await {
        Ok(info) => info,
        Err(e) => {
            tracing::debug!("an invitation for an agent: {e}");
            return told("There is no invitation in that message.");
        }
    };
    if !info.method.eq_ignore_ascii_case("REQUEST") {
        return told(format!(
            "That message does not ask for an answer: it is a {} for {}.",
            line(&info.method, 20),
            quoted(&info.summary, 200)
        ));
    }
    let tz = cx.tz;
    cx.run(move |access| {
        let (mine, _) = access.my_addresses()?;
        let Some(organizer) = info
            .organizer
            .as_ref()
            .filter(|o| !mine.contains(&o.email.to_lowercase()))
        else {
            return told("That invitation names nobody else who organizes it: there is nobody to answer.");
        };
        let calendar = match info.event_id {
            Some(event) => match access.event(event) {
                Ok(calendar) => Some(calendar),
                Err(_) => {
                    return told(
                        "That invitation is on a calendar this connection does not cover. The person can answer in Envelope.",
                    );
                }
            },
            None => {
                // It is filed on a calendar of the account it came to; without
                // one there the engine takes another account's.
                let own = access
                    .calendars()?
                    .iter()
                    .any(|c| c.account_id == Some(account) && !c.read_only);
                if access.limited() && !own {
                    return told(
                        "The account of that message has no calendar this connection covers. The person can answer in Envelope.",
                    );
                }
                None
            }
        };
        let post = if access.account(account)?.kind == AccountKind::Exchange {
            Post::Server("Exchange")
        } else {
            calendar.as_ref().map_or(Post::Envelope, answers_by)
        };
        Ok(Invited {
            title: line(&info.summary, 200),
            about: format!("{} ({})", quoted(&info.summary, 200), mail::invited_when(&info, tz)),
            organizer: show::person(organizer),
            post,
            all: info.recurring,
        })
    })
    .await
}

async fn respond(cx: Arc<Cx>, args: RespondArgs) -> Result<Did> {
    let tz = cx.tz;
    let status = match args.answer {
        Answer::Accept => PartStat::Accepted,
        Answer::Decline => PartStat::Declined,
        Answer::Tentative => PartStat::Tentative,
    };
    let comment = args
        .comment
        .as_deref()
        .map(|c| line(c, 1000))
        .filter(|c| !c.is_empty());
    let (message, event, invited) = match Kind::of(&args.id) {
        Some((Kind::Message, id)) => {
            // What the invitation says comes out of the mail.
            cx.need(&[Scope::MailRead])?;
            (Some(id), None, invited_by_mail(&cx, id).await?)
        }
        Some((kind, _)) if kind != Kind::Event => {
            return told(
                "Name the invitation by its event (evt_…, from `list_events`) or by the message it came in (msg_…, from `read_conversation`).",
            );
        }
        _ => {
            // And here out of the calendar.
            cx.need(&[Scope::CalendarRead])?;
            let id = args.id.clone();
            let (event, invited) = cx
                .run(move |access| invited_by_event(access, &id, tz))
                .await?;
            (None, Some(event), invited)
        }
    };
    let word = answer_name(status);
    cx.note(format!(
        "{} · {word} → {}",
        invited.title, invited.organizer
    ));
    let mut question = format!(
        "Answer {} with “{word}”? The answer goes to {}.",
        invited.about, invited.organizer
    );
    if let Some(comment) = &comment {
        question.push_str(&format!("\n\nWith the words: {comment}"));
    }
    let about = (
        ("respond_to_event", &args.id, args.answer, &comment),
        (&invited.about, &invited.organizer),
    );
    announce(&cx, &question, &about).await?;
    let later = cx.engine().mail_later(MAIL_WAITS);
    let done = match (message, event) {
        (Some(message), _) => later.respond_invite(message, status, comment).await,
        (None, Some(event)) => later.respond_event(event, status, comment).await,
        (None, None) => return Err(Fail::Internal("no event to answer".into())),
    };
    if let Err(e) = done {
        return Err(failed(&cx, &later, e, true).await);
    }
    let (says, waiting_to_go_out) =
        goes_out(&cx, &later, invited.post, "the answer", &invited.organizer).await?;
    Ok(Did {
        note: OTHERS_WORDS,
        result: format!(
            "Answered {}: {word}{}. {says}",
            invited.about,
            if invited.all {
                ", for every time it repeats"
            } else {
                ""
            }
        ),
        waiting_to_go_out,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FreeArgs {
    /// From this day or time. Now unless given.
    from: Option<String>,
    /// Until this day (included) or time. Seven days after `from` unless given; six weeks at most.
    to: Option<String>,
    /// How long it has to be: 30 unless given.
    minutes: Option<u32>,
    /// Addresses of others who should be free as well.
    #[serde(default)]
    people: Vec<String>,
    /// Hours of the day to look at: 09:00 unless given.
    day_start: Option<String>,
    /// 18:00 unless given.
    day_end: Option<String>,
    /// Saturdays and Sundays too.
    #[serde(default)]
    weekends: bool,
    /// The zone the hours of the day are in, when it is not the person's.
    time_zone: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Slot {
    /// In words.
    when: String,
    start: String,
    end: String,
    minutes: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FreeTime {
    #[serde(flatten)]
    clock: Clock,
    /// Everybody whose times are known is free then.
    free: Vec<Slot>,
    /// There are more, later: ask from here on.
    #[serde(skip_serializing_if = "Option::is_none")]
    more_from: Option<String>,
    /// People whose busy times can't be seen: ask them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_known: Vec<String>,
    /// What was looked at.
    looked_at: String,
}

fn hour(text: Option<&str>, or: u32) -> Result<i64> {
    let Some(text) = text else {
        return Ok(i64::from(or) * 60);
    };
    let read = || {
        let (h, m) = text.trim().split_once(':').unwrap_or((text.trim(), "0"));
        let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
        ((0..=24).contains(&h) && (0..60).contains(&m) && h * 60 + m <= 24 * 60)
            .then_some(h * 60 + m)
    };
    read().ok_or_else(|| {
        Fail::Told(format!(
            "{} is not a time of day. Write 09:00.",
            quoted(text, 20)
        ))
    })
}

/// The hours of each day between two moments, on the clock of `tz`.
fn windows(from: i64, to: i64, hours: (i64, i64), weekends: bool, tz: Tz) -> Vec<(i64, i64)> {
    use chrono::{Datelike, TimeZone};
    let mut out = Vec::new();
    let mut day = when::local(from, tz).date_naive();
    while when::day_start(day, tz) < to && out.len() < 400 {
        if weekends || day.weekday().number_from_monday() < 6 {
            let at = |minutes: i64| {
                if minutes >= 24 * 60 {
                    return when::day_start(when::next_day(day), tz);
                }
                let local = day.and_hms_opt(0, 0, 0).unwrap_or_default()
                    + chrono::TimeDelta::minutes(minutes);
                tz.from_local_datetime(&local)
                    .earliest()
                    .map_or_else(|| when::day_start(day, tz), |t| t.timestamp_millis())
            };
            let window = (at(hours.0).max(from), at(hours.1).min(to));
            if window.0 < window.1 {
                out.push(window);
            }
        }
        day = when::next_day(day);
    }
    out
}

/// What is left of the windows once everything busy is taken out.
fn open(windows: &[(i64, i64)], mut busy: Vec<(i64, i64)>, least: i64) -> Vec<(i64, i64)> {
    busy.sort_unstable();
    let mut out = Vec::new();
    for (start, end) in windows {
        let mut at = *start;
        for (from, to) in busy.iter().filter(|b| b.1 > *start && b.0 < *end) {
            if from - at >= least {
                out.push((at, *from));
            }
            at = at.max(*to);
        }
        if end - at >= least {
            out.push((at, *end));
        }
    }
    out
}

async fn free(cx: Arc<Cx>, args: FreeArgs) -> Result<FreeTime> {
    const SLOTS: usize = 40;
    let zone = args.time_zone.as_deref().map(when::zone).transpose()?;
    let (tz, clock_of) = (cx.tz, zone.unwrap_or(cx.tz));
    // Not in the past, and on a round minute.
    let quarter = 15 * MINUTE;
    let soon = cx.now.div_euclid(quarter) * quarter + quarter;
    let from = match &args.from {
        Some(from) => when::moment(from, tz)?.max(soon),
        None => soon,
    };
    let to = match &args.to {
        Some(to) => when::until(to, tz)?,
        None => when::day_start(
            when::local(from, tz).date_naive() + chrono::Days::new(8),
            tz,
        ),
    };
    if to <= from {
        return told(format!(
            "That time is past: it is {} now.",
            when::rfc3339(cx.now, tz)
        ));
    }
    if to - from > 42 * DAY {
        return told("Look at six weeks at most at once.");
    }
    let hours = (
        hour(args.day_start.as_deref(), 9)?,
        hour(args.day_end.as_deref(), 18)?,
    );
    if hours.0 >= hours.1 {
        return told("`day_end` is before `day_start`.");
    }
    let least = i64::from(args.minutes.unwrap_or(30).clamp(5, 24 * 60)) * MINUTE;
    let people = addresses(&args.people)?;
    if people.len() > 20 {
        return told("Look at 20 people at most at once.");
    }
    let (mut busy, asked, mut not_known, calendar, limited) = cx
        .run(move |access| {
            let calendars = access.calendars()?;
            let feeds: HashSet<i64> = calendars
                .iter()
                .filter(|c| c.kind == "subscription")
                .map(|c| c.id)
                .collect();
            let busy: Vec<(i64, i64)> = occurrences(access, from, to, tz)?
                .iter()
                .filter(|o| {
                    !feeds.contains(&o.calendar_id)
                        && !o.transparent
                        && o.status != EventStatus::Cancelled
                        && o.my_status != Some(PartStat::Declined)
                })
                .map(|o| {
                    let t = times(o, tz);
                    (t.start, t.end)
                })
                .collect();
            let (mine, hidden) = access.my_addresses()?;
            let (mut asked, mut not_known) = (Vec::new(), Vec::new());
            for p in people {
                let email = p.email.to_lowercase();
                if hidden.contains(&email) {
                    // The person's own, of an account not covered: the engine
                    // would answer from its calendars.
                    not_known.push(line(&email, 200));
                } else if !mine.contains(&email) {
                    asked.push(email);
                }
            }
            // Their servers are asked through a calendar of an account.
            let through = calendars
                .iter()
                .filter(|c| c.account_id.is_some() && !c.read_only)
                .max_by_key(|c| c.is_default)
                .map(|c| c.id);
            Ok((busy, asked, not_known, through, access.limited()))
        })
        .await?;
    cx.note(asked.join(", "));
    let mut others = 0;
    match (asked.is_empty(), calendar) {
        (true, _) => {}
        (false, None) => not_known.extend(asked),
        (false, Some(calendar)) => {
            match cx
                .engine()
                .free_busy(calendar, asked.clone(), from, to)
                .await
            {
                Ok(answers) => {
                    for a in answers {
                        match a.busy {
                            Some(times) => {
                                others += 1;
                                busy.extend(times.iter().map(|b| (b.start, b.end)));
                            }
                            None => not_known.push(line(&a.email, 200)),
                        }
                    }
                }
                Err(e) => {
                    tracing::info!("busy times for an agent: {e}");
                    not_known.extend(asked);
                }
            }
        }
    }
    let windows = windows(from, to, hours, args.weekends, clock_of);
    let slots = open(&windows, busy, least);
    let more_from = slots.get(SLOTS).map(|s| when::rfc3339(s.0, tz));
    Ok(FreeTime {
        clock: Clock::of(&cx),
        free: slots
            .iter()
            .take(SLOTS)
            .map(|(s, e)| Slot {
                when: when::span(*s, *e, tz),
                start: when::rfc3339(*s, tz),
                end: when::rfc3339(*e, tz),
                minutes: (e - s) / MINUTE,
            })
            .collect(),
        more_from,
        not_known,
        looked_at: format!(
            "{}{}, {:02}:{:02}–{:02}:{:02} ({}){}",
            if limited {
                "The person's calendars this connection covers (not all of them)"
            } else {
                "The person's calendars"
            },
            match others {
                0 => String::new(),
                1 => " and those of one other person".into(),
                n => format!(" and those of {n} other people"),
            },
            hours.0 / 60,
            hours.0 % 60,
            hours.1 / 60,
            hours.1 % 60,
            clock_of.name(),
            if args.weekends {
                ""
            } else {
                ", Monday to Friday"
            }
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISTANBUL: Tz = chrono_tz::Europe::Istanbul;
    const BERLIN: Tz = chrono_tz::Europe::Berlin;

    #[test]
    fn ids_name_the_occurrence_they_mean() {
        for id in [
            "evt_55",
            "evt_55@2026-12-28",
            "evt_55@2026-12-28T06:00:00Z",
            "evt_55@2026-12-28T09:00:00",
            "evt_55@2026-12-28T09:00:00[Europe/Istanbul]",
            "evt_55@2026-12-28T09:00:00[W. Europe Standard Time]",
        ] {
            let (event, rid) = read_id(id).unwrap();
            assert_eq!(id_of(event, rid.as_ref()), id);
        }
        for id in [
            "evt_x",
            "evt_-5",
            "conv_5",
            "evt_55@",
            "evt_55@noon",
            "evt_0",
            "55",
        ] {
            assert!(read_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn a_series_moves_on_the_wall_clock() {
        let t = |s: &str| when::moment(s, BERLIN).unwrap();
        // Planned in winter at nine; the agent moves an occurrence in summer
        // from nine to ten.
        let first = Span::Time(t("2027-01-04T09:00"), t("2027-01-04T09:30"));
        let was = Span::Time(t("2027-07-05T09:00"), t("2027-07-05T09:30"));
        let new = Span::Time(t("2027-07-05T10:00"), t("2027-07-05T11:00"));
        assert!(
            shifted(first, was, new, BERLIN)
                == Span::Time(t("2027-01-04T10:00"), t("2027-01-04T11:00"))
        );
    }

    #[test]
    fn free_time_is_what_nobody_uses() {
        let t = |s: &str| when::moment(s, ISTANBUL).unwrap();
        // Monday to Monday, nine to six; weekends out.
        let days = windows(
            t("2026-12-28"),
            t("2027-01-05"),
            (540, 1080),
            false,
            ISTANBUL,
        );
        assert_eq!(days.len(), 6);
        let busy = vec![
            (t("2026-12-28T10:00"), t("2026-12-28T11:00")),
            (t("2026-12-28T10:30"), t("2026-12-28T12:00")),
            (t("2026-12-28T12:15"), t("2026-12-28T19:00")),
            (t("2026-12-29"), t("2027-01-04")),
        ];
        let slots = open(&days, busy, 30 * MINUTE);
        assert_eq!(
            slots,
            [
                (t("2026-12-28T09:00"), t("2026-12-28T10:00")),
                (t("2027-01-04T09:00"), t("2027-01-04T18:00")),
            ]
        );
        // Nine to six stays nine to six when the clock changes.
        let spring = windows(
            when::moment("2027-03-27", BERLIN).unwrap(),
            when::moment("2027-03-30", BERLIN).unwrap(),
            (540, 1080),
            true,
            BERLIN,
        );
        assert!(
            spring
                .iter()
                .all(|(s, _)| when::rfc3339(*s, BERLIN).contains("T09:00:00"))
        );
    }

    #[test]
    fn rules_that_are_none_are_refused() {
        assert_eq!(
            rule("RRULE:FREQ=WEEKLY;BYDAY=MO").unwrap().as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO")
        );
        assert_eq!(rule(" ").unwrap(), None);
        for bad in [
            "every monday",
            "FREQ=SECONDLY",
            "FREQ=WEEKLY\nATTENDEE:mailto:x@example.com",
            "BYDAY=MO",
        ] {
            assert!(rule(bad).is_err(), "{bad}");
        }
    }
}
