//! The time of tasks whose service keeps the day only.
//!
//! Google's, Microsoft's and Exchange's interfaces for programs tell the day a task is due and
//! take no more. A time given in Envelope is therefore kept here, next to the day the service
//! has, and goes along when that changes ([`keep_time`]).
//!
//! Google's own apps have times, and one kind of them can be read: a task that takes up time in
//! the calendar, from one time to another, is an event there too, its block, which names the task
//! (`events.task`, `tasks.web_id`). [`follow`] gives such tasks the time of their block.

use std::collections::HashMap;

use chrono::NaiveDate;
use chrono_tz::Tz;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::now_ms;
use super::tasks::{RemoteTask, SYNCED, TaskRow, get_task};
use crate::error::Result;
use crate::tasks::day_in;

/// The time Google's calendar has for a task, as last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub at: i64,
    pub minutes: i64,
}

impl Block {
    fn of(start: i64, end: i64) -> Block {
        Block {
            at: start,
            minutes: (end - start) / 60_000,
        }
    }
}

/// When a task is due.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Due {
    /// `YYYY-MM-DD`, local.
    pub day: Option<String>,
    pub at: Option<i64>,
    /// The day the service has, where `at` is on another one in the present time zone.
    pub there: Option<String>,
}

/// When a task is due now that its service, which keeps the day only, has it on `day`: at the
/// time known here, on that day.
pub(super) fn keep_time(row: &TaskRow, day: Option<&str>, zone: Tz) -> Due {
    let Some(day) = day else {
        return Due::default();
    };
    let Some(at) = row.due_at else {
        return Due {
            day: Some(day.to_owned()),
            ..Due::default()
        };
    };
    // A block says by itself when it moves.
    let of_block = row.block.is_some_and(|b| b.at == at);
    if of_block || row.service_day() == Some(day) {
        return Due {
            there: (row.due_date.as_deref() != Some(day)).then(|| day.to_owned()),
            day: row.due_date.clone(),
            at: Some(at),
        };
    }
    Due {
        day: Some(day.to_owned()),
        at: same_time(at, day, zone),
        there: None,
    }
}

/// The time of day of `at` on another day.
fn same_time(at: i64, day: &str, zone: Tz) -> Option<i64> {
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let time = chrono::DateTime::from_timestamp_millis(at)?
        .with_timezone(&zone)
        .time();
    let local = envelope_ical::EventTime::Floating {
        local: day.and_time(time),
    };
    Some(crate::calendar::to_ms(&local, zone))
}

/// Gives `id`, a task that is new at its service, the time that the one before it was given here.
///
/// Google makes a new task for each time a repeating one is due, and does not say that they belong
/// together: the one before has the same title and notes, and is done or its day has come.
pub(super) fn carry_time(tx: &Transaction<'_>, id: i64, zone: Tz) -> Result<()> {
    let new = get_task(tx, id)?;
    let Some(day) = new.due_date.as_deref().filter(|_| new.due_at.is_none()) else {
        return Ok(());
    };
    let today = day_in(now_ms(), zone);
    let before: Option<(i64, Option<i64>)> = tx
        .query_row(
            "SELECT due_at, minutes FROM tasks
             WHERE list_id = ?1 AND id != ?2 AND title = ?3 AND notes = ?4 AND parent_uid IS ?5
               AND due_at IS NOT NULL AND block IS NULL AND due_date < ?6
               AND (completed_at IS NOT NULL OR due_date <= ?7)
             ORDER BY due_date DESC, id DESC LIMIT 1",
            params![
                new.list_id,
                id,
                new.title,
                new.notes,
                new.parent_uid,
                day,
                today
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((at, minutes)) = before
        && new.completed_at.is_none()
    {
        tx.execute(
            "UPDATE tasks SET due_at = ?, minutes = ?, notified = 0 WHERE id = ?",
            params![same_time(at, day, zone), minutes, id],
        )?;
    }
    Ok(())
}

/// Tasks of an account with a block, or that had one: the block as last seen, and as it is.
/// Those changed here wait until their service has heard of it.
fn blocks(c: &Connection, account_id: i64) -> Result<Vec<(i64, Option<Block>, Option<Block>)>> {
    let mut st = c.prepare_cached(
        "SELECT t.id, t.block, b.start_ts, b.end_ts
         FROM tasks t JOIN task_lists l ON l.id = t.list_id
         LEFT JOIN (
             SELECT e.task, min(e.start_ts) AS start_ts, e.end_ts
             FROM events e JOIN calendars c ON c.id = e.calendar_id
             WHERE e.task IS NOT NULL AND c.account_id = ?1 GROUP BY e.task
         ) b ON b.task = t.web_id
         WHERE l.account_id = ?1 AND t.web_id IS NOT NULL AND t.local_state = ?2
           AND (b.task IS NOT NULL OR t.block IS NOT NULL)",
    )?;
    let rows = st.query_map([account_id, SYNCED], |r| {
        let seen: Option<String> = r.get(1)?;
        let start: Option<i64> = r.get(2)?;
        let end: Option<i64> = r.get(3)?;
        Ok((
            r.get(0)?,
            seen.and_then(|b| serde_json::from_str(&b).ok()),
            start.zip(end).map(|(start, end)| Block::of(start, end)),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether [`follow`] has something to do.
pub fn anything_new(c: &Connection, account_id: i64) -> Result<bool> {
    let all = blocks(c, account_id)?;
    Ok(all.iter().any(|(_, seen, found)| seen != found))
}

/// What [`follow`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Followed {
    /// How many tasks have the time of a block now, and how many lost theirs.
    pub timed: usize,
    pub cleared: usize,
    /// Lists with tasks that are due at another time now.
    pub lists: Vec<i64>,
    /// Calendars with events that turned out to be the time of a task.
    pub calendars: Vec<i64>,
}

/// Gives the tasks of a Google account the times of their blocks in the
/// calendar, where those are not as they were at the last look.
pub fn follow(tx: &Transaction<'_>, account_id: i64, zone: Tz) -> Result<Followed> {
    let mut changed = Followed::default();
    for (id, seen, found) in blocks(tx, account_id)? {
        if seen == found {
            continue;
        }
        let row = get_task(tx, id)?;
        let there = row.service_day().map(str::to_owned);
        set_block(tx, id, found.as_ref())?;
        let (due, minutes) = match (found, seen) {
            (Some(found), _) => {
                let day = day_in(found.at, zone);
                let due = Due {
                    there: there.filter(|there| *there != day),
                    day: Some(day),
                    at: Some(found.at),
                };
                (due, Some(found.minutes))
            }
            // The time went with the block, unless another one was given here.
            (None, Some(seen)) if row.due_at == Some(seen.at) => {
                let due = Due {
                    day: there,
                    ..Due::default()
                };
                (due, None)
            }
            (None, _) => continue,
        };
        tx.execute(
            "UPDATE tasks SET notified = CASE WHEN due_at IS ?2 THEN notified ELSE 0 END,
               due_date = ?1, due_at = ?2, day_there = ?3, minutes = ?4 WHERE id = ?5",
            params![due.day, due.at, due.there, minutes, id],
        )?;
        match found {
            Some(_) => changed.timed += 1,
            None => changed.cleared += 1,
        }
        changed.lists.push(row.list_id);
        if seen.is_none()
            && let Some(web_id) = &row.web_id
            && let Some(event) = event_of(tx, account_id, web_id)?
        {
            changed.calendars.push(event.calendar_id);
        }
    }
    for ids in [&mut changed.lists, &mut changed.calendars] {
        ids.sort_unstable();
        ids.dedup();
    }
    Ok(changed)
}

/// Notes the block of a task as it is in the calendar.
pub fn set_block(tx: &Transaction<'_>, id: i64, block: Option<&Block>) -> Result<()> {
    let block = block.map(serde_json::to_string).transpose()?;
    tx.execute(
        "UPDATE tasks SET block = ? WHERE id = ?",
        params![block, id],
    )?;
    Ok(())
}

/// A block in the calendar of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEvent {
    pub calendar_id: i64,
    /// The calendar's id at Google, and the event's.
    pub calendar: String,
    pub event: String,
}

/// The event that holds the time of a task.
pub fn event_of(c: &Connection, account_id: i64, web_id: &str) -> Result<Option<BlockEvent>> {
    Ok(c.query_row(
        "SELECT c.id, c.remote_id, e.remote_id FROM events e JOIN calendars c ON c.id = e.calendar_id
         WHERE e.task = ? AND c.account_id = ? AND e.remote_id IS NOT NULL
         ORDER BY e.start_ts LIMIT 1",
        params![web_id, account_id],
        |r| {
            Ok(BlockEvent {
                calendar_id: r.get(0)?,
                calendar: r.get(1)?,
                event: r.get(2)?,
            })
        },
    )
    .optional()?)
}

/// The tasks here whose times the events of a calendar are, by the ids in
/// links to them.
pub fn tasks_of(
    c: &Connection,
    calendar_id: i64,
    web_ids: &[&str],
) -> Result<HashMap<String, i64>> {
    let mut st = c.prepare_cached(
        "SELECT t.id FROM tasks t JOIN task_lists l ON l.id = t.list_id
         JOIN calendars c ON c.account_id = l.account_id
         WHERE t.web_id = ? AND c.id = ? ORDER BY t.local_state = 3, t.id LIMIT 1",
    )?;
    let mut found = HashMap::new();
    for web_id in web_ids {
        let task = st
            .query_row(params![web_id, calendar_id], |r| r.get(0))
            .optional()?;
        found.extend(task.map(|task| ((*web_id).to_owned(), task)));
    }
    Ok(found)
}

/// Whether an account's calendar has the times of tasks that are not here.
pub fn any_without_task(c: &Connection, account_id: i64) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM events e JOIN calendars c ON c.id = e.calendar_id
             WHERE e.task IS NOT NULL AND c.account_id = ?1 AND NOT EXISTS (
                 SELECT 1 FROM tasks t JOIN task_lists l ON l.id = t.list_id
                 WHERE t.web_id = e.task AND l.account_id = ?1))",
        [account_id],
        |r| r.get(0),
    )?)
}

/// Removes the block of a task that was deleted from here: Google does the same.
pub fn delete_events(tx: &Transaction<'_>, account_id: i64, web_id: &str) -> Result<usize> {
    super::use_reserve(tx)?;
    Ok(tx.execute(
        "DELETE FROM events WHERE task = ? AND calendar_id IN (SELECT id FROM calendars WHERE account_id = ?)",
        params![web_id, account_id],
    )?)
}

/// Fills in what a database from before blocks were known does not say: the ids that name Google's
/// tasks in links. Calendars with something that looks like a block are read again as a whole, as
/// only Google can tell what it is.
pub(crate) fn fill(tx: &Transaction<'_>) -> Result<()> {
    let tasks: Vec<(i64, String)> = {
        let mut st = tx.prepare(
            "SELECT t.id, t.data FROM tasks t JOIN task_lists l ON l.id = t.list_id
             WHERE l.kind = 'google' AND t.data IS NOT NULL",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, data) in tasks {
        let task = serde_json::from_str::<envelope_google::GoogleTask>(&data).ok();
        if let Some(web_id) = task.as_ref().and_then(|t| t.web_id()) {
            tx.execute(
                "UPDATE tasks SET web_id = ? WHERE id = ?",
                params![web_id, id],
            )?;
        }
    }
    tx.execute(
        "UPDATE calendars SET sync_state = '{}' WHERE kind = 'google' AND id IN (
             SELECT calendar_id FROM events WHERE data LIKE '%tasks.google.com/task/%')",
        [],
    )?;
    Ok(())
}

impl TaskRow {
    /// The day its service has, or is to have.
    pub fn service_day(&self) -> Option<&str> {
        self.day_there.as_deref().or(self.due_date.as_deref())
    }
}

impl RemoteTask {
    /// When the task is due, given what is known of it here.
    pub(super) fn due(&self, row: Option<&TaskRow>, zone: Tz) -> Due {
        match row {
            Some(row) if self.only_days => keep_time(row, self.due_date.as_deref(), zone),
            _ => Due {
                day: self.due_date.clone(),
                at: self.due_at,
                there: None,
            },
        }
    }
}
