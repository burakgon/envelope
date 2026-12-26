//! Background synchronization: per-account workers and schedulers.

mod breaks;
pub mod calendar;
pub mod contacts;
pub(crate) mod dav;
pub mod ews;
pub mod graph;
mod identities;
pub mod imap;
pub mod outbox;
pub(crate) mod subscriptions;
pub mod tasks;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::compose::{self, FilePart, Outgoing, Rendered};
use crate::db::mail;
use crate::db::misc;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::*;

pub(crate) use breaks::Breaks;

/// Runs the right sync implementation for an account.
pub(crate) async fn run_account(
    engine: Engine,
    account_id: i64,
    wake: Arc<Notify>,
    stop: CancellationToken,
) {
    let Ok(mut account) = engine.account_row(account_id) else {
        return;
    };
    match engine.signed_in_since(&account).await {
        Ok(false) => {}
        Ok(true) => match engine.account_row(account_id) {
            Ok(now) => account = now,
            Err(_) => return,
        },
        Err(e) => tracing::warn!(account_id, "Google's sign-in is not used: {e}"),
    }
    if account.kind == AccountKind::Gmail && account.config.auth == AuthMethod::OAuthGoogle {
        let this = engine.clone();
        let account = account.clone();
        engine.spawn(async move {
            // Grants from before the settings permission cannot list aliases.
            if let Err(e) = identities::import_gmail_aliases(&this, &account).await {
                tracing::debug!(account = account.id, "Gmail aliases not imported: {e}");
            }
        });
    }
    match account.kind {
        AccountKind::Imap | AccountKind::Gmail => imap::run(engine, account_id, wake, stop).await,
        AccountKind::Microsoft => graph::run(engine, account_id, wake, stop).await,
        AccountKind::Exchange => ews::run(engine, account_id, wake, stop).await,
    }
}

/// Why the most recent attempt to obtain an access token failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenFailure {
    /// The grant was rejected or is missing: the user has to sign in again.
    Auth,
    /// The identity provider could not be reached.
    Network,
    /// Anything else, such as an unavailable keyring.
    Other,
}

/// OAuth access tokens for the protocol crates.
pub(crate) struct AccountTokens {
    engine: Engine,
    account_id: i64,
    stale: AtomicBool,
    failure: parking_lot::Mutex<Option<TokenFailure>>,
}

impl AccountTokens {
    pub(crate) fn new(engine: &Engine, account_id: i64) -> Arc<AccountTokens> {
        Arc::new(AccountTokens {
            engine: engine.clone(),
            account_id,
            stale: AtomicBool::new(false),
            failure: parking_lot::Mutex::new(None),
        })
    }

    async fn token(&self) -> std::result::Result<String, String> {
        let force = self.stale.swap(false, Ordering::SeqCst);
        let result = self
            .engine
            .tokens
            .access_token(self.account_id, force)
            .await;
        *self.failure.lock() = result.as_ref().err().map(|e| {
            if e.is_auth() {
                TokenFailure::Auth
            } else if e.is_transient() {
                TokenFailure::Network
            } else {
                TokenFailure::Other
            }
        });
        result.map_err(|e| e.to_string())
    }

    /// Why the most recent token request failed, if it did. Protocol crates
    /// only pass the error text along; this tells "sign in again" apart from
    /// "offline".
    pub(crate) fn last_failure(&self) -> Option<TokenFailure> {
        *self.failure.lock()
    }
}

#[async_trait::async_trait]
impl envelope_dav::TokenSource for AccountTokens {
    async fn access_token(&self) -> std::result::Result<String, String> {
        self.token().await
    }
    async fn invalidate(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl envelope_google::TokenSource for AccountTokens {
    async fn access_token(&self) -> std::result::Result<String, String> {
        self.token().await
    }
    async fn invalidate(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl envelope_graph::TokenSource for AccountTokens {
    async fn access_token(&self) -> std::result::Result<String, String> {
        self.token().await
    }
    async fn invalidate(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }
}

/// How much of an account's mail is here while the history of its folders comes. Years of mail
/// take minutes, and whoever waits for them wants to see them come.
#[derive(Default)]
pub(crate) struct Coming {
    /// By folder: how many messages are here, and how many there are. Empty when all is here.
    folders: BTreeMap<i64, (u64, u64)>,
    began: Option<Instant>,
    told: Option<Instant>,
}

/// How often it is told how much is here.
const TELLS: Duration = Duration::from_millis(500);

impl Coming {
    /// What was counted in the folders of `account_id`, those included whose history is complete.
    pub(crate) fn count(&mut self, account_id: i64, folders: BTreeMap<i64, (u64, u64)>) {
        self.folders = folders;
        if self.began.is_none() {
            self.began = Some(Instant::now());
            let (here, there) = self.sum();
            tracing::info!(account_id, here, there, "mail is coming");
        }
    }

    /// The same for the folders of services that list them with their sizes
    /// (by the services' own ids). Nothing when all is here, or when it is
    /// being counted already.
    pub(crate) fn count_listed(
        &mut self,
        engine: &Engine,
        account_id: i64,
        folders: &[mail::FolderRow],
        sizes: &std::collections::HashMap<String, u32>,
    ) -> Result<()> {
        if !self.is_over() {
            return Ok(());
        }
        let counted = engine.db.read(|c| {
            let mut all = true;
            let mut counted = BTreeMap::new();
            for f in folders {
                all &= mail::get_folder(c, f.id)?.sync_state.complete;
                let there = sizes.get(&f.remote_id).copied().unwrap_or(0);
                counted.insert(f.id, (mail::count_messages(c, f.id)?, u64::from(there)));
            }
            Ok((!all).then_some(counted))
        })?;
        if let Some(counted) = counted {
            self.count(account_id, counted);
        }
        Ok(())
    }

    /// Everything is here.
    pub(crate) fn over(&mut self, account_id: i64) {
        if let Some(began) = self.began {
            let (here, _) = self.sum();
            let seconds = began.elapsed().as_secs();
            tracing::info!(account_id, here, seconds, "all mail is here");
        }
        *self = Coming::default();
    }

    /// Whether nothing is missing.
    pub(crate) fn is_over(&self) -> bool {
        self.folders.is_empty()
    }

    /// So many more messages of a folder are here.
    pub(crate) fn came(&mut self, folder_id: i64, messages: usize) {
        if let Some((here, _)) = self.folders.get_mut(&folder_id) {
            *here += messages as u64;
        }
    }

    /// So many messages of a folder are here.
    pub(crate) fn are_here(&mut self, folder_id: i64, messages: u64) {
        if let Some((here, _)) = self.folders.get_mut(&folder_id) {
            *here = messages;
        }
    }

    /// The server says how many messages a folder has.
    pub(crate) fn are_there(&mut self, folder_id: i64, messages: u32) {
        if let Some((_, there)) = self.folders.get_mut(&folder_id) {
            *there = u64::from(messages);
        }
    }

    fn sum(&self) -> (u64, u64) {
        self.folders
            .values()
            .fold((0, 0), |(all_here, all_there), (here, there)| {
                (all_here + here.min(there), all_there + there)
            })
    }

    /// What to tell while `folder` comes; nothing when that was done a moment ago, or when nothing
    /// is missing.
    pub(crate) fn news(&mut self, folder: &str) -> Option<SyncState> {
        if self.folders.is_empty() || self.told.is_some_and(|at| at.elapsed() < TELLS) {
            return None;
        }
        self.told = Some(Instant::now());
        let (fetched, total) = self.sum();
        Some(SyncState::Syncing {
            folder: Some(folder.to_string()),
            progress: (total > 0).then_some((fetched as f64 / total as f64) as f32),
            fetched: Some(fetched),
            total: Some(total),
        })
    }
}

/// How long the loops of a hosted engine sleep when only a change can give
/// them something to do.
pub(crate) const RESTING: Duration = Duration::from_secs(24 * 3600);
/// Longest sleep of a loop that waits for something due: clocks are set now
/// and then.
pub(crate) const LONGEST: Duration = Duration::from_secs(3600);
/// How long a burst of changes may go on before a hosted engine looks at
/// what it brought.
pub(crate) const SETTLE: Duration = Duration::from_millis(500);

/// How long it is enough to know that a round came before, in milliseconds.
const NOTED: i64 = 24 * 3600 * 1000;

/// Whether a round that found nothing new need not be noted: the next one starts from where this
/// one did, and finds the same. Most rounds of most mailboxes find nothing, and a server copies
/// all that is written to its store. One a day is noted, because services forget old cursors.
pub(crate) fn noted(last_sync: Option<i64>) -> bool {
    last_sync.is_some_and(|at| (0..NOTED).contains(&(crate::db::now_ms() - at)))
}

/// How long to sleep until something is due (unix ms).
pub(crate) fn until(at: i64) -> Duration {
    let left = at.saturating_sub(crate::db::now_ms()).max(0);
    Duration::from_millis(left as u64).min(LONGEST)
}

/// In `kv`: the conversations were compared with their messages.
const COMPARED_KEY: &str = "threads_compared";

/// Until 0.6.1 a sync that broke off left mail that no list showed, and
/// conversations that counted messages long read or gone. This finds them,
/// once in the life of a mailbox.
async fn mend_threads(engine: &Engine) -> Result<()> {
    if engine
        .db
        .read(|c| misc::kv_get(c, COMPARED_KEY))?
        .unwrap_or(false)
    {
        return Ok(());
    }
    let mut after = 0;
    loop {
        let (last, wrong) = engine
            .db
            .read_async(move |c| mail::threads_out_of_step(c, after))
            .await?;
        let mut by_account: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for (account, thread) in wrong {
            by_account.entry(account).or_default().insert(thread);
        }
        for (account_id, threads) in by_account {
            let thread_ids = threads.iter().copied().collect();
            let folders = engine
                .db
                .write_async(move |tx| {
                    let folders = mail::refresh_threads(tx, &threads)?;
                    mail::refresh_folder_counts(tx, &folders)?;
                    Ok(folders)
                })
                .await?;
            engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids,
            });
        }
        let Some(last) = last else { break };
        after = last;
    }
    engine
        .db
        .write_async(|tx| misc::kv_set(tx, COMPARED_KEY, &true))
        .await
}

/// Whether text of mail is fetched before anybody opens it ([`set_fetch_ahead`]).
static FETCH_AHEAD: AtomicBool = AtomicBool::new(true);

/// Whether the engines of this process fetch the text of mail before anybody
/// opens it, as they do from the start. A server turns it off while its disk
/// is filling up. Mail itself comes in all the same, and what is opened is
/// fetched then.
pub fn set_fetch_ahead(on: bool) {
    FETCH_AHEAD.store(on, Ordering::Relaxed);
}

/// Text is fetched ahead until a mailbox with a limit is this full: the rest
/// is for the mail to come.
const AHEAD_UNTIL: f64 = 0.5;
/// And new mail until it is this full. What the person writes, reads and
/// changes still fits then.
const MAIL_UNTIL: f64 = 0.94;
/// The most a server fetches ahead, whatever an account is set to.
const A_YEAR_MS: i64 = 365 * 86_400_000;
/// How long a full mailbox waits before it is looked at again, unless the
/// person changes something.
const FULL_LOOK: Duration = Duration::from_secs(15 * 60);
/// While the connection is there, a change goes out as soon as it is due.
pub(crate) const AT_ONCE: Duration = Duration::from_millis(50);
/// When it broke off for want of room, trying again starts from the
/// beginning: not that often.
pub(crate) const AFTER_FULL: Duration = Duration::from_secs(60);

/// The oldest date (ms) of the mail whose text is fetched before anybody
/// opens it. None: right now, nothing is.
pub(crate) fn ahead_since(engine: &Engine, config: &AccountConfig) -> Result<Option<i64>> {
    if !FETCH_AHEAD.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let fullness = engine.db.fullness()?;
    Ok(ahead(
        config,
        engine.is_hosted(),
        fullness,
        crate::db::now_ms(),
    ))
}

fn ahead(config: &AccountConfig, hosted: bool, fullness: f64, now: i64) -> Option<i64> {
    if fullness >= AHEAD_UNTIL {
        return None;
    }
    let since = config.bodies_since(now).unwrap_or(0);
    Some(if hosted {
        since.max(now - A_YEAR_MS)
    } else {
        since
    })
}

/// Whether there is room for new mail.
pub(crate) fn has_room(engine: &Engine) -> Result<bool> {
    Ok(engine.db.fullness()? < MAIL_UNTIL)
}

/// The mailbox is full: says so, once, and waits until it may have room
/// again. Returns sooner when the person changes something, or did and it is
/// due now: that still goes to the server, and what they delete makes the
/// room. `least`: what is due waits so long at least.
pub(crate) async fn wait_for_room(
    engine: &Engine,
    account_id: i64,
    wake: &Notify,
    stop: &CancellationToken,
    least: Duration,
) {
    tracing::debug!(account_id, "the mailbox is full");
    engine.set_sync_state(
        account_id,
        SyncState::failed(Error::Full.to_string(), false),
    );
    let due = engine
        .db
        .read(|c| misc::next_op_time(c, account_id))
        .unwrap_or_default()
        .map(until);
    let wait = due.map_or(FULL_LOOK, |due| due.clamp(least, FULL_LOOK));
    tokio::select! {
        _ = stop.cancelled() => {}
        _ = wake.notified() => {}
        _ = tokio::time::sleep(wait) => {}
    }
}

/// Periodic local chores: snoozed threads coming back.
pub(crate) fn spawn_housekeeping(engine: Engine) {
    subscriptions::spawn(engine.clone());
    let mending = engine.clone();
    engine.spawn(async move {
        if let Err(e) = mend_threads(&mending).await {
            tracing::warn!("conversations were not compared with their messages: {e}");
        }
    });
    engine.clone().spawn(async move {
        // On a computer, which may sleep meanwhile, by the clock; a server's
        // engines sleep until something is due or mail changes.
        let mut wait = if engine.hosted {
            Duration::ZERO
        } else {
            CHORES
        };
        loop {
            tokio::select! {
                _ = engine.shutdown.cancelled() => return,
                _ = engine.chores_wake.notified(), if engine.hosted => {
                    engine.settle(SETTLE).await;
                }
                _ = tokio::time::sleep(wait) => {}
            }
            let now = crate::db::now_ms();
            check_followups(&engine, now);
            wake_snoozed(&engine, now);
            if engine.hosted {
                wait = next_chore(&engine, now);
            }
        }
    });
}

/// How often a computer looks for snoozes and follow-ups that are due.
const CHORES: Duration = Duration::from_secs(20);

/// How long until a snooze ends or a follow-up is due after `now`.
fn next_chore(engine: &Engine, now: i64) -> Duration {
    let next = engine.db.read(|c| {
        Ok(mail::next_snooze(c)?
            .into_iter()
            .chain(misc::followup_next_due(c, now)?)
            .min())
    });
    match next {
        Ok(Some(at)) if at > now => until(at),
        Ok(None) => LONGEST,
        // What was due by then could not be written: try again soon.
        Ok(Some(_)) | Err(_) => CHORES,
    }
}

/// Brings back the conversations whose snooze is over.
fn wake_snoozed(engine: &Engine, now: i64) {
    let due = match engine.db.read(|c| mail::due_snoozes(c, now)) {
        Ok(d) if !d.is_empty() => d,
        _ => return,
    };
    let Ok(folders) = engine.db.write(|tx| mail::set_snooze(tx, &due, None)) else {
        return;
    };
    let summaries = engine
        .db
        .read(|c| mail::thread_summaries(c, &due))
        .unwrap_or_default();
    let mut by_account: std::collections::HashMap<i64, Vec<ThreadSummary>> = Default::default();
    for s in summaries {
        by_account.entry(s.account_id).or_default().push(s);
    }
    for (account_id, threads) in by_account {
        engine.emit(EngineEvent::MailChanged {
            account_id,
            folder_ids: folders.iter().copied().collect(),
            thread_ids: threads.iter().map(|t| t.id).collect(),
        });
        engine.emit(EngineEvent::NewMail {
            account_id,
            threads,
        });
    }
}

/// Follow-up reminders: tells the user about sent messages nobody answered in
/// time, and stops watching once someone replies.
fn check_followups(engine: &Engine, now: i64) {
    let Ok(list) = engine.db.read(|c| misc::followups_to_check(c, now)) else {
        return;
    };
    for f in list {
        // The sent copy hasn't synced yet: look again later.
        let Some(thread_id) = f.thread_id else {
            continue;
        };
        if f.replied {
            let _ = engine
                .db
                .write(|tx| misc::followup_remove(tx, &f.message_id));
            if f.notified {
                engine.emit(EngineEvent::FollowUpDue {
                    thread_id,
                    subject: String::new(),
                });
            }
        } else if !f.notified
            && engine
                .db
                .write(|tx| misc::followup_mark_notified(tx, &f.message_id))
                .is_ok()
        {
            engine.emit(EngineEvent::FollowUpDue {
                thread_id,
                subject: f.subject,
            });
        }
    }
}

/// The longest path of a folder. Exchange lets them lie 300 deep, and each
/// would repeat the names of all above it.
const MAX_PATH: usize = 2_000;

/// How people read where a folder is, inside the one at `parent`. One that
/// lies too deep goes by its own name.
pub(crate) fn folder_path(parent: Option<&String>, name: &str) -> String {
    match parent.filter(|p| p.len() + name.len() < MAX_PATH) {
        Some(parent) => format!("{parent}/{name}"),
        None => name.to_string(),
    }
}

/// Sender identity for a draft.
pub(crate) fn draft_identity(
    engine: &Engine,
    draft: &DraftInput,
) -> Result<(Address, Option<Address>)> {
    let identities = engine.db.read(misc::list_identities)?;
    let identity = draft
        .identity_id
        .and_then(|id| identities.iter().find(|i| i.id == id))
        .or_else(|| {
            identities
                .iter()
                .find(|i| i.account_id == draft.account_id && i.is_default)
        })
        .or_else(|| identities.iter().find(|i| i.account_id == draft.account_id));
    match (&draft.from, identity) {
        (Some(from), _) if !from.email.is_empty() => Ok((from.clone(), None)),
        (_, Some(i)) => Ok((
            Address::new(Some(i.name.clone()), i.email.clone()),
            i.reply_to
                .as_ref()
                .filter(|r| !r.is_empty())
                .map(|r| Address::new(None, r.clone())),
        )),
        _ => {
            let account = engine.account_row(draft.account_id)?;
            Ok((Address::new(Some(account.name), account.email), None))
        }
    }
}

/// How much one message carries on a server: its text and its files, each as
/// often as it is attached. Hardly a mail server takes more than 50 MB, which
/// is this much in the form it is sent in.
const MAX_CARRIED: usize = 40 << 20;
const TOO_LARGE: &str = "These files are too large to be sent in one message. \
                         Most mail servers take up to 25 MB.";

/// Takes `size` bytes of the `room` a message has.
fn carry(room: &mut usize, size: usize) -> Result<()> {
    let left = room.checked_sub(size);
    *room = left.ok_or_else(|| Error::Invalid(TOO_LARGE.into()))?;
    Ok(())
}

/// Something a draft names as attached.
enum Attached {
    File(std::path::PathBuf),
    /// Forwarded as an attachment: the message as it arrived.
    Message(i64),
}

/// Renders a draft into MIME, loading attachments from disk or the server.
pub(crate) async fn render_draft(
    engine: &Engine,
    draft: &DraftInput,
    for_draft: bool,
) -> Result<Rendered> {
    let (from, reply_to) = draft_identity(engine, draft)?;
    let (in_reply_to, references) = match draft.reply_to_message_id {
        Some(id) if draft.mode.as_deref() != Some("forward") => {
            match engine.db.read(|c| mail::get_message(c, id)) {
                Ok(m) => (m.message_id.clone(), m.references.clone()),
                Err(_) => (None, Vec::new()),
            }
        }
        _ => (None, Vec::new()),
    };
    // OpenPGP: the sender's key in an Autocrypt header, encryption and
    // signatures as the composer asked.
    let plan = crate::crypto::plan_outgoing(engine, draft, &from, for_draft).await?;
    // On a server others need the memory too, and what a message carries is
    // there several times while it is put together. So it is added up before
    // any of it is read.
    let most = if engine.is_hosted() {
        MAX_CARRIED
    } else {
        usize::MAX
    };
    let mut room = most;
    let text = draft.text.as_ref().map_or(0, String::len);
    carry(&mut room, draft.html.len() + text)?;
    let mut attached = Vec::new();
    for a in &draft.attachments {
        let unread = |e: std::io::Error| Error::Invalid(format!("cannot read {}: {e}", a.filename));
        let file = if let Some(path) = &a.path {
            engine
                .local_file(path)
                .map_err(|e| Error::Invalid(format!("{}: {e}", a.filename)))?
        } else if let Some(id) = a.attachment_id {
            engine.attachment_file(id).await?
        } else {
            attached.extend(a.message_id.map(|id| (a, Attached::Message(id))));
            continue;
        };
        let size = tokio::fs::metadata(&file).await.map_err(unread)?.len();
        carry(&mut room, usize::try_from(size).unwrap_or(usize::MAX))?;
        attached.push((a, Attached::File(file)));
    }
    // One large message at a time for each person.
    let messages = attached
        .iter()
        .any(|(_, a)| matches!(a, Attached::Message(_)));
    let large = if messages || most - room > crate::heavy::LARGE {
        engine.large().await
    } else {
        None
    };
    let mut attachments = Vec::new();
    for (a, content) in attached {
        let whole = matches!(content, Attached::Message(_));
        let data = match content {
            Attached::File(file) => tokio::fs::read(file)
                .await
                .map_err(|e| Error::Invalid(format!("cannot read {}: {e}", a.filename)))?,
            Attached::Message(id) => {
                let raw = engine.message_source_within(id, room, TOO_LARGE).await?;
                carry(&mut room, raw.len())?;
                raw
            }
        };
        attachments.push(FilePart {
            filename: a.filename.clone(),
            mime_type: if whole {
                "message/rfc822".to_string()
            } else {
                a.mime_type.clone()
            },
            data,
            content_id: if a.inline { a.content_id.clone() } else { None },
        });
    }
    // Pasted and inserted pictures go along as inline parts.
    let (html, pictures) = compose::inline_data_images(&draft.html);
    attachments.extend(pictures);
    // A long message takes a moment to be read.
    let text = draft.text.clone();
    let (html, text) = tokio::task::spawn_blocking(move || {
        let html = crate::quoted::settled(html);
        let text = text.unwrap_or_else(|| compose::text_of(&html));
        (html, text)
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))?;
    let mut out = Outgoing {
        from,
        reply_to,
        to: draft.to.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        subject: draft.subject.clone(),
        html,
        text: Some(text),
        in_reply_to,
        references,
        attachments,
        read_receipt: draft.request_read_receipt,
        allow_no_recipients: for_draft,
        ..Default::default()
    };
    // Marked important or not, in the headers mail programs read (Outlook
    // reads `Importance`, many others `X-Priority`).
    match draft.importance {
        1 => out.extra_headers.extend([
            ("Importance".to_string(), "high".to_string()),
            ("X-Priority".to_string(), "1 (Highest)".to_string()),
        ]),
        -1 => out.extra_headers.extend([
            ("Importance".to_string(), "low".to_string()),
            ("X-Priority".to_string(), "5 (Lowest)".to_string()),
        ]),
        _ => {}
    }
    if let Some(header) = &plan.autocrypt {
        out.extra_headers
            .push(("Autocrypt".to_string(), header.clone()));
    }
    let render = || crate::crypto::apply_plan(&plan, compose::render(&out)?);
    match large {
        Some(_) => engine.heavy(render).await?,
        None => render(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_fetched_ahead_while_there_is_plenty_of_room() {
        let now = 1_800_000_000_000;
        let day = 86_400_000;
        let keeps = |days| AccountConfig {
            body_sync_days: days,
            ..AccountConfig::default()
        };
        // On a computer: as set.
        assert_eq!(ahead(&keeps(Some(0)), false, 0.0, now), Some(0));
        assert_eq!(
            ahead(&keeps(Some(3_650)), false, 0.0, now),
            Some(now - 3_650 * day)
        );
        // On a server: a year at most, and less when asked for.
        for days in [Some(0), Some(3_650), Some(u32::MAX), None] {
            assert_eq!(ahead(&keeps(days), true, 0.2, now), Some(now - 365 * day));
        }
        assert_eq!(
            ahead(&keeps(Some(30)), true, 0.2, now),
            Some(now - 30 * day)
        );
        // Half full: the rest is for mail.
        assert_eq!(ahead(&keeps(Some(30)), true, 0.5, now), None);
    }
}
