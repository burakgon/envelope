//! Task lists and tasks.
//!
//! A task row keeps the task as last edited here (the columns Envelope
//! shows and edits), the server copy those started from (`data`: a VTODO,
//! a Google or Graph task as JSON, …) and a `local_state` saying whether it
//! still has to be written to the server. Sync never overwrites rows with
//! local changes; the push step reconciles them with the server copy.

use std::collections::{HashMap, HashSet};

use chrono_tz::Tz;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::db::blocks::{self, Block};
use crate::db::now_ms;
use crate::error::{Error, Result};
use crate::tasks::{LOCAL_LIST_NAME, TaskListKind, TaskSource, day_in};

/// `local_state`: in sync with the server (or a list on this computer).
pub const SYNCED: i64 = 0;
/// `local_state`: created here, not on the server yet.
pub const CREATED: i64 = 1;
/// `local_state`: changed here, not written to the server yet.
pub const MODIFIED: i64 = 2;
/// `local_state`: deleted here, still on the server.
pub const DELETED: i64 = 3;

/// Distance between the positions of tasks added at the end, which leaves
/// room to move tasks between others without renumbering them.
pub const POSITION_STEP: i64 = 1024;

/// How long before a create whose answer got lost the server may have made
/// the task, by its clock: the request took its time, and clocks differ.
pub const UNANSWERED_SLACK_MS: i64 = 10 * 60_000;

/// Color of lists on this computer.
const LOCAL_COLOR: &str = "#3e72d8";

/// Per-list sync bookkeeping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListSyncState {
    /// CalDAV `getctag`.
    pub ctag: Option<String>,
    /// CalDAV sync token.
    pub sync_token: Option<String>,
    /// What else a service needs to pull only what changed (a delta link,
    /// the time of the last pull, …).
    pub cursor: Option<serde_json::Value>,
    pub last_sync: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ListRow {
    pub id: i64,
    pub account_id: Option<i64>,
    pub kind: TaskListKind,
    pub remote_id: String,
    pub name: String,
    /// `#rrggbb`: the server's color, else the account's.
    pub color: String,
    pub read_only: bool,
    pub is_default: bool,
    pub sort_order: i64,
    pub sync_state: ListSyncState,
}

const LIST_COLUMNS: &str = "l.id, l.account_id, l.kind, l.remote_id, l.name,
    coalesce(nullif(l.color, ''), a.color, '#3e72d8') AS shown_color, l.read_only, l.is_default,
    l.sort_order, l.sync_state";

/// The order lists are shown in: this computer's first (its default list
/// on top), then by account, each account's default list first.
const LIST_ORDER: &str = "l.account_id IS NOT NULL, a.sort_order, l.account_id, l.is_default DESC,
    l.sort_order, l.name COLLATE NOCASE, l.id";

fn list_from_row(r: &Row<'_>) -> rusqlite::Result<ListRow> {
    let kind: String = r.get("kind")?;
    let state: String = r.get("sync_state")?;
    Ok(ListRow {
        id: r.get("id")?,
        account_id: r.get("account_id")?,
        kind: TaskListKind::parse(&kind).unwrap_or(TaskListKind::Local),
        remote_id: r.get("remote_id")?,
        name: r.get("name")?,
        color: r.get("shown_color")?,
        read_only: r.get::<_, i64>("read_only")? != 0,
        is_default: r.get::<_, i64>("is_default")? != 0,
        sort_order: r.get("sort_order")?,
        sync_state: serde_json::from_str(&state).unwrap_or_default(),
    })
}

/// Lists of this computer and of enabled accounts, in display order.
pub fn list_lists(c: &Connection) -> Result<Vec<ListRow>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {LIST_COLUMNS} FROM task_lists l LEFT JOIN accounts a ON a.id = l.account_id
         WHERE l.account_id IS NULL OR a.enabled = 1 ORDER BY {LIST_ORDER}"
    ))?;
    let rows = st.query_map([], list_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn account_lists(c: &Connection, account_id: i64) -> Result<Vec<ListRow>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {LIST_COLUMNS} FROM task_lists l LEFT JOIN accounts a ON a.id = l.account_id
         WHERE l.account_id = ? ORDER BY l.is_default DESC, l.sort_order, l.id"
    ))?;
    let rows = st.query_map([account_id], list_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_list(c: &Connection, id: i64) -> Result<ListRow> {
    c.query_row(
        &format!(
            "SELECT {LIST_COLUMNS} FROM task_lists l LEFT JOIN accounts a ON a.id = l.account_id
             WHERE l.id = ?"
        ),
        [id],
        list_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("task list {id}")))
}

/// The default list on this computer, if it exists.
pub fn local_default_list(c: &Connection) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT id FROM task_lists WHERE account_id IS NULL AND kind = 'local' AND is_default = 1
         ORDER BY id LIMIT 1",
        [],
        |r| r.get(0),
    )
    .optional()?)
}

pub fn create_local_list(tx: &Transaction<'_>, name: &str, is_default: bool) -> Result<i64> {
    let order: i64 = tx.query_row(
        "SELECT coalesce(max(sort_order), 0) + 1 FROM task_lists WHERE account_id IS NULL",
        [],
        |r| r.get(0),
    )?;
    let id = super::new_id(tx, "task_lists")?;
    tx.execute(
        "INSERT INTO task_lists (id, account_id, kind, remote_id, name, color, is_default, sort_order)
         VALUES (?, NULL, 'local', ?, ?, ?, ?, ?)",
        params![
            id,
            format!("local-{}", uuid::Uuid::new_v4()),
            name,
            LOCAL_COLOR,
            is_default as i64,
            if is_default { 0 } else { order }
        ],
    )?;
    Ok(id)
}

/// A list as reported by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListUpsert {
    pub remote_id: String,
    pub name: String,
    /// `#rrggbb`, when the server keeps one.
    pub color: Option<String>,
    pub read_only: bool,
    pub is_default: bool,
    pub sort_order: i64,
}

/// Creates/updates the lists of an account and removes the ones that
/// vanished, with their tasks; tasks the server never heard about stay, in
/// the list on this computer. Returns the ids of lists that were added,
/// changed or removed.
pub fn sync_lists(
    tx: &Transaction<'_>,
    account_id: i64,
    kind: TaskListKind,
    lists: &[ListUpsert],
) -> Result<Vec<i64>> {
    let mut changed = Vec::new();
    let existing: HashMap<String, (i64, String, String, bool, bool)> = {
        let mut st = tx.prepare(
            "SELECT remote_id, id, name, color, read_only, is_default FROM task_lists WHERE account_id = ?",
        )?;
        st.query_map([account_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                    r.get::<_, i64>(5)? != 0,
                ),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    for list in lists {
        let color = list.color.clone().unwrap_or_default();
        match existing.get(&list.remote_id) {
            Some((id, name, old_color, read_only, is_default)) => {
                if *name != list.name
                    || *old_color != color
                    || *read_only != list.read_only
                    || *is_default != list.is_default
                {
                    changed.push(*id);
                }
                tx.execute(
                    "UPDATE task_lists SET name = ?1, color = ?2, read_only = ?3, is_default = ?4, sort_order = ?5,
                       kind = ?6
                     WHERE id = ?7
                       AND (name, color, read_only, is_default, sort_order, kind) IS NOT (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        list.name,
                        color,
                        list.read_only as i64,
                        list.is_default as i64,
                        list.sort_order,
                        kind.as_str(),
                        id
                    ],
                )?;
            }
            None => changed.push(insert_list(tx, account_id, kind, list)?),
        }
    }
    let keep: HashSet<&str> = lists.iter().map(|l| l.remote_id.as_str()).collect();
    for (remote, (id, ..)) in &existing {
        if !keep.contains(remote.as_str()) {
            keep_unsynced(tx, *id)?;
            tx.execute("DELETE FROM task_lists WHERE id = ?", [id])?;
            changed.push(*id);
        }
    }
    Ok(changed)
}

/// Moves the tasks of a list that are about to go with it (the server
/// deleted it) but were created or changed here without the server hearing
/// about it to the list on this computer, with their subtasks, so that
/// nothing the user wrote is lost.
fn keep_unsynced(tx: &Transaction<'_>, list_id: i64) -> Result<()> {
    let unsynced: Vec<i64> = {
        let mut st = tx.prepare(
            "SELECT id FROM tasks WHERE list_id = ? AND local_state IN (?, ?)
             ORDER BY parent_id IS NOT NULL, position, id",
        )?;
        st.query_map(params![list_id, CREATED, MODIFIED], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    if unsynced.is_empty() {
        return Ok(());
    }
    let local = match local_default_list(tx)? {
        Some(id) => id,
        None => create_local_list(tx, LOCAL_LIST_NAME, true)?,
    };
    for id in unsynced {
        // A subtask may have moved with its task already.
        let still_there: bool = tx.query_row(
            "SELECT list_id = ? FROM tasks WHERE id = ?",
            [list_id, id],
            |r| r.get(0),
        )?;
        if still_there {
            move_to_local(tx, id, local)?;
        }
    }
    Ok(())
}

/// Adds one list of an account (one just created on the server). Returns
/// its id; a list already known by its remote id is updated instead.
pub fn insert_list(
    tx: &Transaction<'_>,
    account_id: i64,
    kind: TaskListKind,
    list: &ListUpsert,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO task_lists (id, account_id, kind, remote_id, name, color, read_only, is_default, sort_order)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (account_id, remote_id) DO UPDATE SET name = excluded.name, color = excluded.color,
           read_only = excluded.read_only",
        params![
            super::new_id(tx, "task_lists")?,
            account_id,
            kind.as_str(),
            list.remote_id,
            list.name,
            list.color.clone().unwrap_or_default(),
            list.read_only as i64,
            list.is_default as i64,
            list.sort_order
        ],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM task_lists WHERE account_id = ? AND remote_id = ?",
        params![account_id, list.remote_id],
        |r| r.get(0),
    )?)
}

pub fn rename_list(tx: &Transaction<'_>, id: i64, name: &str) -> Result<()> {
    tx.execute(
        "UPDATE task_lists SET name = ? WHERE id = ?",
        params![name, id],
    )?;
    Ok(())
}

/// Deletes a list with its tasks.
pub fn delete_list(tx: &Transaction<'_>, id: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute("DELETE FROM task_lists WHERE id = ?", [id])?;
    Ok(())
}

pub fn set_list_sync_state(tx: &Transaction<'_>, id: i64, state: &ListSyncState) -> Result<()> {
    tx.execute(
        "UPDATE task_lists SET sync_state = ? WHERE id = ?",
        params![serde_json::to_string(state)?, id],
    )?;
    Ok(())
}

/// How many tasks a list has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListCounts {
    /// Not completed yet (subtasks included).
    pub open: i64,
    /// Completed top-level tasks: what clearing the completed tasks deletes.
    pub completed: i64,
}

/// The counts of every list that has tasks.
pub fn list_counts(c: &Connection) -> Result<HashMap<i64, ListCounts>> {
    let mut st = c.prepare_cached(
        "SELECT list_id, sum(completed_at IS NULL),
           sum(completed_at IS NOT NULL AND parent_id IS NULL)
         FROM tasks WHERE local_state != 3 GROUP BY list_id",
    )?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get(0)?,
            ListCounts {
                open: r.get(1)?,
                completed: r.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ---------------------------------------------------------------------------
// Task rows

/// What Envelope shows and edits of a task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFields {
    pub title: String,
    pub notes: String,
    /// `YYYY-MM-DD`, local.
    pub due_date: Option<String>,
    pub due_at: Option<i64>,
    /// How long it takes, from `due_at` on.
    pub minutes: Option<i64>,
    pub completed_at: Option<i64>,
    pub important: bool,
    pub parent_id: Option<i64>,
    /// The parent's `uid`, which links the two on the server.
    pub parent_uid: Option<String>,
    /// Order among the tasks with the same parent (lower first).
    pub position: i64,
}

/// A stored task.
#[derive(Debug, Clone)]
pub struct TaskRow {
    pub id: i64,
    pub list_id: i64,
    pub parent_id: Option<i64>,
    pub parent_uid: Option<String>,
    pub uid: String,
    pub remote_id: Option<String>,
    pub etag: Option<String>,
    pub title: String,
    pub notes: String,
    pub due_date: Option<String>,
    pub due_at: Option<i64>,
    /// How long it takes, from `due_at` on.
    pub minutes: Option<i64>,
    /// The day its service has, where that keeps no times and `due_at` is on
    /// another day in the present time zone ([`TaskRow::service_day`]).
    pub day_there: Option<String>,
    /// A Google task's id in links to it.
    pub web_id: Option<String>,
    /// Its time in Google's calendar, as last seen.
    pub block: Option<Block>,
    pub completed_at: Option<i64>,
    pub important: bool,
    pub position: i64,
    pub source: Option<TaskSource>,
    /// The server copy local changes started from.
    pub data: Option<String>,
    pub repeats: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub local_state: i64,
    pub version: i64,
    pub push_attempts: i64,
    /// When it may be uploaded next (a retry, or a deletion that can still be
    /// undone).
    pub push_after: i64,
    pub push_error: Option<String>,
    /// Deleted with `task_delete`: the state undoing it brings back…
    pub deleted_state: Option<i64>,
    /// …and the task whose deletion took it along (itself, or its parent).
    pub deleted_with: Option<i64>,
    /// When a create of it got no answer: it may be on the server already.
    pub sent_at: Option<i64>,
    /// Subtasks (not deleted), and how many of them are done.
    pub subtask_count: i64,
    pub subtasks_done: i64,
}

impl TaskRow {
    pub fn fields(&self) -> TaskFields {
        TaskFields {
            title: self.title.clone(),
            notes: self.notes.clone(),
            due_date: self.due_date.clone(),
            due_at: self.due_at,
            minutes: self.minutes,
            completed_at: self.completed_at,
            important: self.important,
            parent_id: self.parent_id,
            parent_uid: self.parent_uid.clone(),
            position: self.position,
        }
    }
}

const TASK_COLUMNS: &str = "t.*,
    (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id AND c.local_state != 3) AS subtask_count,
    (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id AND c.local_state != 3
       AND c.completed_at IS NOT NULL) AS subtasks_done";

/// Tasks of visible lists.
const TASK_FROM: &str = "FROM tasks t JOIN task_lists l ON l.id = t.list_id
    LEFT JOIN accounts a ON a.id = l.account_id";

/// Tasks shown: not deleted, in lists of this computer or enabled accounts.
const VISIBLE: &str = "t.local_state != 3 AND (l.account_id IS NULL OR a.enabled = 1)";

/// Earliest due first: by day, then time, tasks without a time last within
/// a day; important tasks first among equals.
const BY_DUE: &str = "t.due_date, t.due_at IS NULL, t.due_at, t.important DESC, t.position, t.id";

fn task_from_row(r: &Row<'_>) -> rusqlite::Result<TaskRow> {
    let source: Option<String> = r.get("source")?;
    let block: Option<String> = r.get("block")?;
    Ok(TaskRow {
        id: r.get("id")?,
        list_id: r.get("list_id")?,
        parent_id: r.get("parent_id")?,
        parent_uid: r.get("parent_uid")?,
        uid: r.get("uid")?,
        remote_id: r.get("remote_id")?,
        etag: r.get("etag")?,
        title: r.get("title")?,
        notes: r.get("notes")?,
        due_date: r.get("due_date")?,
        due_at: r.get("due_at")?,
        minutes: r.get("minutes")?,
        day_there: r.get("day_there")?,
        web_id: r.get("web_id")?,
        block: block.and_then(|b| serde_json::from_str(&b).ok()),
        completed_at: r.get("completed_at")?,
        important: r.get::<_, i64>("important")? != 0,
        position: r.get("position")?,
        source: source.and_then(|s| serde_json::from_str(&s).ok()),
        data: r.get("data")?,
        repeats: r.get::<_, i64>("repeats")? != 0,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        local_state: r.get("local_state")?,
        version: r.get("version")?,
        push_attempts: r.get("push_attempts")?,
        push_after: r.get("push_after")?,
        push_error: r.get("push_error")?,
        deleted_state: r.get("deleted_state")?,
        deleted_with: r.get("deleted_with")?,
        sent_at: r.get("sent_at")?,
        subtask_count: r.get("subtask_count")?,
        subtasks_done: r.get("subtasks_done")?,
    })
}

fn tasks_where(
    c: &Connection,
    filter: &str,
    order: &str,
    args: impl rusqlite::Params,
) -> Result<Vec<TaskRow>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT t.id {TASK_FROM} WHERE {VISIBLE} AND {filter} ORDER BY {order}"
    ))?;
    let ids = st.query_map(args, |r| r.get(0))?;
    tasks_shown(c, &ids.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// These tasks in this order, for a list to look at.
fn tasks_shown(c: &Connection, ids: &[i64]) -> Result<Vec<TaskRow>> {
    let one = format!("SELECT {TASK_COLUMNS} FROM tasks t WHERE t.id = ?");
    super::gather_sorted(&mut *c.prepare_cached(&one)?, ids, task_from_row)
}

pub fn get_task(c: &Connection, id: i64) -> Result<TaskRow> {
    c.query_row(
        &format!("SELECT {TASK_COLUMNS} FROM tasks t WHERE t.id = ?"),
        [id],
        task_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("task {id}")))
}

/// Open top-level tasks of a list, in order.
pub fn list_open(c: &Connection, list_id: i64) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.list_id = ? AND t.parent_id IS NULL AND t.completed_at IS NULL",
        "t.position, t.created_at, t.id",
        [list_id],
    )
}

/// Completed top-level tasks of a list, most recently completed first.
pub fn list_completed(c: &Connection, list_id: i64, limit: i64) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.list_id = ? AND t.parent_id IS NULL AND t.completed_at IS NOT NULL",
        "t.completed_at DESC, t.id DESC LIMIT ?",
        params![list_id, limit],
    )
}

/// Open tasks (subtasks too) due on or before `day`.
pub fn due_until(c: &Connection, day: &str) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.completed_at IS NULL AND t.due_date IS NOT NULL AND t.due_date <= ?",
        BY_DUE,
        [day],
    )
}

/// Open tasks (subtasks too) due after `day`.
pub fn due_after(c: &Connection, day: &str) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.completed_at IS NULL AND t.due_date > ?",
        BY_DUE,
        [day],
    )
}

/// Open important tasks (subtasks too), by due date, undated ones last.
pub fn important(c: &Connection) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.completed_at IS NULL AND t.important = 1",
        &format!("t.due_date IS NULL, {BY_DUE}"),
        [],
    )
}

/// Open top-level tasks of every visible list, list by list.
pub fn all_open(c: &Connection) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.completed_at IS NULL AND t.parent_id IS NULL",
        &format!("{LIST_ORDER}, t.position, t.created_at, t.id"),
        [],
    )
}

/// Open tasks due at a time in `[from, to)` or, without a time, on a day
/// from `first_day` to `last_day`.
pub fn due_between(
    c: &Connection,
    from: i64,
    to: i64,
    first_day: &str,
    last_day: &str,
) -> Result<Vec<TaskRow>> {
    tasks_where(
        c,
        "t.completed_at IS NULL AND ((t.due_at IS NOT NULL AND t.due_at >= ? AND t.due_at < ?)
           OR (t.due_at IS NULL AND t.due_date >= ? AND t.due_date <= ?))",
        BY_DUE,
        params![from, to, first_day, last_day],
    )
}

/// Subtasks of a task, in order, completed ones included.
pub fn children(c: &Connection, parent_id: i64) -> Result<Vec<TaskRow>> {
    tasks_shown(c, &child_ids(c, parent_id)?)
}

/// The same subtasks, every one of them, for a change that takes them along.
pub fn child_ids(c: &Connection, parent_id: i64) -> Result<Vec<i64>> {
    let mut st = c.prepare_cached(
        "SELECT id FROM tasks WHERE parent_id = ? AND local_state != 3
         ORDER BY position, created_at, id",
    )?;
    let ids = st.query_map([parent_id], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// Completed top-level tasks of a list, which clearing its completed
/// tasks deletes (with their subtasks). Completed subtasks of open tasks
/// stay with them.
pub fn completed_ids(c: &Connection, list_id: i64) -> Result<Vec<i64>> {
    let mut st = c.prepare_cached(
        "SELECT id FROM tasks WHERE list_id = ? AND parent_id IS NULL
           AND local_state != 3 AND completed_at IS NOT NULL ORDER BY id",
    )?;
    let ids = st.query_map([list_id], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// `(id, position)` of the tasks with the same parent, in order.
pub fn siblings(c: &Connection, list_id: i64, parent_id: Option<i64>) -> Result<Vec<(i64, i64)>> {
    let mut st = c.prepare_cached(
        "SELECT id, position FROM tasks WHERE list_id = ? AND parent_id IS ? AND local_state != 3
         ORDER BY position, created_at, id",
    )?;
    let rows = st.query_map(params![list_id, parent_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The highest position among the tasks with the same parent (0 if none).
pub fn max_position(c: &Connection, list_id: i64, parent_id: Option<i64>) -> Result<i64> {
    Ok(c.query_row(
        "SELECT coalesce(max(position), 0) FROM tasks WHERE list_id = ? AND parent_id IS ?
           AND local_state != 3",
        params![list_id, parent_id],
        |r| r.get(0),
    )?)
}

/// A task created here.
#[derive(Debug, Clone)]
pub struct NewTask<'a> {
    pub list_id: i64,
    pub uid: &'a str,
    /// Assigned up front where the client names resources (a CalDAV href),
    /// which makes repeated uploads idempotent.
    pub remote_id: Option<&'a str>,
    pub fields: &'a TaskFields,
    pub source: Option<&'a TaskSource>,
    /// A server copy to start from (a task moved between CalDAV lists).
    pub data: Option<&'a str>,
    pub repeats: bool,
    pub created_at: i64,
    pub state: i64,
}

pub fn insert_local(tx: &Transaction<'_>, task: &NewTask<'_>) -> Result<i64> {
    let f = task.fields;
    let source = task.source.map(serde_json::to_string).transpose()?;
    let id = super::new_id(tx, "tasks")?;
    tx.execute(
        "INSERT INTO tasks (id, list_id, parent_id, parent_uid, uid, remote_id, title, notes, due_date, due_at,
           minutes, completed_at, important, position, source, data, repeats, created_at, updated_at, local_state,
           version)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)",
        params![
            id,
            task.list_id,
            f.parent_id,
            f.parent_uid,
            task.uid,
            task.remote_id,
            f.title,
            f.notes,
            f.due_date,
            f.due_at,
            f.minutes,
            f.completed_at,
            f.important as i64,
            f.position,
            source,
            task.data,
            task.repeats as i64,
            task.created_at,
            now_ms(),
            task.state
        ],
    )?;
    Ok(id)
}

/// Stores a local edit of a task. A new due time is announced again, and its
/// day is the one the service is to have.
pub fn update_local(tx: &Transaction<'_>, id: i64, f: &TaskFields, state: i64) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET title = ?1, notes = ?2,
           notified = CASE WHEN due_at IS ?4 THEN notified ELSE 0 END,
           day_there = CASE WHEN due_date IS ?3 AND due_at IS ?4 THEN day_there END,
           due_date = ?3, due_at = ?4, completed_at = ?5, important = ?6, parent_id = ?7,
           parent_uid = ?8, position = ?9, local_state = ?10, updated_at = ?11, version = version + 1,
           push_attempts = 0, push_after = 0, push_error = NULL, minutes = ?13
         WHERE id = ?12",
        params![
            f.title,
            f.notes,
            f.due_date,
            f.due_at,
            f.completed_at,
            f.important as i64,
            f.parent_id,
            f.parent_uid,
            f.position,
            state,
            now_ms(),
            id,
            f.minutes
        ],
    )?;
    Ok(())
}

/// Moves a task between lists on this computer.
pub fn move_local(tx: &Transaction<'_>, id: i64, list_id: i64, f: &TaskFields) -> Result<()> {
    tx.execute("UPDATE tasks SET list_id = ? WHERE id = ?", [list_id, id])?;
    update_local(tx, id, f, SYNCED)
}

/// Marks a task deleted here; the push step deletes it on the server.
pub fn mark_deleted(tx: &Transaction<'_>, id: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute(
        "UPDATE tasks SET local_state = ?, version = version + 1, push_attempts = 0, push_after = 0,
           push_error = NULL, deleted_state = NULL, deleted_with = NULL WHERE id = ?",
        params![DELETED, id],
    )?;
    Ok(())
}

/// Marks a task deleted with `task_delete`, which can be undone until
/// `until`: nothing is uploaded (or removed, on this computer) before then.
/// `with` is the task whose deletion takes it along (itself, or its
/// parent).
pub fn delete_undoably(tx: &Transaction<'_>, id: i64, with: i64, until: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute(
        "UPDATE tasks SET deleted_state = local_state, deleted_with = ?1, local_state = ?2,
           version = version + 1, push_attempts = 0, push_after = ?3, push_error = NULL
         WHERE id = ?4 AND local_state != ?2",
        params![with, DELETED, until, id],
    )?;
    Ok(())
}

/// Brings back a task deleted with `task_delete`, and the subtasks deleted
/// with it, in the state they were in (with the changes the server has not
/// heard about yet). Returns whether there are such changes.
pub fn restore_deleted(tx: &Transaction<'_>, id: i64) -> Result<bool> {
    super::use_reserve(tx)?;
    let pending: bool = tx.query_row(
        "SELECT count(*) > 0 FROM tasks WHERE deleted_with = ? AND local_state = ? AND deleted_state != ?",
        params![id, DELETED, SYNCED],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE tasks SET local_state = deleted_state, deleted_state = NULL, deleted_with = NULL,
           version = version + 1, push_attempts = 0, push_after = 0, push_error = NULL
         WHERE deleted_with = ? AND local_state = ? AND deleted_state IS NOT NULL",
        params![id, DELETED],
    )?;
    Ok(pending)
}

/// Removes the tasks deleted from lists on this computer that can't be
/// brought back after `until`. Returns how many went.
pub fn purge_deleted(tx: &Transaction<'_>, until: i64) -> Result<usize> {
    super::use_reserve(tx)?;
    Ok(tx.execute(
        "DELETE FROM tasks WHERE local_state = ? AND push_after <= ?
           AND list_id IN (SELECT id FROM task_lists WHERE account_id IS NULL)",
        params![DELETED, until],
    )?)
}

/// When [`purge_deleted`] has something to remove next (unix ms).
pub fn next_purge_at(c: &Connection) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT min(push_after) FROM tasks WHERE local_state = ?
           AND list_id IN (SELECT id FROM task_lists WHERE account_id IS NULL)",
        [DELETED],
        |r| r.get(0),
    )?)
}

pub fn delete_row(tx: &Transaction<'_>, id: i64) -> Result<()> {
    super::use_reserve(tx)?;
    tx.execute("DELETE FROM tasks WHERE id = ?", [id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The message a task came from

/// The source of a task made from a stored message.
pub fn message_source(c: &Connection, message_id: i64) -> Result<TaskSource> {
    c.query_row(
        "SELECT message_id, thread_id, account_id, subject, from_name, from_email FROM messages
         WHERE id = ?",
        [message_id],
        |r| {
            let header: Option<String> = r.get(0)?;
            let name: Option<String> = r.get(4)?;
            let email: Option<String> = r.get(5)?;
            Ok(TaskSource {
                message_id: header
                    .unwrap_or_default()
                    .trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_owned(),
                thread_id: r.get(1)?,
                account_id: r.get(2)?,
                subject: r.get(3)?,
                from: name
                    .filter(|n| !n.trim().is_empty())
                    .or(email)
                    .map(|f| f.trim().to_owned()),
            })
        },
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("message {message_id}")))
}

/// A stored source with its conversation as it is now: found again by
/// `Message-ID` (sync may have regrouped messages), else the remembered
/// one; `None` for both when the account or message is gone.
pub fn resolve_source(c: &Connection, source: &TaskSource) -> Result<TaskSource> {
    let mut resolved = source.clone();
    let account = match source.account_id {
        Some(id) => c
            .query_row("SELECT id FROM accounts WHERE id = ?", [id], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?,
        None => None,
    };
    resolved.account_id = account;
    resolved.thread_id = match account {
        None => None,
        Some(account) => {
            let found: Option<i64> = if source.message_id.is_empty() {
                None
            } else {
                c.query_row(
                    "SELECT thread_id FROM messages WHERE account_id = ? AND message_id = ?
                     ORDER BY date DESC LIMIT 1",
                    params![account, source.message_id],
                    |r| r.get(0),
                )
                .optional()?
            };
            match (found, source.thread_id) {
                (Some(thread), _) => Some(thread),
                (None, Some(thread)) => c
                    .query_row("SELECT id FROM threads WHERE id = ?", [thread], |r| {
                        r.get::<_, i64>(0)
                    })
                    .optional()?,
                (None, None) => None,
            }
        }
    };
    Ok(resolved)
}

// ---------------------------------------------------------------------------
// Due notifications

/// Open tasks due at a time up to `now` that were not announced yet:
/// `(id, title, due_at)`. Some of them, when there are very many: once these
/// are marked, the next ones come. The title as a notification shows it.
pub fn due_unnotified(c: &Connection, now: i64) -> Result<Vec<(i64, String, i64)>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT t.id, substr(t.title, 1, 500), t.due_at {TASK_FROM}
         WHERE {VISIBLE} AND t.notified = 0 AND t.completed_at IS NULL AND t.due_at IS NOT NULL
           AND t.due_at <= ? ORDER BY t.due_at, t.id LIMIT 1000"
    ))?;
    let rows = st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether a task is open still, and due at a time up to `now`.
pub fn is_due(c: &Connection, id: i64, now: i64) -> Result<bool> {
    let mut st = c.prepare_cached(&format!(
        "SELECT 1 {TASK_FROM} WHERE t.id = ? AND {VISIBLE} AND t.completed_at IS NULL AND t.due_at <= ?"
    ))?;
    Ok(st.exists(params![id, now])?)
}

pub fn mark_notified(tx: &Transaction<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        tx.execute("UPDATE tasks SET notified = 1 WHERE id = ?", [id])?;
    }
    Ok(())
}

/// Works out again, in `zone`, the day of every task due at a time of day
/// (after the time zone changed). Services that keep the day only keep the
/// one they have. Returns the lists whose tasks changed.
pub fn redo_due_days(tx: &Transaction<'_>, zone: Tz) -> Result<Vec<i64>> {
    type Timed = (i64, i64, i64, Option<String>, Option<String>);
    let timed: Vec<Timed> = {
        let mut st = tx.prepare(
            "SELECT id, list_id, due_at, due_date, coalesce(day_there, due_date) FROM tasks
             WHERE due_at IS NOT NULL",
        )?;
        st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut lists = Vec::new();
    for (id, list_id, at, day, there) in timed {
        let local = day_in(at, zone);
        if day.as_deref() != Some(local.as_str()) {
            let there = there.filter(|there| *there != local);
            tx.execute(
                "UPDATE tasks SET due_date = ?, day_there = ? WHERE id = ?",
                params![local, there, id],
            )?;
            lists.push(list_id);
        }
    }
    lists.sort_unstable();
    lists.dedup();
    Ok(lists)
}

/// When the next open task not announced yet is due, after `now`.
pub fn next_due_at(c: &Connection, now: i64) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT min(due_at) FROM tasks WHERE notified = 0 AND completed_at IS NULL AND local_state != 3
           AND due_at > ?",
        [now],
        |r| r.get(0),
    )?)
}

// ---------------------------------------------------------------------------
// Sync

/// A task as a server has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteTask {
    /// The task's id on the server (CalDAV href, Google or Graph id).
    pub remote_id: String,
    pub etag: Option<String>,
    /// iCalendar `UID`, or the id other tasks name it by as their parent.
    pub uid: String,
    pub title: String,
    pub notes: String,
    /// `YYYY-MM-DD`, local.
    pub due_date: Option<String>,
    /// Due at a time of day.
    pub due_at: Option<i64>,
    /// The service keeps the day only: that there is no `due_at` says nothing
    /// about the time.
    pub only_days: bool,
    /// A Google task's id in links to it, by which its time in the calendar
    /// names it.
    pub web_id: Option<String>,
    pub completed_at: Option<i64>,
    pub important: bool,
    /// The parent's `uid`.
    pub parent_uid: Option<String>,
    /// Order among its siblings, when the server keeps one (lower first).
    pub position: Option<i64>,
    pub repeats: bool,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    /// The server's representation, kept for lossless updates and merges.
    pub data: Option<String>,
}

/// `remote_id → (etag, local_state)` of every task of a list that exists
/// on the server.
pub type RemoteIndex = HashMap<String, (Option<String>, i64)>;

pub fn remote_index(c: &Connection, list_id: i64) -> Result<RemoteIndex> {
    let mut st = c.prepare_cached(
        "SELECT remote_id, etag, local_state FROM tasks WHERE list_id = ? AND remote_id IS NOT NULL",
    )?;
    let rows = st.query_map([list_id], |r| {
        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The task of a list with this id on the server.
pub fn by_remote(c: &Connection, list_id: i64, remote_id: &str) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT id FROM tasks WHERE list_id = ? AND remote_id = ? ORDER BY id LIMIT 1",
        params![list_id, remote_id],
        |r| r.get(0),
    )
    .optional()?)
}

/// Inserts or updates a task from the server. Rows with local changes are
/// left alone (`None`); the push step reconciles them. A changed due time
/// is announced again.
pub fn upsert_synced(
    tx: &Transaction<'_>,
    list_id: i64,
    task: &RemoteTask,
    zone: Tz,
) -> Result<Option<i64>> {
    let existing = match by_remote(tx, list_id, &task.remote_id)? {
        Some(id) => Some(get_task(tx, id)?),
        None => None,
    };
    match existing {
        Some(row) if row.local_state != SYNCED => Ok(None),
        Some(row) => {
            let (id, due) = (row.id, task.due(Some(&row), zone));
            tx.execute(
                "UPDATE tasks SET uid = ?1, etag = ?2, title = ?3, notes = ?4,
                   notified = CASE WHEN due_at IS ?6 THEN notified ELSE 0 END,
                   due_date = ?5, due_at = ?6, completed_at = ?7, important = ?8, parent_uid = ?9,
                   position = coalesce(?10, position), repeats = ?11, data = ?12,
                   created_at = coalesce(?13, created_at), updated_at = coalesce(?14, updated_at),
                   day_there = ?16, minutes = CASE WHEN ?6 IS NOT NULL THEN minutes END, web_id = ?17
                 WHERE id = ?15",
                params![
                    task.uid,
                    task.etag,
                    task.title,
                    task.notes,
                    due.day,
                    due.at,
                    task.completed_at,
                    task.important as i64,
                    task.parent_uid,
                    task.position,
                    task.repeats as i64,
                    task.data,
                    task.created_at,
                    task.updated_at,
                    id,
                    due.there,
                    task.web_id
                ],
            )?;
            Ok(Some(id))
        }
        None => {
            if let Some(id) = unanswered_create(tx, list_id, task)? {
                adopt(tx, id, task)?;
                return upsert_synced(tx, list_id, task, zone).map(|_| Some(id));
            }
            let position = match task.position {
                Some(position) => position,
                None => {
                    tx.query_row(
                        "SELECT coalesce(max(position), 0) FROM tasks WHERE list_id = ?",
                        [list_id],
                        |r| r.get::<_, i64>(0),
                    )? + POSITION_STEP
                }
            };
            let now = now_ms();
            let id = super::new_id(tx, "tasks")?;
            tx.execute(
                "INSERT INTO tasks (id, list_id, parent_uid, uid, remote_id, etag, title, notes, due_date, due_at,
                   web_id, completed_at, important, position, data, repeats, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    list_id,
                    task.parent_uid,
                    task.uid,
                    task.remote_id,
                    task.etag,
                    task.title,
                    task.notes,
                    task.due_date,
                    task.due_at,
                    task.web_id,
                    task.completed_at,
                    task.important as i64,
                    position,
                    task.data,
                    task.repeats as i64,
                    task.created_at.unwrap_or(now),
                    task.updated_at.unwrap_or(now)
                ],
            )?;
            if task.only_days {
                blocks::carry_time(tx, id, zone)?;
            }
            Ok(Some(id))
        }
    }
}

/// The task of a list whose create got no answer that `task`, new from the
/// server, is: the same title, notes, due day and parent, made since the
/// create was sent. Deleted ones count too.
fn unanswered_create(tx: &Transaction<'_>, list_id: i64, task: &RemoteTask) -> Result<Option<i64>> {
    Ok(tx
        .query_row(
            "SELECT t.id FROM tasks t WHERE t.list_id = ?1 AND t.remote_id IS NULL
               AND t.sent_at IS NOT NULL AND t.local_state IN (?2, ?3) AND t.title = ?4
               AND t.notes = ?5 AND coalesce(t.day_there, t.due_date) IS ?6
               AND coalesce((SELECT p.remote_id FROM tasks p WHERE p.id = t.parent_id), '')
                 = coalesce(?7, '')
               AND (?8 IS NULL OR ?8 >= t.sent_at - ?9)
             ORDER BY t.sent_at, t.id LIMIT 1",
            params![
                list_id,
                CREATED,
                DELETED,
                task.title,
                task.notes,
                task.due_date,
                task.parent_uid,
                task.created_at.or(task.updated_at),
                UNANSWERED_SLACK_MS
            ],
            |r| r.get(0),
        )
        .optional()?)
}

/// Makes `task`, the server's copy of a task whose create got no answer,
/// that task's copy: in sync when they agree, else what differs here is
/// uploaded to it (and a deleted task is deleted there).
fn adopt(tx: &Transaction<'_>, id: i64, task: &RemoteTask) -> Result<()> {
    let row = get_task(tx, id)?;
    let agree = row.local_state == CREATED
        && row.completed_at.is_some() == task.completed_at.is_some()
        && row.important == task.important;
    tx.execute(
        "UPDATE tasks SET remote_id = ?1, etag = ?2, uid = ?3, data = ?4, web_id = ?7,
           local_state = CASE WHEN ?5 THEN 0 WHEN local_state = 1 THEN 2 ELSE local_state END,
           sent_at = NULL, push_attempts = 0, push_error = NULL,
           push_after = CASE WHEN local_state = 3 THEN push_after ELSE 0 END
         WHERE id = ?6",
        params![
            task.remote_id,
            task.etag,
            task.uid,
            task.data,
            agree,
            id,
            task.web_id
        ],
    )?;
    Ok(())
}

/// Records that a create of a task got no answer: it may be on the server,
/// which the next pull shows.
pub fn mark_unanswered(tx: &Transaction<'_>, id: i64) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET sent_at = ? WHERE id = ?",
        params![now_ms(), id],
    )?;
    Ok(())
}

/// When the latest create of a task of a list got no answer, if a task
/// waits for a pull to show whether its create made it.
pub fn unanswered_since(c: &Connection, list_id: i64) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT max(sent_at) FROM tasks WHERE list_id = ?",
        [list_id],
        |r| r.get(0),
    )?)
}

/// Removes a task the server no longer has. Tasks changed here stay:
/// pushing them puts them back on the server. Returns whether a row went.
pub fn delete_synced(tx: &Transaction<'_>, list_id: i64, remote_id: &str) -> Result<bool> {
    super::use_reserve(tx)?;
    Ok(tx.execute(
        "DELETE FROM tasks WHERE list_id = ? AND remote_id = ? AND local_state IN (?, ?)",
        params![list_id, remote_id, SYNCED, DELETED],
    )? > 0)
}

/// After a full listing: removes synced tasks the server did not report.
pub fn sweep(tx: &Transaction<'_>, list_id: i64, seen: &HashSet<String>) -> Result<usize> {
    super::use_reserve(tx)?;
    let stale: Vec<i64> = {
        let mut st = tx.prepare(
            "SELECT id, remote_id FROM tasks WHERE list_id = ? AND remote_id IS NOT NULL AND local_state IN (?, ?)",
        )?;
        st.query_map(params![list_id, SYNCED, DELETED], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .filter_map(|r| r.ok())
        .filter(|(_, remote)| !seen.contains(remote))
        .map(|(id, _)| id)
        .collect()
    };
    for id in &stale {
        tx.execute("DELETE FROM tasks WHERE id = ?", [id])?;
    }
    Ok(stale.len())
}

/// Links synced tasks of a list to their parents by `parent_uid` (tasks
/// whose parent is not in the list become top-level).
pub fn resolve_parents(tx: &Transaction<'_>, list_id: i64) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET parent_id = (
           SELECT p.id FROM tasks p WHERE p.list_id = tasks.list_id AND p.uid = tasks.parent_uid
             AND p.id != tasks.id ORDER BY p.local_state = 3, p.id LIMIT 1)
         WHERE list_id = ? AND local_state = 0 AND parent_uid IS NOT NULL",
        [list_id],
    )?;
    tx.execute(
        "UPDATE tasks SET parent_id = NULL
         WHERE list_id = ? AND local_state = 0 AND parent_uid IS NULL AND parent_id IS NOT NULL",
        [list_id],
    )?;
    Ok(())
}

/// Tasks of a list with local changes due to be pushed, parents before
/// their subtasks, each in list order (servers that place a task after the
/// one before it end up in the same order as here).
pub fn dirty_ids(c: &Connection, list_id: i64) -> Result<Vec<i64>> {
    let mut st = c.prepare_cached(
        "SELECT id FROM tasks WHERE list_id = ? AND local_state != 0 AND push_after <= ?
         ORDER BY parent_id IS NOT NULL, position, created_at, id",
    )?;
    let ids = st.query_map(params![list_id, now_ms()], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// When the next upload waiting out a retry delay (or the time a deletion
/// can be undone) comes due. Uploads that are already due are left to the
/// next regular round.
pub fn next_push_at(c: &Connection) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT min(push_after) FROM tasks WHERE local_state != 0 AND push_after > ?
           AND list_id IN (SELECT id FROM task_lists WHERE account_id IS NOT NULL)",
        [now_ms()],
        |r| r.get(0),
    )?)
}

/// Records a successful upload of the task as it was at `version`, as the
/// server now has it. If it changed meanwhile, the newer local state is kept
/// (and pushed next time).
pub fn finish_push(
    tx: &Transaction<'_>,
    id: i64,
    version: i64,
    pushed: &RemoteTask,
    zone: Tz,
) -> Result<()> {
    let current: Option<(i64, i64, i64)> = tx
        .query_row(
            "SELECT version, local_state, list_id FROM tasks WHERE id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((current_version, state, list_id)) = current else {
        return Ok(());
    };
    if current_version == version {
        let due = pushed.due(Some(&get_task(tx, id)?), zone);
        tx.execute(
            "UPDATE tasks SET remote_id = ?1, etag = ?2, uid = ?3, data = ?4, title = ?5, notes = ?6,
               notified = CASE WHEN due_at IS ?8 THEN notified ELSE 0 END,
               due_date = ?7, due_at = ?8, completed_at = ?9, important = ?10, parent_uid = ?11,
               position = coalesce(?12, position), repeats = ?13, local_state = 0, push_attempts = 0,
               push_after = 0, push_error = NULL, sent_at = NULL, day_there = ?15,
               minutes = CASE WHEN ?8 IS NOT NULL THEN minutes END, web_id = ?16
             WHERE id = ?14",
            params![
                pushed.remote_id,
                pushed.etag,
                pushed.uid,
                pushed.data,
                pushed.title,
                pushed.notes,
                due.day,
                due.at,
                pushed.completed_at,
                pushed.important as i64,
                pushed.parent_uid,
                pushed.position,
                pushed.repeats as i64,
                id,
                due.there,
                pushed.web_id
            ],
        )?;
        resolve_parents(tx, list_id)?;
    } else {
        // Edited again while uploading: it exists on the server now, so the
        // newer state is an update of what was just written (and so is the
        // state undoing a deletion brings back). A deletion that can still
        // be undone keeps waiting.
        let state = if state == CREATED { MODIFIED } else { state };
        tx.execute(
            "UPDATE tasks SET remote_id = ?, etag = ?, uid = ?, data = ?, web_id = ?, local_state = ?,
               push_attempts = 0,
               push_after = CASE WHEN local_state = 3 THEN push_after ELSE 0 END, push_error = NULL,
               deleted_state = CASE WHEN deleted_state = 1 THEN 2 ELSE deleted_state END,
               sent_at = NULL
             WHERE id = ?",
            params![
                pushed.remote_id,
                pushed.etag,
                pushed.uid,
                pushed.data,
                pushed.web_id,
                state,
                id
            ],
        )?;
    }
    Ok(())
}

/// Records a failed upload to retry at `retry_at`.
pub fn push_failed(tx: &Transaction<'_>, id: i64, error: &str, retry_at: i64) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET push_attempts = push_attempts + 1, push_error = ?, push_after = ? WHERE id = ?",
        params![error, retry_at, id],
    )?;
    Ok(())
}

/// Gives up on a local change the server keeps refusing: the task is the
/// server copy the change started from again (`base`), and the list is
/// synced from scratch, which brings the server's latest. Its subtasks stay
/// with it.
pub fn revert(
    tx: &Transaction<'_>,
    id: i64,
    list_id: i64,
    base: &RemoteTask,
    zone: Tz,
) -> Result<()> {
    let due = base.due(Some(&get_task(tx, id)?), zone);
    tx.execute(
        "UPDATE tasks SET title = ?1, notes = ?2,
           notified = CASE WHEN due_at IS ?4 THEN notified ELSE 0 END,
           due_date = ?3, due_at = ?4, completed_at = ?5, important = ?6, parent_uid = ?7,
           position = coalesce(?8, position), repeats = ?9, data = ?10, etag = NULL, local_state = 0,
           push_attempts = 0, push_after = 0, push_error = NULL, deleted_state = NULL,
           deleted_with = NULL, day_there = ?12, minutes = CASE WHEN ?4 IS NOT NULL THEN minutes END
         WHERE id = ?11",
        params![
            base.title,
            base.notes,
            due.day,
            due.at,
            base.completed_at,
            base.important as i64,
            base.parent_uid,
            base.position,
            base.repeats as i64,
            base.data,
            id,
            due.there
        ],
    )?;
    resolve_parents(tx, list_id)?;
    tx.execute(
        "UPDATE task_lists SET sync_state = '{}' WHERE id = ?",
        [list_id],
    )?;
    Ok(())
}

/// Puts a copy of a task as it is here (a change the server refused, which
/// would be lost otherwise) at the end of the list on this computer.
/// Returns its id.
pub fn copy_to_local(tx: &Transaction<'_>, row: &TaskRow, local_list: i64) -> Result<i64> {
    let fields = TaskFields {
        parent_id: None,
        parent_uid: None,
        position: max_position(tx, local_list, None)?.saturating_add(POSITION_STEP),
        ..row.fields()
    };
    insert_local(
        tx,
        &NewTask {
            list_id: local_list,
            uid: &uuid::Uuid::new_v4().to_string(),
            remote_id: None,
            fields: &fields,
            source: row.source.as_ref(),
            data: None,
            repeats: false,
            created_at: row.created_at,
            state: SYNCED,
        },
    )
}

/// Gives up on a local change the server keeps refusing when there is no
/// server copy to go back to: the row goes and the list is synced from
/// scratch, which brings back the server's copy.
pub fn discard_local_change(tx: &Transaction<'_>, id: i64, list_id: i64) -> Result<()> {
    tx.execute("DELETE FROM tasks WHERE id = ?", [id])?;
    tx.execute(
        "UPDATE task_lists SET sync_state = '{}' WHERE id = ?",
        [list_id],
    )?;
    Ok(())
}

/// Keeps a task the server refuses to create in the list on this computer
/// instead, with its subtasks (which wait for it to be on the server), so
/// that nothing the user wrote is lost. A subtask that is on the server as
/// something else (it was moved under the task here) is deleted there, as
/// moving it asked.
pub fn keep_locally(tx: &Transaction<'_>, id: i64, local_list: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO tasks (id, list_id, uid, remote_id, etag, title, notes, data, created_at, updated_at,
           local_state, version)
         SELECT ? + row_number() OVER (ORDER BY id) - 1, list_id, uid, remote_id, etag, title, notes, data,
           created_at, updated_at, ?, 1
         FROM tasks WHERE parent_id = ? AND local_state IN (?, ?) AND remote_id IS NOT NULL",
        params![super::new_id(tx, "tasks")?, DELETED, id, SYNCED, MODIFIED],
    )?;
    move_to_local(tx, id, local_list)
}

/// Moves a task, with its subtasks, to the list on this computer as tasks
/// of that list: the task at the end, its subtasks still under it.
/// Subtasks deleted here stay behind (without it), for the server.
fn move_to_local(tx: &Transaction<'_>, id: i64, local_list: i64) -> Result<()> {
    let position: i64 = tx.query_row(
        "SELECT coalesce(max(position), 0) + ? FROM tasks WHERE list_id = ? AND parent_id IS NULL
           AND local_state != 3",
        params![POSITION_STEP, local_list],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE tasks SET list_id = ?1, remote_id = NULL, etag = NULL, data = NULL, repeats = 0,
           day_there = NULL, web_id = NULL, block = NULL,
           local_state = 0, push_attempts = 0, push_after = 0, push_error = NULL, sent_at = NULL,
           position = CASE WHEN id = ?3 THEN ?2 ELSE position END,
           parent_id = CASE WHEN id = ?3 THEN NULL ELSE parent_id END,
           parent_uid = CASE WHEN id = ?3 THEN NULL ELSE parent_uid END
         WHERE id = ?3 OR (parent_id = ?3 AND local_state != 3)",
        params![local_list, position, id],
    )?;
    tx.execute(
        "UPDATE tasks SET parent_id = NULL, parent_uid = NULL WHERE parent_id = ?1 AND list_id != ?2",
        [id, local_list],
    )?;
    Ok(())
}

/// Whether a subtask's task is not on the server yet, so that the subtask
/// can't be placed under it there.
pub fn parent_unsent(c: &Connection, row: &TaskRow) -> Result<bool> {
    let Some(parent) = row.parent_id else {
        return Ok(false);
    };
    Ok(c.query_row(
        "SELECT remote_id IS NULL FROM tasks WHERE id = ?",
        [parent],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::db::mail;
    use crate::model::{AccountConfig, AccountKind};

    fn db() -> Db {
        Db::open(std::path::Path::new(":memory:")).expect("db")
    }

    fn fields(title: &str, position: i64) -> TaskFields {
        TaskFields {
            title: title.into(),
            position,
            ..TaskFields::default()
        }
    }

    fn insert(db: &Db, list: i64, f: &TaskFields, state: i64) -> i64 {
        db.write(|tx| {
            insert_local(
                tx,
                &NewTask {
                    list_id: list,
                    uid: &uuid::Uuid::new_v4().to_string(),
                    remote_id: None,
                    fields: f,
                    source: None,
                    data: None,
                    repeats: false,
                    created_at: now_ms(),
                    state,
                },
            )
        })
        .expect("insert")
    }

    fn remote(id: &str, title: &str) -> RemoteTask {
        RemoteTask {
            remote_id: id.into(),
            uid: id.into(),
            title: title.into(),
            ..RemoteTask::default()
        }
    }

    #[test]
    fn lists_are_ordered_and_synced() {
        let db = db();
        let account = db
            .write(|tx| {
                mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "a@example.com",
                    "A",
                    "#10b981",
                    &AccountConfig::default(),
                )
            })
            .expect("account");
        let upserts = vec![
            ListUpsert {
                remote_id: "https://dav.example.com/tasks/".into(),
                name: "Tasks".into(),
                color: None,
                read_only: false,
                is_default: true,
                sort_order: 1,
            },
            ListUpsert {
                remote_id: "https://dav.example.com/shared/".into(),
                name: "Shared".into(),
                color: Some("#ff0000".into()),
                read_only: true,
                is_default: false,
                sort_order: 0,
            },
        ];
        let changed = db
            .write(|tx| sync_lists(tx, account, TaskListKind::Caldav, &upserts))
            .expect("sync");
        assert_eq!(changed.len(), 2);
        let local = db
            .write(|tx| {
                create_local_list(tx, "Tasks", true)?;
                create_local_list(tx, "Groceries", false)
            })
            .expect("local");
        let lists = db.read(list_lists).expect("lists");
        let names: Vec<(&str, &str)> = lists
            .iter()
            .map(|l| (l.name.as_str(), l.color.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Tasks", LOCAL_COLOR),
                ("Groceries", LOCAL_COLOR),
                ("Tasks", "#10b981"),
                ("Shared", "#ff0000")
            ],
            "local first, then the account's default list, then the server's order"
        );
        assert_eq!(lists[1].id, local);
        assert!(lists[3].read_only);

        // Unchanged lists are not reported; vanished ones go.
        let changed = db
            .write(|tx| sync_lists(tx, account, TaskListKind::Caldav, &upserts[..1]))
            .expect("sync");
        assert_eq!(changed, [lists[3].id]);
        assert_eq!(
            db.read(|c| account_lists(c, account)).expect("lists").len(),
            1
        );
    }

    #[test]
    fn synced_rows_keep_local_changes_and_find_their_parents() {
        let db = db();
        let list = db
            .write(|tx| create_local_list(tx, "Tasks", true))
            .expect("list");
        let mut child = remote("c", "Child");
        child.parent_uid = Some("p".into());
        child.position = Some(5);
        db.write(|tx| {
            upsert_synced(tx, list, &child, Tz::UTC)?;
            upsert_synced(tx, list, &remote("p", "Parent"), Tz::UTC)?;
            resolve_parents(tx, list)
        })
        .expect("store");
        let parent = db.read(|c| list_open(c, list)).expect("open");
        assert_eq!(parent.len(), 1, "the child is a subtask");
        assert_eq!(parent[0].title, "Parent");
        assert_eq!(parent[0].subtask_count, 1);
        let kids = db.read(|c| children(c, parent[0].id)).expect("children");
        assert_eq!((kids[0].title.as_str(), kids[0].position), ("Child", 5));

        // A local edit is not overwritten by the next server copy.
        let mut edited = kids[0].fields();
        edited.title = "Mine".into();
        db.write(|tx| update_local(tx, kids[0].id, &edited, MODIFIED))
            .expect("edit");
        let mut newer = child.clone();
        newer.title = "Theirs".into();
        assert_eq!(
            db.write(|tx| upsert_synced(tx, list, &newer, Tz::UTC))
                .expect("upsert"),
            None
        );
        assert_eq!(
            db.read(|c| get_task(c, kids[0].id)).expect("row").title,
            "Mine"
        );
        // Nor removed when the server drops it.
        let swept = db
            .write(|tx| sweep(tx, list, &HashSet::from(["p".to_owned()])))
            .expect("sweep");
        assert_eq!(swept, 0);
        let swept = db
            .write(|tx| sweep(tx, list, &HashSet::new()))
            .expect("sweep");
        assert_eq!(swept, 1, "the synced parent goes");
        let orphan = db.read(|c| get_task(c, kids[0].id)).expect("row");
        assert_eq!(orphan.parent_id, None);
    }

    /// A list of an account.
    fn account_list(db: &Db) -> i64 {
        db.write(|tx| {
            let account = mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "a@example.com",
                "A",
                "#10b981",
                &AccountConfig::default(),
            )?;
            let list = ListUpsert {
                remote_id: "https://dav.example.com/tasks/".into(),
                name: "Tasks".into(),
                color: None,
                read_only: false,
                is_default: true,
                sort_order: 0,
            };
            insert_list(tx, account, TaskListKind::Caldav, &list)
        })
        .expect("account list")
    }

    #[test]
    fn pushes_record_the_server_state() {
        let db = db();
        let list = account_list(&db);
        let id = insert(&db, list, &fields("Draft", 1024), CREATED);
        let row = db.read(|c| get_task(c, id)).expect("row");
        let mut pushed = remote("https://dav.example.com/t/1.ics", "Draft");
        pushed.uid = row.uid.clone();
        pushed.etag = Some("\"1\"".into());
        pushed.data = Some("BEGIN:VCALENDAR…".into());
        db.write(|tx| finish_push(tx, id, row.version, &pushed, Tz::UTC))
            .expect("finish");
        let row = db.read(|c| get_task(c, id)).expect("row");
        assert_eq!(row.local_state, SYNCED);
        assert_eq!(row.etag.as_deref(), Some("\"1\""));
        assert_eq!(row.position, 1024, "kept when the server has no order");

        // Edited during an upload: the newer edit stays to be pushed.
        let mut f = row.fields();
        f.title = "Final".into();
        db.write(|tx| update_local(tx, id, &f, MODIFIED))
            .expect("edit");
        db.write(|tx| finish_push(tx, id, row.version, &pushed, Tz::UTC))
            .expect("finish");
        let row = db.read(|c| get_task(c, id)).expect("row");
        assert_eq!((row.title.as_str(), row.local_state), ("Final", MODIFIED));

        db.write(|tx| push_failed(tx, id, "offline", now_ms() + 60_000))
            .expect("failed");
        assert!(db.read(|c| dirty_ids(c, list)).expect("dirty").is_empty());
        assert!(db.read(next_push_at).expect("next").is_some());
        assert_eq!(
            db.read(|c| get_task(c, id))
                .expect("row")
                .push_error
                .as_deref(),
            Some("offline")
        );
    }

    #[test]
    fn days_of_timed_tasks_are_worked_out_in_the_zone() {
        let db = db();
        let list = db
            .write(|tx| create_local_list(tx, "Tasks", true))
            .expect("list");
        // 22:00 UTC on 30 October: the 31st in Tokyo, the 30th in New York.
        let mut timed = fields("Call", 1024);
        timed.due_at = Some(1_793_397_600_000);
        timed.due_date = Some("2026-10-30".into());
        let id = insert(&db, list, &timed, SYNCED);
        let mut day_only = fields("Plants", 2048);
        day_only.due_date = Some("2026-10-30".into());
        let other = insert(&db, list, &day_only, SYNCED);
        assert_eq!(
            db.write(|tx| redo_due_days(tx, Tz::Asia__Tokyo))
                .expect("redo"),
            [list]
        );
        let day = |id| db.read(|c| get_task(c, id)).expect("row").due_date;
        assert_eq!(day(id).as_deref(), Some("2026-10-31"));
        assert_eq!(day(other).as_deref(), Some("2026-10-30"));
        assert!(
            db.write(|tx| redo_due_days(tx, Tz::Asia__Tokyo))
                .expect("redo")
                .is_empty(),
            "nothing changes twice"
        );
        db.write(|tx| redo_due_days(tx, Tz::America__New_York))
            .expect("redo");
        assert_eq!(day(id).as_deref(), Some("2026-10-30"));
    }

    #[test]
    fn due_notifications_come_once_and_again_after_a_change() {
        let db = db();
        let list = db
            .write(|tx| create_local_list(tx, "Tasks", true))
            .expect("list");
        let now = now_ms();
        let mut due = fields("Call", 1024);
        due.due_at = Some(now - 1_000);
        due.due_date = Some("2026-01-01".into());
        let id = insert(&db, list, &due, SYNCED);
        let mut later = fields("Later", 2048);
        later.due_at = Some(now + 60_000);
        insert(&db, list, &later, SYNCED);
        assert_eq!(
            db.read(|c| due_unnotified(c, now)).expect("due"),
            [(id, "Call".to_owned(), now - 1_000)]
        );
        db.write(|tx| mark_notified(tx, &[id])).expect("mark");
        assert!(db.read(|c| due_unnotified(c, now)).expect("due").is_empty());
        assert_eq!(
            db.read(|c| next_due_at(c, now)).expect("next"),
            Some(now + 60_000)
        );
        let is_due = |id: i64| db.read(|c| is_due(c, id, now)).expect("due");
        assert!(is_due(id), "whoever was told of it still has to do it");
        assert!(!is_due(id + 1), "later");
        assert!(!is_due(99), "no such task");
        // Same due time: still announced; a new one: announced again.
        let row = db.read(|c| get_task(c, id)).expect("row");
        let mut f = row.fields();
        f.title = "Call Maya".into();
        db.write(|tx| update_local(tx, id, &f, SYNCED))
            .expect("edit");
        assert!(db.read(|c| due_unnotified(c, now)).expect("due").is_empty());
        f.due_at = Some(now - 500);
        db.write(|tx| update_local(tx, id, &f, SYNCED))
            .expect("edit");
        assert_eq!(db.read(|c| due_unnotified(c, now)).expect("due").len(), 1);
        f.completed_at = Some(now);
        db.write(|tx| update_local(tx, id, &f, SYNCED))
            .expect("done");
        assert!(!is_due(id));
    }
}
