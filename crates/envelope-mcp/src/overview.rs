//! Where an agent starts: what waits for the person, and what there is.

use std::sync::Arc;
use std::time::Duration;

use envelope_cloud::Scope;
use envelope_core::InStep;
use envelope_core::envelope_ical::{EventStatus, PartStat};
use envelope_core::model::{Account, FolderRole, ListFilter, Mailbox, SyncState};
use envelope_core::tasks::{Task, TaskView};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::Access;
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
        )
        .never_has("/properties/mail/properties/from_people/items", "match"),
        tool(
            (
                "list_accounts",
                "List accounts and mailboxes",
                "Lists the person's mail accounts and addresses with their mailboxes and labels, and their calendars, \
                 task lists and address books, each with its id; and what this connection may do. `sync` of an account tells \
                 whether there is no new mail or whether it just didn't arrive in Envelope yet.",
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

// In the schema, for rows that it has told about next to them: every
// conversation of an agent pays for the list of tools.
#[derive(JsonSchema)]
struct Same {}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Mail {
    /// Conversations with unread mail in the inbox.
    unread: i64,
    /// Those from people, newest first.
    from_people: Vec<Conversation>,
    /// Sent mail nobody answered in the time the person set, listed in the same way.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<Same>")]
    no_answer_yet: Vec<Conversation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_to_go_out: Vec<Waiting>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Days {
    today: Vec<Listed>,
    /// As those of today.
    #[schemars(with = "Vec<Same>")]
    tomorrow: Vec<Listed>,
    /// Invitations of the next two months without an answer, listed in the same way.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<Same>")]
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
    /// Accounts of which some mail may be missing here.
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

/// How much of an account's mail of before is here, while it comes.
fn imported(state: &SyncState) -> Option<String> {
    match state {
        SyncState::Syncing {
            fetched,
            total: Some(total),
            ..
        } => Some(format!(
            "{} of {total} messages",
            fetched.unwrap_or_default().min(*total)
        )),
        _ => None,
    }
}

/// Of which accounts, or of this one, there may be more mail than is here.
pub fn problems(access: &Access, only: Option<i64>) -> Vec<String> {
    let accounts = access.accounts.iter();
    let accounts = accounts.filter(|a| only.is_none_or(|id| id == a.id));
    let problem = |a: &Account| {
        let what = match imported(&a.sync) {
            Some(part) => format!("its older mail is still coming in, {part} so far"),
            None => trouble(&a.sync)?.into(),
        };
        Some(format!("{}: {what}.", line(&a.email, 200)))
    };
    accounts.filter_map(problem).collect()
}

/// So much longer than planned an account may take for a look at its server,
/// and is well still, in milliseconds.
const LATE: i64 = 2 * 60_000;
/// How long it is from one look to the next where that is not known yet: some
/// servers are only visited every quarter of an hour.
const LATELY: i64 = 18 * 60_000;

// Whether what is here of an account is all there is.
#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct Sync {
    /// healthy, importing (older mail is still coming in), connecting (ask again in a minute), offline, sign_in_needed or error
    status: &'static str,
    /// When Envelope last had all the mail that the account's server has.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_success: Option<String>,
    /// Seconds since then. 0 while the server tells Envelope of new mail in the inbox as it comes.
    #[serde(skip_serializing_if = "Option::is_none")]
    lag_seconds: Option<i64>,
    /// How large lag_seconds gets, give or take a minute, while all is well.
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_interval_seconds: Option<i64>,
    /// What went wrong, while it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
    /// How much is here, while older mail comes in.
    #[serde(skip_serializing_if = "Option::is_none")]
    imported: Option<String>,
}

/// In seconds, and in full minutes from the first one on: when a server is
/// visited again depends on when it ended the last visit.
fn rhythm(again: Duration) -> i64 {
    let seconds = again.as_secs_f64().ceil() as i64;
    if seconds <= 60 {
        seconds
    } else {
        (seconds + 59) / 60 * 60
    }
}

impl Sync {
    fn new(state: &SyncState, last: Option<InStep>, now: i64, tz: chrono_tz::Tz) -> Sync {
        // As long as its server would say so, nothing is new.
        let since = last.map(|l| if l.told { 0 } else { (now - l.at).max(0) });
        let again = last.and_then(|l| l.again).map(rhythm);
        let late = again.map_or(LATELY, |seconds| seconds * 1000) + LATE;
        let imported = imported(state);
        let (status, error) = match state {
            SyncState::AuthError { message } => ("sign_in_needed", Some(message)),
            SyncState::Offline { message, .. } => ("offline", Some(message)),
            SyncState::Error { message, .. } => ("error", Some(message)),
            _ if imported.is_some() => ("importing", None),
            _ if since.is_some_and(|since| since < late) => ("healthy", None),
            _ => ("connecting", None),
        };
        Sync {
            status,
            last_success: since.map(|since| when::rfc3339(now - since, tz)),
            lag_seconds: since.map(|since| since / 1000),
            expected_interval_seconds: again,
            last_error: error.map(|e| line(e, 300)).filter(|e| !e.is_empty()),
            imported,
        }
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
            let all = list(inbox.clone(), unread(None), 1)?;
            let people = list(inbox, unread(Some("people")), 10)?;
            let silent = list(Mailbox::FollowUp, ListFilter::default(), 5)?;
            Some(Mail {
                unread: all.conversations,
                from_people: show::conversations(access, tz, people.items)?,
                no_answer_yet: show::conversations(access, tz, silent.items)?,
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
            // The times of tasks are told with the tasks.
            let tasks = due.is_some();
            let on = |from, to| -> Result<Vec<_>> {
                let mut all = calendar::occurrences(access, from, to, tz)?;
                all.retain(|o| {
                    o.status != EventStatus::Cancelled
                        && o.my_status != Some(PartStat::Declined)
                        && !(tasks && o.task_id.is_some())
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
            problems: problems(access, None),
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
pub struct Shown {
    id: String,
    address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Other people use this mailbox too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    shared: bool,
    /// Addresses the person can write from, aliases too: for `from` of `create_draft`.
    writes_from: Vec<String>,
    /// Whether its mail here is up to date.
    sync: Sync,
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
    accounts: Vec<Shown>,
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
    let (clock, now, tz) = (Clock::of(&cx), cx.now, cx.tz);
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
            .map(|a| Shown {
                id: Kind::Account.id(a.id),
                address: line(&a.email, 200),
                name: Some(show::account_name(a)).filter(|n| *n != a.email),
                shared: a.config.shared_through.is_some(),
                writes_from: identities
                    .iter()
                    .filter(|i| i.account_id == a.id)
                    .map(|i| line(&i.email, 200))
                    .collect(),
                sync: Sync::new(&a.sync, access.engine().in_step(a.id), now, tz),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_says_how_far_behind_it_is() {
        let now = 1_798_373_400_000;
        let every = |state: SyncState, last: Option<(i64, bool)>, again: Option<u64>| {
            let last = last.map(|(ago, told)| InStep {
                at: now - ago,
                told,
                again: again.map(Duration::from_secs),
            });
            Sync::new(&state, last, now, chrono_tz::UTC)
        };
        let sync = |state, last| every(state, last, Some(300));
        let well = sync(SyncState::Idle, Some((42_500, false)));
        assert_eq!((well.status, well.lag_seconds), ("healthy", Some(42)));
        assert_eq!(well.expected_interval_seconds, Some(300));
        // Its server tells of new mail by itself: nothing is new since.
        let told = sync(SyncState::Idle, Some((600_000, true)));
        assert_eq!((told.status, told.lag_seconds), ("healthy", Some(0)));
        assert_eq!(told.last_success, Some(when::rfc3339(now, chrono_tz::UTC)));

        // A look that is on its way changes nothing, unless the last one is long over: that
        // depends on how often there is one.
        let looks = |ago: i64, again| {
            let sync = every(SyncState::Connecting, Some((ago * 1000, false)), again);
            (sync.status, sync.expected_interval_seconds)
        };
        assert_eq!(looks(60, Some(300)), ("healthy", Some(300)));
        assert_eq!(looks(419, Some(300)), ("healthy", Some(300)));
        assert_eq!(looks(420, Some(300)), ("connecting", Some(300)));
        assert_eq!(looks(100, Some(45)), ("healthy", Some(45)));
        assert_eq!(looks(468, Some(45)), ("connecting", Some(45)));
        // One that ends every connection after five minutes, and is visited every fifteen.
        assert_eq!(looks(468, Some(597)), ("healthy", Some(600)));
        assert_eq!(looks(719, Some(597)), ("healthy", Some(600)));
        assert_eq!(looks(720, Some(597)), ("connecting", Some(600)));
        // It waited for nothing yet.
        assert_eq!(looks(60, None), ("healthy", None));
        assert_eq!(looks(1200, None), ("connecting", None));
        assert_eq!(sync(SyncState::Connecting, None).status, "connecting");

        let comes = SyncState::Syncing {
            folder: None,
            progress: None,
            fetched: Some(1200),
            total: Some(75_000),
        };
        let comes = sync(comes, None);
        assert_eq!((comes.status, comes.lag_seconds), ("importing", None));
        assert_eq!(comes.imported.as_deref(), Some("1200 of 75000 messages"));

        let refused = SyncState::AuthError {
            message: "Wrong password".into(),
        };
        let refused = sync(refused, Some((3_600_000, false)));
        assert_eq!(refused.status, "sign_in_needed");
        assert_eq!(refused.last_error.as_deref(), Some("Wrong password"));
        assert_eq!(refused.lag_seconds, Some(3600));
    }
}
