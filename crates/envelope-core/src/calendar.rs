//! Calendar API used by the UI: calendars, occurrences in a range, editing,
//! invitations, proposals for a new time and reminders.

mod proposals;
#[cfg(test)]
mod series_tests;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use envelope_ical::{
    Alarm, AlarmAction, Attendee, AttendeeRole, Budget, Event, EventStatus, EventTime,
    ExpandOptions, Organizer, PartStat, Transparency, TzContext,
};
use serde::{Deserialize, Serialize};

use crate::db::calendar::{self as cdb, CalendarRow, EventRow, EventWrite};
use crate::db::{blocks, mail, misc, now_ms};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::{Address, EngineEvent};
use crate::sync::LONGEST;

pub use proposals::{ProposalInfo, ProposalState};

/// The most occurrences of one calendar, and of all of them, in the range
/// asked for. Nobody has fifty a day all year; but a calendar that somebody
/// else feeds could have millions.
const MAX_OCCURRENCES: usize = 20_000;
const MAX_ALL_OCCURRENCES: usize = 30_000;

/// The longest text an occurrence carries, in bytes: its series can have
/// thousands of them. All of it is in the event's details.
const MAX_SHOWN: usize = 500;

fn shorten(o: &mut Occurrence) {
    let texts = [&mut o.uid, &mut o.title, &mut o.color];
    for text in texts.into_iter().chain(&mut o.location) {
        text.truncate(text.floor_char_boundary(MAX_SHOWN));
    }
    for guest in &mut o.guests {
        for text in std::iter::once(&mut guest.email).chain(&mut guest.name) {
            text.truncate(text.floor_char_boundary(MAX_SHOWN));
        }
    }
    // A part of an address leads nowhere.
    o.conference_url = o.conference_url.take().filter(|url| url.len() <= 2_000);
}

/// Whether the user has planned it: nobody else is named as its organizer.
fn organized_by(event: &Event, me: &[String]) -> bool {
    let organizer = event.organizer.as_ref();
    organizer.is_none_or(|o| me.contains(&o.email.to_lowercase()))
}

/// How many of those invited come along with each event: as many as one sees on it.
const MAX_GUESTS: usize = 6;

/// The most reminders that go out at once.
const MAX_REMINDERS: usize = 100;

/// The time zone of the computer Envelope runs on. An engine on a server is
/// for somebody elsewhere: ask [`Engine::time_zone`] instead.
pub fn system_time_zone() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|n| n.parse::<Tz>().ok())
        .unwrap_or(Tz::UTC)
}

/// The instant of a time, on the clocks of `tz` (the person's zone) when it
/// names no zone itself: a day, or a time without one.
pub(crate) fn to_ms(t: &EventTime, tz: Tz) -> i64 {
    envelope_ical::to_utc(t, &TzContext::new(), tz).timestamp_millis()
}

/// When an event starts and ends, and when its series ends at the latest, as
/// the database keeps them for range queries.
pub(crate) fn placed(event: &Event, tz: Tz) -> (i64, i64, Option<i64>) {
    let start = to_ms(&event.start, tz);
    let end = to_ms(&event.end, tz).max(start);
    let until = event.is_recurring().then(|| until_ms(event, tz)).flatten();
    (start, end, until)
}

/// Places every event again for a person who is in `tz` now: all-day events
/// and times without a zone are elsewhere on the time line there. Returns
/// the calendars with events that moved.
pub(crate) fn place_events(tx: &rusqlite::Transaction<'_>, tz: Tz) -> Result<Vec<i64>> {
    let mut moved = std::collections::BTreeSet::new();
    let mut st =
        tx.prepare("SELECT id, calendar_id, start_ts, end_ts, until_ts, data FROM events")?;
    let mut update =
        tx.prepare("UPDATE events SET start_ts = ?, end_ts = ?, until_ts = ? WHERE id = ?")?;
    let mut rows = st.query([])?;
    let mut again = Vec::new();
    while let Some(r) = rows.next()? {
        let data: String = r.get("data")?;
        let Ok(event) = serde_json::from_str::<Event>(&data) else {
            continue;
        };
        let now = placed(&event, tz);
        if now != (r.get("start_ts")?, r.get("end_ts")?, r.get("until_ts")?) {
            again.push((r.get::<_, i64>("id")?, now));
            moved.insert(r.get::<_, i64>("calendar_id")?);
        }
    }
    for (id, (start, end, until)) in again {
        update.execute(rusqlite::params![start, end, until, id])?;
    }
    Ok(moved.into_iter().collect())
}

/// End of the recurrence for range queries (None = unbounded or COUNT-limited).
pub(crate) fn until_ms(event: &Event, tz: Tz) -> Option<i64> {
    let rule = event.rrule.as_deref()?;
    let until = rule.split(';').find_map(|p| {
        p.strip_prefix("UNTIL=")
            .or_else(|| p.strip_prefix("until="))
    })?;
    let duration = to_ms(&event.end, tz) - to_ms(&event.start, tz);
    let ts = if until.len() == 8 {
        NaiveDate::parse_from_str(until, "%Y%m%d")
            .ok()?
            .and_hms_opt(23, 59, 59)?
            .and_utc()
            .timestamp_millis()
    } else {
        let s = until.trim_end_matches('Z');
        let naive = chrono::NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S").ok()?;
        if until.ends_with('Z') {
            naive.and_utc().timestamp_millis()
        } else {
            tz.from_local_datetime(&naive)
                .earliest()?
                .timestamp_millis()
        }
    };
    Some(ts + duration.max(0) + 86_400_000)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarView {
    pub id: i64,
    pub account_id: Option<i64>,
    pub kind: String,
    pub name: String,
    pub color: String,
    pub read_only: bool,
    pub is_default: bool,
    pub visible: bool,
}

impl From<&CalendarRow> for CalendarView {
    fn from(c: &CalendarRow) -> Self {
        CalendarView {
            id: c.id,
            account_id: c.account_id,
            kind: c.kind.clone(),
            name: c.name.clone(),
            color: c.color.clone(),
            read_only: c.read_only,
            is_default: c.is_default,
            visible: c.visible,
        }
    }
}

/// One occurrence of an event, ready to draw.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    /// Unique per occurrence: `<event row>:<start ms>`.
    pub key: String,
    pub event_id: i64,
    pub calendar_id: i64,
    pub uid: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// All-day events: first day and exclusive end day (`YYYY-MM-DD`).
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub location: Option<String>,
    pub color: String,
    pub status: EventStatus,
    pub transparent: bool,
    pub is_recurring: bool,
    pub recurrence_id: Option<EventTime>,
    pub my_status: Option<PartStat>,
    pub has_attendees: bool,
    /// Somebody else has planned it and invited the user: only they can change
    /// when and where it is.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub invited: bool,
    /// The others who are invited, the first few of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<Guest>,
    pub conference_url: Option<String>,
    pub read_only: bool,
    /// The task whose time in Google's calendar this is. It is shown as the
    /// task, which it goes along with.
    pub task_id: Option<i64>,
}

/// Somebody invited, as a calendar shows them on the event itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Guest {
    pub email: String,
    pub name: Option<String>,
    pub partstat: PartStat,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDetail {
    pub occurrence: Occurrence,
    pub event: Event,
    pub calendar: CalendarView,
    pub organizer_is_me: bool,
    pub my_email: Option<String>,
    /// The IANA zone the event is planned in, whatever its data calls it
    /// (`Eastern Standard Time` from Exchange is `America/New_York`); none
    /// for all-day and floating events and bare UTC times.
    pub timezone: Option<String>,
}

/// The IANA zone of a time planned in one.
fn zone_name(t: &EventTime) -> Option<String> {
    match t {
        EventTime::Zoned { tzid, .. } => {
            envelope_ical::resolve_tzid(tzid).map(|tz| tz.name().to_string())
        }
        _ => None,
    }
}

/// Event fields edited in the UI.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInput {
    pub calendar_id: i64,
    pub summary: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    pub all_day: bool,
    /// Timed events: unix ms.
    #[serde(default)]
    pub start: i64,
    #[serde(default)]
    pub end: i64,
    /// All-day events: `YYYY-MM-DD`, end exclusive.
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub rrule: Option<String>,
    #[serde(default)]
    pub attendees: Vec<Address>,
    #[serde(default)]
    pub alarms: Vec<i64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default)]
    pub add_conference: bool,
}

/// Which occurrences of a series an edit applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditScope {
    This,
    Following,
    All,
}

fn date_str(t: &EventTime) -> Option<String> {
    match t {
        EventTime::Date { date } => Some(date.format("%Y-%m-%d").to_string()),
        _ => None,
    }
}

impl Engine {
    pub(crate) fn my_emails(&self) -> Result<Vec<String>> {
        Ok(self
            .identities()?
            .into_iter()
            .map(|i| i.email.to_lowercase())
            .chain(
                self.db
                    .read(mail::list_accounts)?
                    .into_iter()
                    .map(|a| a.email.to_lowercase()),
            )
            .collect())
    }

    /// Makes sure there is somewhere to put events: a local calendar when no
    /// account provides calendars.
    pub fn ensure_local_calendar(&self) -> Result<()> {
        let has_remote = self.accounts()?.iter().any(|a| a.has_calendar && a.enabled);
        if has_remote {
            // Drop the placeholder local calendar once a real one exists and it is unused.
            self.db.write(|tx| {
                tx.execute(
                    "DELETE FROM calendars WHERE kind = 'local' AND account_id IS NULL
                     AND NOT EXISTS (SELECT 1 FROM events e WHERE e.calendar_id = calendars.id)
                     AND EXISTS (SELECT 1 FROM calendars r WHERE r.account_id IS NOT NULL)",
                    [],
                )?;
                Ok(())
            })?;
            return Ok(());
        }
        // Subscriptions are read-only: events need a calendar of their own.
        if self.db.read(cdb::writable_calendar_count)? == 0 {
            self.db
                .write(|tx| cdb::create_local_calendar(tx, "Personal", "#3e72d8"))?;
        }
        Ok(())
    }

    pub fn calendars(&self) -> Result<Vec<CalendarView>> {
        self.ensure_local_calendar()?;
        Ok(self
            .db
            .read(cdb::list_calendars)?
            .iter()
            .map(Into::into)
            .collect())
    }

    pub fn set_calendar_visible(&self, id: i64, visible: bool) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE calendars SET visible = ? WHERE id = ?",
                rusqlite::params![visible as i64, id],
            )?;
            Ok(())
        })?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![id],
        });
        Ok(())
    }

    pub fn set_calendar_color(&self, id: i64, color: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE calendars SET color = ?, sync_state = json_set(sync_state, '$.colorOverride', 1) WHERE id = ?",
                rusqlite::params![color, id],
            )?;
            Ok(())
        })?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![id],
        });
        Ok(())
    }

    fn occurrence(
        &self,
        row: &EventRow,
        event: &Event,
        cal: &CalendarRow,
        start: i64,
        end: i64,
        rid: Option<EventTime>,
        me: &[String],
    ) -> Occurrence {
        let my_status = event
            .attendees
            .iter()
            .find(|a| me.contains(&a.email.to_lowercase()))
            .map(|a| a.partstat);
        Occurrence {
            key: format!("{}:{}", row.id, start),
            event_id: row.id,
            calendar_id: row.calendar_id,
            uid: event.uid.clone(),
            title: if event.summary.trim().is_empty() {
                "(No title)".into()
            } else {
                event.summary.clone()
            },
            start,
            end,
            all_day: event.is_all_day(),
            start_date: None,
            end_date: None,
            location: event.location.clone().filter(|l| !l.trim().is_empty()),
            color: event.color.clone().unwrap_or_else(|| cal.color.clone()),
            status: event.status,
            transparent: event.transparency == Transparency::Transparent,
            is_recurring: row.is_recurring || event.recurrence_id.is_some(),
            recurrence_id: rid,
            my_status,
            has_attendees: !event.attendees.is_empty(),
            invited: !event.attendees.is_empty() && !organized_by(event, me),
            guests: event
                .attendees
                .iter()
                .filter(|a| !me.contains(&a.email.to_lowercase()))
                .take(MAX_GUESTS)
                .map(|a| Guest {
                    email: a.email.clone(),
                    name: a.name.clone(),
                    partstat: a.partstat,
                })
                .collect(),
            conference_url: event.conference_url.clone(),
            read_only: cal.read_only,
            task_id: None,
        }
    }

    /// The tasks whose times some of these events of a calendar are, by the
    /// id of the event.
    fn tasks_of(&self, rows: &[EventRow]) -> Result<HashMap<i64, i64>> {
        let named = rows.iter().filter_map(|r| Some((r, r.task.as_deref()?)));
        let named: Vec<(&EventRow, &str)> = named.collect();
        let Some((first, _)) = named.first() else {
            return Ok(HashMap::new());
        };
        let web_ids: Vec<&str> = named.iter().map(|(_, web_id)| *web_id).collect();
        let tasks = self
            .db
            .read(|c| blocks::tasks_of(c, first.calendar_id, &web_ids))?;
        let task_of = |(row, web_id): &(&EventRow, &str)| Some((row.id, *tasks.get(*web_id)?));
        Ok(named.iter().filter_map(task_of).collect())
    }

    /// Fails for the time of a task, which goes along with its task.
    fn not_of_a_task(&self, row: &EventRow) -> Result<()> {
        if self.tasks_of(std::slice::from_ref(row))?.is_empty() {
            return Ok(());
        }
        Err(Error::Invalid(
            "This is the time of a task. Change the task instead.".into(),
        ))
    }

    /// Occurrences of visible calendars overlapping `[from, to)`.
    pub fn occurrences(&self, from: i64, to: i64) -> Result<Vec<Occurrence>> {
        self.occurrences_in(from, to, false)
    }

    /// The same; with `ringing`, only of events that have reminders.
    fn occurrences_in(&self, from: i64, to: i64, ringing: bool) -> Result<Vec<Occurrence>> {
        let mut calendars = self.db.read(cdb::list_calendars)?;
        calendars.retain(|c| c.visible);
        // What others feed comes last, and finds what the person's own
        // calendars leave of the work and the room.
        calendars.sort_by_key(|c| c.kind == "subscription");
        let me = self.my_emails()?;
        let ctx = TzContext::new();
        let mut budget = Budget::default();
        let mut out = Vec::new();
        for cal in &calendars {
            let room = MAX_OCCURRENCES.min(MAX_ALL_OCCURRENCES - out.len());
            let mut rows = self.db.read(|c| cdb::range_rows(c, cal, from, to))?;
            if ringing {
                let with: HashSet<String> = rows
                    .iter()
                    .filter(|r| !r.event.alarms.is_empty())
                    .map(|r| r.uid.clone())
                    .collect();
                rows.retain(|r| with.contains(&r.uid));
            }
            let mut found = budget.share(|budget| {
                self.occurrences_of(cal, &rows, (from, to), room, &me, &ctx, budget)
            });
            found.truncate(room);
            let tasks = self.tasks_of(&rows)?;
            if !tasks.is_empty() {
                for o in &mut found {
                    o.task_id = tasks.get(&o.event_id).copied();
                }
            }
            out.append(&mut found);
        }
        out.sort_by_key(|o| (o.start, -(o.end - o.start)));
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn occurrences_of(
        &self,
        cal: &CalendarRow,
        rows: &[EventRow],
        (from, to): (i64, i64),
        room: usize,
        me: &[String],
        ctx: &TzContext,
        budget: &mut Budget,
    ) -> Vec<Occurrence> {
        let opts = ExpandOptions {
            default_tz: self.time_zone(),
            ..Default::default()
        };
        let window_from = Utc
            .timestamp_millis_opt(from)
            .single()
            .unwrap_or_else(Utc::now);
        let window_to = Utc
            .timestamp_millis_opt(to)
            .single()
            .unwrap_or_else(Utc::now);

        // Looks through the guests: once for each event, not each occurrence.
        let shown = |row: &EventRow, event: &Event| {
            let mut o = self.occurrence(row, event, cal, 0, 0, None, me);
            shorten(&mut o);
            o
        };
        let mut out = Vec::new();
        let mut masters: Vec<&EventRow> = Vec::new();
        let mut overrides: HashMap<&str, (Vec<&EventRow>, Vec<Event>)> = HashMap::new();
        for r in rows {
            if out.len() >= room {
                break;
            }
            if r.is_recurring {
                masters.push(r);
            } else if r.recurrence_id.is_some() && !cdb::stores_instances(&cal.kind) {
                let (rows, events) = overrides.entry(r.uid.as_str()).or_default();
                rows.push(r);
                events.push(r.event.clone());
            } else {
                if r.event.status == EventStatus::Cancelled && r.recurrence_id.is_some() {
                    continue;
                }
                out.push(Occurrence {
                    key: format!("{}:{}", r.id, r.start_ts),
                    start: r.start_ts,
                    end: r.end_ts,
                    recurrence_id: r.recurrence_id.clone(),
                    start_date: date_str(&r.event.start),
                    end_date: date_str(&r.event.end),
                    ..shown(r, &r.event)
                });
            }
        }
        let none = Default::default();
        for m in masters {
            if out.len() >= room {
                break;
            }
            let (changed, changes) = overrides.get(m.uid.as_str()).unwrap_or(&none);
            let expansion = envelope_ical::expand_within(
                budget,
                &m.event,
                changes,
                window_from,
                window_to,
                ctx,
                &opts,
            );
            let series = shown(m, &m.event);
            for occ in expansion.occurrences {
                let (row, o) = match occ.override_index {
                    Some(i) => (changed[i], shown(changed[i], &changes[i])),
                    None => (m, series.clone()),
                };
                let start = occ.start.timestamp_millis();
                out.push(Occurrence {
                    key: format!("{}:{start}", row.id),
                    event_id: m.id,
                    start,
                    end: occ.end.timestamp_millis(),
                    is_recurring: true,
                    recurrence_id: occ.recurrence_id,
                    start_date: date_str(&occ.start_time),
                    end_date: date_str(&occ.end_time),
                    ..o
                });
            }
        }
        out
    }

    pub fn event_detail(
        &self,
        event_id: i64,
        recurrence_id: Option<EventTime>,
    ) -> Result<EventDetail> {
        let row = self.db.read(|c| cdb::get_event(c, event_id))?;
        let cal = self.db.read(|c| cdb::get_calendar(c, row.calendar_id))?;
        let me = self.my_emails()?;
        let tz = self.time_zone();
        // An occurrence of a series may have its own override row.
        let (event, start, end, src_row) = match &recurrence_id {
            Some(rid) if row.is_recurring => {
                let series = self
                    .db
                    .read(|c| cdb::series_rows(c, row.calendar_id, &row.uid))?;
                match series.iter().find(|r| {
                    r.recurrence_id.as_ref().map(|t| to_ms(t, tz)) == Some(to_ms(rid, tz))
                }) {
                    Some(o) => (o.event.clone(), o.start_ts, o.end_ts, o.clone()),
                    None => {
                        let dur = row.end_ts - row.start_ts;
                        let start = to_ms(rid, tz);
                        let mut e = row.event.clone();
                        e.recurrence_id = Some(rid.clone());
                        (e, start, start + dur, row.clone())
                    }
                }
            }
            _ => (row.event.clone(), row.start_ts, row.end_ts, row.clone()),
        };
        let mut occurrence = self.occurrence(
            &src_row,
            &event,
            &cal,
            start,
            end,
            recurrence_id.clone(),
            &me,
        );
        occurrence.event_id = row.id;
        occurrence.task_id = self
            .tasks_of(std::slice::from_ref(&row))?
            .get(&row.id)
            .copied();
        occurrence.start_date = date_str(&event.start);
        occurrence.end_date = date_str(&event.end);
        let organizer_is_me = organized_by(&event, &me);
        let my_email = cal
            .account_id
            .and_then(|a| self.db.read(|c| mail::get_account(c, a)).ok())
            .map(|a| a.email);
        Ok(EventDetail {
            occurrence,
            timezone: zone_name(&event.start),
            event,
            calendar: (&cal).into(),
            organizer_is_me,
            my_email,
        })
    }

    /// Builds the canonical event from UI input.
    pub(crate) fn event_from_input(
        &self,
        input: &EventInput,
        base: Option<&Event>,
        cal: &CalendarRow,
    ) -> Result<Event> {
        // Times are wall-clock times in the event's zone, under its IANA name
        // (each provider writes it as it needs).
        let tz = input
            .timezone
            .as_deref()
            .and_then(envelope_ical::resolve_tzid)
            .unwrap_or_else(|| self.time_zone());
        let tz_name = tz.name().to_string();
        let (start, end) = if input.all_day {
            let s =
                NaiveDate::parse_from_str(input.start_date.as_deref().unwrap_or(""), "%Y-%m-%d")
                    .map_err(|_| Error::Invalid("Invalid start date".into()))?;
            let e = input
                .end_date
                .as_deref()
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                .filter(|e| *e > s)
                .unwrap_or_else(|| s.succ_opt().unwrap_or(s));
            (EventTime::Date { date: s }, EventTime::Date { date: e })
        } else {
            let to_local = |ms: i64| -> Result<chrono::NaiveDateTime> {
                Ok(DateTime::from_timestamp_millis(ms)
                    .ok_or_else(|| Error::Invalid("Invalid time".into()))?
                    .with_timezone(&tz)
                    .naive_local())
            };
            if input.end < input.start {
                return Err(Error::Invalid("The event ends before it starts".into()));
            }
            (
                EventTime::Zoned {
                    local: to_local(input.start)?,
                    tzid: tz_name.clone(),
                },
                EventTime::Zoned {
                    local: to_local(input.end)?,
                    tzid: tz_name.clone(),
                },
            )
        };
        let mut e = base
            .cloned()
            .unwrap_or_else(|| Event::new(envelope_ical::new_uid(), start.clone(), end.clone()));
        e.summary = input.summary.trim().to_string();
        e.description = input.description.clone().filter(|d| !d.trim().is_empty());
        e.location = input.location.clone().filter(|l| !l.trim().is_empty());
        e.start = start;
        e.end = end;
        let rule = input.rrule.clone().filter(|r| !r.trim().is_empty());
        let long = rule.as_ref().map_or(0, String::len) > envelope_ical::MAX_RULE;
        // One that is there already may stay.
        if long && rule != e.rrule {
            return Err(Error::Invalid("The rule for repeating is too long.".into()));
        }
        e.rrule = rule;
        e.color = input.color.clone();
        e.transparency = if input.transparent {
            Transparency::Transparent
        } else {
            Transparency::Opaque
        };
        e.alarms = input
            .alarms
            .iter()
            .map(|m| Alarm {
                action: AlarmAction::Display,
                minutes_before: *m,
                description: None,
            })
            .collect();
        e.last_modified = Some(Utc::now());
        if e.created.is_none() {
            e.created = Some(Utc::now());
        }
        // Attendees: keep existing statuses, add new people as needs-action.
        let mut attendees: Vec<Attendee> = Vec::new();
        for a in &input.attendees {
            let email = a.email.trim().to_lowercase();
            if email.is_empty() {
                continue;
            }
            match e.attendees.iter().find(|x| x.email == email) {
                Some(existing) => attendees.push(existing.clone()),
                None => attendees.push(Attendee {
                    email,
                    name: a.name.clone(),
                    partstat: PartStat::NeedsAction,
                    role: AttendeeRole::Required,
                    rsvp: true,
                    ..Default::default()
                }),
            }
        }
        if !attendees.is_empty() && e.organizer.is_none() {
            let account = cal
                .account_id
                .and_then(|id| self.db.read(|c| mail::get_account(c, id)).ok());
            if let Some(acc) = account {
                e.organizer = Some(Organizer {
                    email: acc.email.clone(),
                    name: Some(acc.name.clone()),
                });
                if !attendees
                    .iter()
                    .any(|a| a.email == acc.email.to_lowercase())
                {
                    attendees.insert(
                        0,
                        Attendee {
                            email: acc.email.to_lowercase(),
                            name: Some(acc.name.clone()),
                            partstat: PartStat::Accepted,
                            role: AttendeeRole::Chair,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        e.attendees = attendees;
        if base.is_some() {
            e.sequence += 1;
        }
        Ok(e)
    }

    /// Stores an event row locally (after a successful server write, or for local calendars).
    pub(crate) fn store_event(
        &self,
        calendar_id: i64,
        event: &Event,
        remote_id: Option<&str>,
        etag: Option<&str>,
        raw: Option<&str>,
        provider_data: Option<&serde_json::Value>,
        expanded: bool,
    ) -> Result<i64> {
        self.db.write(|tx| {
            // The zone as it is now: a change of it waits for this write, or
            // has been written, and then places the event again.
            let (start_ts, end_ts, until_ts) = placed(event, self.time_zone());
            cdb::upsert_event(
                tx,
                &EventWrite {
                    calendar_id,
                    remote_id,
                    etag,
                    event,
                    raw,
                    provider_data,
                    start_ts,
                    end_ts,
                    until_ts,
                    expanded,
                },
            )
        })
    }

    /// Replaces every event of a calendar at once (a subscribed feed after
    /// it changed).
    pub(crate) fn replace_events(&self, calendar_id: i64, events: &[Event]) -> Result<()> {
        self.db.write(|tx| {
            let mut kept = HashSet::new();
            for event in events {
                let (start_ts, end_ts, until_ts) = placed(event, self.time_zone());
                kept.insert(cdb::upsert_event(
                    tx,
                    &EventWrite {
                        calendar_id,
                        remote_id: None,
                        etag: None,
                        event,
                        raw: None,
                        provider_data: None,
                        start_ts,
                        end_ts,
                        until_ts,
                        expanded: false,
                    },
                )?);
            }
            cdb::keep_events(tx, calendar_id, None, &kept)
        })
    }

    /// Creates an event and returns its id.
    pub async fn create_event(&self, input: EventInput) -> Result<i64> {
        self.create_without(input, Vec::new()).await
    }

    /// Creates an event, as a series without the days `exdates`.
    async fn create_without(&self, input: EventInput, exdates: Vec<EventTime>) -> Result<i64> {
        let cal = self.db.read(|c| cdb::get_calendar(c, input.calendar_id))?;
        if cal.read_only {
            return Err(Error::Invalid("This calendar is read-only".into()));
        }
        let mut event = self.event_from_input(&input, None, &cal)?;
        event.exdates = exdates;
        let id =
            crate::sync::calendar::write_create(self, &cal, &event, input.add_conference).await?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![cal.id],
        });
        Ok(id)
    }

    /// Updates an event (or occurrence/series according to `scope`). The times
    /// in `input` are those of the occurrence `recurrence_id`: a whole series
    /// moves as far as they were moved. Without one they are the event's own.
    pub async fn update_event(
        &self,
        event_id: i64,
        recurrence_id: Option<EventTime>,
        scope: EditScope,
        input: EventInput,
    ) -> Result<()> {
        let row = self.db.read(|c| cdb::get_event(c, event_id))?;
        let cal = self.db.read(|c| cdb::get_calendar(c, row.calendar_id))?;
        if cal.read_only {
            return Err(Error::Invalid("This calendar is read-only".into()));
        }
        self.not_of_a_task(&row)?;
        if input.calendar_id != row.calendar_id {
            return self
                .change_calendar(&cal, &row, recurrence_id, scope, input)
                .await;
        }
        if input.add_conference && row.event.conference_url.is_none() {
            // The call first: whoever is told of the change then has its address, too.
            crate::sync::calendar::write_conference(self, &cal, &row).await?;
        }
        crate::sync::calendar::write_update(self, &cal, &row, recurrence_id, scope, &input).await?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![cal.id],
        });
        Ok(())
    }

    /// Moves an event to another calendar: it is created there, then deleted
    /// here. Of a series goes what `scope` says; the rest of it stays.
    async fn change_calendar(
        &self,
        cal: &CalendarRow,
        row: &EventRow,
        rid: Option<EventTime>,
        scope: EditScope,
        mut input: EventInput,
    ) -> Result<()> {
        use crate::sync::calendar::{rest_of_series, whole_series};
        // Microsoft 365 and Exchange keep each occurrence of a series, and not the series.
        let alone = !row.is_recurring && row.event.recurrence_id.is_some();
        let scope = if alone || (row.is_recurring && rid.is_some()) {
            scope
        } else {
            EditScope::All
        };
        let series = match (&rid, scope) {
            (_, EditScope::This) => {
                input.rrule = None;
                None
            }
            _ if alone => {
                return Err(Error::Invalid(
                    "The events of this series can go to another calendar one by one, but not all at once.".into(),
                ));
            }
            (Some(rid), EditScope::Following) => Some(rest_of_series(self, cal, row, rid, &input)?),
            _ if row.is_recurring => Some(whole_series(self, cal, row, rid.as_ref(), &input)?),
            _ => None,
        };
        let mut exdates = Vec::new();
        if let Some(series) = series {
            let tz = self.time_zone();
            input.start = to_ms(&series.start, tz);
            input.end = to_ms(&series.end, tz);
            input.start_date = date_str(&series.start);
            input.end_date = date_str(&series.end);
            input.rrule = series.rrule;
            exdates = series.exdates;
        }
        self.create_without(input, exdates).await?;
        self.delete_event(row.id, rid, scope).await
    }

    /// Moves/resizes an occurrence (drag and drop).
    pub async fn move_event(
        &self,
        event_id: i64,
        recurrence_id: Option<EventTime>,
        scope: EditScope,
        start: i64,
        end: i64,
    ) -> Result<()> {
        let detail = self.event_detail(event_id, recurrence_id.clone())?;
        let tz = self.time_zone();
        let e = &detail.event;
        let input = EventInput {
            calendar_id: detail.calendar.id,
            summary: e.summary.clone(),
            description: e.description.clone(),
            location: e.location.clone(),
            all_day: e.is_all_day(),
            start,
            end,
            start_date: if e.is_all_day() {
                DateTime::from_timestamp_millis(start).map(|d| {
                    d.with_timezone(&tz)
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                })
            } else {
                None
            },
            end_date: if e.is_all_day() {
                DateTime::from_timestamp_millis(end).map(|d| {
                    d.with_timezone(&tz)
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                })
            } else {
                None
            },
            timezone: detail.timezone.clone(),
            rrule: if scope == EditScope::This {
                None
            } else {
                e.rrule.clone()
            },
            attendees: e
                .attendees
                .iter()
                .map(|a| Address::new(a.name.clone(), a.email.clone()))
                .collect(),
            alarms: e.alarms.iter().map(|a| a.minutes_before).collect(),
            color: e.color.clone(),
            transparent: e.transparency == Transparency::Transparent,
            add_conference: false,
        };
        self.update_event(event_id, recurrence_id, scope, input)
            .await
    }

    pub async fn delete_event(
        &self,
        event_id: i64,
        recurrence_id: Option<EventTime>,
        scope: EditScope,
    ) -> Result<()> {
        let row = self.db.read(|c| cdb::get_event(c, event_id))?;
        let cal = self.db.read(|c| cdb::get_calendar(c, row.calendar_id))?;
        if cal.read_only {
            return Err(Error::Invalid("This calendar is read-only".into()));
        }
        self.not_of_a_task(&row)?;
        crate::sync::calendar::write_delete(self, &cal, &row, recurrence_id, scope).await?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![cal.id],
        });
        Ok(())
    }

    /// RSVP to an event in one of the user's calendars.
    pub async fn respond_event(
        &self,
        event_id: i64,
        status: PartStat,
        comment: Option<String>,
    ) -> Result<()> {
        let row = self.db.read(|c| cdb::get_event(c, event_id))?;
        let cal = self.db.read(|c| cdb::get_calendar(c, row.calendar_id))?;
        crate::sync::calendar::write_respond(self, &cal, &row, status, comment.as_deref(), true)
            .await?;
        self.emit(EngineEvent::CalendarChanged {
            calendar_ids: vec![cal.id],
        });
        Ok(())
    }

    /// Fires the reminders due since the last look (on a computer, every
    /// half minute).
    pub(crate) fn check_reminders(&self, now: i64) -> Result<()> {
        self.fire_reminders(now, 7 * 86_400_000).map(drop)
    }

    /// Fires the reminders due since the last look, and returns when the next
    /// one is due, as far as events up to `ahead` milliseconds from now tell.
    fn fire_reminders(&self, now: i64, ahead: i64) -> Result<Option<i64>> {
        let since = (*self.reminded.lock()).min(now);
        let occurrences = self.occurrences_in(since - 86_400_000, now + ahead, true)?;
        // The occurrences of a series share its reminders.
        let mut alarms: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut fired = 0;
        let mut next = None;
        for o in occurrences {
            if o.status == EventStatus::Cancelled || o.my_status == Some(PartStat::Declined) {
                continue;
            }
            // The task is announced when it is due.
            if o.task_id.is_some() {
                continue;
            }
            let alarms = alarms.entry(o.event_id).or_insert_with(|| {
                self.db
                    .read(|c| cdb::get_event(c, o.event_id))
                    .map(|row| row.event.alarms)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|a| a.action != AlarmAction::Email)
                    .map(|a| a.minutes_before)
                    .collect()
            });
            for minutes in alarms {
                let fire = o.start.saturating_sub(minutes.saturating_mul(60_000));
                if fire > now {
                    next = Some(next.map_or(fire, |n: i64| n.min(fire)));
                } else if fire > since && o.start > now - 3_600_000 && fired < MAX_REMINDERS {
                    fired += 1;
                    self.emit(EngineEvent::Reminder {
                        event_id: o.event_id,
                        title: o.title.clone(),
                        start: o.start,
                        location: o.location.clone(),
                    });
                }
            }
        }
        *self.reminded.lock() = now;
        if fired > 0 && self.hosted {
            self.db.write(|tx| misc::kv_set(tx, REMINDED_KEY, &now))?;
        }
        Ok(next)
    }

    /// A hosted engine goes on where the last one stopped: reminders that
    /// came due while the server restarted still go out.
    pub(crate) fn resume_reminders(&self) -> Result<()> {
        let now = now_ms();
        let last: Option<i64> = self.db.read(|c| misc::kv_get(c, REMINDED_KEY))?;
        match last {
            Some(last) => *self.reminded.lock() = last.clamp(now - 3_600_000, now),
            None => self.db.write(|tx| misc::kv_set(tx, REMINDED_KEY, &now))?,
        }
        Ok(())
    }

    /// Remembers up to when reminders went out, for the next one to go on
    /// from ([`Engine::resume_reminders`]).
    pub(crate) fn keep_reminded(&self) -> Result<()> {
        let last = *self.reminded.lock();
        self.db.write(|tx| misc::kv_set(tx, REMINDED_KEY, &last))
    }

    /// Fires the reminders of a hosted engine and returns when the next one is
    /// due, if that is before it looks again anyway ([`LONGEST`]).
    pub(crate) fn hosted_reminders(&self, now: i64) -> Result<Option<i64>> {
        self.fire_reminders(now, REMINDERS_AHEAD + 2 * LONGEST.as_millis() as i64)
    }
}

/// Up to when a hosted engine fired reminders (written when it does, and as
/// it closes).
const REMINDED_KEY: &str = "calendar.reminded";
/// Longest time before an event its reminder may be (four weeks, as with
/// Google).
const REMINDERS_AHEAD: i64 = 28 * 86_400_000;

/// An invitation found in a message.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteInfo {
    pub method: String,
    pub uid: String,
    pub summary: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: Option<String>,
    pub description: Option<String>,
    pub organizer: Option<Address>,
    pub attendees: Vec<Address>,
    pub my_status: Option<PartStat>,
    pub event_id: Option<i64>,
    pub conference_url: Option<String>,
    pub recurring: bool,
    /// Whether a new time can be proposed: for a single event or one
    /// occurrence that someone else organizes and takes proposals for,
    /// through a server that can send them.
    pub can_propose: bool,
}

impl Engine {
    async fn invite_ics(&self, message_id: i64) -> Result<(String, i64)> {
        let message = self.db.read(|c| mail::get_message(c, message_id))?;
        let att = message
            .attachments
            .iter()
            .find(|a| {
                a.mime_type == "text/calendar"
                    || a.mime_type == "application/ics"
                    || a.filename.ends_with(".ics")
            })
            .ok_or_else(|| Error::NotFound("invitation".into()))?;
        let path = self.attachment_file(att.id).await?;
        let bytes = tokio::fs::read(path).await?;
        Ok((
            String::from_utf8_lossy(&bytes).into_owned(),
            message.account_id,
        ))
    }

    /// Parses the invitation carried by a message.
    pub async fn invite_info(&self, message_id: i64) -> Result<InviteInfo> {
        let (ics, _) = self.invite_ics(message_id).await?;
        let itip = envelope_ical::parse_itip(&ics).map_err(|e| Error::Other(e.to_string()))?;
        let event = invited_event(&itip)?;
        let me = self.my_emails()?;
        let existing = self.db.read(|c| cdb::rows_by_uid(c, &event.uid))?;
        let my_status = existing
            .first()
            .map(|r| &r.event)
            .unwrap_or(event)
            .attendees
            .iter()
            .find(|a| me.contains(&a.email.to_lowercase()))
            .map(|a| a.partstat);
        let tz = self.time_zone();
        let start = envelope_ical::to_utc(&event.start, &itip.tz, tz).timestamp_millis();
        let end = envelope_ical::to_utc(&event.end, &itip.tz, tz).timestamp_millis();
        let can_propose = self.takes_proposal(message_id, &itip, event, &existing, &me)?;
        Ok(InviteInfo {
            method: itip
                .method
                .as_ref()
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "REQUEST".into()),
            uid: event.uid.clone(),
            summary: event.summary.clone(),
            start,
            end,
            all_day: event.is_all_day(),
            location: event.location.clone(),
            description: event.description.clone(),
            organizer: event
                .organizer
                .as_ref()
                .map(|o| Address::new(o.name.clone(), o.email.clone())),
            attendees: event
                .attendees
                .iter()
                .map(|a| Address::new(a.name.clone(), a.email.clone()))
                .collect(),
            my_status,
            event_id: existing.first().map(|r| r.id),
            conference_url: event.conference_url.clone(),
            recurring: event.is_recurring(),
            can_propose,
        })
    }

    /// Accepts, declines or tentatively accepts an invitation from a message.
    pub async fn respond_invite(
        &self,
        message_id: i64,
        status: PartStat,
        comment: Option<String>,
    ) -> Result<()> {
        // Exchange answers its own meeting requests (and updates the calendar).
        if crate::sync::ews::calendar::respond_to_request(
            self,
            message_id,
            status,
            comment.as_deref(),
        )
        .await?
        {
            return Ok(());
        }
        let info = self.invite_info(message_id).await?;
        if let Some(event_id) = info.event_id {
            return self.respond_event(event_id, status, comment).await;
        }
        let (ics, account_id) = self.invite_ics(message_id).await?;
        let me = self.my_emails()?;
        let account = self.account_row(account_id)?;
        let itip = envelope_ical::parse_itip(&ics).map_err(|e| Error::Other(e.to_string()))?;
        let my_email = itip
            .events
            .iter()
            .flat_map(|e| e.attendees.iter())
            .find(|a| me.contains(&a.email.to_lowercase()))
            .map(|a| a.email.clone())
            .unwrap_or_else(|| account.email.clone());
        if let Some(organizer) = &info.organizer {
            let reply = envelope_ical::build_reply(&ics, &my_email, status, comment.as_deref())
                .map_err(|e| Error::Other(e.to_string()))?;
            crate::sync::calendar::send_reply(
                self,
                account_id,
                &info.summary,
                &organizer.email,
                status,
                reply,
            )
            .await?;
        }
        if status != PartStat::Declined {
            self.file_invitation(account_id, &itip, &my_email, status)
                .await?;
        }
        Ok(())
    }

    /// Puts an answered invitation on the user's calendar (the default one
    /// of the account it came to, or one of this computer when no account
    /// has calendars), with `my_email`'s answer `status`.
    async fn file_invitation(
        &self,
        account_id: i64,
        itip: &envelope_ical::ItipMessage,
        my_email: &str,
        status: PartStat,
    ) -> Result<()> {
        self.ensure_local_calendar()?;
        let calendars = self.db.read(cdb::list_calendars)?;
        let target = calendars
            .iter()
            .find(|c| c.account_id == Some(account_id) && c.is_default && !c.read_only)
            .or_else(|| {
                calendars
                    .iter()
                    .find(|c| c.account_id == Some(account_id) && !c.read_only)
            })
            .or_else(|| calendars.iter().find(|c| !c.read_only));
        if let Some(cal) = target {
            for mut event in itip.events.clone() {
                for a in event.attendees.iter_mut() {
                    if a.email.eq_ignore_ascii_case(my_email) {
                        a.partstat = status;
                    }
                }
                crate::sync::calendar::write_create(self, cal, &event, false).await?;
            }
            self.emit(EngineEvent::CalendarChanged {
                calendar_ids: vec![cal.id],
            });
        }
        Ok(())
    }
}

/// The event an invitation is about: the event or series (its `VEVENT`
/// without `RECURRENCE-ID`), else the first occurrence it carries.
fn invited_event(itip: &envelope_ical::ItipMessage) -> Result<&Event> {
    itip.events
        .iter()
        .find(|e| e.recurrence_id.is_none())
        .or(itip.events.first())
        .ok_or_else(|| Error::NotFound("event".into()))
}
