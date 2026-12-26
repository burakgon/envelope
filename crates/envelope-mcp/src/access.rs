//! A mailbox as one grant sees it. Every id that comes in and every list that
//! goes out passes here: ids are small numbers, so an agent can guess them,
//! and what it may not reach must look like what does not exist.

use std::collections::HashMap;
use std::sync::Arc;

use envelope_cloud::{Grant, Mailbox, Scope};
use envelope_core::Engine;
use envelope_core::calendar::CalendarView;
use envelope_core::contacts::ContactBook;
use envelope_core::db::contacts as condb;
use envelope_core::db::misc::OutboxMeta;
use envelope_core::db::tasks as tdb;
use envelope_core::model::{Account, Address, Draft, Folder};
use envelope_core::tasks::TaskList;

use crate::fail::{Fail, Result};
use crate::ids::Kind;

/// A message or invitation in the outbox.
pub struct Queued {
    pub id: i64,
    pub subject: String,
    pub to: Vec<Address>,
    pub send_at: i64,
    pub state: String,
    pub error: Option<String>,
}

pub struct Access {
    mailbox: Arc<Mailbox>,
    pub grant: Arc<Grant>,
    /// The accounts in use that the grant covers.
    pub accounts: Vec<Account>,
}

impl Access {
    pub fn new(mailbox: Arc<Mailbox>, grant: Arc<Grant>) -> Result<Access> {
        let mut accounts = mailbox.accounts()?;
        accounts.retain(|a| a.enabled && grant.allows_account(a.id));
        Ok(Access {
            mailbox,
            grant,
            accounts,
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.mailbox
    }

    pub fn may(&self, scope: Scope) -> bool {
        self.grant.allows(scope)
    }

    /// Why there is no mail at all, where that is so.
    pub fn no_mail(&self) -> Option<&'static str> {
        if !self.accounts.is_empty() {
            None
        } else if self.limited() {
            Some("This connection covers no mail account that is in use.")
        } else {
            Some("No mail account is in use in Envelope yet: the person can add one there.")
        }
    }

    /// Whether the grant covers some accounts only.
    pub fn limited(&self) -> bool {
        self.grant.accounts.is_some()
    }

    pub fn has(&self, account: i64) -> bool {
        self.accounts.iter().any(|a| a.id == account)
    }

    /// What belongs to no account (a calendar, list or address book of
    /// Envelope itself, a subscription) is the person's as a whole: a grant
    /// for some accounts does not cover it.
    fn has_or_free(&self, account: Option<i64>) -> bool {
        match account {
            Some(id) => self.has(id),
            None => !self.limited(),
        }
    }

    pub fn account(&self, id: i64) -> Result<&Account> {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| Kind::Account.gone(id))
    }

    /// An account by its id or address.
    pub fn account_named(&self, text: &str) -> Result<&Account> {
        let t = text.trim();
        if let Some(a) = self
            .accounts
            .iter()
            .find(|a| a.email.eq_ignore_ascii_case(t) || Kind::Account.id(a.id) == t)
        {
            return Ok(a);
        }
        Err(Fail::Told(format!(
            "There is no account {}. There is: {}.",
            crate::text::quoted(t, 80),
            self.accounts
                .iter()
                .map(|a| a.email.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    /// `AND column IN (…)`, for a query over mail.
    pub fn only(&self, column: &str) -> String {
        let ids: Vec<String> = self.accounts.iter().map(|a| a.id.to_string()).collect();
        // Nothing is in an empty list.
        format!(" AND {column} IN ({})", ids.join(","))
    }

    /// The account of a row, when it exists and the grant covers it.
    fn owner(&self, sql: &str, id: i64, kind: Kind) -> Result<i64> {
        let owner: Option<i64> = self.engine().db.read(|c| {
            let mut st = c.prepare_cached(sql)?;
            let mut rows = st.query([id])?;
            Ok(match rows.next()? {
                Some(r) => r.get(0)?,
                None => None,
            })
        })?;
        owner.filter(|a| self.has(*a)).ok_or_else(|| kind.gone(id))
    }

    pub fn conversation(&self, id: i64) -> Result<i64> {
        self.owner(
            "SELECT account_id FROM threads WHERE id = ?",
            id,
            Kind::Conversation,
        )
    }

    pub fn message(&self, id: i64) -> Result<i64> {
        self.owner(
            "SELECT account_id FROM messages WHERE id = ?",
            id,
            Kind::Message,
        )
    }

    pub fn attachment(&self, id: i64) -> Result<i64> {
        self.owner(
            "SELECT m.account_id FROM attachments a JOIN messages m ON m.id = a.message_id WHERE a.id = ?",
            id,
            Kind::Attachment,
        )
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut folders = self.engine().folders()?;
        folders.retain(|f| self.has(f.account_id) && !f.hidden && f.selectable);
        Ok(folders)
    }

    pub fn folder(&self, id: i64) -> Result<Folder> {
        self.folders()?
            .into_iter()
            .find(|f| f.id == id)
            .ok_or_else(|| Kind::Folder.gone(id))
    }

    /// Leaves out drafts of accounts not covered, and those that go out from
    /// one: a draft in one account can be written from an address of another.
    fn covered(&self, mut drafts: Vec<Draft>) -> Result<Vec<Draft>> {
        let identities = self.engine().identities()?;
        let (_, hidden) = self.my_addresses()?;
        drafts.retain(|d| {
            let identity = identities.iter().find(|i| Some(i.id) == d.data.identity_id);
            let from = d.data.from.as_ref().map(|f| f.email.to_lowercase());
            self.has(d.data.account_id)
                && identity.is_none_or(|i| self.has(i.account_id))
                && from.is_none_or(|f| !hidden.contains(&f))
        });
        Ok(drafts)
    }

    pub fn draft(&self, id: i64) -> Result<Draft> {
        self.owner(
            "SELECT account_id FROM drafts WHERE id = ?",
            id,
            Kind::Draft,
        )?;
        self.covered(vec![self.engine().draft(id)?])?
            .pop()
            .ok_or_else(|| Kind::Draft.gone(id))
    }

    pub fn drafts(&self) -> Result<Vec<Draft>> {
        self.covered(self.engine().drafts()?)
    }

    /// What has not gone out yet, without the messages themselves: those can
    /// be large.
    pub fn outbox(&self) -> Result<Vec<Queued>> {
        let only = self.only("account_id");
        Ok(self.engine().db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT id, meta, send_at, state, error FROM outbox
                 WHERE state != 'sent'{only} ORDER BY send_at, id"
            ))?;
            let rows = st.query_map([], |r| {
                let meta: OutboxMeta =
                    serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default();
                Ok(Queued {
                    id: r.get(0)?,
                    subject: meta.subject,
                    to: meta.to,
                    send_at: r.get(2)?,
                    state: r.get(3)?,
                    error: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?)
    }

    pub fn calendars(&self) -> Result<Vec<CalendarView>> {
        let mut calendars = self.engine().calendars()?;
        calendars.retain(|c| self.has_or_free(c.account_id));
        Ok(calendars)
    }

    /// The calendar an event is on.
    pub fn event(&self, id: i64) -> Result<CalendarView> {
        let calendar: Option<i64> = self.engine().db.read(|c| {
            // 3: deleted here, and waiting for the server to hear about it.
            let mut st = c.prepare_cached(
                "SELECT calendar_id FROM events WHERE id = ? AND local_state != 3",
            )?;
            let mut rows = st.query([id])?;
            Ok(match rows.next()? {
                Some(r) => Some(r.get(0)?),
                None => None,
            })
        })?;
        self.calendars()?
            .into_iter()
            .find(|c| Some(c.id) == calendar)
            .ok_or_else(|| Kind::Event.gone(id))
    }

    pub fn books(&self) -> Result<Vec<ContactBook>> {
        let mut books = self.engine().contact_books()?;
        books.retain(|b| self.has_or_free(b.account_id));
        // Mailboxes from before December 2026 call their own "On this computer".
        for own in books.iter_mut().filter(|b| b.account_id.is_none()) {
            own.name = "In Envelope".into();
        }
        Ok(books)
    }

    pub fn contact(&self, id: i64) -> Result<condb::ContactRow> {
        let row = self
            .engine()
            .db
            .read(|c| condb::get_contact(c, id))
            .map_err(|e| missing(e, Kind::Contact, id))?;
        if row.local_state == 3 || !self.books()?.iter().any(|b| b.id == row.book_id) {
            return Err(Kind::Contact.gone(id));
        }
        Ok(row)
    }

    pub fn task_lists(&self) -> Result<Vec<TaskList>> {
        let mut lists = self.engine().task_lists()?;
        lists.retain(|l| self.has_or_free(l.account_id));
        Ok(lists)
    }

    pub fn task(&self, id: i64) -> Result<TaskList> {
        let row = self
            .engine()
            .db
            .read(|c| tdb::get_task(c, id))
            .map_err(|e| missing(e, Kind::Task, id))?;
        self.task_lists()?
            .into_iter()
            .find(|l| l.id == row.list_id && row.local_state != 3)
            .ok_or_else(|| Kind::Task.gone(id))
    }

    /// Names of the mailboxes a conversation is in.
    pub fn folder_names(&self) -> Result<HashMap<i64, String>> {
        Ok(self
            .folders()?
            .into_iter()
            .map(|f| (f.id, crate::text::line(&f.path, 80)))
            .collect())
    }

    /// The person's own addresses among the accounts covered, and those of
    /// other accounts (which must not be given away).
    pub fn my_addresses(&self) -> Result<(Vec<String>, Vec<String>)> {
        let all = self.engine().accounts()?;
        let identities = self.engine().identities()?;
        let (mut mine, mut others) = (Vec::new(), Vec::new());
        let each = all
            .iter()
            .map(|a| (a.id, &a.email))
            .chain(identities.iter().map(|i| (i.account_id, &i.email)));
        for (account, email) in each {
            let email = email.to_lowercase();
            let list = if self.has(account) {
                &mut mine
            } else {
                &mut others
            };
            if !list.contains(&email) {
                list.push(email);
            }
        }
        others.retain(|e| !mine.contains(e));
        Ok((mine, others))
    }
}

fn missing(e: envelope_core::Error, kind: Kind, id: i64) -> Fail {
    match e {
        envelope_core::Error::NotFound(_) => kind.gone(id),
        e => e.into(),
    }
}
