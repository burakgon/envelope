//! Calendars and events.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use envelope_ical::{Event, EventTime};

/// Per-calendar sync bookkeeping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CalendarSyncState {
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    /// Graph delta link / Google sync token.
    pub cursor: Option<String>,
    pub last_sync: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct CalendarRow {
    pub id: i64,
    pub account_id: Option<i64>,
    pub kind: String,
    pub remote_id: String,
    pub name: String,
    pub color: String,
    pub read_only: bool,
    pub is_default: bool,
    pub visible: bool,
    pub timezone: Option<String>,
    pub sync_state: CalendarSyncState,
}

fn calendar_from_row(r: &Row<'_>) -> rusqlite::Result<CalendarRow> {
    let state: String = r.get("sync_state")?;
    Ok(CalendarRow {
        id: r.get("id")?,
        account_id: r.get("account_id")?,
        kind: r.get("kind")?,
        remote_id: r.get("remote_id")?,
        name: r.get("name")?,
        color: r.get("color")?,
        read_only: r.get::<_, i64>("read_only")? != 0,
        is_default: r.get::<_, i64>("is_default")? != 0,
        visible: r.get::<_, i64>("visible")? != 0,
        timezone: r.get("timezone")?,
        sync_state: serde_json::from_str(&state).unwrap_or_default(),
    })
}

pub fn list_calendars(c: &Connection) -> Result<Vec<CalendarRow>> {
    let mut st = c.prepare_cached(
        "SELECT c.* FROM calendars c LEFT JOIN accounts a ON a.id = c.account_id
         WHERE c.account_id IS NULL OR a.enabled = 1
         ORDER BY coalesce(a.sort_order, 999), c.account_id, c.is_default DESC, c.sort_order, c.name COLLATE NOCASE",
    )?;
    let rows = st.query_map([], calendar_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn account_calendars(c: &Connection, account_id: i64) -> Result<Vec<CalendarRow>> {
    let mut st =
        c.prepare_cached("SELECT * FROM calendars WHERE account_id = ? ORDER BY sort_order, name")?;
    let rows = st.query_map([account_id], calendar_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_calendar(c: &Connection, id: i64) -> Result<CalendarRow> {
    c.query_row(
        "SELECT * FROM calendars WHERE id = ?",
        [id],
        calendar_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("calendar {id}")))
}

/// Fields of a calendar as reported by the server.
#[derive(Debug, Clone)]
pub struct CalendarUpsert {
    pub remote_id: String,
    pub name: String,
    pub color: String,
    pub read_only: bool,
    pub is_default: bool,
    pub timezone: Option<String>,
    pub sort_order: i64,
    pub visible_default: bool,
}

/// Creates/updates calendars of an account and removes the ones that vanished.
pub fn sync_calendars(
    tx: &Transaction<'_>,
    account_id: i64,
    kind: &str,
    list: &[CalendarUpsert],
) -> Result<Vec<i64>> {
    let mut ids = Vec::new();
    for c in list {
        tx.execute(
            "INSERT INTO calendars (id, account_id, kind, remote_id, name, color, read_only, is_default, timezone, sort_order, visible)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (account_id, remote_id) DO UPDATE SET
               name = excluded.name, read_only = excluded.read_only, is_default = excluded.is_default,
               timezone = excluded.timezone, sort_order = excluded.sort_order, kind = excluded.kind,
               color = CASE WHEN json_extract(calendars.sync_state, '$.colorOverride') = 1 THEN calendars.color ELSE excluded.color END
             WHERE (name, read_only, is_default, timezone, sort_order, kind) IS NOT
                 (excluded.name, excluded.read_only, excluded.is_default, excluded.timezone, excluded.sort_order, excluded.kind)
               OR (color IS NOT excluded.color AND json_extract(calendars.sync_state, '$.colorOverride') IS NOT 1)",
            params![
                super::new_id(tx, "calendars")?,
                account_id,
                kind,
                c.remote_id,
                c.name,
                c.color,
                c.read_only as i64,
                c.is_default as i64,
                c.timezone,
                c.sort_order,
                c.visible_default as i64
            ],
        )?;
        let id: i64 = tx.query_row(
            "SELECT id FROM calendars WHERE account_id = ? AND remote_id = ?",
            params![account_id, c.remote_id],
            |r| r.get(0),
        )?;
        ids.push(id);
    }
    let keep: std::collections::HashSet<&str> = list.iter().map(|c| c.remote_id.as_str()).collect();
    let existing: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, remote_id FROM calendars WHERE account_id = ?")?;
        st.query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (id, remote) in existing {
        if !keep.contains(remote.as_str()) {
            tx.execute("DELETE FROM calendars WHERE id = ?", [id])?;
        }
    }
    Ok(ids)
}

pub fn set_calendar_sync_state(
    tx: &Transaction<'_>,
    id: i64,
    state: &CalendarSyncState,
) -> Result<()> {
    tx.execute(
        "UPDATE calendars SET sync_state = json_patch(sync_state, ?) WHERE id = ?",
        params![serde_json::to_string(state)?, id],
    )?;
    Ok(())
}

/// A stored event row.
#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: i64,
    pub calendar_id: i64,
    pub remote_id: Option<String>,
    pub etag: Option<String>,
    pub uid: String,
    pub recurrence_id: Option<EventTime>,
    pub start_ts: i64,
    pub end_ts: i64,
    pub is_recurring: bool,
    pub event: Event,
    pub raw: Option<String>,
    pub provider_data: Option<serde_json::Value>,
    /// The time of a Google task: its id in links to it.
    pub task: Option<String>,
}

fn event_from_row(r: &Row<'_>) -> rusqlite::Result<EventRow> {
    let data: String = r.get("data")?;
    let rid: Option<String> = r.get("recurrence_id")?;
    let pd: Option<String> = r.get("provider_data")?;
    let event: Event = serde_json::from_str(&data).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(EventRow {
        id: r.get("id")?,
        calendar_id: r.get("calendar_id")?,
        remote_id: r.get("remote_id")?,
        etag: r.get("etag")?,
        uid: r.get("uid")?,
        recurrence_id: rid.and_then(|s| serde_json::from_str(&s).ok()),
        start_ts: r.get("start_ts")?,
        end_ts: r.get("end_ts")?,
        is_recurring: r.get::<_, i64>("is_recurring")? != 0,
        event,
        raw: r.get("raw")?,
        provider_data: pd.and_then(|s| serde_json::from_str(&s).ok()),
        task: r.get("task")?,
    })
}

pub fn get_event(c: &Connection, id: i64) -> Result<EventRow> {
    c.query_row("SELECT * FROM events WHERE id = ?", [id], event_from_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("event {id}")))
}

/// All rows sharing a UID in a calendar (series master + overrides).
pub fn series_rows(c: &Connection, calendar_id: i64, uid: &str) -> Result<Vec<EventRow>> {
    let mut st = c.prepare_cached("SELECT * FROM events WHERE calendar_id = ? AND uid = ? ORDER BY recurrence_id IS NOT NULL, id")?;
    let rows = st.query_map(params![calendar_id, uid], event_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn rows_by_remote(c: &Connection, calendar_id: i64, remote_id: &str) -> Result<Vec<EventRow>> {
    let mut st =
        c.prepare_cached("SELECT * FROM events WHERE calendar_id = ? AND remote_id = ?")?;
    let rows = st.query_map(params![calendar_id, remote_id], event_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Rows whose UID matches in any calendar (invitations).
pub fn rows_by_uid(c: &Connection, uid: &str) -> Result<Vec<EventRow>> {
    let mut st = c.prepare_cached(
        "SELECT * FROM events WHERE calendar_id IN (SELECT id FROM calendars) AND uid = ?
         ORDER BY recurrence_id IS NOT NULL, id",
    )?;
    let rows = st.query_map([uid], event_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether an event with this UID is on one of the person's own calendars
/// (subscribed ones do not count). `alone`: a changed occurrence without its
/// series is enough.
pub fn on_own_calendar(c: &Connection, uid: &str, alone: bool) -> Result<bool> {
    // By calendar, because the index is.
    let mut st = c.prepare_cached(
        "SELECT 1 FROM events
         WHERE calendar_id IN (SELECT id FROM calendars WHERE kind != 'subscription')
           AND uid = ?1 AND (?2 OR recurrence_id IS NULL)
         LIMIT 1",
    )?;
    Ok(st.exists(rusqlite::params![uid, alone])?)
}

/// `(remote_id, etag)` of every resource in a calendar.
pub fn remote_etags(c: &Connection, calendar_id: i64) -> Result<Vec<(String, Option<String>)>> {
    let mut st = c.prepare_cached(
        "SELECT remote_id, max(etag) FROM events WHERE calendar_id = ? AND remote_id IS NOT NULL GROUP BY remote_id",
    )?;
    let rows = st.query_map([calendar_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What names the task in the provider data of an event that is the time of one.
pub const TASK: &str = "task";

/// Data to store for one event.
pub struct EventWrite<'a> {
    pub calendar_id: i64,
    pub remote_id: Option<&'a str>,
    pub etag: Option<&'a str>,
    pub event: &'a Event,
    pub raw: Option<&'a str>,
    pub provider_data: Option<&'a serde_json::Value>,
    pub start_ts: i64,
    pub end_ts: i64,
    pub until_ts: Option<i64>,
    /// The row is a concrete instance even if it has a recurrence id (Graph).
    pub expanded: bool,
}

/// Inserts or replaces the row for (calendar, uid, recurrence-id).
/// Stores an event and returns its id. One that is stored already, just as it is, is left alone:
/// calendars are read again and again, and most of what they say is not new.
pub fn upsert_event(tx: &Transaction<'_>, w: &EventWrite<'_>) -> Result<i64> {
    let rid = w
        .event
        .recurrence_id
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let is_recurring = w.event.is_recurring() && !w.expanded;
    let data = serde_json::to_string(w.event)?;
    let pd = w.provider_data.map(serde_json::to_string).transpose()?;
    let task = w.provider_data.and_then(|d| d[TASK].as_str());
    let existing: Option<(i64, bool)> = tx
        .prepare_cached(
            "SELECT id, remote_id IS ?4 AND etag IS ?5 AND start_ts IS ?6 AND end_ts IS ?7 AND until_ts IS ?8
               AND all_day IS ?9 AND is_recurring IS ?10 AND summary IS ?11 AND data IS ?12 AND raw IS ?13
               AND provider_data IS ?14 AND local_state IS 0
             FROM events WHERE calendar_id = ?1 AND uid = ?2 AND recurrence_id IS ?3",
        )?
        .query_row(
            params![
                w.calendar_id,
                w.event.uid,
                rid,
                w.remote_id,
                w.etag,
                w.start_ts,
                w.end_ts,
                w.until_ts,
                w.event.is_all_day() as i64,
                is_recurring as i64,
                w.event.summary,
                data,
                w.raw,
                pd
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match existing {
        Some((id, true)) => Ok(id),
        Some((id, false)) => {
            tx.execute(
                "UPDATE events SET remote_id = ?, etag = ?, start_ts = ?, end_ts = ?, until_ts = ?, all_day = ?,
                   is_recurring = ?, summary = ?, data = ?, raw = ?, provider_data = ?, task = ?, local_state = 0
                 WHERE id = ?",
                params![
                    w.remote_id,
                    w.etag,
                    w.start_ts,
                    w.end_ts,
                    w.until_ts,
                    w.event.is_all_day() as i64,
                    is_recurring as i64,
                    w.event.summary,
                    data,
                    w.raw,
                    pd,
                    task,
                    id
                ],
            )?;
            Ok(id)
        }
        None => {
            let id = super::new_id(tx, "events")?;
            tx.execute(
                "INSERT INTO events (id, calendar_id, remote_id, etag, uid, recurrence_id, start_ts, end_ts, until_ts, all_day,
                   is_recurring, summary, data, raw, provider_data, task)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    w.calendar_id,
                    w.remote_id,
                    w.etag,
                    w.event.uid,
                    rid,
                    w.start_ts,
                    w.end_ts,
                    w.until_ts,
                    w.event.is_all_day() as i64,
                    is_recurring as i64,
                    w.event.summary,
                    data,
                    w.raw,
                    pd,
                    task
                ],
            )?;
            Ok(id)
        }
    }
}

pub fn delete_by_remote(tx: &Transaction<'_>, calendar_id: i64, remote_id: &str) -> Result<usize> {
    super::use_reserve(tx)?;
    Ok(tx.execute(
        "DELETE FROM events WHERE calendar_id = ? AND remote_id = ?",
        params![calendar_id, remote_id],
    )?)
}

pub fn delete_event_row(tx: &Transaction<'_>, id: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute("DELETE FROM events WHERE id = ?", [id])?;
    Ok(())
}

/// Removes the rows of a calendar (with `remote_id`: of one object in it) that were not stored
/// again just now; `kept` are those that were. Storing first and removing after, an event keeps
/// its id, which an open window or an agent may hold.
pub fn keep_events(
    tx: &Transaction<'_>,
    calendar_id: i64,
    remote_id: Option<&str>,
    kept: &HashSet<i64>,
) -> Result<()> {
    let ids = {
        let mut st = tx.prepare_cached(
            "SELECT id FROM events WHERE calendar_id = ?1 AND (?2 IS NULL OR remote_id = ?2)",
        )?;
        let rows = st.query_map(params![calendar_id, remote_id], |r| r.get::<_, i64>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for id in ids.into_iter().filter(|id| !kept.contains(id)) {
        delete_event_row(tx, id)?;
    }
    Ok(())
}

/// The first stored occurrence of a Microsoft 365 series, by the id of the series there.
pub fn first_of_series(c: &Connection, calendar_id: i64, series: &str) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT id FROM events WHERE calendar_id = ? AND json_extract(provider_data, '$.seriesMasterId') = ?
         ORDER BY start_ts, id LIMIT 1",
        params![calendar_id, series],
        |r| r.get(0),
    )
    .optional()?)
}

/// Whether calendars of this kind store concrete occurrences (Microsoft
/// Graph and Exchange calendar views) instead of series masters plus
/// overrides: their rows with a recurrence id stand on their own.
pub fn stores_instances(kind: &str) -> bool {
    matches!(kind, "graph" | "ews")
}

/// The most that the events of one calendar for a time range may take up, by
/// what is stored of them: tens of thousands of events. Somebody else may
/// write in a calendar, and could put millions there.
const MAX_RANGE: usize = 32 << 20;

/// Candidate rows of a calendar for a time range: concrete events overlapping
/// it, recurring masters that may produce occurrences in it, and their
/// overrides. All without the source they came from.
pub fn range_rows(
    c: &Connection,
    calendar: &CalendarRow,
    from: i64,
    to: i64,
) -> Result<Vec<EventRow>> {
    let mut st = c.prepare_cached(
        "SELECT e.id, e.calendar_id, e.remote_id, e.etag, e.uid, e.recurrence_id, e.start_ts, e.end_ts,
                e.is_recurring, e.data, NULL AS raw, e.provider_data, e.task
         FROM events e
         WHERE e.calendar_id = ?1 AND e.local_state != 3 AND (
           (e.is_recurring = 0 AND (e.recurrence_id IS NULL OR ?4) AND e.start_ts < ?3 AND e.end_ts > ?2)
           OR (e.is_recurring = 1 AND e.start_ts < ?3 AND (e.until_ts IS NULL OR e.until_ts > ?2))
           OR (e.recurrence_id IS NOT NULL AND NOT ?4 AND EXISTS (
                SELECT 1 FROM events m WHERE m.calendar_id = e.calendar_id AND m.uid = e.uid AND m.is_recurring = 1
                  AND m.start_ts < ?3 AND (m.until_ts IS NULL OR m.until_ts > ?2)))
         )",
    )?;
    let instances = stores_instances(&calendar.kind);
    let mut found = st.query(params![calendar.id, from, to, instances])?;
    let mut rows = Vec::new();
    let mut room = MAX_RANGE;
    while let Some(row) = found.next()? {
        let stored = row.get_ref("data")?.as_bytes().map_or(0, <[u8]>::len);
        let Some(left) = room.checked_sub(1000 + stored) else {
            tracing::warn!(calendar = calendar.id, "calendar: too many events at once");
            break;
        };
        room = left;
        rows.extend(event_from_row(row).ok());
    }
    Ok(rows)
}

/// Rows with alarms that may fire soon (for reminders).
pub fn calendar_count(c: &Connection) -> Result<i64> {
    Ok(c.query_row("SELECT count(*) FROM calendars", [], |r| r.get(0))?)
}

pub fn writable_calendar_count(c: &Connection) -> Result<i64> {
    Ok(c.query_row(
        "SELECT count(*) FROM calendars WHERE read_only = 0",
        [],
        |r| r.get(0),
    )?)
}

/// A read-only calendar fed from an iCalendar URL.
pub fn create_subscription(
    tx: &Transaction<'_>,
    url: &str,
    name: &str,
    color: &str,
) -> Result<i64> {
    let id = super::new_id(tx, "calendars")?;
    tx.execute(
        "INSERT INTO calendars (id, account_id, kind, remote_id, name, color, read_only, is_default)
         VALUES (?, NULL, 'subscription', ?, ?, ?, 1, 0)",
        params![id, url, name, color],
    )?;
    Ok(id)
}

/// Removes a calendar with its events.
pub fn delete_calendar(tx: &Transaction<'_>, id: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute("DELETE FROM events WHERE calendar_id = ?", [id])?;
    tx.execute("DELETE FROM calendars WHERE id = ?", [id])?;
    Ok(())
}

pub fn create_local_calendar(tx: &Transaction<'_>, name: &str, color: &str) -> Result<i64> {
    let remote = format!("local-{}", uuid::Uuid::new_v4());
    let id = super::new_id(tx, "calendars")?;
    tx.execute(
        "INSERT INTO calendars (id, account_id, kind, remote_id, name, color, is_default) VALUES (?, NULL, 'local', ?, ?, ?, 1)",
        params![id, remote, name, color],
    )?;
    Ok(id)
}
