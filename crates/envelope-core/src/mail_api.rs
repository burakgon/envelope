//! Mail operations exposed to the UI. Changes are applied locally first
//! (instant UI) and queued for the server.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};

use crate::db::mail::{self, FolderRow};
use crate::db::misc::{self, OpItem, PendingOp};
use crate::db::now_ms;
use crate::engine::{Engine, ImapSlot, STORE_PATIENCE};
use crate::error::{Error, Result};
use crate::model::*;
use crate::uploads::safe_file_name;

/// Delay before moves hit the server, so they can be undone cheaply.
const UNDO_WINDOW_MS: i64 = if cfg!(test) { 3_000 } else { 6_000 };
/// How long to wait for the store once a message is in the outbox. It goes out
/// in any case.
pub(crate) const SEND_STORE_PATIENCE: std::time::Duration = std::time::Duration::from_secs(3);

/// The largest message whose source is shown by a server: as text and as JSON
/// a hostile one takes ten times its size.
const MAX_SHOWN_SOURCE: usize = 25 << 20;

/// The largest message a server takes apart or sends on. Few servers of mail
/// take more than 50 MB.
pub(crate) const MAX_WHOLE_SOURCE: usize = 60 << 20;

/// How many messages [`Engine::load_bodies`] opens at once.
const BODIES_AT_ONCE: usize = 1000;

/// How much text of messages one answer of a server has, as JSON. A person can
/// ask for several at a time, and each is in memory more than once.
pub(crate) const MAX_ANSWER: usize = 32 << 20;
const TOO_LARGE: &str = "This message is too large to be shown. Save it instead.";

/// The length of a text in JSON, where one byte can become six.
pub(crate) fn in_json(text: &str) -> usize {
    let more = |b: u8| match b {
        b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 1,
        0..0x20 => 5,
        _ => 0,
    };
    text.bytes().map(|b| 1 + more(b)).sum()
}

/// What one person may have on a server of the things that are answered all
/// at once, whenever the interface starts: a draft (with the pictures in its
/// text), all of them, the signatures, and what the outbox says about its
/// messages. Attached files do not count.
const DRAFT_SIZE: usize = 10 << 20;
const DRAFTS_SIZE: usize = 64 << 20;
const IDENTITIES_SIZE: usize = 16 << 20;
const OUTBOX_SIZE: usize = 16 << 20;

/// Information needed to revert an action.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoToken {
    pub account_ops: Vec<(i64, i64)>,
    /// message id → previous (folder id, uid) locations
    pub locations: Vec<(i64, Vec<(i64, Option<u32>)>)>,
    pub flags: Vec<(i64, i64)>,
    pub snoozed: Vec<(i64, Option<i64>)>,
}

/// What "Mark all as read" changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkedRead {
    /// Conversations marked read (messages, in a list of messages one by one).
    pub threads: i64,
    /// Messages that were unread: marking them unread again undoes it.
    pub message_ids: Vec<i64>,
}

/// A conversation of a list, with its account (the folder an action takes it out of depends on it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRef {
    pub id: i64,
    pub account_id: i64,
}

/// A change to the follow-up reminders of conversations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum FollowUpChange {
    /// No more reminders ("Done").
    Done,
    /// Remind again at this time (unix ms) unless someone replies first.
    RemindAt { at: i64 },
    /// Back in Follow up, as when the reminder came due (undo).
    Due,
}

/// What an action takes: whole conversations, or single messages (from a list
/// that shows them one by one).
#[derive(Debug, Clone, Copy)]
enum Picked<'a> {
    Threads(&'a [i64]),
    Messages(&'a [i64]),
}

impl Picked<'_> {
    /// The messages taken, by account, and their conversations. Ids that are
    /// gone are left out.
    fn by_account(
        &self,
        c: &rusqlite::Connection,
    ) -> Result<(BTreeMap<i64, Vec<i64>>, BTreeSet<i64>)> {
        let mut by_account: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        let mut threads = BTreeSet::new();
        match self {
            Picked::Threads(ids) => {
                let mut of_account: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
                let mut st = c.prepare_cached("SELECT account_id FROM threads WHERE id = ?")?;
                for t in *ids {
                    let account: Option<i64> =
                        rusqlite::OptionalExtension::optional(st.query_row([t], |r| r.get(0)))?;
                    if let Some(account) = account {
                        of_account.entry(account).or_default().push(*t);
                        threads.insert(*t);
                    }
                }
                for (account, tids) in of_account {
                    by_account.insert(account, mail::thread_message_ids(c, &tids, None)?);
                }
            }
            Picked::Messages(ids) => {
                let mut st =
                    c.prepare_cached("SELECT account_id, thread_id FROM messages WHERE id = ?")?;
                for m in *ids {
                    let row: Option<(i64, i64)> = rusqlite::OptionalExtension::optional(
                        st.query_row([m], |r| Ok((r.get(0)?, r.get(1)?))),
                    )?;
                    if let Some((account, thread)) = row {
                        let list = by_account.entry(account).or_default();
                        if !list.contains(m) {
                            list.push(*m);
                        }
                        threads.insert(thread);
                    }
                }
            }
        }
        Ok((by_account, threads))
    }
}

/// A connection that nobody used for this long may be closed by now.
const UNUSED: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(60)
};

impl Engine {
    // ----- listing -------------------------------------------------------------

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.db.read(mail::list_folders)
    }

    /// A page of a list: conversations, or messages one by one (`q.messages`,
    /// as rows whose `id` is the message's and `thread_id` its conversation's).
    pub fn threads(&self, q: &ThreadQuery) -> Result<ThreadPage> {
        let search = q
            .search
            .as_deref()
            .and_then(|s| crate::search::compile_in(s, self.time_zone()));
        self.db.read(|c| {
            let sql = mail::list_sql(c, &q.mailbox, &q.filter, search, q.sort, q.messages)?;
            mail::query_threads(c, &sql, q.offset.max(0), q.limit.clamp(1, 500))
        })
    }

    /// A conversation. On a server the bodies of a very large one do not all come at once: those
    /// that are `None` are there for [`Engine::load_bodies`], in parts.
    pub fn thread(&self, id: i64) -> Result<ThreadDetail> {
        let bodies = if self.is_hosted() {
            16 << 20
        } else {
            usize::MAX
        };
        self.db.read(|c| mail::get_thread(c, id, bodies))
    }

    /// One message as a list of messages one by one opens it: its row as
    /// `thread`, the message, and the `conversation` it is in.
    pub fn message(&self, id: i64) -> Result<ThreadDetail> {
        self.db.read(|c| mail::get_message_detail(c, id))
    }

    /// Downloads missing bodies (if any) and returns the messages, each once.
    pub async fn load_bodies(&self, mut message_ids: Vec<i64>) -> Result<Vec<MessageView>> {
        // On a server one request must not ask for more than there is memory.
        let mut asked = HashSet::new();
        message_ids.retain(|id| asked.insert(*id));
        if message_ids.len() > BODIES_AT_ONCE {
            return Err(Error::Invalid(format!(
                "At most {BODIES_AT_ONCE} messages can be opened at once."
            )));
        }
        let missing: Vec<(i64, i64)> = self.db.read(|c| {
            let mut out = Vec::new();
            for id in &message_ids {
                let row: Option<(i64, i64)> = rusqlite::OptionalExtension::optional(c.query_row(
                    "SELECT account_id, body_state FROM messages WHERE id = ?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                ))?;
                if let Some((account, state)) = row
                    && state != 1
                    && !(state == mail::TOO_LARGE && envelope_net::answer_limit() < usize::MAX)
                {
                    out.push((account, *id));
                }
            }
            Ok(out)
        })?;
        let mut by_account: HashMap<i64, Vec<i64>> = HashMap::new();
        for (a, m) in missing {
            by_account.entry(a).or_default().push(m);
        }
        for (account_id, ids) in by_account {
            let account = self.account_row(account_id)?;
            match account.kind {
                AccountKind::Imap | AccountKind::Gmail => {
                    self.with_imap(account_id, async |engine, client| {
                        crate::sync::imap::fetch_bodies(engine, &account, client, &ids).await
                    })
                    .await?;
                }
                AccountKind::Microsoft => {
                    crate::sync::graph::fetch_bodies(self, account_id, &ids).await?;
                }
                AccountKind::Exchange => {
                    crate::sync::ews::fetch_bodies(self, &account, &ids).await?;
                }
            }
            let threads: BTreeSet<i64> = self.db.read(|c| {
                let mut set = BTreeSet::new();
                for id in &message_ids {
                    if let Ok(t) =
                        c.query_row("SELECT thread_id FROM messages WHERE id = ?", [id], |r| {
                            r.get(0)
                        })
                    {
                        set.insert(t);
                    }
                }
                Ok(set)
            })?;
            self.db.write(|tx| mail::refresh_threads(tx, &threads))?;
        }
        let refused = match message_ids.len() {
            1 => TOO_LARGE,
            _ => "These messages are too large to open at once.",
        };
        self.db.read(|c| {
            let mut size = 0;
            message_ids
                .iter()
                .map(|id| {
                    let message = mail::get_message(c, *id)?;
                    size += message.body.as_ref().map_or(0, |body| {
                        [&body.html, &body.text]
                            .into_iter()
                            .flatten()
                            .map(|text| in_json(text))
                            .sum()
                    });
                    if self.hosted && size > MAX_ANSWER {
                        return Err(Error::Invalid(refused.into()));
                    }
                    Ok(message)
                })
                .collect()
        })
    }

    /// Runs `f` with this account's interactive IMAP connection (connecting lazily).
    pub(crate) async fn with_imap<T>(
        &self,
        account_id: i64,
        f: impl AsyncFnOnce(&Engine, &mut envelope_imap::Client) -> Result<T>,
    ) -> Result<T> {
        let slot: ImapSlot = self
            .interactive
            .lock()
            .entry(account_id)
            .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(None)))
            .clone();
        let mut guard = slot.lock().await;
        // Whoever had it before gave up in the middle of an answer, or that was
        // so long ago that the server closed it.
        if let Some(client) = guard.as_mut()
            && !client.answers(UNUSED).await
        {
            *guard = None;
        }
        if guard.is_none() {
            let account = self.account_row(account_id)?;
            *guard = Some(self.own(crate::sync::imap::connect(self, &account)).await?);
        }
        let client = guard.as_mut().expect("connected above");
        let result = f(self, client).await;
        // It stays open for the next one, but with nothing in its hands.
        client.rest();
        let stale = |e: &Error| e.is_transient() && !e.is_not_now();
        if client.is_broken() || result.as_ref().is_err_and(stale) {
            // Stale connection: the next one connects anew.
            *guard = None;
        }
        result
    }

    // ----- flags ---------------------------------------------------------------

    /// Marks threads (or single messages) read/unread/starred.
    pub fn set_flags(
        &self,
        thread_ids: &[i64],
        message_ids: &[i64],
        change: &FlagChange,
    ) -> Result<()> {
        let mut per_account: HashMap<i64, (Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>)> =
            HashMap::new();
        let threads: BTreeSet<i64> = self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            let mut targets: Vec<(i64, i64, i64, i64, bool)> = Vec::new(); // (msg, account, thread, flags, is_last)
            let mut load = |sql: &str, id: i64| -> Result<()> {
                let mut st = tx.prepare_cached(sql)?;
                let rows: Vec<(i64, i64, i64, i64)> = st
                    .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let n = rows.len();
                for (i, (m, a, t, f)) in rows.into_iter().enumerate() {
                    targets.push((m, a, t, f, i + 1 == n));
                }
                Ok(())
            };
            for t in thread_ids {
                load(
                    "SELECT id, account_id, thread_id, flags FROM messages WHERE thread_id = ? AND (flags & 8) = 0 ORDER BY date",
                    *t,
                )?;
            }
            for m in message_ids {
                load("SELECT id, account_id, thread_id, flags FROM messages WHERE id = ?", *m)?;
            }
            let mut touched = BTreeSet::new();
            for (msg, account, thread, flags, is_last) in targets {
                let mut new = flags;
                let entry = per_account.entry(account).or_default();
                if let Some(seen) = change.seen {
                    // Marking a conversation unread only flips its newest message.
                    if seen || is_last || !message_ids.is_empty() {
                        if seen && flags & Flags::SEEN == 0 {
                            new |= Flags::SEEN;
                            entry.0.push(msg);
                        } else if !seen && flags & Flags::SEEN != 0 {
                            new &= !Flags::SEEN;
                            entry.1.push(msg);
                        }
                    }
                }
                if let Some(flagged) = change.flagged {
                    if flagged && (is_last || !message_ids.is_empty()) && flags & Flags::FLAGGED == 0 {
                        new |= Flags::FLAGGED;
                        entry.2.push(msg);
                    } else if !flagged && flags & Flags::FLAGGED != 0 {
                        new &= !Flags::FLAGGED;
                        entry.3.push(msg);
                    }
                }
                if new != flags {
                    mail::set_message_flags(tx, msg, new)?;
                    touched.insert(thread);
                }
            }
            for (account, (seen, unseen, flag, unflag)) in &per_account {
                for (ids, add, flag_name) in [
                    (seen, true, "\\Seen"),
                    (unseen, false, "\\Seen"),
                    (flag, true, "\\Flagged"),
                    (unflag, false, "\\Flagged"),
                ] {
                    if ids.is_empty() {
                        continue;
                    }
                    let op = PendingOp::Flags {
                        message_ids: ids.clone(),
                        add: if add { vec![flag_name.into()] } else { vec![] },
                        remove: if add { vec![] } else { vec![flag_name.into()] },
                    };
                    misc::queue_op(tx, *account, &op, 0)?;
                }
            }
            let folders = mail::refresh_threads(tx, &touched)?;
            mail::refresh_folder_counts(tx, &folders)?;
            Ok(touched)
        })?;
        self.after_local_change(&per_account.keys().copied().collect::<Vec<_>>(), &threads)?;
        Ok(())
    }

    /// Every conversation of a list (the mailbox with its filter, inbox tab and
    /// search, as the list shows it), not only the pages loaded: "Select all"
    /// of a whole folder acts on these. With `messages`, every message of a
    /// list that shows them one by one.
    pub fn thread_refs(
        &self,
        mailbox: &Mailbox,
        filter: &ListFilter,
        search: Option<&str>,
        messages: bool,
    ) -> Result<Vec<ThreadRef>> {
        let search = search
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| crate::search::compile_in(s, self.time_zone()));
        self.db.read(|c| {
            let sql = mail::list_sql(c, mailbox, filter, search, SortOrder::Newest, messages)?;
            let mut st = c.prepare(&format!(
                "SELECT DISTINCT {} FROM {}",
                sql.id_and_account(),
                sql.from_where
            ))?;
            let refs = st
                .query_map(rusqlite::params_from_iter(sql.values.iter()), |r| {
                    Ok(ThreadRef {
                        id: r.get(0)?,
                        account_id: r.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(refs)
        })
    }

    /// Where the words of a search stand in the conversations it found (with
    /// `messages`, in the messages): a passage of the newest message whose text
    /// says them. Those found by something else, a file's name or whom it went
    /// to, have none.
    pub fn passages(&self, search: &str, ids: &[i64], messages: bool) -> Result<Vec<Passage>> {
        /// A page of the list, and as many messages as anybody looks through.
        const MOST: usize = 100;
        const EACH: i64 = 12;
        self.db.read(|c| {
            let mut st = c.prepare_cached(&format!(
                "SELECT b.text FROM messages m JOIN bodies b ON b.message_id = m.id
                 WHERE m.{} = ? AND b.text IS NOT NULL ORDER BY m.date DESC, m.id DESC LIMIT {EACH}",
                if messages { "id" } else { "thread_id" }
            ))?;
            let mut out = Vec::new();
            for &id in ids.iter().take(MOST) {
                let mut found = None;
                let mut rows = st.query([id])?;
                while let Some(r) = rows.next()? {
                    let text = crate::db::unpack(&r.get::<_, Vec<u8>>(0)?);
                    // An answer often quotes what it is about: then it is in
                    // an earlier message, too, and that one said it.
                    match crate::search::passage(&text, search) {
                        Some((text, true)) => {
                            found = Some(text);
                            break;
                        }
                        Some((text, false)) => found = found.or(Some(text)),
                        None => {}
                    }
                }
                out.extend(found.map(|text| Passage { id, text }));
            }
            Ok(out)
        })
    }

    /// Marks every unread conversation of a list as read: the mailbox with its
    /// filter, inbox tab and search, as the list shows it — with `messages`,
    /// the unread messages of a list that shows them one by one. Returns the
    /// messages that were unread, to undo it.
    pub fn mark_read(
        &self,
        mailbox: &Mailbox,
        filter: &ListFilter,
        search: Option<&str>,
        messages: bool,
    ) -> Result<MarkedRead> {
        let search = search
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| crate::search::compile_in(s, self.time_zone()));
        let filter = ListFilter {
            unread: true,
            ..filter.clone()
        };
        let (rows, message_ids) = self.db.read(|c| {
            let sql = mail::list_sql(c, mailbox, &filter, search, SortOrder::Newest, messages)?;
            let mut st = c.prepare(&format!(
                "SELECT DISTINCT {} FROM {}",
                sql.id_and_account(),
                sql.from_where
            ))?;
            let rows: Vec<i64> = st
                .query_map(rusqlite::params_from_iter(sql.values.iter()), |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if messages {
                return Ok((rows.clone(), rows));
            }
            let mut unread = c.prepare_cached(
                "SELECT id FROM messages WHERE thread_id = ? AND (flags & 1) = 0 AND (flags & 8) = 0",
            )?;
            let mut message_ids = Vec::new();
            for t in &rows {
                for m in unread.query_map([t], |r| r.get::<_, i64>(0))? {
                    message_ids.push(m?);
                }
            }
            Ok((rows, message_ids))
        })?;
        if !rows.is_empty() {
            let (threads, message_ids) = if messages {
                (&[][..], &message_ids[..])
            } else {
                (&rows[..], &[][..])
            };
            self.set_flags(
                threads,
                message_ids,
                &FlagChange {
                    seen: Some(true),
                    flagged: None,
                },
            )?;
        }
        Ok(MarkedRead {
            threads: rows.len() as i64,
            message_ids,
        })
    }

    /// Follow-up reminders of conversations: done, remind again later, or
    /// back in Follow up (to undo either).
    pub fn set_follow_up(&self, thread_ids: &[i64], change: &FollowUpChange) -> Result<()> {
        let ids = thread_ids.to_vec();
        let accounts: Vec<i64> = self.db.write(|tx| {
            match change {
                FollowUpChange::Done => misc::followup_set(tx, &ids, misc::FOLLOWUP_DONE, None)?,
                FollowUpChange::RemindAt { at } => {
                    misc::followup_set(tx, &ids, misc::FOLLOWUP_WAITING, Some(*at))?
                }
                FollowUpChange::Due => misc::followup_set(tx, &ids, misc::FOLLOWUP_DUE, None)?,
            };
            Ok(mail::thread_summaries(tx, &ids)?
                .into_iter()
                .map(|t| t.account_id)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect())
        })?;
        self.after_local_change(&accounts, &thread_ids.iter().copied().collect())
    }

    pub(crate) fn after_local_change(
        &self,
        accounts: &[i64],
        threads: &BTreeSet<i64>,
    ) -> Result<()> {
        let ids: Vec<i64> = threads.iter().copied().collect();
        let folders_by_account: HashMap<i64, Vec<i64>> = self.db.read(|c| {
            let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
            for t in &ids {
                let mut st = c.prepare_cached(
                    "SELECT t.account_id, tf.folder_id FROM threads t LEFT JOIN thread_folders tf ON tf.thread_id = t.id WHERE t.id = ?",
                )?;
                for row in st.query_map([t], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)))? {
                    let (a, f) = row?;
                    let e = map.entry(a).or_default();
                    if let Some(f) = f {
                        e.push(f);
                    }
                }
            }
            Ok(map)
        })?;
        let mut all_accounts: BTreeSet<i64> = accounts.iter().copied().collect();
        all_accounts.extend(folders_by_account.keys());
        for account_id in all_accounts {
            self.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders_by_account
                    .get(&account_id)
                    .cloned()
                    .unwrap_or_default(),
                thread_ids: ids.clone(),
            });
            self.wake(account_id);
        }
        Ok(())
    }

    // ----- moving ------------------------------------------------------------

    /// Archives, trashes, marks as spam or moves threads. `source` is the
    /// folder being viewed (only its messages move); `None` moves the whole
    /// conversation except sent mail and drafts.
    pub fn move_threads(
        &self,
        thread_ids: &[i64],
        source: Option<i64>,
        target: &MoveTarget,
    ) -> Result<UndoToken> {
        self.move_picked(Picked::Threads(thread_ids), source, target)
    }

    /// Archives, trashes, marks as spam or moves single messages (a list that
    /// shows them one by one), and nothing else of their conversations: from
    /// `source`, or with `None` from every folder but Sent and Drafts.
    pub fn move_messages(
        &self,
        message_ids: &[i64],
        source: Option<i64>,
        target: &MoveTarget,
    ) -> Result<UndoToken> {
        self.move_picked(Picked::Messages(message_ids), source, target)
    }

    fn move_picked(
        &self,
        picked: Picked<'_>,
        source: Option<i64>,
        target: &MoveTarget,
    ) -> Result<UndoToken> {
        let mut token = UndoToken {
            account_ops: Vec::new(),
            locations: Vec::new(),
            flags: Vec::new(),
            snoozed: Vec::new(),
        };
        let mut accounts = BTreeSet::new();
        let threads = self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            let (by_account, threads) = picked.by_account(tx)?;
            for (account_id, message_ids) in by_account {
                accounts.insert(account_id);
                let account = mail::get_account(tx, account_id)?;
                let folders = mail::list_folder_rows(tx, account_id)?;
                let locations = mail::locations(tx, &message_ids)?;
                // Snapshot for undo.
                let mut snap: HashMap<i64, Vec<(i64, Option<u32>)>> = HashMap::new();
                for l in &locations {
                    snap.entry(l.message_id)
                        .or_default()
                        .push((l.folder_id, l.uid));
                }
                token.locations.extend(snap);
                let op_ids = if by_label(account.kind, &folders) {
                    gmail_move(tx, account_id, &folders, &locations, source, target)?
                } else {
                    imap_move(tx, account_id, &folders, &locations, source, target)?
                };
                token
                    .account_ops
                    .extend(op_ids.into_iter().map(|id| (account_id, id)));
            }
            // A conversation acted on as a whole is no longer snoozed.
            if let Picked::Threads(ids) = picked {
                for t in ids {
                    let s: Option<Option<i64>> = rusqlite::OptionalExtension::optional(
                        tx.query_row("SELECT snoozed_until FROM threads WHERE id = ?", [t], |r| {
                            r.get(0)
                        }),
                    )?;
                    if let Some(s) = s {
                        token.snoozed.push((*t, s));
                        tx.execute("UPDATE threads SET snoozed_until = NULL WHERE id = ?", [t])?;
                    }
                }
            }
            let folders = mail::refresh_threads(tx, &threads)?;
            mail::refresh_folder_counts(tx, &folders)?;
            Ok(threads)
        })?;
        self.after_local_change(&accounts.iter().copied().collect::<Vec<_>>(), &threads)?;
        Ok(token)
    }

    /// Archives conversations out of their accounts' inboxes, leaving any
    /// other folder they are in alone (from a notification, a rule, muting).
    pub fn archive_from_inbox(&self, thread_ids: &[i64]) -> Result<Vec<UndoToken>> {
        let mut by_account: std::collections::BTreeMap<i64, Vec<i64>> = Default::default();
        for t in self.db.read(|c| mail::thread_summaries(c, thread_ids))? {
            by_account.entry(t.account_id).or_default().push(t.id);
        }
        let mut tokens = Vec::new();
        for (account, ids) in by_account {
            let inbox = self
                .db
                .read(|c| mail::list_folder_rows(c, account))?
                .into_iter()
                .find(|f| f.role == Some(FolderRole::Inbox))
                .map(|f| f.id);
            tokens.push(self.move_threads(&ids, inbox, &MoveTarget::Archive)?);
        }
        Ok(tokens)
    }

    /// Mutes conversations (archiving them from the inbox, like Gmail) or
    /// unmutes them. Muting returns the undo tokens of the archive.
    pub fn mute_threads(&self, thread_ids: &[i64], muted: bool) -> Result<Vec<UndoToken>> {
        let ids = thread_ids.to_vec();
        self.db.write(|tx| mail::set_muted(tx, &ids, muted))?;
        let tokens = if muted {
            self.archive_from_inbox(thread_ids)?
        } else {
            Vec::new()
        };
        let threads: BTreeSet<i64> = thread_ids.iter().copied().collect();
        let accounts: Vec<i64> = self
            .db
            .read(|c| {
                Ok(mail::thread_summaries(c, thread_ids)?
                    .into_iter()
                    .map(|t| t.account_id)
                    .collect::<BTreeSet<_>>())
            })?
            .into_iter()
            .collect();
        self.after_local_change(&accounts, &threads)?;
        Ok(tokens)
    }

    /// Reverts an action from its undo token.
    pub fn undo(&self, token: &UndoToken) -> Result<()> {
        let mut accounts = BTreeSet::new();
        let mut threads = BTreeSet::new();
        let mut all_cancelled = true;
        self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            for (account_id, op_id) in &token.account_ops {
                accounts.insert(*account_id);
                if !misc::cancel_op(tx, *op_id)? {
                    all_cancelled = false;
                }
            }
            for (message_id, locs) in &token.locations {
                let thread: Option<i64> = rusqlite::OptionalExtension::optional(tx.query_row(
                    "SELECT thread_id FROM messages WHERE id = ?",
                    [message_id],
                    |r| r.get(0),
                ))?;
                let Some(thread) = thread else { continue };
                threads.insert(thread);
                if all_cancelled {
                    tx.execute("DELETE FROM message_folders WHERE message_id = ?", [message_id])?;
                    let mut back = tx.prepare_cached(
                        "INSERT OR REPLACE INTO message_folders (folder_id, message_id, uid, date, sender)
                         SELECT ?1, id, ?3, date, sort_key(from_name, from_email) FROM messages WHERE id = ?2",
                    )?;
                    for (folder, uid) in locs {
                        back.execute(params![folder, message_id, uid])?;
                    }
                }
            }
            for (t, s) in &token.snoozed {
                tx.execute("UPDATE threads SET snoozed_until = ? WHERE id = ?", params![s, t])?;
            }
            let folders = mail::refresh_threads(tx, &threads)?;
            mail::refresh_folder_counts(tx, &folders)?;
            Ok(())
        })?;
        if !all_cancelled {
            // The server already applied the change: move the messages back,
            // each to where it was (not their whole conversations).
            let mut back: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
            for (message_id, locs) in &token.locations {
                if let Some((folder, _)) = locs.first() {
                    back.entry(*folder).or_default().push(*message_id);
                }
            }
            for (folder, ids) in back {
                let _ = self.move_messages(&ids, None, &MoveTarget::Folder { id: folder });
            }
        }
        self.after_local_change(&accounts.iter().copied().collect::<Vec<_>>(), &threads)
    }

    /// Permanently deletes threads (from Trash/Junk).
    pub fn delete_forever(&self, thread_ids: &[i64]) -> Result<()> {
        self.delete_picked(Picked::Threads(thread_ids))
    }

    /// Permanently deletes single messages (from Trash/Junk, in a list that
    /// shows messages one by one).
    pub fn delete_messages_forever(&self, message_ids: &[i64]) -> Result<()> {
        self.delete_picked(Picked::Messages(message_ids))
    }

    fn delete_picked(&self, picked: Picked<'_>) -> Result<()> {
        let mut accounts = BTreeSet::new();
        let threads = self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            let (picked, threads) = picked.by_account(tx)?;
            for (account_id, message_ids) in picked {
                let account = mail::get_account(tx, account_id)?;
                let folders = mail::list_folder_rows(tx, account_id)?;
                let locations = mail::locations(tx, &message_ids)?;
                let places = places(by_label(account.kind, &folders), &folders, &locations);
                let items: Vec<OpItem> = places.iter().map(mail::Location::item).collect();
                if !items.is_empty() {
                    accounts.insert(account_id);
                    misc::queue_op(tx, account_id, &PendingOp::Expunge { items }, 0)?;
                }
                for l in &locations {
                    mail::remove_from_folder(tx, l.folder_id, l.message_id)?;
                }
            }
            let folders = mail::refresh_threads(tx, &threads)?;
            mail::refresh_folder_counts(tx, &folders)?;
            Ok(threads)
        })?;
        self.after_local_change(&accounts.iter().copied().collect::<Vec<_>>(), &threads)
    }

    /// Snoozes threads until a time (or un-snoozes with `None`).
    pub fn snooze(&self, thread_ids: &[i64], until: Option<i64>) -> Result<()> {
        self.db
            .write(|tx| mail::set_snooze(tx, thread_ids, until))?;
        let accounts: Vec<i64> = self.db.read(|c| {
            let mut out = Vec::new();
            for t in thread_ids {
                if let Ok(a) =
                    c.query_row("SELECT account_id FROM threads WHERE id = ?", [t], |r| {
                        r.get(0)
                    })
                {
                    out.push(a);
                }
            }
            Ok(out)
        })?;
        self.after_local_change(&accounts, &thread_ids.iter().copied().collect())
    }

    /// Adds or removes a Gmail label or Outlook category (or copies to an IMAP
    /// folder when adding).
    pub fn set_label(&self, thread_ids: &[i64], folder_id: i64, add: bool) -> Result<()> {
        self.label_picked(Picked::Threads(thread_ids), folder_id, add)
    }

    /// Adds or removes a label on single messages (a list that shows them one
    /// by one), as [`Engine::set_label`] does on conversations.
    pub fn label_messages(&self, message_ids: &[i64], folder_id: i64, add: bool) -> Result<()> {
        self.label_picked(Picked::Messages(message_ids), folder_id, add)
    }

    fn label_picked(&self, picked: Picked<'_>, folder_id: i64, add: bool) -> Result<()> {
        let folder = self.db.read(|c| mail::get_folder(c, folder_id))?;
        let account = self.account_row(folder.account_id)?;
        let folders = self
            .db
            .read(|c| mail::list_folder_rows(c, folder.account_id))?;
        let category = match account.kind {
            AccountKind::Microsoft | AccountKind::Exchange => {
                crate::sync::graph::category_name(&folder)
            }
            _ => None,
        };
        if !by_label(account.kind, &folders) && category.is_none() {
            if add {
                self.move_picked(picked, None, &MoveTarget::Folder { id: folder_id })?;
            }
            return Ok(());
        }
        let label = match category {
            Some(name) => name.to_string(),
            None => gmail_label_name(&folder),
        };
        let threads = self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            let (picked, threads) = picked.by_account(tx)?;
            let message_ids: Vec<i64> = picked.into_values().flatten().collect();
            for m in &message_ids {
                if add {
                    mail::add_location(tx, folder_id, *m)?;
                } else {
                    tx.execute(
                        "DELETE FROM message_folders WHERE folder_id = ? AND message_id = ? AND uid IS NULL",
                        params![folder_id, m],
                    )?;
                }
            }
            let op = PendingOp::Labels {
                message_ids,
                add: if add { vec![label.clone()] } else { vec![] },
                remove: if add { vec![] } else { vec![label.clone()] },
            };
            misc::queue_op(tx, account.id, &op, 0)?;
            let folders = mail::refresh_threads(tx, &threads)?;
            mail::refresh_folder_counts(tx, &folders)?;
            Ok(threads)
        })?;
        self.after_local_change(&[account.id], &threads)
    }

    // ----- drafts and sending ---------------------------------------------------

    /// Drafts not waiting in the outbox, with their server copies.
    pub fn drafts(&self) -> Result<Vec<Draft>> {
        self.db.read(misc::draft_list)
    }

    pub fn draft(&self, id: i64) -> Result<Draft> {
        self.db
            .read(|c| misc::draft_info(c, misc::draft_get(c, id)?))
    }

    /// Whether the mail server may have a draft. Encrypted ones go there encrypted to the sender's
    /// key (or S/MIME certificate); without one they stay on this device.
    pub(crate) fn draft_may_leave(&self, data: &DraftInput) -> bool {
        data.encrypt != Some(true)
            || crate::sync::draft_identity(self, data).is_ok_and(|(from, _)| {
                let email = from.email.trim().to_lowercase();
                match self.uses_smime(data, &email) {
                    Ok(true) => self.can_encrypt_to_self(&email).unwrap_or(false),
                    Ok(false) => self.own_key_for(&email).is_ok_and(|k| k.is_some()),
                    Err(_) => false,
                }
            })
    }

    /// Saves a draft locally; with `upload`, also stores it on the server.
    /// What somebody else wrote in it meanwhile ([`DraftInput::seen`]) stays,
    /// and this gets an id of its own.
    pub fn save_draft(&self, id: Option<i64>, data: &DraftInput, upload: bool) -> Result<i64> {
        let upload = upload && self.draft_may_leave(data);
        let files = self.uploads_to_keep(data)?;
        let stored = self.db.write(|tx| {
            let stored = self.store_draft(tx, id, data)?;
            crate::uploads::keep(tx, &files)?;
            let id = stored.id;
            if upload {
                // Coalesce: one pending upload per draft is enough.
                tx.execute(
                    "DELETE FROM pending_ops WHERE account_id = ? AND payload = ?",
                    params![
                        data.account_id,
                        serde_json::to_string(&PendingOp::SaveDraft { draft_id: id })?
                    ],
                )?;
                misc::queue_op(
                    tx,
                    data.account_id,
                    &PendingOp::SaveDraft { draft_id: id },
                    2_000,
                )?;
            }
            Ok(stored)
        })?;
        // Sent from another account now: its copy left the old account's server.
        if let Some((account, threads)) = &stored.left {
            self.after_local_change(&[*account], threads)?;
        }
        self.emit(EngineEvent::DraftChanged {
            draft_id: stored.id,
            writer: data.writer.clone(),
        });
        if upload {
            self.wake(data.account_id);
        }
        Ok(stored.id)
    }

    fn store_draft(
        &self,
        tx: &Transaction<'_>,
        id: Option<i64>,
        data: &DraftInput,
    ) -> Result<misc::DraftStored> {
        let (before, _) = misc::drafts_size(tx, 0)?;
        let stored = misc::draft_store(tx, id, data)?;
        self.check_drafts(tx, stored.id, before)?;
        Ok(stored)
    }

    /// An error when the draft that was just stored is too much for a server.
    /// `before`: what all of them held until then. Making one smaller always
    /// works.
    fn check_drafts(&self, tx: &Transaction<'_>, id: i64, before: usize) -> Result<()> {
        if !self.is_hosted() {
            return Ok(());
        }
        let (all, this) = misc::drafts_size(tx, id)?;
        if this > DRAFT_SIZE {
            return Err(Error::Invalid(
                "This message is too long. Attach pictures as files instead of putting them into the text."
                    .into(),
            ));
        }
        if all > DRAFTS_SIZE && all > before {
            return Err(Error::Invalid(
                "There is no room for more drafts. Send some, or delete some.".into(),
            ));
        }
        Ok(())
    }

    /// Discards a draft: its server copy is deleted too.
    pub fn delete_draft(&self, id: i64) -> Result<()> {
        let Some((draft, threads)) = self.db.write(|tx| misc::draft_discard(tx, id))? else {
            return Ok(());
        };
        self.forget_draft_files(&draft.data);
        self.after_local_change(&[draft.account_id], &threads)
    }

    /// Where the attachments of drafts made from server copies are kept.
    fn draft_files_dir(&self) -> PathBuf {
        self.paths.data.join("draft-files")
    }

    /// Deletes the files kept for a draft that is done with.
    pub(crate) fn forget_draft_files(&self, data: &DraftInput) {
        if self.hosted {
            if data.attachments.iter().any(|a| a.path.is_some()) {
                self.drop_unused_uploads();
            }
            return;
        }
        let dir = self.draft_files_dir();
        for a in &data.attachments {
            // Each draft's files are in a folder of their own under `dir`.
            if let Some(own) = a
                .path
                .as_deref()
                .and_then(|p| std::path::Path::new(p).strip_prefix(&dir).ok())
                .and_then(|rest| rest.components().next())
            {
                let _ = std::fs::remove_dir_all(dir.join(own));
            }
        }
    }

    /// The draft to edit for a draft message (one in Drafts, or a draft in a
    /// conversation): the local draft whose server copy it is, or else a new
    /// local draft made from it (written on another computer, or here before
    /// Envelope knew it), keeping its recipients, text and attachments.
    /// Saving that draft replaces the server copy; sending or discarding it
    /// deletes the copy.
    pub async fn draft_for_message(&self, message_id: i64) -> Result<Draft> {
        let mine = self.db.read(|c| misc::draft_of_message(c, message_id))?;
        // Changed on the server since (edited elsewhere), and not here: brought up to date.
        let stale = mine
            .as_ref()
            .is_some_and(|d| d.uploaded() && d.synced_at.is_none());
        if let Some(d) = mine.as_ref().filter(|_| !stale) {
            return self.db.read(|c| misc::draft_info(c, d.clone()));
        }
        let m = self
            .load_bodies(vec![message_id])
            .await?
            .pop()
            .ok_or_else(|| Error::NotFound(format!("message {message_id}")))?;
        // An encrypted draft: what was decrypted (the interface opens it first).
        let opened = m
            .crypto
            .as_ref()
            .and_then(|_| self.crypto.opened(message_id));
        let encrypted = m
            .crypto
            .as_deref()
            .is_some_and(crate::crypto::is_encrypted_kind);
        let smime = m.crypto.as_deref().is_some_and(|k| k.starts_with("smime-"));
        if encrypted && opened.as_ref().is_none_or(|o| o.view.body.is_none()) {
            return Err(Error::Invalid(
                "This draft is encrypted and could not be decrypted here.".into(),
            ));
        }
        let (body, attachments, subject) = match &opened {
            Some(o) if encrypted => (
                o.view.body.clone(),
                o.view.attachments.clone(),
                o.view.subject.clone().unwrap_or_else(|| m.subject.clone()),
            ),
            _ => (m.body.clone(), m.attachments.clone(), m.subject.clone()),
        };
        let identities = self.db.read(misc::list_identities)?;
        let identity = m.from.as_ref().and_then(|f| {
            identities
                .iter()
                .find(|i| i.account_id == m.account_id && i.email.eq_ignore_ascii_case(&f.email))
        });
        let replied = match &m.in_reply_to {
            Some(irt) => self.db.read(|c| {
                Ok(rusqlite::OptionalExtension::optional(c.query_row(
                    "SELECT id FROM messages WHERE account_id = ? AND message_id = ? AND id != ? ORDER BY date DESC LIMIT 1",
                    params![m.account_id, irt, m.id],
                    |r| r.get::<_, i64>(0),
                ))?)
            })?,
            None => None,
        };
        let mut html = match &body {
            Some(MessageBody { html: Some(h), .. }) => {
                let html = h.clone();
                tokio::task::spawn_blocking(move || crate::quoted::clean(&html))
                    .await
                    .map_err(|e| Error::Other(e.to_string()))?
                    .ok_or_else(|| {
                        Error::Invalid("This draft is too large to be opened here.".into())
                    })?
            }
            Some(MessageBody { text: Some(t), .. }) => text_to_paragraphs(t),
            _ => html_escape::encode_text(&m.snippet).to_string(),
        };
        // The files go next to the draft: the server copy, and the
        // attachments it has, go away once the draft is saved again.
        let dir = self
            .draft_files_dir()
            .join(uuid::Uuid::new_v4().simple().to_string());
        let mut files = Vec::new();
        let ids: Vec<Option<&str>> = attachments
            .iter()
            .map(|a| Some(a.content_id.as_deref()?.trim_matches(['<', '>'])))
            .collect();
        let pictures: HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .rev()
            .filter(|(n, _)| attachments[*n].mime_type.starts_with("image/"))
            .filter_map(|(n, id)| Some(((*id)?, n)))
            .collect();
        let pictured: HashSet<usize> = crate::files::references(&html, &pictures)
            .map(|(_, n)| *n)
            .collect();
        let mut shown = HashMap::new();
        for (n, a) in attachments.iter().enumerate() {
            let source = self.attachment_file(a.id).await?;
            if pictured.contains(&n) {
                shown.insert(n, source);
                continue;
            }
            // The interface sends the path back with the draft.
            let (path, target) = if self.hosted {
                let (file, target) = self.new_file(&a.filename)?;
                (format!("upload:{file}"), target)
            } else {
                let target = dir.join(n.to_string()).join(safe_file_name(&a.filename));
                if let Some(parent) = target.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                (target.to_string_lossy().into_owned(), target)
            };
            tokio::fs::copy(&source, &target).await?;
            files.push(DraftAttachment {
                filename: a.filename.clone(),
                mime_type: a.mime_type.clone(),
                size: a.size,
                path: Some(path),
                attachment_id: None,
                message_id: None,
                content_id: a.content_id.clone(),
                inline: a.inline && ids[n].is_some(),
            });
        }
        // Pictures in the text are shown (and sent again) as they were.
        let load = |n: &usize| {
            let kind = attachments[*n].mime_type.clone();
            Some((kind, std::fs::read(shown.get(n)?).ok()?))
        };
        if !pictures.is_empty() {
            html = crate::uploads::blocking(|| {
                crate::files::embed_pictures(&html, &pictures, self.hosted, load)
            });
        }
        let data = DraftInput {
            account_id: m.account_id,
            identity_id: identity.map(|i| i.id),
            // An address this computer has no identity for is kept as it is.
            from: if identity.is_none() {
                m.from.clone()
            } else {
                None
            },
            to: m.to.clone(),
            cc: m.cc.clone(),
            bcc: m.bcc.clone(),
            subject,
            html,
            attachments: files,
            reply_to_message_id: replied,
            mode: Some(if replied.is_some() { "reply" } else { "new" }.into()),
            encrypt: encrypted.then_some(true),
            smime: (encrypted && smime).then_some(true),
            ..Default::default()
        };
        let uid: Option<u32> = self.db.read(|c| {
            Ok(rusqlite::OptionalExtension::optional(c.query_row(
                "SELECT mf.uid FROM message_folders mf JOIN folders f ON f.id = mf.folder_id
                 WHERE mf.message_id = ? AND f.role = 'drafts' AND mf.uid IS NOT NULL",
                [message_id],
                |r| r.get(0),
            ))?)
        })?;
        let account = self.account_row(m.account_id)?;
        // Graph and Exchange address the copy by id; IMAP by its UID in
        // Drafts, or by Message-ID (Gmail lists drafts in All Mail).
        let remote_id: Option<String> =
            if matches!(account.kind, AccountKind::Microsoft | AccountKind::Exchange) {
                self.db.read(|c| {
                    Ok(c.query_row(
                        "SELECT remote_id FROM messages WHERE id = ?",
                        [message_id],
                        |r| r.get(0),
                    )?)
                })?
            } else {
                None
            };
        let files = self.uploads_to_keep(&data)?;
        let id = self.db.write(|tx| {
            crate::uploads::keep(tx, &files)?;
            let (before, _) = misc::drafts_size(tx, 0)?;
            let id = match &mine {
                Some(d) => {
                    // Another version: a window that still shows the one before finds out.
                    let now = now_ms().max(d.updated_at + 1);
                    tx.execute(
                        "UPDATE drafts SET data = ?, updated_at = ?, synced_at = ? WHERE id = ?",
                        params![serde_json::to_string(&data)?, now, now, d.id],
                    )?;
                    d.id
                }
                None => misc::draft_adopt(
                    tx,
                    &data,
                    uid,
                    remote_id.as_deref(),
                    m.message_id.as_deref(),
                )?,
            };
            self.check_drafts(tx, id, before)?;
            Ok(id)
        })?;
        if let Some(old) = &mine {
            self.forget_draft_files(&old.data);
        }
        self.draft(id)
    }

    /// Queues a message for sending after `delay_ms` (undo window) or at `send_at`, and returns
    /// its id in the outbox.
    ///
    /// Asked again with the same `key` it queues nothing and returns the id of the first
    /// message, also when that has been sent since: whoever got no answer can ask again. A key
    /// counts for a day, and until the message is stopped and becomes a draft again.
    pub async fn send(
        &self,
        draft_id: Option<i64>,
        data: &DraftInput,
        delay_ms: i64,
        send_at: Option<i64>,
        key: Option<&str>,
    ) -> Result<i64> {
        if let Some(key) = key {
            if key.is_empty() || key.len() > 200 {
                return Err(Error::Invalid(
                    "a key has between 1 and 200 characters".into(),
                ));
            }
            if let Some(id) = self.db.read(|c| misc::sent_with_key(c, key))? {
                let _ = self.stored(SEND_STORE_PATIENCE).await;
                return Ok(id);
            }
        }
        let rendered = crate::sync::render_draft(self, data, false).await?;
        let (from, _) = crate::sync::draft_identity(self, data)?;
        let meta = misc::OutboxMeta {
            from: from.email.clone(),
            recipients: rendered.recipients.clone(),
            to: data
                .to
                .iter()
                .chain(&data.cc)
                .chain(&data.bcc)
                .cloned()
                .collect(),
            subject: data.subject.clone(),
            reply_to_message_id: data
                .reply_to_message_id
                .filter(|_| matches!(data.mode.as_deref(), Some("reply" | "replyAll"))),
            forward_of: data
                .reply_to_message_id
                .filter(|_| data.mode.as_deref() == Some("forward")),
            message_id: rendered.message_id.clone(),
        };
        let when = send_at.unwrap_or_else(|| now_ms() + delay_ms.max(0));
        // The draft comes back from the outbox when sending is undone.
        let files = self.uploads_to_keep(data)?;
        let store = || {
            self.db.write(|tx| {
                // Asked twice at the same time.
                if let Some(key) = key
                    && let Some(id) = misc::sent_with_key(tx, key)?
                {
                    return Ok((id, None));
                }
                if let Some(draft_id) = draft_id {
                    misc::outbox_replace(tx, draft_id)?;
                }
                let stored = self.store_draft(tx, draft_id, data)?;
                crate::uploads::keep(tx, &files)?;
                if let Some(days) = data.follow_up_days.filter(|d| *d > 0) {
                    misc::followup_add(
                        tx,
                        &rendered.message_id,
                        data.account_id,
                        &data.subject,
                        when,
                        when + i64::from(days) * 86_400_000,
                    )?;
                }
                let id = misc::outbox_add(
                    tx,
                    data.account_id,
                    Some(stored.id),
                    &rendered.mime,
                    &meta,
                    when,
                )?;
                if self.is_hosted() && misc::outbox_size(tx)? > OUTBOX_SIZE {
                    return Err(Error::Invalid(
                        "Too many messages wait in the outbox. Try again when some have gone out."
                            .into(),
                    ));
                }
                if let Some(key) = key {
                    misc::send_key_add(tx, key, id)?;
                }
                Ok((id, stored.left))
            })
        };
        // The message and its files are written, which may be megabytes.
        let (id, left) = crate::uploads::blocking(store)?;
        // Sent from another account than the draft was saved in: its copy
        // left that account's server.
        if let Some((account, threads)) = &left {
            self.after_local_change(&[*account], threads)?;
        }
        self.outbox_wake.notify_one();
        self.emit(EngineEvent::OutboxChanged);
        // The person counts on it from here on. If the store is out of reach
        // it waits here all the same.
        let _ = self.stored(SEND_STORE_PATIENCE).await;
        Ok(id)
    }

    /// Stops a message that waits in the outbox (undo send, or no second try)
    /// and returns its draft, if it has one.
    ///
    /// The answer is certain: whoever opens the mailbox next, from a copy on
    /// another machine too, does not send it either ([`Durable`]). With
    /// [`Error::NotStored`] it was stopped here, but that is not known there
    /// yet; asking again waits for it again. With any other error it was not
    /// stopped: [`Error::NotFound`] when it has gone out, or was stopped
    /// before, [`Error::Invalid`] when it may be going out right now.
    ///
    /// [`Durable`]: crate::Durable
    pub async fn stop_send(&self, outbox_id: i64) -> Result<Option<i64>> {
        let draft = {
            // Held over the write: of two that stop it at once, the second
            // must not take it for sent.
            let mut stopped = self.stopped.lock();
            match self.take_back(outbox_id)? {
                Some(draft) => *stopped.entry(outbox_id).or_insert(draft),
                None => *stopped.get(&outbox_id).ok_or_else(|| {
                    Error::NotFound(
                        "The message is not in the outbox any more. It has been sent, or was stopped before."
                            .into(),
                    )
                })?,
            }
        };
        if self.stored(STORE_PATIENCE).await.is_err() {
            return Err(Error::NotStored(
                "The message was stopped, but Envelope can’t reach its storage to make sure of it. Try again in a moment.",
            ));
        }
        self.stopped.lock().remove(&outbox_id);
        Ok(draft)
    }

    /// [`Engine::stop_send`] for an engine whose mailbox is not copied
    /// anywhere: it does not wait until that is stored. None also when the
    /// message is not there (any more).
    pub fn cancel_send(&self, outbox_id: i64) -> Result<Option<i64>> {
        Ok(self.take_back(outbox_id)?.flatten())
    }

    /// Takes a message out of the outbox, unless it is on its way: its draft,
    /// if it has one. None when it is not there.
    fn take_back(&self, outbox_id: i64) -> Result<Option<Option<i64>>> {
        let row = self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            let Some(row) = misc::outbox_get(tx, outbox_id)? else {
                return Ok(None);
            };
            match row.state.as_str() {
                "queued" | "failed" | "unsure" => {
                    misc::outbox_delete(tx, outbox_id)?;
                    misc::send_key_forget(tx, outbox_id)?;
                    misc::followup_remove(tx, &row.meta.message_id)?;
                    Ok(Some(row))
                }
                "checking" => Err(Error::Invalid(
                    "The message may have been sent. Envelope is finding out; try again in a minute."
                        .into(),
                )),
                _ => Err(Error::Invalid("The message is already being sent".into())),
            }
        })?;
        if row.is_some() {
            self.emit(EngineEvent::OutboxChanged);
        }
        Ok(row.map(|r| r.draft_id))
    }

    /// Sends a message now: one that waits, one that failed, or one that may
    /// have been sent already.
    pub fn retry_send(&self, outbox_id: i64) -> Result<()> {
        let queued = self.db.write(|tx| {
            if misc::outbox_reschedule(tx, outbox_id, now_ms())? {
                return Ok(true);
            }
            match misc::outbox_get(tx, outbox_id)?.as_ref().map(|r| r.state.as_str()) {
                Some("checking") => Err(Error::Invalid(
                    "The message may have been sent. Envelope is finding out; try again in a minute."
                        .into(),
                )),
                _ => Ok(false),
            }
        })?;
        if queued {
            self.outbox_wake.notify_one();
            self.emit(EngineEvent::OutboxChanged);
        }
        Ok(())
    }

    pub fn outbox(&self) -> Result<Vec<OutboxItem>> {
        self.db.read(misc::outbox_list)
    }

    /// Prefills a reply / reply-all / forward. The header above the quoted
    /// original is written with `quote`'s texts (the interface language).
    pub fn compose_reply(
        &self,
        message_id: i64,
        mode: &str,
        quote: &QuoteText,
    ) -> Result<DraftInput> {
        let m = self.db.read(|c| mail::get_message(c, message_id))?;
        let identities = self.db.read(misc::list_identities)?;
        let mine: Vec<&Identity> = identities
            .iter()
            .filter(|i| i.account_id == m.account_id)
            .collect();
        let is_me = |e: &str| mine.iter().any(|i| i.email.eq_ignore_ascii_case(e));
        // Reply from the address the message was sent to.
        let identity =
            m.to.iter()
                .chain(&m.cc)
                .find_map(|a| mine.iter().find(|i| i.email.eq_ignore_ascii_case(&a.email)))
                .or_else(|| mine.iter().find(|i| i.is_default))
                .or(mine.first())
                .copied();
        let from_me = m.from.as_ref().is_some_and(|f| is_me(&f.email));
        let mut draft = DraftInput {
            account_id: m.account_id,
            identity_id: identity.map(|i| i.id),
            reply_to_message_id: Some(message_id),
            mode: Some(mode.to_string()),
            ..Default::default()
        };
        // An encrypted original: quote what was decrypted, reply encrypted.
        let opened = m
            .crypto
            .as_ref()
            .and_then(|_| self.crypto.opened(message_id));
        let encrypted_original = m
            .crypto
            .as_deref()
            .is_some_and(crate::crypto::is_encrypted_kind);
        // Opaque S/MIME signed content is inside the signature, as
        // encrypted content is inside the encryption.
        let contained = encrypted_original || m.crypto.as_deref() == Some("smime-opaque");
        if encrypted_original {
            draft.encrypt = Some(true);
        }
        let subject = opened
            .as_ref()
            .and_then(|o| o.view.subject.clone())
            .unwrap_or_else(|| m.subject.clone());
        let body = match opened.as_ref().and_then(|o| o.view.body.clone()) {
            Some(b) if encrypted_original || m.crypto.as_deref() == Some("inline-signed") => {
                Some(b)
            }
            _ => m.body.clone(),
        };
        let original_html = match &body {
            Some(MessageBody {
                html: Some(h),
                text,
            }) => crate::quoted::quote(h).unwrap_or_else(|| match text {
                Some(t) => text_to_html(t),
                None => text_to_html(&crate::mime::html_to_text(h)),
            }),
            Some(MessageBody { text: Some(t), .. }) => text_to_html(t),
            _ => html_escape::encode_text(&m.snippet).to_string(),
        };
        let date = quote
            .when
            .clone()
            .filter(|w| !w.trim().is_empty())
            .unwrap_or_else(|| {
                chrono::DateTime::from_timestamp_millis(m.date)
                    .map(|d| {
                        d.with_timezone(&self.time_zone())
                            .format("%a, %b %-d, %Y at %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default()
            });
        let date = html_escape::encode_text(&date).to_string();
        // A text of the interface, escaped; English when it is missing.
        let text = |t: &Option<String>, english: &str| {
            html_escape::encode_text(
                t.as_deref()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or(english),
            )
            .to_string()
        };
        let sender = m
            .from
            .as_ref()
            .map(|f| match &f.name {
                Some(n) => format!(
                    "{} &lt;{}&gt;",
                    html_escape::encode_text(n),
                    html_escape::encode_text(&f.email)
                ),
                None => html_escape::encode_text(&f.email).to_string(),
            })
            .unwrap_or_default();
        match mode {
            "forward" => {
                draft.subject = crate::compose::prefixed_subject("Fwd: ", &subject);
                let to_list =
                    m.to.iter()
                        .map(|a| a.to_header())
                        .collect::<Vec<_>>()
                        .join(", ");
                draft.html = format!(
                    "<p></p><p></p><div class=\"envelope-forward\">{}<br>{} {sender}<br>{} {date}<br>{} {}<br>{} {}<br><br>{original_html}</div>",
                    text(&quote.forwarded, "---------- Forwarded message ---------"),
                    text(&quote.from, "From:"),
                    text(&quote.date, "Date:"),
                    text(&quote.subject, "Subject:"),
                    html_escape::encode_text(&subject),
                    text(&quote.to, "To:"),
                    html_escape::encode_text(&to_list)
                );
                let attachments = match &opened {
                    Some(o) if contained => o.view.attachments.clone(),
                    _ => m.attachments.clone(),
                };
                draft.attachments = attachments
                    .iter()
                    .filter(|a| !a.inline)
                    .map(|a| DraftAttachment {
                        filename: a.filename.clone(),
                        mime_type: a.mime_type.clone(),
                        size: a.size,
                        path: None,
                        attachment_id: Some(a.id),
                        message_id: None,
                        content_id: None,
                        inline: false,
                    })
                    .collect();
            }
            _ => {
                draft.subject = crate::compose::prefixed_subject("Re: ", &subject);
                let primary: Vec<Address> = if from_me {
                    m.to.clone()
                } else if !m.reply_to.is_empty() {
                    m.reply_to.clone()
                } else {
                    m.from.clone().into_iter().collect()
                };
                draft.to = primary.clone();
                if mode == "replyAll" {
                    let mut seen: Vec<String> =
                        primary.iter().map(|a| a.email.to_lowercase()).collect();
                    let mut push = |list: &mut Vec<Address>, a: &Address| {
                        let e = a.email.to_lowercase();
                        if !is_me(&e) && !seen.contains(&e) {
                            seen.push(e);
                            list.push(a.clone());
                        }
                    };
                    let mut to = draft.to.clone();
                    for a in &m.to {
                        push(&mut to, a);
                    }
                    let mut cc = Vec::new();
                    for a in &m.cc {
                        push(&mut cc, a);
                    }
                    draft.to = to;
                    draft.cc = cc;
                }
                let wrote = text(&quote.wrote, "On {date}, {sender} wrote:")
                    .replace("{date}", &date)
                    .replace("{sender}", &sender);
                draft.html = format!(
                    "<p></p><p></p><div class=\"envelope-quote\"><div>{wrote}</div><blockquote style=\"margin:0 0 0 .8ex;border-left:2px solid #d0d4dc;padding-left:1ex\">{original_html}</blockquote></div>"
                );
            }
        }
        if let Some(sig) = identity
            .and_then(|i| i.signature.clone())
            .filter(|s| !s.trim().is_empty())
        {
            draft.html = format!(
                "<p></p><div class=\"envelope-signature\">{sig}</div>{}",
                draft.html.trim_start_matches("<p></p>")
            );
        }
        Ok(draft)
    }

    // ----- attachments ---------------------------------------------------------

    /// Ensures an attachment is downloaded and returns its local path.
    pub async fn attachment_file(&self, attachment_id: i64) -> Result<PathBuf> {
        // Attachments inside encrypted messages are decrypted on demand.
        if attachment_id < 0 {
            return self.decrypted_attachment_file(attachment_id).await;
        }
        let att = self.db.read(|c| mail::get_attachment(c, attachment_id))?;
        let account_id: i64 = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT account_id FROM messages WHERE id = ?",
                [att.message_id],
                |r| r.get(0),
            )?)
        })?;
        let dir = self
            .paths
            .cache
            .join(format!("account-{account_id}"))
            .join(format!("att-{attachment_id}"));
        let path = dir.join(safe_file_name(&att.filename));
        if let Ok(kept) = tokio::fs::metadata(&path).await {
            self.has_size(&att, kept.len());
            self.cache_used(&path);
            return Ok(path);
        }
        let data = self.attachment_data(&att, account_id).await?;
        self.has_size(&att, data.len() as u64);
        tokio::fs::create_dir_all(&dir).await?;
        // Two that ask for it at once write one each.
        let tmp = dir.join(format!(".{}.part", uuid::Uuid::new_v4().simple()));
        tokio::fs::write(&tmp, &data).await?;
        tokio::fs::rename(&tmp, &path).await?;
        self.cache_grew(data.len());
        Ok(path)
    }

    /// Writes down how large a file is, now that it is here.
    fn has_size(&self, att: &mail::AttachmentRow, len: u64) {
        let size = i64::try_from(len).ok();
        let Some(size) = size.filter(|size| *size != att.size || !att.measured) else {
            return;
        };
        let written = self
            .db
            .write(|tx| mail::set_attachment_size(tx, att.id, size));
        if let Err(e) = written {
            tracing::debug!("the size of an attachment is not written down: {e}");
        }
    }

    async fn attachment_data(&self, att: &mail::AttachmentRow, account_id: i64) -> Result<Vec<u8>> {
        let account = self.account_row(account_id)?;
        if account.kind == AccountKind::Microsoft {
            return crate::sync::graph::attachment_data(
                self,
                account_id,
                att.message_id,
                &att.part_id,
            )
            .await;
        }
        if account.kind == AccountKind::Exchange {
            return crate::sync::ews::attachment_data(self, &account, att.message_id, &att.part_id)
                .await;
        }
        let locations = self.db.read(|c| mail::locations(c, &[att.message_id]))?;
        let location = locations
            .into_iter()
            .find(|l| l.uid.is_some())
            .ok_or_else(|| Error::NotFound("message is not on the server yet".into()))?;
        let part = att.part_id.clone();
        let encoding = att.encoding.clone().unwrap_or_default();
        self.with_imap(account_id, async |_, client| {
            crate::sync::imap::fetch_part(
                client,
                &location.folder_remote,
                location.uid.unwrap_or(0),
                &part,
                &encoding,
            )
            .await
        })
        .await
    }

    /// Bytes of an inline image referenced by `cid:`.
    pub async fn inline_image(&self, message_id: i64, cid: &str) -> Result<(String, PathBuf)> {
        let cid = cid
            .trim_start_matches('<')
            .trim_end_matches('>')
            .to_string();
        if let Some(found) = self.decrypted_inline(message_id, &cid).await? {
            return Ok(found);
        }
        let att = self
            .db
            .read(|c| mail::attachment_by_cid(c, message_id, &cid))?
            .ok_or_else(|| Error::NotFound(format!("inline image {cid}")))?;
        let path = self.attachment_file(att.id).await?;
        Ok((att.mime_type, path))
    }

    /// The raw RFC 5322 source of a message.
    pub async fn message_source(&self, message_id: i64) -> Result<String> {
        let raw = self
            .message_source_within(message_id, MAX_SHOWN_SOURCE, TOO_LARGE)
            .await?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        if self.hosted && in_json(&text) > MAX_ANSWER {
            return Err(Error::Invalid(TOO_LARGE.into()));
        }
        Ok(text)
    }

    /// The raw source of a message for work that takes several times its
    /// room. On a server, where many do this at once, it has at most `most`
    /// bytes; a larger one is `refused`.
    pub(crate) async fn message_source_within(
        &self,
        message_id: i64,
        most: usize,
        refused: &str,
    ) -> Result<Vec<u8>> {
        let check = |size: usize| match self.hosted && size > most {
            true => Err(Error::Invalid(refused.into())),
            false => Ok(()),
        };
        // This size is only what the other server says.
        let said = self.db.read(|c| {
            let size = "SELECT size FROM messages WHERE id = ?";
            Ok(c.query_row(size, [message_id], |r| r.get::<_, i64>(0))?)
        })?;
        check(usize::try_from(said).unwrap_or(0))?;
        let raw = self.message_source_bytes(message_id).await?;
        check(raw.len())?;
        Ok(raw)
    }

    /// A message as it came, in a file (`.eml`) of the cache.
    pub async fn message_file(&self, message_id: i64) -> Result<PathBuf> {
        let account_id: i64 = self.db.read(|c| {
            let account = "SELECT account_id FROM messages WHERE id = ?";
            Ok(c.query_row(account, [message_id], |r| r.get(0))?)
        })?;
        let path = crate::sync::graph::source_path(self, account_id, message_id);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            self.cache_used(&path);
            return Ok(path);
        }
        let raw = self.message_source_bytes(message_id).await?;
        crate::sync::graph::save_source(self, &path, &raw).await;
        Ok(path)
    }

    /// The raw source of a message, as bytes.
    pub(crate) async fn message_source_bytes(&self, message_id: i64) -> Result<Vec<u8>> {
        let account_id: i64 = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT account_id FROM messages WHERE id = ?",
                [message_id],
                |r| r.get(0),
            )?)
        })?;
        let account = self.account_row(account_id)?;
        if account.kind == AccountKind::Microsoft {
            return crate::sync::graph::message_source(self, account_id, message_id).await;
        }
        if account.kind == AccountKind::Exchange {
            return crate::sync::ews::message_source(self, &account, message_id).await;
        }
        let location = self
            .db
            .read(|c| mail::locations(c, &[message_id]))?
            .into_iter()
            .find(|l| l.uid.is_some())
            .ok_or_else(|| Error::NotFound("message is not on the server".into()))?;
        self.with_imap(account_id, async |_, client| {
            crate::sync::imap::fetch_raw(client, &location.folder_remote, location.uid.unwrap_or(0))
                .await
        })
        .await
    }

    // ----- contacts, identities -------------------------------------------------

    pub fn suggest_contacts(&self, query: &str, limit: i64) -> Result<Vec<ContactSuggestion>> {
        self.db.read(|c| misc::suggest_addresses(c, query, limit))
    }

    pub fn identities(&self) -> Result<Vec<Identity>> {
        self.db.read(misc::list_identities)
    }

    pub fn save_identity(&self, identity: &Identity) -> Result<i64> {
        let id = self.db.write(|tx| {
            let before = misc::identities_size(tx)?;
            let id = misc::upsert_identity(tx, identity)?;
            if self.is_hosted() {
                let all = misc::identities_size(tx)?;
                if all > IDENTITIES_SIZE && all > before {
                    return Err(Error::Invalid(
                        "This signature is too large. Use smaller pictures in it.".into(),
                    ));
                }
            }
            Ok(id)
        })?;
        self.emit(EngineEvent::AccountsChanged);
        Ok(id)
    }

    pub fn delete_identity(&self, id: i64) -> Result<()> {
        self.db.write(|tx| misc::delete_identity(tx, id))?;
        self.emit(EngineEvent::AccountsChanged);
        Ok(())
    }

    /// Performs a one-click (RFC 8058) unsubscribe when supported. Returns a
    /// URL the UI should open otherwise.
    pub async fn unsubscribe(&self, message_id: i64) -> Result<Option<String>> {
        let m = self.db.read(|c| mail::get_message(c, message_id))?;
        let info = m
            .unsubscribe
            .ok_or_else(|| Error::NotFound("no unsubscribe information".into()))?;
        if info.one_click
            && let Some(url) = &info.url
        {
            // Whoever wrote the mail says where this goes. Only whether it
            // worked is of interest: the answer itself is not read.
            let resp = envelope_net::http()
                .timeout(std::time::Duration::from_secs(30))
                .build()?
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body("List-Unsubscribe=One-Click")
                .send()
                .await?;
            if resp.status().is_success() {
                return Ok(None);
            }
        }
        if let Some(mailto) = &info.mailto {
            let addr = mailto.trim_start_matches("mailto:");
            let (to, query) = addr.split_once('?').unwrap_or((addr, ""));
            let subject = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("subject="))
                .map(|s| {
                    percent_encoding::percent_decode_str(s)
                        .decode_utf8_lossy()
                        .to_string()
                })
                .unwrap_or_else(|| "unsubscribe".into());
            let draft = DraftInput {
                account_id: m.account_id,
                to: vec![Address::new(
                    None,
                    percent_encoding::percent_decode_str(to)
                        .decode_utf8_lossy()
                        .to_string(),
                )],
                subject,
                html: "<p>unsubscribe</p>".into(),
                ..Default::default()
            };
            self.send(None, &draft, 0, None, None).await?;
            return Ok(None);
        }
        Ok(info.url)
    }
}

fn gmail_label_name(folder: &FolderRow) -> String {
    match folder.role {
        Some(FolderRole::Inbox) => "\\Inbox".into(),
        Some(FolderRole::Starred) => "\\Starred".into(),
        Some(FolderRole::Important) => "\\Important".into(),
        Some(FolderRole::Sent) => "\\Sent".into(),
        Some(FolderRole::Drafts) => "\\Draft".into(),
        _ => folder.remote_id.clone(),
    }
}

/// Whether labels say where the mail of an account is: at Gmail, unless its
/// owner hides All Mail from other apps. Then its labels are folders like
/// those of any other server.
pub(crate) fn by_label(kind: AccountKind, folders: &[FolderRow]) -> bool {
    kind == AccountKind::Gmail && find_role(folders, FolderRole::All).is_some()
}

/// Where the server keeps messages. At Gmail these are All Mail, Trash and
/// Spam, and labels only say where they are seen. One that has a label and no
/// place has not been found in All Mail yet.
pub(crate) fn places(
    by_label: bool,
    folders: &[FolderRow],
    locations: &[mail::Location],
) -> Vec<mail::Location> {
    if !by_label {
        return locations.iter().filter(|l| !l.is_label).cloned().collect();
    }
    let keeps = |l: &&mail::Location| {
        use FolderRole::{All, Junk, Trash};
        matches!(l.role, Some(All | Trash | Junk))
    };
    let mut places: Vec<mail::Location> = locations.iter().filter(keeps).cloned().collect();
    let mut placed: HashSet<i64> = places.iter().map(|l| l.message_id).collect();
    if let Some(all) = find_role(folders, FolderRole::All) {
        for l in locations {
            if placed.insert(l.message_id) {
                places.push(mail::Location {
                    folder_id: all.id,
                    folder_remote: all.remote_id.clone(),
                    role: all.role,
                    uid: None,
                    ..l.clone()
                });
            }
        }
    }
    places
}

fn find_role(folders: &[FolderRow], role: FolderRole) -> Option<&FolderRow> {
    folders.iter().find(|f| f.role == Some(role))
}

fn target_folder<'a>(folders: &'a [FolderRow], target: &MoveTarget) -> Result<&'a FolderRow> {
    let found = match target {
        MoveTarget::Inbox => find_role(folders, FolderRole::Inbox),
        MoveTarget::Archive => {
            find_role(folders, FolderRole::Archive).or_else(|| find_role(folders, FolderRole::All))
        }
        MoveTarget::Trash => find_role(folders, FolderRole::Trash),
        MoveTarget::Junk => find_role(folders, FolderRole::Junk),
        MoveTarget::Folder { id } => folders.iter().find(|f| f.id == *id),
    };
    found.ok_or_else(|| Error::Invalid("This account has no folder for that action".into()))
}

/// Local + queued move for an account with real folders (standard IMAP,
/// Microsoft Graph). Labels (Outlook categories) stay with the messages.
/// Returns op ids.
fn imap_move(
    tx: &rusqlite::Transaction<'_>,
    account_id: i64,
    folders: &[FolderRow],
    locations: &[mail::Location],
    source: Option<i64>,
    target: &MoveTarget,
) -> Result<Vec<i64>> {
    let dest = target_folder(folders, target)?;
    if dest.kind == "label" {
        return Err(Error::Invalid(
            "Labels are added to conversations, not moved into".into(),
        ));
    }
    // Acting from a label's view moves the conversation out of its folder.
    let source = source.filter(|s| !folders.iter().any(|f| f.id == *s && f.kind == "label"));
    let keep_roles = [FolderRole::Sent, FolderRole::Drafts];
    let moving: Vec<&mail::Location> = locations
        .iter()
        .filter(|l| l.folder_id != dest.id && !l.is_label)
        .filter(|l| match source {
            Some(s) => l.folder_id == s,
            None => {
                !l.role.is_some_and(|r| keep_roles.contains(&r))
                    || matches!(target, MoveTarget::Trash)
            }
        })
        .collect();
    // Deleting from Trash means deleting forever.
    if matches!(target, MoveTarget::Trash)
        && source.is_some_and(|s| Some(s) == find_role(folders, FolderRole::Trash).map(|f| f.id))
    {
        let items: Vec<OpItem> = moving.iter().map(|l| l.item()).collect();
        for l in &moving {
            mail::remove_from_folder(tx, l.folder_id, l.message_id)?;
        }
        return Ok(vec![misc::queue_op(
            tx,
            account_id,
            &PendingOp::Expunge { items },
            UNDO_WINDOW_MS,
        )?]);
    }
    let items: Vec<OpItem> = moving.iter().map(|l| l.item()).collect();
    for l in &moving {
        tx.execute(
            "DELETE FROM message_folders WHERE folder_id = ? AND message_id = ?",
            params![l.folder_id, l.message_id],
        )?;
        mail::add_location(tx, dest.id, l.message_id)?;
    }
    if items.is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![misc::queue_op(
        tx,
        account_id,
        &PendingOp::Move {
            items,
            dest_folder: dest.remote_id.clone(),
        },
        UNDO_WINDOW_MS,
    )?])
}

/// Gmail semantics: archive removes the Inbox label, trash/spam move the
/// message, folders are labels.
fn gmail_move(
    tx: &rusqlite::Transaction<'_>,
    account_id: i64,
    folders: &[FolderRow],
    locations: &[mail::Location],
    source: Option<i64>,
    target: &MoveTarget,
) -> Result<Vec<i64>> {
    let inbox = find_role(folders, FolderRole::Inbox);
    let mut message_ids: Vec<i64> = locations.iter().map(|l| l.message_id).collect();
    message_ids.sort_unstable();
    message_ids.dedup();
    let mut ops = Vec::new();
    let trash = find_role(folders, FolderRole::Trash);
    let junk = find_role(folders, FolderRole::Junk);
    let in_trash_or_junk = |l: &mail::Location| {
        Some(l.folder_id) == trash.map(|f| f.id) || Some(l.folder_id) == junk.map(|f| f.id)
    };
    let places = places(true, folders, locations);

    match target {
        MoveTarget::Archive => {
            if let Some(inbox) = inbox {
                tx.execute(
                    &format!(
                        "DELETE FROM message_folders WHERE folder_id = ? AND message_id IN ({})",
                        message_ids
                            .iter()
                            .map(|m| m.to_string())
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    [inbox.id],
                )?;
                ops.push(misc::queue_op(
                    tx,
                    account_id,
                    &PendingOp::Labels {
                        message_ids: message_ids.clone(),
                        add: vec![],
                        remove: vec!["\\Inbox".into()],
                    },
                    UNDO_WINDOW_MS,
                )?);
            }
        }
        MoveTarget::Trash | MoveTarget::Junk => {
            let dest = target_folder(folders, target)?;
            if source.is_some_and(|s| s == dest.id) && matches!(target, MoveTarget::Trash) {
                let there = places.iter().filter(|l| l.folder_id == dest.id);
                let items: Vec<OpItem> = there.map(mail::Location::item).collect();
                for l in locations {
                    mail::remove_from_folder(tx, l.folder_id, l.message_id)?;
                }
                ops.push(misc::queue_op(
                    tx,
                    account_id,
                    &PendingOp::Expunge { items },
                    UNDO_WINDOW_MS,
                )?);
                return Ok(ops);
            }
            let elsewhere = places.iter().filter(|l| l.folder_id != dest.id);
            let items: Vec<OpItem> = elsewhere.map(mail::Location::item).collect();
            for m in &message_ids {
                tx.execute("DELETE FROM message_folders WHERE message_id = ?", [m])?;
                mail::add_location(tx, dest.id, *m)?;
            }
            if !items.is_empty() {
                ops.push(misc::queue_op(
                    tx,
                    account_id,
                    &PendingOp::Move {
                        items,
                        dest_folder: dest.remote_id.clone(),
                    },
                    UNDO_WINDOW_MS,
                )?);
            }
        }
        MoveTarget::Inbox | MoveTarget::Folder { .. } => {
            let dest = target_folder(folders, target)?;
            // Out of Trash/Spam: move back into the mailbox first.
            let stuck = places.iter().filter(|l| in_trash_or_junk(l));
            let stuck: Vec<OpItem> = stuck.map(mail::Location::item).collect();
            if !stuck.is_empty()
                && let Some(inbox) = inbox
            {
                for l in locations.iter().filter(|l| in_trash_or_junk(l)) {
                    tx.execute(
                        "DELETE FROM message_folders WHERE folder_id = ? AND message_id = ?",
                        params![l.folder_id, l.message_id],
                    )?;
                }
                ops.push(misc::queue_op(
                    tx,
                    account_id,
                    &PendingOp::Move {
                        items: stuck,
                        dest_folder: inbox.remote_id.clone(),
                    },
                    UNDO_WINDOW_MS,
                )?);
            }
            let label = gmail_label_name(dest);
            for m in &message_ids {
                mail::add_location(tx, dest.id, *m)?;
            }
            // "Move to label" also removes it from the folder being viewed.
            let mut remove = Vec::new();
            if let Some(src) = source.and_then(|s| folders.iter().find(|f| f.id == s))
                && src.id != dest.id
                && !matches!(
                    src.role,
                    Some(FolderRole::All | FolderRole::Trash | FolderRole::Junk)
                )
            {
                remove.push(gmail_label_name(src));
                for m in &message_ids {
                    tx.execute(
                        "DELETE FROM message_folders WHERE folder_id = ? AND message_id = ? AND uid IS NULL",
                        params![src.id, m],
                    )?;
                }
            }
            ops.push(misc::queue_op(
                tx,
                account_id,
                &PendingOp::Labels {
                    message_ids: message_ids.clone(),
                    add: vec![label],
                    remove,
                },
                UNDO_WINDOW_MS,
            )?);
        }
    }
    Ok(ops)
}

fn text_to_html(text: &str) -> String {
    let escaped = html_escape::encode_text(text).to_string();
    escaped.replace('\n', "<br>")
}

/// Plain text as editor paragraphs: one per block of lines.
fn text_to_paragraphs(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::new();
    for block in text.split("\n\n").map(|b| b.trim_matches('\n')) {
        if block.trim().is_empty() {
            continue;
        }
        out.push_str("<p>");
        out.push_str(&text_to_html(block));
        out.push_str("</p>");
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod mailbox_tests;

#[cfg(test)]
mod list_tests;

#[cfg(test)]
mod server_tests;
