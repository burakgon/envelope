//! Microsoft Graph mail synchronization (Outlook.com and Microsoft 365).
//!
//! * Folders come from the mail folder tree, with roles for the well-known
//!   folders; Outlook categories become colored labels.
//! * Messages are tracked per folder with delta queries. A folder's first
//!   round lists it newest first, a few pages per cycle, so the inbox fills
//!   quickly while older history keeps arriving in the background; later
//!   rounds return only changes. Item ids are immutable, so a message keeps
//!   its id (and its local row) when it moves between folders.
//! * Bodies are downloaded lazily as MIME (`$value`) and parsed exactly like
//!   IMAP messages, so HTML, inline images and attachments behave the same.
//! * Graph offers a desktop client no push channel: the inbox, sent items and
//!   drafts are polled often, every other folder every few minutes.
//! * Local changes are replayed from the pending-operation queue, batched
//!   through `$batch`; messages are sent as MIME through `sendMail`.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use envelope_graph::{
    BatchRequest, DeltaCursor, FlagStatus, GraphClient, GraphError, GraphRequest,
    InferenceClassification, MailFolder, Message, MessageDeltaOptions, MessageListOptions,
    MessageUpdate, NewAttachment, OutlookCategory, Recipient, SMALL_ATTACHMENT,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::imap::folder_priority;
use super::{AccountTokens, TokenFailure};
use crate::db::contacts as cdb;
use crate::db::mail::{self, AccountRow, FolderRow, FolderSyncState, FolderUpsert, MessageMeta};
use crate::db::misc::{self, OpItem, PendingOp};
use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::mime;
use crate::model::*;

/// Messages per delta page.
const PAGE_SIZE: u32 = 200;
/// Delta pages fetched per folder and cycle before other work gets a turn
/// (about as many messages as one IMAP backfill step).
const PAGES_PER_CYCLE: usize = 15;
/// How often the inbox, sent items and drafts are checked for changes.
const POLL_INTERVAL: Duration = Duration::from_secs(45);
/// How often every folder is checked.
const FULL_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// A wake-up (manual refresh, local change) checks every folder at most this
/// often.
const MIN_FULL_SYNC_GAP: Duration = Duration::from_secs(60);
/// Wake-ups in quick succession poll the frequent folders at most this often.
const MIN_POLL_GAP: Duration = Duration::from_secs(5);
/// How often the folder tree and categories are refreshed.
const FOLDER_LIST_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// Concurrent downloads (Outlook serves four requests per mailbox at a time).
const DOWNLOADS_IN_FLIGHT: usize = 3;
/// Newest inbox messages stored while the inbox's first listing still runs.
const PROBE_SIZE: u32 = 25;
/// Remote id prefix of the label folders that stand for Outlook categories.
pub(crate) const CATEGORY_PREFIX: &str = "category:";

// ---------------------------------------------------------------------------
// Client and errors

/// A Graph client for one account's mailbox, plus what is needed to turn its
/// failures into engine errors.
#[derive(Clone)]
pub(crate) struct GraphMail {
    client: GraphClient,
    tokens: Option<Arc<AccountTokens>>,
    throttled_until: Arc<parking_lot::Mutex<Option<Instant>>>,
}

impl GraphMail {
    /// A client for the mailbox of an account, authenticating with the stored
    /// OAuth tokens: its own, or those of the account it is shared with.
    pub(crate) fn for_account(engine: &Engine, account_id: i64) -> Result<GraphMail> {
        #[cfg(test)]
        if engine.api_base.lock().is_some() {
            let client = super::calendar::graph_client(engine, account_id)?;
            return Ok(GraphMail::with_client(client));
        }
        let account = engine.account_row(account_id)?;
        let tokens = AccountTokens::new(engine, account.signs_in_with());
        let source: Arc<dyn envelope_graph::TokenSource> = tokens.clone();
        let client = GraphClient::builder(source)
            .http_client(one_http())
            .mailbox(account.shared_address())
            .build()
            .map_err(|e| Error::Other(e.to_string()))?;
        Ok(GraphMail {
            client,
            tokens: Some(tokens),
            throttled_until: Arc::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_client(client: GraphClient) -> GraphMail {
        GraphMail {
            client,
            tokens: None,
            throttled_until: Arc::default(),
        }
    }

    pub(crate) fn client(&self) -> &GraphClient {
        &self.client
    }

    /// The mailbox of whoever signed in, beside a shared one.
    fn of_own_mailbox(&self) -> GraphMail {
        GraphMail {
            client: self.client.of_own_mailbox(),
            tokens: self.tokens.clone(),
            throttled_until: self.throttled_until.clone(),
        }
    }

    /// Converts a Graph failure, remembering how long the server asked us to
    /// back off.
    pub(crate) fn err(&self, e: GraphError) -> Error {
        if let Some(after) = e.retry_after() {
            *self.throttled_until.lock() = Some(Instant::now() + after);
        }
        graph_error(e, self.tokens.as_ref().and_then(|t| t.last_failure()))
    }

    /// Remaining time the server asked us to stay away.
    fn throttle_delay(&self) -> Duration {
        let until = *self.throttled_until.lock();
        until
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or_default()
    }
}

/// One HTTP connection pool for every Graph mail client.
fn one_http() -> reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        envelope_net::http()
            .user_agent(concat!("Envelope/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(120))
            .build()
            .expect("a client with fixed settings")
    })
    .clone()
}

/// Maps a Graph failure onto engine errors: rejected sign-ins become
/// [`Error::Auth`] (the UI asks to sign in again), unreachable or overloaded
/// servers [`Error::Network`] (offline, retried), everything else a readable
/// error. `token_failure` tells why no access token could be obtained when
/// Graph was never reached.
fn graph_error(e: GraphError, token_failure: Option<TokenFailure>) -> Error {
    match e {
        GraphError::Auth(message) => match token_failure {
            Some(TokenFailure::Network) => Error::Network(message),
            Some(TokenFailure::Other) => Error::Other(message),
            Some(TokenFailure::Auth) | None => Error::Auth(message),
        },
        GraphError::Transport(e) => Error::Network(e.to_string()),
        GraphError::Api(api) => {
            let text = match api.message.trim() {
                "" => format!("Microsoft Graph error {} ({})", api.status, api.code),
                message => message.to_string(),
            };
            let unsupported = [
                "MailboxNotEnabledForRESTAPI",
                "MailboxNotSupportedForRESTAPI",
            ]
            .iter()
            .any(|c| api.code.eq_ignore_ascii_case(c));
            if api.code.eq_ignore_ascii_case("ErrorSendAsDenied") {
                return Error::Invalid(
                    "Your account at Microsoft 365 may not write from this address. An \
                     administrator allows it in the settings of the mailbox, with “Send as”."
                        .into(),
                );
            }
            if unsupported {
                return Error::Other(
                    "This mailbox cannot be reached through Microsoft Graph \
                     (it may be hosted on an on-premises Exchange server)"
                        .into(),
                );
            }
            match api.status {
                401 => Error::Auth(format!(
                    "Microsoft rejected the sign-in, please sign in again ({text})"
                )),
                0 | 429 | 500..=599 => Error::Network(text),
                404 => Error::NotFound(text),
                413 => Error::Invalid(
                    "The message is too large for Microsoft 365 \
                     (each attachment can be up to 150 MB)"
                        .into(),
                ),
                _ => Error::Other(text),
            }
        }
        other => Error::Other(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Mapping Graph data

/// Delta bookkeeping of a folder, kept in [`FolderSyncState::cursor`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DeltaState {
    /// Where the current round stands; `None` starts a full listing.
    delta: Option<DeltaCursor>,
    /// The current round lists the whole folder (first sync, or after an
    /// expired delta link) rather than reporting changes.
    full: bool,
    /// An expired delta link forced a full round: once it completes, local
    /// copies the server no longer has are removed.
    prune: bool,
}

impl DeltaState {
    fn load(state: &FolderSyncState) -> DeltaState {
        state
            .cursor
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default()
    }

    fn store(&self, state: &mut FolderSyncState) {
        state.cursor = serde_json::to_string(self).ok();
    }
}

fn address(r: &Recipient) -> Option<Address> {
    let email = r.address()?.trim();
    if email.is_empty() {
        return None;
    }
    Some(Address::new(r.name().map(|n| n.trim().to_string()), email))
}

fn addresses(list: &[Recipient]) -> Vec<Address> {
    list.iter().filter_map(address).collect()
}

fn clean_message_id(id: &str) -> Option<String> {
    let id = id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// What a listed message tells about itself. Threading and mailing-list
/// headers are filled in from the MIME source when the body is downloaded;
/// conversations are grouped by Graph's conversation id meanwhile.
fn message_meta(m: &Message) -> MessageMeta {
    let mut flags = 0;
    if m.is_read {
        flags |= Flags::SEEN;
    }
    if m.is_flagged() {
        flags |= Flags::FLAGGED;
    }
    if m.is_draft {
        flags |= Flags::DRAFT;
    }
    let mut keywords = Vec::new();
    if m.inference_classification == Some(InferenceClassification::Other) {
        keywords.push(mail::OTHER_INBOX_KEYWORD.to_string());
    }
    MessageMeta {
        importance: match m.importance {
            envelope_graph::Importance::High => 1,
            envelope_graph::Importance::Low => -1,
            _ => 0,
        },
        remote_id: Some(m.id.clone()),
        remote_thread_id: m.conversation_id.clone().filter(|c| !c.is_empty()),
        message_id: m.internet_message_id.as_deref().and_then(clean_message_id),
        subject: m.subject.as_deref().unwrap_or("").trim().to_string(),
        from: m
            .from
            .as_ref()
            .and_then(address)
            .or_else(|| m.sender.as_ref().and_then(address)),
        to: addresses(&m.to_recipients),
        cc: addresses(&m.cc_recipients),
        bcc: addresses(&m.bcc_recipients),
        reply_to: addresses(&m.reply_to),
        date: m
            .received_date_time
            .or(m.sent_date_time)
            .map(|d| d.timestamp_millis())
            .unwrap_or_else(now_ms),
        flags,
        keywords,
        has_attachments: m.has_attachments,
        snippet: m
            .body_preview
            .as_deref()
            .map(mime::make_snippet)
            .filter(|s| !s.is_empty()),
        ..Default::default()
    }
}

/// Our role for a well-known Graph folder. The outbox is not synchronized:
/// messages only pass through it while Exchange sends them.
fn folder_role(role: envelope_graph::FolderRole) -> Option<FolderRole> {
    use envelope_graph::FolderRole as Graph;
    match role {
        Graph::Inbox => Some(FolderRole::Inbox),
        Graph::Drafts => Some(FolderRole::Drafts),
        Graph::SentItems => Some(FolderRole::Sent),
        Graph::DeletedItems => Some(FolderRole::Trash),
        Graph::JunkEmail => Some(FolderRole::Junk),
        Graph::Archive => Some(FolderRole::Archive),
        Graph::Outbox => None,
    }
}

/// Folder rows for the mailbox's folder tree (parents first, as
/// [`GraphClient::mail_folder_tree`] returns it) and its master categories.
fn folder_upserts(tree: &[MailFolder], categories: &[OutlookCategory]) -> Vec<FolderUpsert> {
    let synced: Vec<&MailFolder> = tree
        .iter()
        .filter(|f| !f.is_hidden && f.role != Some(envelope_graph::FolderRole::Outbox))
        .collect();
    let known: HashSet<&str> = synced.iter().map(|f| f.id.as_str()).collect();
    let mut paths: HashMap<&str, String> = HashMap::new();
    for f in &synced {
        let name = f.display_name.trim();
        let parent = f.parent_id.as_deref().and_then(|p| paths.get(p));
        paths.insert(f.id.as_str(), super::folder_path(parent, name));
    }
    let mut roles: Vec<Option<FolderRole>> = synced
        .iter()
        .map(|f| f.role.and_then(folder_role))
        .collect();
    if !roles.contains(&Some(FolderRole::Archive)) {
        // Mailboxes without the well-known archive folder: archive into a
        // top-level folder called "Archive", like IMAP accounts do.
        let top_level_archive = synced.iter().position(|f| {
            f.display_name.trim().eq_ignore_ascii_case("archive")
                && f.parent_id.as_deref().is_none_or(|p| !known.contains(p))
        });
        if let Some(i) = top_level_archive {
            roles[i] = Some(FolderRole::Archive);
        }
    }
    let mut out: Vec<FolderUpsert> = synced
        .iter()
        .zip(roles)
        .map(|(f, role)| FolderUpsert {
            remote_id: f.id.clone(),
            name: f.display_name.trim().to_string(),
            path: paths.get(f.id.as_str()).cloned().unwrap_or_default(),
            parent_remote_id: f.parent_id.clone().filter(|p| known.contains(p.as_str())),
            role,
            kind: "folder".into(),
            delimiter: Some("/".into()),
            selectable: true,
            sort_order: folder_priority(role) as i64,
            color: None,
        })
        .collect();
    let mut seen = HashSet::new();
    for c in categories {
        let name = c.display_name.trim();
        if name.is_empty() || !seen.insert(name.to_lowercase()) {
            continue;
        }
        out.push(category_upsert(name, c.color.hex().map(str::to_string)));
    }
    out
}

/// A label folder for an Outlook category. Categories are applied rather than
/// moved into, so they are not offered as move targets.
pub(crate) fn category_upsert(name: &str, color: Option<String>) -> FolderUpsert {
    FolderUpsert {
        remote_id: format!("{CATEGORY_PREFIX}{name}"),
        name: name.to_string(),
        path: name.to_string(),
        parent_remote_id: None,
        role: None,
        kind: "label".into(),
        delimiter: None,
        selectable: false,
        sort_order: 20,
        color,
    }
}

/// The Outlook category a label folder stands for.
pub(crate) fn category_name(folder: &FolderRow) -> Option<&str> {
    folder.remote_id.strip_prefix(CATEGORY_PREFIX)
}

/// Graph takes the recipients of a MIME submission from its headers, but Bcc
/// recipients only exist in our envelope: name them in a `Bcc:` header,
/// which Exchange delivers to and strips before delivery.
pub(crate) fn with_bcc_header<'a>(mime: &'a [u8], recipients: &[String]) -> Cow<'a, [u8]> {
    let end = header_end(mime);
    let meta = mime::meta_from_headers(&mime[..end]);
    let listed: HashSet<String> = meta
        .to
        .iter()
        .chain(&meta.cc)
        .chain(&meta.bcc)
        .map(|a| a.email.trim().to_lowercase())
        .collect();
    let mut hidden: Vec<&str> = Vec::new();
    for r in recipients.iter().map(|r| r.trim()) {
        if !r.is_empty()
            && !listed.contains(&r.to_lowercase())
            && !hidden.iter().any(|h| h.eq_ignore_ascii_case(r))
        {
            hidden.push(r);
        }
    }
    if hidden.is_empty() {
        return Cow::Borrowed(mime);
    }
    let mut out = format!("Bcc: {}\r\n", hidden.join(",\r\n ")).into_bytes();
    out.extend_from_slice(mime);
    Cow::Owned(out)
}

/// Length of the header block of a message, including the blank line.
fn header_end(mime: &[u8]) -> usize {
    mime.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| p + 4)
        .or_else(|| mime.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
        .unwrap_or(mime.len())
}

// ---------------------------------------------------------------------------
// The sync worker

/// Runs the sync loop of a Microsoft account until stopped.
pub async fn run(engine: Engine, account_id: i64, wake: Arc<Notify>, stop: CancellationToken) {
    match GraphMail::for_account(&engine, account_id) {
        Ok(graph) => run_with(engine, account_id, graph, wake, stop).await,
        Err(e) => engine.set_sync_state(account_id, SyncState::failed(e.to_string(), false)),
    }
}

async fn run_with(
    engine: Engine,
    account_id: i64,
    graph: GraphMail,
    wake: Arc<Notify>,
    stop: CancellationToken,
) {
    let mut backoff = Duration::from_secs(2);
    loop {
        if stop.is_cancelled() {
            return;
        }
        let Ok(account) = engine.account_row(account_id) else {
            return;
        };
        engine.set_sync_state(account_id, SyncState::Connecting);
        let started = Instant::now();
        let result = match crate::shared::is_allowed(&engine, &account).await {
            Ok(()) => {
                let mut session =
                    Session::new(engine.clone(), account, graph.clone(), stop.clone());
                crate::heavy::guarded(session.run(&wake)).await
            }
            Err(e) => Err(e),
        };
        if started.elapsed() > Duration::from_secs(120) {
            backoff = Duration::from_secs(2);
        }
        match result {
            Ok(()) => return,
            // More came at once than there was room for.
            Err(Error::Full) => {
                super::wait_for_room(&engine, account_id, &wake, &stop, super::AFTER_FULL).await;
            }
            Err(e) if e.is_auth() => {
                tracing::warn!(account_id, "Microsoft sign-in failed: {e}");
                engine.set_sync_state(
                    account_id,
                    SyncState::AuthError {
                        message: e.to_string(),
                    },
                );
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(30 * 60)) => {}
                }
            }
            Err(e) => {
                tracing::warn!(account_id, "Microsoft sync error: {e}");
                let state = SyncState::failed(e.to_string(), e.is_transient());
                engine.set_sync_state(account_id, state);
                let delay = backoff.max(graph.throttle_delay());
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => { backoff = Duration::from_secs(2); }
                    _ = tokio::time::sleep(delay) => {
                        backoff = (backoff * 2).min(Duration::from_secs(300));
                    }
                }
            }
        }
    }
}

/// Messages with queued local changes the server has not seen yet.
#[derive(Debug, Default)]
struct PendingChanges {
    /// Moved or deleted locally: their folder is ours to decide.
    moving: HashSet<i64>,
    /// Categories changed locally.
    labeling: HashSet<i64>,
}

fn pending_changes(c: &rusqlite::Connection, account_id: i64) -> Result<PendingChanges> {
    let mut out = PendingChanges::default();
    misc::each_queued_op(c, account_id, |op| match op {
        PendingOp::Move { items, .. } | PendingOp::Expunge { items } => {
            out.moving.extend(items.iter().map(|i| i.message_id));
        }
        PendingOp::Labels { message_ids, .. } => out.labeling.extend(message_ids),
        _ => {}
    })?;
    Ok(out)
}

struct Session {
    engine: Engine,
    account: AccountRow,
    graph: GraphMail,
    stop: CancellationToken,
    folders: Vec<FolderRow>,
    /// Lower-case category name → label folder id.
    categories: HashMap<String, i64>,
    last_full: Option<Instant>,
    last_poll: Option<Instant>,
    last_folder_list: Option<Instant>,
    /// The first pass over every folder finished.
    initial_done: bool,
    /// Folders whose listing continues in the next cycle.
    backfill: BTreeSet<i64>,
    /// Creating a missing archive folder was attempted.
    archive_checked: bool,
    /// How much of the history is here, while it comes.
    coming: super::Coming,
    /// How many messages the server says are in each folder.
    sizes: HashMap<String, u32>,
}

impl Session {
    fn new(engine: Engine, account: AccountRow, graph: GraphMail, stop: CancellationToken) -> Self {
        Session {
            engine,
            account,
            graph,
            stop,
            folders: Vec::new(),
            categories: HashMap::new(),
            last_full: None,
            last_poll: None,
            last_folder_list: None,
            initial_done: false,
            backfill: BTreeSet::new(),
            archive_checked: false,
            coming: super::Coming::default(),
            sizes: HashMap::new(),
        }
    }

    fn id(&self) -> i64 {
        self.account.id
    }

    fn err(&self, e: GraphError) -> Error {
        self.graph.err(e)
    }

    async fn run(&mut self, wake: &Notify) -> Result<()> {
        self.reload_folders()?;
        loop {
            if self.stop.is_cancelled() {
                return Ok(());
            }
            self.process_ops().await?;
            if !super::has_room(&self.engine)? {
                super::wait_for_room(&self.engine, self.id(), wake, &self.stop, super::AT_ONCE)
                    .await;
                self.last_full = None;
                continue;
            }
            if self.engine.take_folders_changed(self.id()) {
                self.sync_folder_list().await?;
            }
            let full_due = self
                .last_full
                .is_none_or(|t| t.elapsed() >= FULL_SYNC_INTERVAL);
            let poll_due = self.last_poll.is_none_or(|t| t.elapsed() >= MIN_POLL_GAP)
                || !self.backfill.is_empty();
            let mut more = false;
            if full_due {
                if self.folders.is_empty()
                    || self
                        .last_folder_list
                        .is_none_or(|t| t.elapsed() >= FOLDER_LIST_INTERVAL)
                {
                    self.sync_folder_list().await?;
                }
                let (backlog, clean) = self.sync_folders(None).await?;
                more |= backlog;
                self.last_full = Some(Instant::now());
                self.last_poll = self.last_full;
                self.initial_done = true;
                if clean && !self.stop.is_cancelled() {
                    self.tidy().await?;
                }
            } else if poll_due {
                let quick = self.quick_folders();
                more |= self.sync_folders(Some(&quick)).await?.0;
                self.last_poll = Some(Instant::now());
            }
            more |= self.prefetch_bodies(if more { 30 } else { 100 }).await?;
            self.process_ops().await?;
            // Every message is in the lists. Their texts come unnoticed.
            if self.backfill.is_empty() && self.initial_done {
                self.coming.over(self.id());
                self.engine.set_sync_state(self.id(), SyncState::Idle);
            }
            if more {
                // Keep downloading, but stay responsive to local changes.
                tokio::select! {
                    _ = self.stop.cancelled() => {}
                    _ = wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                }
                continue;
            }
            self.wait_for_changes(wake).await?;
        }
    }

    /// Sleeps until the next poll, a due queued operation, a wake-up or stop.
    async fn wait_for_changes(&mut self, wake: &Notify) -> Result<()> {
        let since = |t: Option<Instant>| t.map(|t| t.elapsed()).unwrap_or_default();
        let mut wait = POLL_INTERVAL
            .saturating_sub(since(self.last_poll))
            .min(FULL_SYNC_INTERVAL.saturating_sub(since(self.last_full)));
        let account_id = self.id();
        self.engine.looks_again(account_id, POLL_INTERVAL);
        if let Some(next) = self.engine.db.read(|c| misc::next_op_time(c, account_id))? {
            wait = wait.min(Duration::from_millis((next - now_ms()).max(0) as u64));
        }
        tokio::select! {
            _ = self.stop.cancelled() => {}
            _ = wake.notified() => {
                // A manual refresh or local change: look everywhere, but not
                // on every single click.
                if self.last_full.is_none_or(|t| t.elapsed() >= MIN_FULL_SYNC_GAP) {
                    self.last_full = None;
                }
            }
            _ = tokio::time::sleep(wait.max(Duration::from_millis(500))) => {}
        }
        Ok(())
    }

    // ----- folders -----------------------------------------------------------

    async fn sync_folder_list(&mut self) -> Result<()> {
        // Folder changes made meanwhile must not be undone by an older listing.
        let lock = self.engine.folder_lock(self.id());
        let _guard = lock.lock().await;
        let mut tree = self
            .graph
            .client
            .mail_folder_tree()
            .await
            .map_err(|e| self.err(e))?;
        let categories = match self.graph.client.master_categories().await {
            Ok(list) => Some(list),
            Err(e) => {
                let e = self.err(e);
                if e.is_transient() || e.is_auth() {
                    return Err(e);
                }
                // Those of a shared mailbox are its own business.
                if !self.account.is_shared() {
                    tracing::warn!(
                        account_id = self.id(),
                        "cannot read Outlook categories: {e}"
                    );
                }
                None
            }
        };
        let mut upserts = folder_upserts(&tree, categories.as_deref().unwrap_or_default());
        if !self.archive_checked
            && !tree.is_empty()
            && !upserts.iter().any(|u| u.role == Some(FolderRole::Archive))
        {
            // Archiving needs a destination; create the conventional folder.
            self.archive_checked = true;
            match self.graph.client.create_mail_folder(None, "Archive").await {
                Ok(folder) => {
                    tree.push(folder);
                    upserts = folder_upserts(&tree, categories.as_deref().unwrap_or_default());
                }
                Err(e) => tracing::warn!(account_id = self.id(), "cannot create Archive: {e}"),
            }
        }
        if categories.is_none() {
            // Keep the labels we know rather than dropping them.
            for f in self.folders.iter().filter(|f| f.kind == "label") {
                if let Some(name) = category_name(f) {
                    upserts.push(category_upsert(name, None));
                }
            }
        }
        self.sizes = tree.iter().map(|f| (f.id.clone(), f.total_count)).collect();
        let account_id = self.id();
        self.engine
            .db
            .write_async(move |tx| mail::sync_folders(tx, account_id, &upserts).map(|_| ()))
            .await?;
        self.reload_folders()?;
        self.last_folder_list = Some(Instant::now());
        self.engine.emit(EngineEvent::FoldersChanged { account_id });
        Ok(())
    }

    fn reload_folders(&mut self) -> Result<()> {
        let account_id = self.id();
        self.folders = self
            .engine
            .db
            .read(|c| mail::list_folder_rows(c, account_id))?;
        self.categories = self
            .folders
            .iter()
            .filter(|f| f.kind == "label")
            .filter_map(|f| Some((category_name(f)?.to_lowercase(), f.id)))
            .collect();
        Ok(())
    }

    /// Label folders for a message's categories (unknown ones are skipped).
    fn category_folders(&self, names: &[String]) -> Vec<i64> {
        let mut ids: Vec<i64> = names
            .iter()
            .filter_map(|n| self.categories.get(&n.trim().to_lowercase()).copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Folders polled often: inbox, sent items, drafts and folders whose
    /// first listing is still running.
    fn quick_folders(&self) -> BTreeSet<i64> {
        let mut ids: BTreeSet<i64> = self
            .folders
            .iter()
            .filter(|f| {
                matches!(
                    f.role,
                    Some(FolderRole::Inbox | FolderRole::Sent | FolderRole::Drafts)
                )
            })
            .map(|f| f.id)
            .collect();
        ids.extend(self.backfill.iter().copied());
        ids
    }

    /// Synchronizes every folder (or the given ones) in priority order.
    /// Returns whether listings continue in the next cycle and whether every
    /// folder could be read.
    async fn sync_folders(&mut self, only: Option<&BTreeSet<i64>>) -> Result<(bool, bool)> {
        let mut list: Vec<FolderRow> = self
            .folders
            .iter()
            .filter(|f| f.kind != "label" && f.selectable)
            .filter(|f| only.is_none_or(|ids| ids.contains(&f.id)))
            .cloned()
            .collect();
        list.sort_by_key(|f| folder_priority(f.role));
        if only.is_none() {
            self.coming
                .count_listed(&self.engine, self.account.id, &list, &self.sizes)?;
        }
        let total = list.len().max(1);
        let mut more = false;
        let mut clean = true;
        for (i, folder) in list.iter().enumerate() {
            if self.stop.is_cancelled() {
                return Ok((more, false));
            }
            // Full: the next cycle says so.
            if !super::has_room(&self.engine)? {
                return Ok((true, false));
            }
            if self.coming.is_over() && !self.initial_done {
                let state = SyncState::looking(&folder.name, i as f32 / total as f32);
                self.engine.set_sync_state(self.id(), state);
            }
            self.tell(folder);
            match self.sync_folder(folder).await {
                Ok(true) => {
                    self.backfill.insert(folder.id);
                    more = true;
                }
                Ok(false) => {
                    self.backfill.remove(&folder.id);
                }
                Err(Error::NotFound(text)) => {
                    // The folder vanished; the next folder listing fixes it.
                    tracing::debug!("skipping folder {}: {text}", folder.name);
                    self.backfill.remove(&folder.id);
                    self.last_folder_list = None;
                    clean = false;
                }
                Err(e) => return Err(e),
            }
            // Keep local changes flowing during long synchronizations.
            self.process_ops().await?;
        }
        Ok((more, clean))
    }

    /// Says how much is here by now, unless that was said a moment ago.
    fn tell(&mut self, folder: &FolderRow) {
        if let Some(news) = self.coming.news(&folder.name) {
            self.engine.set_sync_state(self.id(), news);
        }
    }

    /// A page of a folder was stored.
    fn page_came(&mut self, folder: &FolderRow) -> Result<()> {
        if !self.coming.is_over() {
            let here = self
                .engine
                .db
                .read(|c| mail::count_messages(c, folder.id))?;
            self.coming.are_here(folder.id, here);
            self.tell(folder);
        }
        Ok(())
    }

    /// Runs (part of) a delta round for one folder. Returns true when the
    /// round continues in the next cycle.
    async fn sync_folder(&mut self, folder: &FolderRow) -> Result<bool> {
        // Re-read: an earlier step may have changed the state.
        let folder = self.engine.db.read(|c| mail::get_folder(c, folder.id))?;
        let mut state = folder.sync_state.clone();
        let mut delta = DeltaState::load(&state);
        let inbox = folder.role == Some(FolderRole::Inbox);
        if inbox && delta.full && delta.delta.is_some() {
            // A long first listing of the inbox: show new arrivals meanwhile.
            self.probe(&folder).await?;
        }
        let options = MessageDeltaOptions {
            page_size: Some(PAGE_SIZE),
            ..MessageDeltaOptions::default()
        };
        let mut restarted = false;
        for _ in 0..PAGES_PER_CYCLE {
            if self.stop.is_cancelled() {
                return Ok(true);
            }
            if delta.delta.is_none() {
                delta.full = true;
            }
            let caught_up = !delta.full && delta.delta.as_ref().is_some_and(DeltaCursor::is_done);
            let page = match self
                .graph
                .client
                .message_delta(&folder.remote_id, delta.delta.as_ref(), &options)
                .await
            {
                Ok(page) => page,
                Err(e) if e.is_resync_required() && delta.delta.is_some() && !restarted => {
                    tracing::info!(
                        account_id = self.id(),
                        "delta link of {} expired, listing the folder again",
                        folder.id
                    );
                    restarted = true;
                    delta = DeltaState {
                        delta: None,
                        full: true,
                        prune: true,
                    };
                    continue;
                }
                Err(e) => return Err(self.err(e)),
            };
            let done = page.next.is_done();
            if caught_up
                && done
                && page.items.is_empty()
                && page.removed_ids.is_empty()
                && super::noted(state.last_sync)
            {
                return Ok(false);
            }
            // New-mail notifications only for changes, not for listings.
            let notify = inbox && !delta.full;
            delta.delta = Some(page.next);
            if done {
                delta.full = false;
                state.complete = true;
            }
            state.last_sync = Some(now_ms());
            delta.store(&mut state);
            self.store_page(&folder, page.items, page.removed_ids, &state, notify)
                .await?;
            self.page_came(&folder)?;
            if done {
                if delta.prune {
                    self.prune_folder(&folder).await?;
                    delta.prune = false;
                    delta.store(&mut state);
                    let folder_id = folder.id;
                    self.engine
                        .db
                        .write(|tx| mail::set_folder_sync_state(tx, folder_id, &state))?;
                }
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Stores the newest messages of a folder outside the delta round.
    async fn probe(&self, folder: &FolderRow) -> Result<()> {
        let options = MessageListOptions {
            top: PROBE_SIZE,
            ..MessageListOptions::default()
        };
        let page = self
            .graph
            .client
            .list_messages(&folder.remote_id, &options)
            .await
            .map_err(|e| self.err(e))?;
        self.store_page(folder, page.items, Vec::new(), &folder.sync_state, false)
            .await
    }

    /// Stores one page of messages (created/changed and removed ones) together
    /// with the folder's new sync state.
    async fn store_page(
        &self,
        folder: &FolderRow,
        items: Vec<Message>,
        removed: Vec<String>,
        state: &FolderSyncState,
        notify: bool,
    ) -> Result<()> {
        let account_id = self.id();
        let folder_id = folder.id;
        let incoming: Vec<(MessageMeta, Vec<i64>)> = items
            .iter()
            .map(|m| (message_meta(m), self.category_folders(&m.categories)))
            .collect();
        let state = state.clone();
        let my_email = self.account.email.to_lowercase();
        let (threads, folders, mut fresh_unread, redrafted, arrivals) = self
            .engine
            .db
            .write_async(move |tx| {
                let pending = pending_changes(tx, account_id)?;
                let mut threads = BTreeSet::new();
                let mut fresh_unread = Vec::new();
                let mut redrafted = Vec::new();
                let mut arrivals = Vec::new();
                for (mut meta, labels) in incoming {
                    let remote = meta.remote_id.clone().unwrap_or_default();
                    let stored = match mail::message_by_remote(tx, account_id, &remote)? {
                        Some((id, thread_id, old_flags)) => {
                            // Graph does not report replied/forwarded: keep ours.
                            meta.flags |= old_flags & (Flags::ANSWERED | Flags::FORWARDED);
                            mail::set_flags_and_keywords(tx, id, meta.flags, &meta.keywords)?;
                            if !pending.moving.contains(&id) {
                                mail::set_only_folder(tx, id, folder_id)?;
                            }
                            if meta.flags & Flags::DRAFT != 0 {
                                // Drafts change in place when edited elsewhere.
                                mail::refresh_draft(tx, id, &meta)?;
                                redrafted.push(id);
                            }
                            mail::Stored {
                                message_id: id,
                                thread_id,
                                is_new: false,
                            }
                        }
                        None => mail::upsert_message(tx, account_id, folder_id, None, &meta)?,
                    };
                    if !pending.labeling.contains(&stored.message_id) {
                        mail::set_label_folders(tx, stored.message_id, &labels)?;
                    }
                    if stored.is_new {
                        let from_me = meta
                            .from
                            .as_ref()
                            .is_some_and(|f| f.email.eq_ignore_ascii_case(&my_email));
                        if from_me {
                            let recipients: Vec<Address> =
                                meta.to.iter().chain(&meta.cc).cloned().collect();
                            misc::record_addresses(tx, &recipients, true, meta.date)?;
                        } else if let Some(f) = &meta.from {
                            misc::record_addresses(tx, std::slice::from_ref(f), false, meta.date)?;
                        }
                        if notify && meta.flags & (Flags::SEEN | Flags::DRAFT) == 0 && !from_me {
                            fresh_unread.push(stored.thread_id);
                        }
                        if notify && meta.flags & Flags::DRAFT == 0 && !from_me {
                            arrivals.push(crate::rules::Incoming {
                                account_id,
                                thread_id: stored.thread_id,
                                from: meta.from.clone(),
                                to: meta.to.clone(),
                                cc: meta.cc.clone(),
                                subject: meta.subject.clone(),
                            });
                        }
                    }
                    threads.insert(stored.thread_id);
                }
                for remote in &removed {
                    if let Some((id, _, _)) = mail::message_by_remote(tx, account_id, remote)?
                        && let Some(thread) = mail::detach_from_folder(tx, folder_id, id)?
                    {
                        threads.insert(thread);
                    }
                }
                mail::set_folder_sync_state(tx, folder_id, &state)?;
                let mut folders = mail::refresh_threads(tx, &threads)?;
                folders.insert(folder_id);
                mail::refresh_folder_counts(tx, &folders)?;
                Ok((threads, folders, fresh_unread, redrafted, arrivals))
            })
            .await?;
        // The user's rules run on new inbox mail before anyone is notified.
        let quiet = crate::rules::apply(&self.engine, &arrivals);
        fresh_unread.retain(|t| !quiet.contains(t));
        for id in redrafted {
            let _ = tokio::fs::remove_file(source_path(&self.engine, account_id, id)).await;
        }
        if !threads.is_empty() {
            self.engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids: threads.into_iter().collect(),
            });
        }
        if !fresh_unread.is_empty() {
            // Notify only for conversations that are still in the inbox.
            let summaries = self.engine.db.read(|c| {
                let mut list = mail::thread_summaries(c, &fresh_unread)?;
                list.retain(|t| t.folder_ids.contains(&folder_id));
                Ok(list)
            })?;
            if !summaries.is_empty() {
                self.engine.emit(EngineEvent::NewMail {
                    account_id,
                    threads: summaries,
                });
            }
        }
        Ok(())
    }

    /// After a full listing that replaced an expired delta link: removes local
    /// copies the server no longer has in the folder.
    async fn prune_folder(&self, folder: &FolderRow) -> Result<()> {
        let options = MessageListOptions {
            top: 1000,
            select: vec!["id".into()],
            order_by: None,
            ..MessageListOptions::default()
        };
        let client = &self.graph.client;
        let mut page = client
            .list_messages(&folder.remote_id, &options)
            .await
            .map_err(|e| self.err(e))?;
        let mut on_server: HashSet<String> = HashSet::new();
        loop {
            on_server.extend(page.items.into_iter().map(|m| m.id));
            match page.next_link {
                Some(link) => {
                    page = client
                        .list_messages_next(&link)
                        .await
                        .map_err(|e| self.err(e))?;
                }
                None => break,
            }
        }
        let account_id = self.id();
        let folder_id = folder.id;
        let (threads, folders) = self
            .engine
            .db
            .write_async(move |tx| {
                let pending = pending_changes(tx, account_id)?;
                let mut threads = BTreeSet::new();
                for (id, thread, remote) in mail::folder_remote_ids(tx, folder_id)? {
                    if !on_server.contains(&remote)
                        && !pending.moving.contains(&id)
                        && mail::detach_from_folder(tx, folder_id, id)?.is_some()
                    {
                        threads.insert(thread);
                    }
                }
                let mut folders = mail::refresh_threads(tx, &threads)?;
                folders.insert(folder_id);
                mail::refresh_folder_counts(tx, &folders)?;
                Ok((threads, folders))
            })
            .await?;
        if !threads.is_empty() {
            self.engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids: threads.into_iter().collect(),
            });
        }
        Ok(())
    }

    /// After every folder was read: deletes messages that left all of them
    /// (deleted, or moved somewhere we do not synchronize) and hides labels
    /// nothing carries.
    async fn tidy(&self) -> Result<()> {
        let account_id = self.id();
        let (orphans, folders, labels_changed) = self
            .engine
            .db
            .write_async(move |tx| {
                let orphans = mail::delete_orphan_messages(tx, account_id)?;
                let threads: BTreeSet<i64> = orphans.iter().map(|(_, t)| *t).collect();
                let folders = mail::refresh_threads(tx, &threads)?;
                mail::refresh_folder_counts(tx, &folders)?;
                let labels_changed = mail::hide_unused_labels(tx, account_id)?;
                Ok((orphans, folders, labels_changed))
            })
            .await?;
        for (id, _) in &orphans {
            let _ = tokio::fs::remove_file(source_path(&self.engine, account_id, *id)).await;
        }
        if !orphans.is_empty() {
            let mut threads: Vec<i64> = orphans.iter().map(|(_, t)| *t).collect();
            threads.sort_unstable();
            threads.dedup();
            self.engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids: threads,
            });
        }
        if labels_changed {
            self.engine.emit(EngineEvent::FoldersChanged { account_id });
        }
        Ok(())
    }

    // ----- bodies ---------------------------------------------------------------

    /// Downloads bodies of recent messages without attachments (messages with
    /// attachments are fetched when opened). Returns true if more are waiting.
    async fn prefetch_bodies(&mut self, limit: i64) -> Result<bool> {
        let Some(since) = super::ahead_since(&self.engine, &self.account.config)? else {
            return Ok(false);
        };
        let account_id = self.id();
        let mut ids = self
            .engine
            .db
            .read(|c| mail::messages_without_body(c, account_id, Some(since), true, limit + 1))?;
        if ids.is_empty() {
            return Ok(false);
        }
        let more = ids.len() as i64 > limit;
        ids.truncate(limit as usize);
        let threads = download_bodies(&self.engine, &self.graph, account_id, &ids, false).await?;
        if !threads.is_empty() {
            let set = threads.clone();
            let folders = self
                .engine
                .db
                .write_async(move |tx| mail::refresh_threads(tx, &set))
                .await?;
            self.engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids: threads.into_iter().collect(),
            });
        }
        Ok(more)
    }

    // ----- pending operations --------------------------------------------------

    async fn process_ops(&mut self) -> Result<()> {
        let account_id = self.id();
        loop {
            let ops = self.engine.db.read(|c| misc::due_ops(c, account_id))?;
            if ops.is_empty() {
                return Ok(());
            }
            for op in ops {
                match self.apply_op(&op.op).await {
                    Ok(()) => {
                        self.engine.db.write(|tx| misc::complete_op(tx, op.id))?;
                    }
                    Err(e) if e.is_transient() || e.is_auth() => return Err(e),
                    Err(e) => {
                        tracing::warn!(
                            account_id,
                            "operation failed ({} attempts): {e}",
                            op.attempts + 1
                        );
                        if op.attempts >= 4 {
                            self.engine.db.write(|tx| misc::complete_op(tx, op.id))?;
                            // Give up: let the server's state replace our
                            // optimistic change.
                            self.restore_from_server(&op.op).await?;
                        } else {
                            let delay = 5_000 * (1 << op.attempts.min(6));
                            self.engine
                                .db
                                .write(|tx| misc::fail_op(tx, op.id, &e.to_string(), delay))?;
                        }
                    }
                }
            }
        }
    }

    async fn apply_op(&mut self, op: &PendingOp) -> Result<()> {
        match op {
            PendingOp::Flags {
                message_ids,
                add,
                remove,
            } => self.apply_flags(message_ids, add, remove).await,
            PendingOp::Labels {
                message_ids,
                add,
                remove,
            } => self.apply_categories(message_ids, add, remove).await,
            PendingOp::Move { items, dest_folder } => self.apply_move(items, dest_folder).await,
            PendingOp::Expunge { items } => self.apply_delete(items).await,
            PendingOp::SaveDraft { draft_id } => self.save_draft(*draft_id).await,
            PendingOp::DeleteDraft { remote_id, .. } => match remote_id {
                Some(id) => self.delete_remote_draft(id).await,
                None => Ok(()),
            },
            PendingOp::AppendSent { outbox_id } => {
                // `sendMail` already filed the message in Sent Items.
                let id = *outbox_id;
                self.engine
                    .db
                    .write(|tx| misc::outbox_delete(tx, id).map(|_| ()))
            }
            PendingOp::EmptyFolder {
                folder, subfolders, ..
            } => empty_folder(&self.graph, folder, subfolders).await,
        }
    }

    /// Fails with the first error other than "the message no longer exists".
    fn check<T>(&self, results: Vec<std::result::Result<T, GraphError>>) -> Result<()> {
        for result in results {
            if let Err(e) = result
                && !e.is_not_found()
            {
                return Err(self.err(e));
            }
        }
        Ok(())
    }

    async fn apply_flags(
        &self,
        message_ids: &[i64],
        add: &[String],
        remove: &[String],
    ) -> Result<()> {
        let targets = self.engine.db.read(|c| mail::remote_ids(c, message_ids))?;
        if targets.is_empty() {
            return Ok(());
        }
        let mut update = MessageUpdate::new();
        let mut verb = None;
        for flag in add {
            match flag.to_ascii_lowercase().as_str() {
                "\\seen" => update = update.read(true),
                "\\flagged" => update = update.flag(FlagStatus::Flagged),
                "\\answered" => verb = Some(false),
                "$forwarded" | "forwarded" => verb = Some(true),
                _ => {}
            }
        }
        for flag in remove {
            match flag.to_ascii_lowercase().as_str() {
                "\\seen" => update = update.read(false),
                "\\flagged" => update = update.flag(FlagStatus::NotFlagged),
                _ => {}
            }
        }
        if !update.is_empty() {
            let updates: Vec<(String, MessageUpdate)> = targets
                .iter()
                .map(|(_, remote)| (remote.clone(), update.clone()))
                .collect();
            let results = self
                .graph
                .client
                .update_messages(&updates)
                .await
                .map_err(|e| self.err(e))?;
            self.check(results)?;
        }
        if let Some(forwarded) = verb {
            self.mark_last_verb(&targets, forwarded).await;
        }
        Ok(())
    }

    /// Records a reply or forward the way Outlook does (last verb executed,
    /// its time and the matching icon), so other Outlook clients show it.
    /// Best effort: failures are only logged.
    async fn mark_last_verb(&self, targets: &[(i64, String)], forwarded: bool) {
        let (verb, icon) = if forwarded { (104, 262) } else { (102, 261) };
        let body = json!({ "singleValueExtendedProperties": [
            { "id": "Integer 0x1081", "value": verb.to_string() },
            { "id": "Integer 0x1080", "value": icon.to_string() },
            { "id": "SystemTime 0x1082", "value": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true) },
        ] });
        let requests: Vec<BatchRequest> = targets
            .iter()
            .enumerate()
            .filter_map(|(i, (_, remote))| {
                let request = GraphRequest::patch(["me", "messages", remote.as_str()])
                    .json(&body)
                    .ok()?;
                Some(BatchRequest::new(i.to_string(), request))
            })
            .collect();
        match self.graph.client.batch(requests).await {
            Ok(responses) => {
                for r in responses.iter().filter(|r| !r.is_success()) {
                    tracing::debug!("cannot mark message as replied/forwarded: {:?}", r.error());
                }
            }
            Err(e) => tracing::debug!("cannot mark messages as replied/forwarded: {e}"),
        }
    }

    async fn apply_categories(
        &self,
        message_ids: &[i64],
        add: &[String],
        remove: &[String],
    ) -> Result<()> {
        let targets = self.engine.db.read(|c| mail::remote_ids(c, message_ids))?;
        if targets.is_empty() {
            return Ok(());
        }
        // An update replaces the whole list: start from the server's.
        let requests: Vec<BatchRequest> = targets
            .iter()
            .enumerate()
            .map(|(i, (_, remote))| {
                BatchRequest::new(
                    i.to_string(),
                    GraphRequest::get(["me", "messages", remote.as_str()])
                        .query("$select", "categories"),
                )
            })
            .collect();
        let responses = self
            .graph
            .client
            .batch(requests)
            .await
            .map_err(|e| self.err(e))?;
        let mut updates = Vec::new();
        for (response, (_, remote)) in responses.into_iter().zip(&targets) {
            let message: Message = match response.json() {
                Ok(m) => m,
                Err(e) if e.is_not_found() => continue,
                Err(e) => return Err(self.err(e)),
            };
            let mut categories = message.categories;
            categories.retain(|c| !remove.iter().any(|r| r.eq_ignore_ascii_case(c)));
            for a in add {
                if !categories.iter().any(|c| c.eq_ignore_ascii_case(a)) {
                    categories.push(a.clone());
                }
            }
            updates.push((remote.clone(), MessageUpdate::new().categories(categories)));
        }
        if updates.is_empty() {
            return Ok(());
        }
        let results = self
            .graph
            .client
            .update_messages(&updates)
            .await
            .map_err(|e| self.err(e))?;
        self.check(results)
    }

    async fn apply_move(&self, items: &[OpItem], dest: &str) -> Result<()> {
        let mut moving: Vec<(i64, String)> = Vec::new();
        for item in items.iter().filter(|i| i.folder != dest) {
            if let Some(remote) = &item.remote_id
                && !moving.iter().any(|(_, r)| r == remote)
            {
                moving.push((item.message_id, remote.clone()));
            }
        }
        if moving.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = moving.iter().map(|(_, r)| r.clone()).collect();
        let results = self
            .graph
            .client
            .move_messages(&ids, dest)
            .await
            .map_err(|e| self.err(e))?;
        let mut renamed = Vec::new();
        let mut failure = None;
        for ((message_id, old), result) in moving.into_iter().zip(results) {
            match result {
                // Without immutable ids a moved message gets a new id.
                Ok(new) if new != old => renamed.push((message_id, new)),
                Ok(_) => {}
                Err(e) if e.is_not_found() => {}
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
        }
        if !renamed.is_empty() {
            self.engine.db.write(|tx| {
                for (id, remote) in &renamed {
                    mail::set_remote_id(tx, *id, remote)?;
                }
                Ok(())
            })?;
        }
        match failure {
            Some(e) => Err(self.err(e)),
            None => Ok(()),
        }
    }

    /// Deletes messages for good (from Deleted Items or Junk). Exchange keeps
    /// them in Recoverable Items for its retention period.
    async fn apply_delete(&self, items: &[OpItem]) -> Result<()> {
        let mut remotes: Vec<&str> = items
            .iter()
            .filter_map(|i| i.remote_id.as_deref())
            .collect();
        remotes.sort_unstable();
        remotes.dedup();
        if remotes.is_empty() {
            return Ok(());
        }
        let requests = remotes
            .iter()
            .enumerate()
            .map(|(i, remote)| {
                BatchRequest::new(
                    i.to_string(),
                    GraphRequest::delete(["me", "messages", *remote]),
                )
            })
            .collect();
        let responses = self
            .graph
            .client
            .batch(requests)
            .await
            .map_err(|e| self.err(e))?;
        self.check(responses.into_iter().map(|r| r.into_result()).collect())
    }

    /// Uploads a draft, replacing its previous server copy.
    async fn save_draft(&self, draft_id: i64) -> Result<()> {
        let Ok(draft) = self.engine.db.read(|c| misc::draft_get(c, draft_id)) else {
            return Ok(()); // already sent or discarded
        };
        let rendered = crate::sync::render_draft(&self.engine, &draft.data, true).await?;
        // Keep Bcc recipients on the server copy too.
        let mime = with_bcc_header(&rendered.mime, &rendered.recipients);
        let created = self
            .graph
            .client
            .create_draft_mime(&mime, None)
            .await
            .map_err(|e| self.err(e))?;
        let message_id = rendered.message_id.clone();
        let kept = self.engine.db.write(|tx| {
            // The draft may have been sent or discarded during the upload.
            if misc::draft_get(tx, draft_id).is_err() {
                return Ok(None);
            }
            misc::draft_uploaded(
                tx,
                draft_id,
                None,
                Some(&created.id),
                &message_id,
                draft.updated_at,
            )
            .map(Some)
        })?;
        if let Some(threads) = kept.as_ref().filter(|t| !t.is_empty()) {
            self.engine.emit(EngineEvent::MailChanged {
                account_id: self.id(),
                folder_ids: Vec::new(),
                thread_ids: threads.iter().copied().collect(),
            });
        }
        let stale = if kept.is_some() {
            draft.remote_id
        } else {
            Some(created.id)
        };
        if let Some(old) = stale
            && let Err(e) = self.delete_remote_draft(&old).await
        {
            tracing::debug!("deleting the old draft failed, retrying later: {e}");
            let account_id = self.id();
            self.engine.db.write(|tx| {
                let op = PendingOp::DeleteDraft {
                    remote_uid: None,
                    remote_id: Some(old.clone()),
                    message_id: None,
                };
                misc::queue_op(tx, account_id, &op, 30_000).map(|_| ())
            })?;
        }
        Ok(())
    }

    async fn delete_remote_draft(&self, remote_id: &str) -> Result<()> {
        match self.graph.client.delete_draft(remote_id).await {
            Ok(()) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(self.err(e)),
        }
    }

    /// Re-reads the messages of an operation that had to be dropped, so the
    /// server's state replaces our optimistic local change.
    async fn restore_from_server(&mut self, op: &PendingOp) -> Result<()> {
        self.last_full = None;
        let remotes: Vec<String> = match op {
            PendingOp::Flags { message_ids, .. } | PendingOp::Labels { message_ids, .. } => self
                .engine
                .db
                .read(|c| mail::remote_ids(c, message_ids))?
                .into_iter()
                .map(|(_, r)| r)
                .collect(),
            PendingOp::Move { items, .. } | PendingOp::Expunge { items } => {
                items.iter().filter_map(|i| i.remote_id.clone()).collect()
            }
            _ => return Ok(()),
        };
        for remote in remotes {
            let message = match self.graph.client.get_message(&remote).await {
                Ok(m) => m,
                Err(e) if e.is_not_found() => continue,
                Err(e) => return Err(self.err(e)),
            };
            let folder = message
                .parent_folder_id
                .as_deref()
                .and_then(|p| self.folders.iter().find(|f| f.remote_id == p))
                .cloned();
            if let Some(folder) = folder {
                let folder = self.engine.db.read(|c| mail::get_folder(c, folder.id))?;
                self.store_page(
                    &folder,
                    vec![message],
                    Vec::new(),
                    &folder.sync_state,
                    false,
                )
                .await?;
            }
        }
        Ok(())
    }
}

/// Deletes everything in a folder (Deleted Items, Junk Email), then the
/// folders below it. Exchange keeps them in Recoverable Items for its
/// retention period.
pub(crate) async fn empty_folder(
    graph: &GraphMail,
    folder: &str,
    subfolders: &[String],
) -> Result<()> {
    let options = MessageListOptions {
        top: 200,
        select: vec!["id".into()],
        ..Default::default()
    };
    // Each round deletes the first page, so the next round lists from the start.
    for _ in 0..500 {
        let page = match graph.client.list_messages(folder, &options).await {
            Ok(page) => page,
            Err(e) if e.is_not_found() => break,
            Err(e) => return Err(graph.err(e)),
        };
        if page.items.is_empty() {
            break;
        }
        let requests = page
            .items
            .iter()
            .enumerate()
            .map(|(i, m)| {
                BatchRequest::new(
                    i.to_string(),
                    GraphRequest::delete(["me", "messages", m.id.as_str()]),
                )
            })
            .collect();
        let responses = graph
            .client
            .batch(requests)
            .await
            .map_err(|e| graph.err(e))?;
        let mut gone = 0;
        for response in responses {
            match response.into_result() {
                Ok(_) => gone += 1,
                Err(e) if e.is_not_found() => gone += 1,
                Err(e) => return Err(graph.err(e)),
            }
        }
        if gone == 0 {
            break;
        }
    }
    for sub in subfolders {
        match graph.client.delete_mail_folder(sub).await {
            Ok(()) => {}
            // Went with the folder above it.
            Err(e) if e.is_not_found() => {}
            Err(e) => return Err(graph.err(e)),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Bodies, attachments and sending (shared by the worker and user actions)

/// Where the MIME source of a message is cached for attachment downloads.
pub(crate) fn source_path(engine: &Engine, account_id: i64, message_id: i64) -> PathBuf {
    engine
        .paths
        .cache
        .join(format!("account-{account_id}"))
        .join("source")
        .join(format!("{message_id}.eml"))
}

/// Serializes downloads of the same message source (a message with several
/// inline images asks for all of them at once).
pub(crate) fn source_lock(path: &Path) -> Arc<tokio::sync::Mutex<()>> {
    type Locks = parking_lot::Mutex<HashMap<PathBuf, Weak<tokio::sync::Mutex<()>>>>;
    static LOCKS: OnceLock<Locks> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock();
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(path).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(path.to_path_buf(), Arc::downgrade(&lock));
    lock
}

pub(crate) async fn save_source(engine: &Engine, path: &Path, raw: &[u8]) {
    let Some(dir) = path.parent() else { return };
    let tmp = dir.join(format!(".{}.part", uuid::Uuid::new_v4().simple()));
    let result = async {
        tokio::fs::create_dir_all(dir).await?;
        tokio::fs::write(&tmp, raw).await?;
        tokio::fs::rename(&tmp, path).await
    }
    .await;
    match result {
        Ok(()) => engine.cache_grew(raw.len()),
        Err(e) => {
            tracing::debug!("cannot cache message source: {e}");
            let _ = tokio::fs::remove_file(&tmp).await;
        }
    }
}

/// Downloads the MIME source of messages and stores their bodies exactly like
/// IMAP full-message fetches. With `keep_source`, the source of messages with
/// attachments is cached for the attachment downloads that usually follow.
/// Returns the touched threads.
async fn download_bodies(
    engine: &Engine,
    graph: &GraphMail,
    account_id: i64,
    message_ids: &[i64],
    keep_source: bool,
) -> Result<BTreeSet<i64>> {
    let targets = engine.db.read(|c| mail::remote_ids(c, message_ids))?;
    let mut downloads = futures::stream::iter(targets)
        .map(|(id, remote)| async move {
            let raw = graph.client.get_message_mime(&remote).await;
            (id, raw.map(|raw| raw.to_vec()))
        })
        .buffer_unordered(DOWNLOADS_IN_FLIGHT);
    let mut threads = BTreeSet::new();
    loop {
        let mut some = Vec::new();
        let mut size = 0;
        while size < mail::BODIES_AT_ONCE
            && let Some((id, raw)) = downloads.next().await
        {
            size += raw.as_ref().map_or(0, Vec::len);
            some.push((id, raw));
        }
        if some.is_empty() {
            return Ok(threads);
        }
        threads.append(&mut store_bodies(engine, graph, account_id, some, keep_source).await?);
    }
}

async fn store_bodies(
    engine: &Engine,
    graph: &GraphMail,
    account_id: i64,
    fetched: Vec<(i64, std::result::Result<Vec<u8>, GraphError>)>,
    keep_source: bool,
) -> Result<BTreeSet<i64>> {
    let mut sources = Vec::new();
    let mut failed = Vec::new();
    let mut too_large = Vec::new();
    let mut error = None;
    for (id, result) in fetched {
        match result {
            Ok(raw) => sources.push((id, raw)),
            Err(GraphError::TooLarge(_)) => too_large.push(id),
            Err(e) => {
                let e = graph.err(e);
                if e.is_transient() || e.is_auth() {
                    error.get_or_insert(e);
                } else {
                    tracing::debug!(message_id = id, "cannot download message: {e}");
                    failed.push(id);
                }
            }
        }
    }
    let hosted = engine.is_hosted();
    let (threads, keep, encrypted) = engine
        .db
        .write_async(move |tx| {
            let mut threads = BTreeSet::new();
            let mut keep = Vec::new();
            let mut encrypted = Vec::new();
            for (id, raw) in sources {
                match mime::parse_full(&raw) {
                    Some((meta, mut body)) => {
                        let pgp = crate::crypto::on_source(tx, id, &raw, &meta, &mut body)?;
                        if pgp.is_some_and(|k| k.is_encrypted()) {
                            encrypted.push(id);
                        }
                        if hosted {
                            mime::shorten_body(&mut body.html, &mut body.text);
                        }
                        mail::store_body(
                            tx,
                            id,
                            body.html.as_deref(),
                            body.text.as_deref(),
                            &body.snippet,
                            Some(&body.attachments),
                        )?;
                        mail::update_from_source(tx, id, &meta, raw.len() as i64)?;
                        if keep_source && !body.attachments.is_empty() {
                            keep.push((id, raw));
                        }
                    }
                    None => mail::mark_body_failed(tx, id)?,
                }
                let thread: Option<i64> = rusqlite::OptionalExtension::optional(tx.query_row(
                    "SELECT thread_id FROM messages WHERE id = ?",
                    [id],
                    |r| r.get(0),
                ))?;
                threads.extend(thread);
            }
            for id in failed {
                mail::mark_body_failed(tx, id)?;
            }
            for id in too_large {
                mail::mark_too_large(tx, id)?;
            }
            Ok((threads, keep, encrypted))
        })
        .await?;
    engine.decrypt_later(encrypted);
    for (id, raw) in keep {
        save_source(engine, &source_path(engine, account_id, id), &raw).await;
    }
    match error {
        Some(e) => Err(e),
        None => Ok(threads),
    }
}

/// The MIME source of a message, from the cache or the server.
pub(crate) async fn source(
    engine: &Engine,
    graph: &GraphMail,
    account_id: i64,
    message_id: i64,
    keep: bool,
) -> Result<Vec<u8>> {
    let path = source_path(engine, account_id, message_id);
    let lock = source_lock(&path);
    let _guard = lock.lock().await;
    if let Ok(raw) = tokio::fs::read(&path).await {
        engine.cache_used(&path);
        return Ok(raw);
    }
    let (_, remote) = engine
        .db
        .read(|c| mail::remote_ids(c, &[message_id]))?
        .into_iter()
        .next()
        .ok_or_else(|| Error::NotFound("message is not on the server yet".into()))?;
    let raw = graph
        .client
        .get_message_mime(&remote)
        .await
        .map_err(|e| graph.err(e))?
        .to_vec();
    if keep {
        save_source(engine, &path, &raw).await;
    }
    Ok(raw)
}

/// Downloads message bodies for the reader.
pub(crate) async fn fetch_bodies(
    engine: &Engine,
    account_id: i64,
    message_ids: &[i64],
) -> Result<()> {
    let graph = GraphMail::for_account(engine, account_id)?;
    download_bodies(engine, &graph, account_id, message_ids, true)
        .await
        .map(drop)
}

/// The decoded content of an attachment (`part_id` as stored from the
/// message source).
pub(crate) async fn attachment_data(
    engine: &Engine,
    account_id: i64,
    message_id: i64,
    part_id: &str,
) -> Result<Vec<u8>> {
    let graph = GraphMail::for_account(engine, account_id)?;
    attachment_with(engine, &graph, account_id, message_id, part_id).await
}

async fn attachment_with(
    engine: &Engine,
    graph: &GraphMail,
    account_id: i64,
    message_id: i64,
    part_id: &str,
) -> Result<Vec<u8>> {
    let raw = source(engine, graph, account_id, message_id, true).await?;
    mime::extract_part(&raw, part_id).ok_or_else(|| Error::NotFound("attachment".into()))
}

/// The raw RFC 5322 source of a message (view source / export).
pub(crate) async fn message_source(
    engine: &Engine,
    account_id: i64,
    message_id: i64,
) -> Result<Vec<u8>> {
    let graph = GraphMail::for_account(engine, account_id)?;
    source(engine, &graph, account_id, message_id, false).await
}

/// Sends a rendered message; Exchange files a copy in Sent Items.
pub(crate) async fn send(
    engine: &Engine,
    account_id: i64,
    mime: &[u8],
    recipients: &[String],
) -> Result<()> {
    let graph = GraphMail::for_account(engine, account_id)?;
    send_with(&graph, mime, recipients).await
}

/// Account state key: whether mail from an alias keeps it as the sender.
const KEEPS_ALIASES: &str = "keepsAliases";
/// When a message is looked for in Sent Items after it went out, in seconds
/// after the time before.
const LOOK_AFTER: [u64; 4] = if cfg!(test) {
    [0, 0, 0, 0]
} else {
    [4, 15, 60, 300]
};

/// Whether mail from the aliases of an account goes out from them, as far as
/// it is known.
pub(crate) fn keeps_aliases(account: &AccountRow) -> Option<bool> {
    account.state.get(KEEPS_ALIASES)?.as_bool()
}

/// Exchange puts the main address of the mailbox in the place of an alias,
/// unless the organization turned on sending from those, and does not say so.
/// Its copy in Sent Items shows it: that is looked at after each message from
/// another address than the account's, for the person to hear of it.
pub(crate) fn check_sender(engine: &Engine, account: &AccountRow, from: &str, message_id: &str) {
    if from.eq_ignore_ascii_case(&account.email) {
        return;
    }
    let (engine, account_id) = (engine.clone(), account.id);
    let (from, message_id) = (from.to_owned(), message_id.to_owned());
    let task = {
        let engine = engine.clone();
        async move {
            let graph = GraphMail::for_account(&engine, account_id)?;
            sender_seen(&engine, &graph, account_id, &from, &message_id).await
        }
    };
    engine.spawn(async move {
        if let Err(e) = task.await {
            tracing::info!(account_id, "the sender of a message is not known: {e}");
        }
    });
}

async fn sender_seen(
    engine: &Engine,
    graph: &GraphMail,
    account_id: i64,
    from: &str,
    message_id: &str,
) -> Result<()> {
    let id = message_id.trim_matches(['<', '>']).replace('\'', "''");
    let options = MessageListOptions {
        top: 1,
        select: vec!["id".into(), "from".into()],
        filter: Some(format!("internetMessageId eq '<{id}>'")),
        // Graph takes no order by something the filter is not about.
        order_by: None,
        ..MessageListOptions::default()
    };
    for after in LOOK_AFTER {
        tokio::time::sleep(Duration::from_secs(after)).await;
        let page = graph.client.list_messages("sentitems", &options).await;
        let page = page.map_err(|e| graph.err(e))?;
        let sender = page.items.into_iter().find_map(|m| m.from);
        let Some(used) = sender.and_then(|s| s.email_address.address) else {
            // Not filed yet.
            continue;
        };
        let kept = used.eq_ignore_ascii_case(from);
        tracing::info!(account_id, kept, "a message from an alias");
        let before = keeps_aliases(&engine.account_row(account_id)?);
        if before != Some(kept) {
            engine.db.write(|tx| {
                cdb::set_account_state_value(tx, account_id, KEEPS_ALIASES, &kept.into())
            })?;
            engine.emit(EngineEvent::AccountsChanged);
        }
        if !kept {
            engine.emit(EngineEvent::SenderReplaced {
                account_id,
                wanted: from.to_owned(),
                used,
            });
        }
        return Ok(());
    }
    Ok(())
}

/// Raw MIME that fits in one `sendMail` request (base64 adds a third; Graph
/// takes about 4 MB per request).
const MIME_LIMIT: usize = 2_900_000;

async fn send_with(graph: &GraphMail, mime: &[u8], recipients: &[String]) -> Result<()> {
    let mime = with_bcc_header(mime, recipients);
    if mime.len() > MIME_LIMIT {
        // Rebuilding the message around its files would undo the OpenPGP
        // or S/MIME encryption or signature.
        if mime::is_protected_mime(&mime) {
            return Err(Error::Invalid(
                "Encrypted or signed messages larger than about 3 MB can't be sent through Microsoft 365. Remove some attachments, or send it unencrypted."
                    .into(),
            ));
        }
        return send_large(graph, &mime).await;
    }
    graph
        .client
        .send_mime(&mime)
        .await
        .map_err(|e| sending_err(graph, e))
}

/// What a failed request to send means: with a lost answer, or a server or
/// gateway that gave up in the middle of it, the message may have gone out.
fn sending_err(graph: &GraphMail, e: GraphError) -> Error {
    let unclear = match &e {
        GraphError::Transport(e) => !e.is_connect(),
        GraphError::Decode(_) | GraphError::TooLarge(_) => true,
        e => e.status().is_some_and(|s| s >= 500 && s != 503),
    };
    match graph.err(e) {
        e if unclear => Error::MaybeSent(e.to_string()),
        e => e,
    }
}

/// Too big for one request: uploads the message without its files as a draft
/// (keeping its headers, so replies stay threaded), attaches the files — large
/// ones through an upload session — and sends the draft.
///
/// Exchange takes no large file in a shared mailbox. Such a message goes out of
/// the mailbox of whoever signed in, and is filed in the Sent Items there. It
/// is from the shared one all the same.
async fn send_large(graph: &GraphMail, mime: &[u8]) -> Result<()> {
    let (skeleton, sender, files) = split_files(mime)?;
    let elsewhere =
        graph.client.opens_another() && files.iter().any(|f| f.data.len() >= SMALL_ATTACHMENT);
    let own = elsewhere.then(|| graph.of_own_mailbox());
    let graph = own.as_ref().unwrap_or(graph);
    let draft = graph
        .client
        .create_draft_mime(&skeleton, None)
        .await
        .map_err(|e| graph.err(e))?;
    let attached = async {
        if elsewhere {
            let from = MessageUpdate::new().from(sender);
            graph.client.update_message(&draft.id, &from).await?;
        }
        for f in &files {
            let attachment = NewAttachment {
                name: &f.filename,
                content_type: &f.mime_type,
                bytes: &f.data,
                content_id: f.content_id.as_deref(),
                inline: f.inline,
            };
            graph.client.add_attachment(&draft.id, &attachment).await?;
        }
        Ok::<_, GraphError>(())
    }
    .await;
    let sent = match attached {
        Ok(()) => graph
            .client
            .send_draft(&draft.id)
            .await
            .map_err(|e| sending_err(graph, e)),
        Err(e) => Err(graph.err(e)),
    };
    // One that may have gone out keeps its id in Sent Items: it must stay.
    if matches!(&sent, Err(e) if !matches!(e, Error::MaybeSent(_))) {
        let _ = graph.client.delete_draft(&draft.id).await;
    }
    sent
}

struct SplitFile {
    filename: String,
    mime_type: String,
    data: Vec<u8>,
    content_id: Option<String>,
    inline: bool,
}

/// The message re-rendered without its files, who it is from, and the files.
fn split_files(raw: &[u8]) -> Result<(Vec<u8>, Recipient, Vec<SplitFile>)> {
    let unreadable = || Error::Invalid("The message to send could not be read".into());
    let (meta, body) = mime::parse_full(raw).ok_or_else(unreadable)?;
    let mut files = Vec::new();
    for a in &body.attachments {
        // An invitation travels as the calendar alternative, not as a file.
        if body.calendar.is_some() && a.mime_type.eq_ignore_ascii_case("text/calendar") {
            continue;
        }
        let Some(data) = mime::extract_part(raw, &a.part_id) else {
            continue;
        };
        files.push(SplitFile {
            filename: a.filename.clone(),
            mime_type: a.mime_type.clone(),
            data,
            content_id: a.content_id.clone(),
            inline: a.inline && a.content_id.is_some(),
        });
    }
    let from = meta.from.clone().ok_or_else(unreadable)?;
    let sender = Recipient::new(from.email.clone(), from.name.clone());
    let out = crate::compose::Outgoing {
        from,
        reply_to: meta.reply_to.first().cloned(),
        to: meta.to.clone(),
        cc: meta.cc.clone(),
        bcc: Vec::new(),
        subject: meta.subject.clone(),
        html: body.html.clone().unwrap_or_default(),
        text: body.text.clone(),
        in_reply_to: meta.in_reply_to.clone(),
        references: meta.references.clone(),
        attachments: Vec::new(),
        read_receipt: false,
        message_id: meta.message_id.clone(),
        extra_headers: Vec::new(),
        calendar: body.calendar.clone(),
        allow_no_recipients: true,
    };
    let rendered = crate::compose::render(&out)?.mime;
    // Bcc recipients only travel in the header block we added for Graph.
    let bcc: Vec<String> = meta.bcc.iter().map(|a| a.email.clone()).collect();
    let mime = with_bcc_header(&rendered, &bcc).into_owned();
    Ok((mime, sender, files))
}

#[cfg(test)]
mod tests;
