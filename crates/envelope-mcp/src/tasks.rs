//! The person's tasks.

use std::sync::Arc;

use chrono::NaiveDate;
use chrono_tz::Tz;
use envelope_cloud::Scope;
use envelope_core::tasks::{Task, TaskInput, TaskList, TaskView};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::Access;
use crate::fail::{Fail, Result, told};
use crate::ids::Kind;
use crate::server::{Cx, Does, Needs, Tool, tool};
use crate::show::{self, Clock, OTHERS_WORDS};
use crate::text::{clean, line, quoted};
use crate::when::{self, When};

const PAGE: usize = 50;
const MOST: usize = 200;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            (
                "list_tasks",
                "List tasks",
                "Lists open tasks, those due first first: all of them, or those due up to a day, of one list, or with some words. \
                 Completed ones too when asked for.",
            ),
            Needs::All(&[Scope::TasksRead]),
            Does::Reads,
            list,
        ),
        tool(
            (
                "create_task",
                "Create a task",
                "Adds a task to one of the person's lists. `message` links it to the mail it is about.",
            ),
            Needs::All(&[Scope::TasksWrite]),
            Does::Writes { again: false },
            create,
        ),
        tool(
            (
                "update_task",
                "Change a task",
                "Changes a task: what you give, the rest stays. `done: true` completes it, `done: false` opens it again. \
                 A task that repeats comes back with its next day.",
            ),
            Needs::All(&[Scope::TasksWrite, Scope::TasksRead]),
            Does::Destroys { again: true },
            update,
        ),
    ]
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Shown {
    pub id: String,
    pub title: String,
    /// The day, or day and time, it is due.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// How long it takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
    /// overdue, important, repeats, done
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub list: String,
    /// Subtasks done, of how many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtasks: Option<String>,
    /// The task it is a part of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_of: Option<String>,
}

/// The day a task is due, on the person's clock.
fn due_day(t: &Task, tz: Tz) -> Option<NaiveDate> {
    match t.due_at {
        Some(at) => Some(when::local(at, tz).date_naive()),
        None => NaiveDate::parse_from_str(t.due_date.as_deref()?, "%Y-%m-%d").ok(),
    }
}

pub fn shown(t: &Task, lists: &[TaskList], now: i64, tz: Tz) -> Shown {
    let due = due_day(t, tz);
    let late = match t.due_at {
        // With an end, not before that.
        Some(at) => at + t.minutes.unwrap_or_default() * 60_000 < now,
        None => due.is_some_and(|d| d < when::local(now, tz).date_naive()),
    };
    let mut marks = Vec::new();
    for (is, mark) in [
        (late && t.completed_at.is_none(), "overdue"),
        (t.important, "important"),
        (t.repeats, "repeats"),
        (t.completed_at.is_some(), "done"),
    ] {
        if is {
            marks.push(mark);
        }
    }
    Shown {
        id: Kind::Task.id(t.id),
        title: line(&t.title, 300),
        due: match t.due_at {
            Some(at) => Some(when::rfc3339(at, tz)),
            None => due.map(|d| d.to_string()),
        },
        minutes: t.minutes,
        marks,
        notes: Some(line(&t.notes, 500)).filter(|n| !n.is_empty()),
        list: lists
            .iter()
            .find(|l| l.id == t.list_id)
            .map(|l| line(&l.name, 80))
            .unwrap_or_default(),
        subtasks: (t.subtask_count > 0).then(|| format!("{}/{}", t.subtasks_done, t.subtask_count)),
        part_of: t.parent_id.map(|p| Kind::Task.id(p)),
    }
}

/// Tasks in the order they are due; those without a day last.
pub fn sorted(mut all: Vec<Task>, tz: Tz) -> Vec<Task> {
    all.sort_by_key(|t| {
        let day = due_day(t, tz);
        (
            t.completed_at.is_some(),
            day.is_none(),
            day,
            t.due_at.unwrap_or(i64::MAX),
            t.id,
        )
    });
    all
}

/// Whether a task is due on a day or before it.
pub fn due_by(t: &Task, day: NaiveDate, tz: Tz) -> bool {
    due_day(t, tz).is_some_and(|d| d <= day)
}

fn list_named(access: &Access, name: &str) -> Result<TaskList> {
    let all = access.task_lists()?;
    show::named(&all, Kind::TaskList, name, |l| l.id, |l| &l.name)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// One list, by id or name.
    list: Option<String>,
    /// Only tasks due on this day or before it (overdue ones too): 2026-12-28.
    due_by: Option<String>,
    /// Words of the title or notes.
    query: Option<String>,
    /// Completed ones as well; needs `list`.
    #[serde(default)]
    completed: bool,
    /// Tasks per page: 50 unless given, 200 at most.
    limit: Option<u32>,
    /// `next_cursor` of the page before, with the same other arguments.
    cursor: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Tasks {
    note: &'static str,
    #[serde(flatten)]
    clock: Clock,
    tasks: Vec<Shown>,
    /// How many more.
    more: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

async fn list(cx: Arc<Cx>, args: ListArgs) -> Result<Tasks> {
    let (now, tz) = (cx.now, cx.tz);
    let due = match args.due_by.as_deref().map(|d| when::parse(d, tz, false)) {
        None => None,
        Some(day) => Some(match day? {
            When::Day(day) => day,
            When::At(at) => when::local(at, tz).date_naive(),
        }),
    };
    let at: usize = match args.cursor.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(c) => c
            .strip_prefix('p')
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| Fail::Told("That cursor is not one of `next_cursor`.".into()))?,
    };
    if args.completed && args.list.is_none() {
        return told("Give a `list` to see completed tasks as well.");
    }
    cx.note(format!(
        "{} {}",
        args.list.as_deref().unwrap_or_default(),
        args.query.as_deref().unwrap_or_default()
    ));
    let name = args.list.clone();
    let (one, lists) = cx
        .run(move |access| {
            let one = name.map(|n| list_named(access, &n)).transpose()?;
            Ok((one, access.task_lists()?))
        })
        .await?;
    let view = one.as_ref().map_or(TaskView::All, |l| TaskView::List(l.id));
    let mut all = cx.engine().tasks_query(view, args.completed).await?;
    let words = crate::query::words(args.query.as_deref().unwrap_or_default())?;
    all.retain(|t| {
        let text = format!("{} {}", t.title, t.notes).to_lowercase();
        lists.iter().any(|l| l.id == t.list_id)
            && due.is_none_or(|d| due_by(t, d, tz))
            && words.iter().all(|w| text.contains(w))
    });
    let total = all.len();
    let limit = args.limit.map_or(PAGE, |l| l as usize).clamp(1, MOST);
    let tasks: Vec<Shown> = sorted(all, tz)
        .iter()
        .skip(at)
        .take(limit)
        .map(|t| shown(t, &lists, now, tz))
        .collect();
    let after = at + tasks.len();
    Ok(Tasks {
        note: OTHERS_WORDS,
        clock: Clock::of(&cx),
        more: total.saturating_sub(after),
        next_cursor: (after < total && !tasks.is_empty()).then(|| format!("p{after}")),
        tasks,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    title: String,
    notes: Option<String>,
    /// 2026-12-28, or 2026-12-28T09:00.
    due: Option<String>,
    /// How long it takes from the time it is due.
    minutes: Option<u32>,
    #[serde(default)]
    important: bool,
    /// The list, by id or name; the person's usual one unless given.
    list: Option<String>,
    /// The message it is about (msg_…).
    message: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Saved {
    note: &'static str,
    result: &'static str,
    task: Shown,
}

/// The day and time a task is due, as the engine takes them.
type Due = (Option<Option<String>>, Option<Option<i64>>);

/// An empty text takes the day away.
fn due(text: Option<&str>, tz: Tz) -> Result<Due> {
    Ok(match text.map(str::trim) {
        None => (None, None),
        Some("") => (Some(None), Some(None)),
        Some(t) => match when::parse(t, tz, false)? {
            When::Day(day) => (Some(Some(day.to_string())), Some(None)),
            When::At(at) => {
                let day = when::local(at, tz).date_naive().to_string();
                (Some(Some(day)), Some(Some(at)))
            }
        },
    })
}

/// How long a task takes, as the engine has it: 0 takes it away.
fn length(minutes: Option<u32>) -> Option<Option<i64>> {
    minutes.map(|m| Some(i64::from(m)).filter(|m| *m > 0))
}

fn writable(list: &TaskList) -> Result<()> {
    if list.read_only {
        told(format!(
            "The list {} can only be read.",
            quoted(&list.name, 80)
        ))
    } else {
        Ok(())
    }
}

async fn create(cx: Arc<Cx>, args: CreateArgs) -> Result<Saved> {
    let title = line(&args.title, 500);
    if title.is_empty() {
        return told("Give the task a `title`.");
    }
    cx.note(&title);
    let message = args
        .message
        .as_deref()
        .map(|m| Kind::Message.parse(m))
        .transpose()?;
    if message.is_some() {
        cx.need(&[Scope::MailRead])?;
    }
    let (now, tz) = (cx.now, cx.tz);
    let (input, lists) = cx
        .run(move |access| {
            if let Some(id) = message {
                access.message(id)?;
            }
            let lists = access.task_lists()?;
            let list = match &args.list {
                Some(name) => list_named(access, name)?,
                None => lists
                    .iter()
                    .filter(|l| !l.read_only)
                    .max_by_key(|l| l.is_default)
                    .cloned()
                    .ok_or_else(|| {
                        Fail::Told(
                            "This connection covers no task list that can be written to.".into(),
                        )
                    })?,
            };
            writable(&list)?;
            let (due_date, due_at) = due(args.due.as_deref(), tz)?;
            let input = TaskInput {
                list_id: list.id,
                title,
                notes: args.notes.as_deref().map(clean),
                due_date,
                due_at,
                minutes: length(args.minutes),
                important: Some(args.important),
                from_message: message,
                ..TaskInput::default()
            };
            Ok((input, lists))
        })
        .await?;
    cx.makes().await?;
    let task = cx.engine().create_task(input).await?;
    Ok(Saved {
        note: OTHERS_WORDS,
        result: "Added.",
        task: shown(&task, &lists, now, tz),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// The task (task_…).
    id: String,
    /// Completes it, or opens it again.
    done: Option<bool>,
    title: Option<String>,
    notes: Option<String>,
    /// 2026-12-28, or 2026-12-28T09:00; empty for no day.
    due: Option<String>,
    /// How long it takes; 0 for not known.
    minutes: Option<u32>,
    important: Option<bool>,
    /// Move it to this list, by id or name.
    list: Option<String>,
}

async fn update(cx: Arc<Cx>, args: UpdateArgs) -> Result<Saved> {
    let id = Kind::Task.parse(&args.id)?;
    let done = args.done;
    let changes = args.title.is_some()
        || args.notes.is_some()
        || args.due.is_some()
        || args.minutes.is_some()
        || args.important.is_some()
        || args.list.is_some();
    if !changes && done.is_none() {
        return told("Say what to change.");
    }
    let (now, tz) = (cx.now, cx.tz);
    cx.run(move |access| access.task(id).map(|_| ())).await?;
    let task = cx.engine().task(id).await?;
    cx.note(&task.title);
    let old = task.title.clone();
    let (input, lists) = cx
        .run(move |access| {
            let now_in = access.task(id)?;
            writable(&now_in)?;
            let list = match &args.list {
                Some(name) => list_named(access, name)?,
                None => now_in,
            };
            writable(&list)?;
            let title = args.title.as_deref().map(|t| line(t, 500));
            if title.as_deref() == Some("") {
                return told("A task needs a title.");
            }
            let (due_date, due_at) = due(args.due.as_deref(), tz)?;
            let input = TaskInput {
                list_id: list.id,
                title: title.unwrap_or(old),
                notes: args.notes.as_deref().map(clean),
                due_date,
                due_at,
                minutes: length(args.minutes),
                important: args.important,
                ..TaskInput::default()
            };
            Ok((input, access.task_lists()?))
        })
        .await?;
    let mut task = task;
    if changes {
        task = cx.engine().update_task(id, input).await?;
    }
    if let Some(done) = done.filter(|d| *d != task.completed_at.is_some()) {
        // Moving it may have given it another id.
        task = cx.engine().complete_task(task.id, done).await?;
    }
    Ok(Saved {
        note: OTHERS_WORDS,
        result: "Changed.",
        task: shown(&task, &lists, now, tz),
    })
}
