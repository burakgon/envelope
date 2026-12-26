//! Where an agent starts: what waits for the person, and what there is.

use std::sync::Arc;

use envelope_cloud::Scope;
use envelope_core::envelope_ical::{EventStatus, PartStat};
use envelope_core::model::{FolderRole, ListFilter, Mailbox, SyncState};
use envelope_core::tasks::{Task, TaskView};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::calendar::{self, Listed};
use crate::drafts::{self, Waiting};
use crate::fail::Result;
use crate::ids::Kind;
use crate::server::{Cx, Does, Needs, Tool, tool};
use crate::show::{self, Clock, Conversation, OTHERS_MAIL, OTHERS_WORDS};
use crate::text::line;
use crate::{mail, tasks, when};

const DAY: i64 = 86_400_000;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            (
                "overview",
                "What needs attention",
                "A short look at what waits for the person right now: unread mail from people, sent mail nobody answered, \
                 invitations without an answer, today's and tomorrow's events, tasks due, and mail waiting to go out. \
                 Also tells the current time and the person's time zone. A good first call.",
            ),
            Needs::Any(&[Scope::MailRead, Scope::CalendarRead, Scope::TasksRead]),
            Does::Reads,
            overview,
        ),
        tool(
            (
                "list_accounts",
                "List accounts and mailboxes",
                "Lists the person's mail accounts and addresses with their mailboxes and labels, and their calendars, \
                 task lists and address books, each with its id; and what this connection may do.",
            ),
            Needs::Any(&[
                Scope::MailRead,
                Scope::CalendarRead,
                Scope::ContactsRead,
                Scope::TasksRead,
            ]),
            Does::Reads,
            accounts,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Mail {
    /// Conversations with unread mail in the inbox.
    unread: i64,
    /// Those from people, newest first.
    from_people: Vec<Conversation>,
    /// Sent mail nobody answered in the time the person set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    no_answer_yet: Vec<Conversation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_to_go_out: Vec<Waiting>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Days {
    today: Vec<Listed>,
    tomorrow: Vec<Listed>,
    /// Invitations of the next two months without an answer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    to_answer: Vec<Listed>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Overview {
    note: &'static str,
    #[serde(flatten)]
    clock: Clock,
    #[serde(skip_serializing_if = "Option::is_none")]
    mail: Option<Mail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calendar: Option<Days>,
    /// Due today or before.
    #[serde(skip_serializing_if = "Option::is_none")]
    tasks: Option<Vec<tasks::Shown>>,
    /// Why there is no mail.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    /// Accounts that don't work right now: what is shown of them may be old.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<String>,
}

fn trouble(state: &SyncState) -> Option<&'static str> {
    match state {
        SyncState::AuthError { .. } => Some("the person has to sign in to it again in Envelope"),
        SyncState::Offline { .. } => Some("its server can't be reached right now"),
        SyncState::Error { .. } => Some("something went wrong with its last sync"),
        _ => None,
    }
}

async fn overview(cx: Arc<Cx>, _: Nothing) -> Result<Overview> {
    let (now, tz) = (cx.now, cx.tz);
    let due: Option<Vec<Task>> = if cx.grant.allows(Scope::TasksRead) {
        Some(cx.engine().tasks_query(TaskView::All, false).await?)
    } else {
        None
    };
    let clock = Clock::of(&cx);
    cx.run(move |access| {
        let today = when::local(now, tz).date_naive();
        let mail = if access.may(Scope::MailRead) {
            let list = |list, filter, limit| {
                let wanted = mail::Wanted {
                    list,
                    filter,
                    search: None,
                    account: None,
                };
                mail::page(access, wanted, None, limit)
            };
            let inbox = Mailbox::Unified {
                role: FolderRole::Inbox,
            };
            let unread = |category: Option<&str>| ListFilter {
                unread: true,
                category: category.map(Into::into),
                ..ListFilter::default()
            };
            let (some, more, _) = list(inbox.clone(), unread(None), 1)?;
            let (people, ..) = list(inbox, unread(Some("people")), 10)?;
            let (silent, ..) = list(Mailbox::FollowUp, ListFilter::default(), 5)?;
            Some(Mail {
                unread: some.len() as i64 + more,
                from_people: show::conversations(access, tz, people)?,
                no_answer_yet: show::conversations(access, tz, silent)?,
                waiting_to_go_out: drafts::outbox(access, tz)?,
            })
        } else {
            None
        };
        let calendar = if access.may(Scope::CalendarRead) {
            let start = when::day_start(today, tz);
            let tomorrow = when::next_day(today);
            let next = when::day_start(tomorrow, tz);
            let end = when::day_start(when::next_day(tomorrow), tz);
            let on = |from, to| -> Result<Vec<_>> {
                let mut all = calendar::occurrences(access, from, to, tz)?;
                all.retain(|o| {
                    o.status != EventStatus::Cancelled && o.my_status != Some(PartStat::Declined)
                });
                Ok(all)
            };
            let listed = |all: &[_]| calendar::listed_all(access, all, tz);
            let mut open = calendar::occurrences(access, now, now + 60 * DAY, tz)?;
            open.retain(|o| {
                o.my_status == Some(PartStat::NeedsAction) && o.status != EventStatus::Cancelled
            });
            // One line for a series.
            let mut seen = std::collections::HashSet::new();
            open.retain(|o| seen.insert(o.event_id));
            open.truncate(10);
            Some(Days {
                today: listed(&on(start, next)?)?,
                tomorrow: listed(&on(next, end)?)?,
                to_answer: listed(&open)?,
            })
        } else {
            None
        };
        let tasks = match due {
            Some(mut due) => {
                let lists = access.task_lists()?;
                due.retain(|t| {
                    lists.iter().any(|l| l.id == t.list_id) && tasks::due_by(t, today, tz)
                });
                Some(
                    tasks::sorted(due, tz)
                        .iter()
                        .take(20)
                        .map(|t| tasks::shown(t, &lists, now, tz))
                        .collect(),
                )
            }
            None => None,
        };
        Ok(Overview {
            note: OTHERS_MAIL,
            clock,
            mail,
            calendar,
            tasks,
            hint: access.no_mail(),
            problems: access
                .accounts
                .iter()
                .filter_map(|a| trouble(&a.sync).map(|t| format!("{}: {t}.", line(&a.email, 200))))
                .collect(),
        })
    })
    .await
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Place {
    id: String,
    name: String,
    /// inbox, sent, drafts, archive, junk or trash
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    /// Conversations carry labels next to the mailbox they are in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    label: bool,
    #[serde(skip_serializing_if = "show::is_zero")]
    unread: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Account {
    id: String,
    address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Addresses the person can write from.
    writes_from: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mailboxes: Vec<Place>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Named {
    id: String,
    name: String,
    /// Can only be read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    read_only: bool,
    /// Where new ones go.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    usual: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Accounts {
    note: &'static str,
    #[serde(flatten)]
    clock: Clock,
    accounts: Vec<Account>,
    /// Why there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    calendars: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    task_lists: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    address_books: Vec<Named>,
    /// What the person allowed this connection.
    allowed: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_allowed: Vec<&'static str>,
    /// Some of the person's accounts are not open to this connection.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    some_accounts_only: bool,
}

async fn accounts(cx: Arc<Cx>, _: Nothing) -> Result<Accounts> {
    let clock = Clock::of(&cx);
    cx.run(move |access| {
        let folders = if access.may(Scope::MailRead) {
            access.folders()?
        } else {
            Vec::new()
        };
        let identities = access.engine().identities()?;
        let accounts = access
            .accounts
            .iter()
            .map(|a| Account {
                id: Kind::Account.id(a.id),
                address: line(&a.email, 200),
                name: Some(show::account_name(a)).filter(|n| *n != a.email),
                writes_from: identities
                    .iter()
                    .filter(|i| i.account_id == a.id)
                    .map(|i| line(&i.email, 200))
                    .collect(),
                problem: trouble(&a.sync),
                mailboxes: folders
                    .iter()
                    .filter(|f| f.account_id == a.id)
                    .take(200)
                    .map(|f| Place {
                        id: Kind::Folder.id(f.id),
                        name: line(&f.path, 120),
                        role: f.role.map(|r| r.as_str()),
                        label: f.kind == "label" && f.role.is_none(),
                        unread: f.unread_count,
                    })
                    .collect(),
            })
            .collect();
        let calendars = if access.may(Scope::CalendarRead) {
            access.calendars()?
        } else {
            Vec::new()
        };
        let lists = if access.may(Scope::TasksRead) {
            access.task_lists()?
        } else {
            Vec::new()
        };
        let books = if access.may(Scope::ContactsRead) {
            access.books()?
        } else {
            Vec::new()
        };
        let (mut allowed, mut not_allowed) = (Vec::new(), Vec::new());
        for scope in Scope::ALL.iter().copied() {
            // The app's own is not for agents.
            if scope == Scope::App {
                continue;
            }
            if access.may(scope) {
                allowed.push(scope.as_str());
            } else {
                not_allowed.push(scope.as_str());
            }
        }
        Ok(Accounts {
            note: OTHERS_WORDS,
            clock,
            accounts,
            hint: access.no_mail(),
            calendars: calendars
                .iter()
                .map(|c| Named {
                    id: Kind::Calendar.id(c.id),
                    name: line(&c.name, 80),
                    read_only: c.read_only,
                    usual: c.is_default,
                })
                .collect(),
            task_lists: lists
                .iter()
                .map(|l| Named {
                    id: Kind::TaskList.id(l.id),
                    name: line(&l.name, 80),
                    read_only: l.read_only,
                    usual: l.is_default,
                })
                .collect(),
            address_books: books
                .iter()
                .map(|b| Named {
                    id: Kind::Book.id(b.id),
                    name: line(&b.name, 80),
                    read_only: b.read_only,
                    usual: false,
                })
                .collect(),
            allowed,
            not_allowed,
            some_accounts_only: access.limited(),
        })
    })
    .await
}
