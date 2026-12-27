//! Google Tasks: the account's task lists, pulled in full the first time
//! and then by what changed since the last pull (`updatedMin`, deletions
//! included), and written back field by field. The API has due days only,
//! no importance, and subtasks one level deep (`parent`); the order among
//! siblings is Google's `position`, changed by moving a task after the one
//! it follows here (`previous`).
//!
//! # Times
//!
//! Google tells programs the time of a task in one case: a task that has a
//! start and an end is an event of the primary calendar as well, its block
//! ([`crate::db::blocks`]). [`follow_blocks`] gives such tasks its time, and
//! a new time given here goes to the block. Google then has the day of the
//! task follow, a few seconds later. What else is known of blocks, all of it
//! tried by people with real accounts:
//!
//! - Writing the task's day takes the block away and makes it a task for the
//!   whole day, so that is written only to clear the time.
//! - A write to the task right after its block moved can put the block back
//!   to the day the task still had. The task is therefore written first.
//! - A repeating task has none, and programs can't create one: any other
//!   time given here stays in Envelope.

use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, Utc};
use envelope_google::{
    EventPatch, GoogleClient, GoogleTask, NewTask, TaskCursor, TaskPatch, TaskPosition, TaskStatus,
    WriteOptions,
};
use envelope_ical::EventTime;

use super::{Done, Failure, Pulled, TaskService};
use crate::db::blocks::{self, Block, BlockEvent};
use crate::db::mail::AccountRow;
use crate::db::now_ms;
use crate::db::tasks::{
    self as tdb, ListRow, ListSyncState, ListUpsert, RemoteIndex, RemoteTask, TaskRow,
};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::EngineEvent;
use crate::sync::calendar::{google_client, store_google_event};
use crate::tasks::TaskListKind;

/// Why an account's tasks are left alone.
const UNAVAILABLE: &str = "Google Tasks isn't available for this account: the account was \
     signed in without access to tasks, or the Google Tasks API is not enabled for Envelope's \
     Google client. Signing in again asks for access.";

/// The Google Tasks service of an account.
pub(crate) struct Google {
    engine: Engine,
    client: GoogleClient,
    account_id: i64,
}

/// A task's block in the calendar, and the time the task is to have there.
struct Move {
    event: BlockEvent,
    to: Block,
    /// It is somewhere else now.
    moves: bool,
}

impl Google {
    /// The service for a Google account, signing in with its OAuth grant.
    pub(crate) fn connect(engine: &Engine, account: &AccountRow) -> Result<Google> {
        let client = google_client(engine, account.id)?;
        Ok(Google::new(engine, account.id, client))
    }

    pub(crate) fn new(engine: &Engine, account_id: i64, client: GoogleClient) -> Google {
        Google {
            engine: engine.clone(),
            client,
            account_id,
        }
    }

    /// Where the block of a task goes, if it has one and a time here.
    fn block_of(&self, row: &TaskRow) -> Result<Option<Move>> {
        let (Some(block), Some(at), Some(web_id)) = (row.block, row.due_at, &row.web_id) else {
            return Ok(None);
        };
        let event = self
            .engine
            .db
            .read(|c| blocks::event_of(c, self.account_id, web_id))?;
        let to = Block {
            at,
            minutes: row.minutes.unwrap_or(block.minutes),
        };
        Ok(event.map(|event| Move {
            event,
            to,
            moves: to != block,
        }))
    }

    /// Moves the block of a task. Returns whether Google took it.
    async fn move_block(&self, row: &TaskRow, block: &Move) -> std::result::Result<bool, Failure> {
        let zone = self.engine.time_zone();
        let time = |ms: i64| EventTime::Zoned {
            local: instant(ms).with_timezone(&zone).naive_local(),
            tzid: zone.name().to_owned(),
        };
        let patch = EventPatch::new()
            .start(time(block.to.at))
            .end(time(block.to.at + block.to.minutes * 60_000));
        let (calendar, event) = (&block.event.calendar, &block.event.event);
        let moved = self
            .client
            .patch_event(calendar, event, &patch, &WriteOptions::default())
            .await;
        match moved {
            Ok(moved) if moved.event.status != envelope_ical::EventStatus::Cancelled => {
                let (engine, calendar_id) = (&self.engine, block.event.calendar_id);
                engine.db.write(|tx| {
                    store_google_event(engine, tx, calendar_id, &moved)?;
                    blocks::set_block(tx, row.id, Some(&block.to))
                })?;
                Ok(true)
            }
            Ok(_) => Ok(false),
            Err(e) if e.is_not_found() || e.is_gone() => Ok(false),
            Err(e) => match failure(e) {
                Failure::Forbidden(m) | Failure::Rejected(m) => {
                    tracing::info!(task = row.id, "the time of a task stays here: {m}");
                    Ok(false)
                }
                other => Err(other),
            },
        }
    }

    /// The server id of the task a subtask belongs to, which the parent
    /// has once it is on the server (parents are uploaded first).
    fn parent_id(&self, row: &TaskRow) -> std::result::Result<Option<String>, Failure> {
        let Some(parent) = row.parent_id else {
            return Ok(None);
        };
        let parent = self.engine.db.read(|c| tdb::get_task(c, parent))?;
        match parent.remote_id {
            Some(id) => Ok(Some(id)),
            None => Err(Failure::Rejected(
                "the task it belongs to is not on the server yet".into(),
            )),
        }
    }

    /// Where `row` goes on the server: under its parent, after the nearest
    /// task before it here that Google can place others after (one that is
    /// on the server and not hidden).
    fn position(
        &self,
        list: &ListRow,
        row: &TaskRow,
    ) -> std::result::Result<TaskPosition, Failure> {
        let parent = self.parent_id(row)?;
        let previous = self.engine.db.read(|c| {
            let siblings = tdb::siblings(c, list.id, row.parent_id)?;
            let before = match siblings.iter().position(|(id, _)| *id == row.id) {
                Some(index) => &siblings[..index],
                None => &siblings[..],
            };
            for (id, _) in before.iter().rev() {
                let sibling = tdb::get_task(c, *id)?;
                let hidden = sibling
                    .data
                    .as_deref()
                    .and_then(|d| serde_json::from_str::<GoogleTask>(d).ok())
                    .is_some_and(|t| t.hidden);
                if let Some(remote) = sibling.remote_id.filter(|_| !hidden) {
                    return Ok(Some(remote));
                }
            }
            Ok(None)
        })?;
        Ok(TaskPosition { parent, previous })
    }

    /// Creates `row` on the server, after the task before it here.
    async fn insert(&self, list: &ListRow, row: &TaskRow) -> std::result::Result<Done, Failure> {
        let task = NewTask {
            title: row.title.clone(),
            notes: Some(row.notes.clone()).filter(|n| !n.is_empty()),
            due: parse_day(row.service_day()),
            completed: row.completed_at.map(instant),
        };
        let position = self.position(list, row)?;
        let saved = self
            .client
            .insert_task(&list.remote_id, &task, &position)
            .await
            .map_err(failure)?;
        Ok(placed_task(saved))
    }
}

#[async_trait::async_trait]
impl TaskService for Google {
    fn kind(&self) -> TaskListKind {
        TaskListKind::Google
    }

    async fn lists(&self) -> Result<Vec<ListUpsert>> {
        let lists = self.client.list_task_lists().await.map_err(err)?;
        let default = self.client.default_task_list().await.map_err(err)?.id;
        Ok(lists
            .into_iter()
            .enumerate()
            .map(|(i, list)| ListUpsert {
                is_default: list.id == default,
                remote_id: list.id,
                name: Some(list.title)
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "Tasks".into()),
                color: None,
                read_only: false,
                sort_order: i as i64,
            })
            .collect())
    }

    async fn pull(&self, list: &ListRow, local: &RemoteIndex) -> Result<Pulled> {
        let stored: Option<TaskCursor> = list
            .sync_state
            .cursor
            .clone()
            .and_then(|v| serde_json::from_value(v).ok());
        // Every page of one run, so that what is stored is never half a run.
        let mut cursor = stored;
        let mut tasks: Vec<GoogleTask> = Vec::new();
        let full = loop {
            match self
                .client
                .task_changes(&list.remote_id, cursor.as_ref())
                .await
            {
                Ok(page) => {
                    tasks.extend(page.tasks);
                    let done = page.next.is_done();
                    cursor = Some(page.next);
                    if done {
                        break page.full;
                    }
                }
                // Too long ago to list the changes: list everything again.
                Err(envelope_google::Error::SyncTokenExpired) if cursor.is_some() => {
                    cursor = None;
                    tasks.clear();
                }
                Err(e) => return Err(err(e)),
            }
        };
        let mut pulled = Pulled {
            state: ListSyncState {
                cursor: cursor.and_then(|c| serde_json::to_value(c).ok()),
                ..ListSyncState::default()
            },
            ..Pulled::default()
        };
        let mut listed = HashSet::new();
        for task in tasks {
            if task.deleted {
                pulled.removed.push(task.id);
                continue;
            }
            listed.insert(task.id.clone());
            let unchanged = local
                .get(&task.id)
                .is_some_and(|(etag, state)| *state == tdb::SYNCED && *etag == task.etag);
            if !unchanged {
                pulled.changed.push(remote_task(&task));
            }
        }
        pulled.listed = full.then_some(listed);
        Ok(pulled)
    }

    async fn push(&self, list: &ListRow, row: &TaskRow) -> std::result::Result<Done, Failure> {
        let Some(id) = row.remote_id.clone() else {
            if row.local_state == tdb::DELETED {
                return Ok(Done::Deleted);
            }
            return self.insert(list, row).await;
        };
        if row.local_state == tdb::DELETED {
            return match self.client.delete_task(&list.remote_id, &id).await {
                Ok(()) => Ok(Done::Deleted),
                Err(e) if e.is_not_found() => Ok(Done::Deleted),
                Err(e) => Err(failure(e)),
            };
        }
        // The copy the changes made here started from (every field, when
        // there is none).
        let base = row
            .data
            .as_deref()
            .and_then(|d| serde_json::from_str::<GoogleTask>(d).ok());
        let before = base.as_ref().map(remote_task);
        let block = self.block_of(row)?;
        let day = match (&block, row.block) {
            (Some(_), _) => Day::Follows,
            // The day alone is what is left of its time.
            (None, Some(_)) if row.due_at.is_none() => Day::Written,
            _ => Day::Changed,
        };
        let patch = patch_for(row, before.as_ref(), day);
        let position = self.position(list, row)?;
        let moved = before
            .as_ref()
            .is_none_or(|b| b.parent_uid != position.parent || b.position != Some(row.position));
        let mut saved = if patch.is_empty() {
            None
        } else {
            match self.client.patch_task(&list.remote_id, &id, &patch).await {
                Ok(task) => Some(task),
                // Deleted there while edited here: the edit wins.
                Err(e) if e.is_not_found() || e.is_gone() => {
                    return self.insert(list, row).await;
                }
                Err(e) => return Err(failure(e)),
            }
        };
        if moved {
            match self
                .client
                .move_task(&list.remote_id, &id, &position, None)
                .await
            {
                Ok(task) => saved = Some(task),
                Err(e) if saved.is_none() && (e.is_not_found() || e.is_gone()) => {
                    return self.insert(list, row).await;
                }
                Err(e) => return Err(failure(e)),
            }
        }
        let day = parse_day(row.due_date.as_deref());
        let (mut saved, behind) = match saved {
            // Still on another day than the block: the write may put that back.
            Some(task) => {
                let behind = task.due != day;
                (task, behind)
            }
            None => {
                let task = self.client.get_task(&list.remote_id, &id).await;
                (task.map_err(failure)?, false)
            }
        };
        if let Some(block) = &block
            && (block.moves || behind)
            && !self.move_block(row, block).await?
            && saved.due != day
        {
            // The time stays here, and the task gets its day.
            let day = TaskPatch::new().due(day);
            let written = self.client.patch_task(&list.remote_id, &id, &day).await;
            saved = written.map_err(failure)?;
        }
        Ok(if moved {
            placed_task(saved)
        } else {
            saved_task(saved)
        })
    }

    fn server_copy(&self, task: &TaskRow) -> Option<RemoteTask> {
        let copy = serde_json::from_str::<GoogleTask>(task.data.as_deref()?).ok()?;
        Some(remote_task(&copy))
    }

    async fn create_list(&self, name: &str) -> Result<ListUpsert> {
        let created = self.client.insert_task_list(name).await.map_err(err)?;
        Ok(ListUpsert {
            remote_id: created.id,
            name: Some(created.title)
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| name.to_owned()),
            color: None,
            read_only: false,
            is_default: false,
            sort_order: i64::from(i32::MAX),
        })
    }

    async fn rename_list(&self, list: &ListRow, name: &str) -> Result<()> {
        self.client
            .rename_task_list(&list.remote_id, name)
            .await
            .map(drop)
            .map_err(err)
    }

    async fn delete_list(&self, list: &ListRow) -> Result<()> {
        match self.client.delete_task_list(&list.remote_id).await {
            Ok(()) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(err(e)),
        }
    }
}

/// A Google error as the engine reports it. Tasks that are not available
/// for the account (no access in its grant, or the API turned off for
/// Envelope's client) are `Invalid`, which the scheduler passes over
/// quietly.
fn err(e: envelope_google::Error) -> Error {
    if e.is_insufficient_scope() || e.is_api_disabled() {
        return Error::Invalid(UNAVAILABLE.into());
    }
    match Failure::from(e) {
        Failure::Transient(m) | Failure::Unanswered(m) => Error::Network(m),
        Failure::Auth(m) => Error::Auth(m),
        Failure::Forbidden(m) | Failure::Rejected(m) => Error::Other(m),
    }
}

/// Why an upload failed. When tasks are not available for the account the
/// change waits (it is kept and tried again later) instead of being undone.
fn failure(e: envelope_google::Error) -> Failure {
    if e.is_insufficient_scope() || e.is_api_disabled() {
        return Failure::Transient(UNAVAILABLE.into());
    }
    Failure::from(e)
}

fn instant(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or_else(Utc::now)
}

fn parse_day(day: Option<&str>) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(day?, "%Y-%m-%d").ok()
}

/// Google's `position`, a zero-padded number that sorts as text, as a
/// number that sorts the same way.
fn position_value(position: &str) -> Option<i64> {
    let digits = position.trim();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(
        digits
            .parse::<u128>()
            .ok()
            .and_then(|n| i64::try_from(n).ok())
            .unwrap_or(i64::MAX),
    )
}

/// What Envelope stores of a Google task.
fn remote_task(task: &GoogleTask) -> RemoteTask {
    RemoteTask {
        remote_id: task.id.clone(),
        etag: task.etag.clone(),
        uid: task.id.clone(),
        title: task.title.clone(),
        notes: task
            .notes
            .as_deref()
            .unwrap_or("")
            .replace("\r\n", "\n")
            .trim()
            .to_owned(),
        due_date: task.due.map(|d| d.format("%Y-%m-%d").to_string()),
        due_at: None,
        only_days: true,
        web_id: task.web_id().map(str::to_owned),
        completed_at: (task.status == TaskStatus::Completed).then(|| {
            task.completed
                .or(task.updated)
                .map_or_else(now_ms, |at| at.timestamp_millis())
        }),
        important: false,
        parent_uid: task.parent.clone(),
        position: task.position.as_deref().and_then(position_value),
        repeats: false,
        created_at: None,
        updated_at: task.updated.map(|at| at.timestamp_millis()),
        data: serde_json::to_string(task).ok(),
    }
}

fn saved_task(task: GoogleTask) -> Done {
    Done::Saved(Box::new(remote_task(&task)))
}

/// A task created or moved on the server. Google's position for it is not
/// comparable with the positions given here to tasks still waiting to be
/// uploaded (which are placed after the task before them here), so it
/// keeps its place here; leaving out the entity tag has the next pull,
/// which lists it as changed, bring Google's position.
fn placed_task(task: GoogleTask) -> Done {
    let mut saved = remote_task(&task);
    saved.position = None;
    saved.etag = None;
    Done::Saved(Box::new(saved))
}

/// Gives the tasks of an account the times that Google's calendar has for
/// them. Returns the lists with tasks that changed.
pub(crate) async fn follow_blocks(engine: &Engine, account_id: i64) -> Result<Vec<i64>> {
    // Most looks find nothing, and write nothing.
    let look = move |c: &rusqlite::Connection| blocks::anything_new(c, account_id);
    if !engine.db.read_async(look).await? {
        return Ok(Vec::new());
    }
    let zone = engine.time_zone();
    let followed = engine
        .db
        .write_async(move |tx| blocks::follow(tx, account_id, zone))
        .await?;
    // Numbers, and nothing of what they are about.
    tracing::info!(
        account = account_id,
        timed = followed.timed,
        cleared = followed.cleared,
        "times of tasks in Google's calendar"
    );
    if !followed.calendars.is_empty() {
        engine.emit(EngineEvent::CalendarChanged {
            calendar_ids: followed.calendars,
        });
    }
    Ok(followed.lists)
}

/// Whether the day of a task is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Day {
    /// When it is another one than before.
    Changed,
    /// In any case: that clears the time the task has there.
    Written,
    /// Never: it follows the task's block in the calendar.
    Follows,
}

/// The fields of `row` that differ from `base`, the copy the changes made
/// here started from (`None`: all of them).
fn patch_for(row: &TaskRow, base: Option<&RemoteTask>, day: Day) -> TaskPatch {
    let changed = |same: &dyn Fn(&RemoteTask) -> bool| base.is_none_or(|b| !same(b));
    let mut patch = TaskPatch::new();
    if changed(&|b| b.title == row.title) {
        patch = patch.title(row.title.clone());
    }
    if changed(&|b| b.notes == row.notes) {
        patch = patch.notes(Some(&row.notes));
    }
    let write_day = match day {
        Day::Changed => changed(&|b| b.due_date.as_deref() == row.service_day()),
        Day::Written => true,
        Day::Follows => false,
    };
    if write_day {
        patch = patch.due(parse_day(row.service_day()));
    }
    if changed(&|b| b.completed_at.is_some() == row.completed_at.is_some()) {
        patch = patch.completed(row.completed_at.map(instant));
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_sort_like_googles() {
        assert_eq!(position_value("00000000000000000000"), Some(0));
        assert_eq!(position_value("00000000002147483647"), Some(2_147_483_647));
        assert!(
            position_value("00000000000000000002") < position_value("00000000000000000010"),
            "as numbers, the same order as the text"
        );
        assert_eq!(position_value("99999999999999999999"), Some(i64::MAX));
        assert_eq!(position_value(""), None);
        assert_eq!(position_value("12ab"), None);
    }
}
