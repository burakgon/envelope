//! IMAP synchronization (generic servers and Gmail).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::{Duration, Instant};

use envelope_imap::{Auth, BodyPart, Changes, Client, FetchItem, IdleEnd, QresyncParams};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::db::mail::{self, AccountRow, FolderRow, FolderSyncState, FolderUpsert, MessageMeta};
use crate::db::misc::{self, OpItem, PendingOp};
use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::mime;
use crate::model::*;

/// Headers + metadata requested for every message. `by_label`: see
/// [`Session::by_label`].
fn header_items(gmail: bool, by_label: bool) -> String {
    let mut items = format!(
        "UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS ({})]",
        mime::SYNC_HEADER_FIELDS
    );
    if gmail {
        items.push_str(" X-GM-MSGID X-GM-THRID");
    }
    if by_label {
        items.push_str(" X-GM-LABELS");
    }
    items
}

fn flag_items(by_label: bool) -> &'static str {
    if by_label {
        "UID FLAGS X-GM-LABELS"
    } else {
        "UID FLAGS"
    }
}

const HEADER_CHUNK: usize = 250;
const BACKFILL_PER_CYCLE: usize = 3000;
/// Servers that do not say what changed are asked for the flags of so many of
/// the newest messages, and with each round of so many older ones.
const NEWEST: u32 = 2000;
const OLDER: usize = 1000;
/// Yahoo opens no more than this many of a folder's messages, the newest.
const OPENS: u32 = 10_000;
/// Messages changed in one transaction: the person wants to write as well
/// while a whole folder changes.
const ROWS: usize = 1000;
/// Conversations of one change that are told by number. When there are more,
/// it can be any.
const TOLD: usize = 5000;
const FULL_BODY_LIMIT: u32 = 256 * 1024;
/// Gives the server a moment to settle bursts of updates.
const SETTLES: Duration = Duration::from_millis(300);
/// How often all folders are looked at. In between nothing is said.
const ROUNDS: Duration = Duration::from_secs(5 * 60);
/// The same for a server that may have ended a connection because nothing was
/// said for so long.
const SOONER: Duration = if cfg!(test) {
    Duration::from_millis(250)
} else {
    Duration::from_secs(3 * 60)
};
/// From one sign-in to the next at a server that lets nobody stay: Yahoo ends
/// a connection after five minutes, whatever is said meanwhile, and lets
/// nobody in who comes too often.
const VISITS: Duration = if cfg!(test) {
    Duration::from_millis(1500)
} else {
    Duration::from_secs(15 * 60)
};
/// The same while somebody looks at Envelope.
const WHILE_SEEN: Duration = if cfg!(test) {
    Duration::from_millis(600)
} else {
    Duration::from_secs(4 * 60)
};
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// On so many days a text is asked for again that the server did not give.
const CHANCES: i64 = 3;
/// When a message is asked for again that the server names and tells nothing
/// of. Some name one that is only just arriving before it can be read. If it
/// still cannot be after the last time, it has peace until the next connection.
const AGAIN: [Duration; 5] = if cfg!(test) {
    [
        Duration::from_millis(50),
        Duration::from_millis(100),
        Duration::from_millis(200),
        Duration::from_millis(400),
        Duration::from_millis(800),
    ]
} else {
    [
        Duration::from_secs(1),
        Duration::from_secs(5),
        Duration::from_secs(30),
        Duration::from_secs(5 * 60),
        Duration::from_secs(30 * 60),
    ]
};
/// How long the sizes of folders are asked for, one by one, before the first
/// mail is fetched. The others are known once they are opened.
const SIZING: Duration = Duration::from_secs(2);
/// How long messages are looked for, one by one, for a change that is made in
/// places where their numbers are not known.
const SEARCHING: Duration = Duration::from_secs(20);

fn security(s: Security) -> envelope_imap::Security {
    match s {
        Security::Tls => envelope_imap::Security::Tls,
        Security::StartTls => envelope_imap::Security::StartTls,
        Security::None => envelope_imap::Security::None,
    }
}

/// Connects and logs in with explicit credentials.
pub async fn connect_with(
    server: &ServerConfig,
    config: &AccountConfig,
    auth: &Auth,
) -> Result<Client> {
    let mut cfg =
        envelope_imap::Config::new(server.host.clone(), server.port, security(server.security));
    cfg.accept_invalid_certs = config.accept_invalid_certs;
    let mut client = Client::connect(&cfg).await?;
    client.authenticate(auth).await?;
    // Not `UTF8=ACCEPT`: names go as every server and every client has written them for long.
    let _ = client.enable(&["QRESYNC"]).await;
    let _ = client.id("Envelope", env!("CARGO_PKG_VERSION")).await;
    Ok(client)
}

/// IMAP credentials for an account (OAuth tokens are refreshed as needed).
pub(crate) async fn imap_auth(
    engine: &Engine,
    account: &AccountRow,
    force_refresh: bool,
) -> Result<Auth> {
    let server_user = account
        .config
        .imap
        .as_ref()
        .map(|s| s.username.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| account.email.clone());
    match account.config.auth {
        AuthMethod::Password => {
            let password = engine
                .secrets
                .get(&crate::secrets::password_key(account.id))
                .await?
                .ok_or_else(|| Error::Auth("password missing, please sign in again".into()))?;
            Ok(Auth::Password {
                user: server_user,
                password,
            })
        }
        AuthMethod::OAuthGoogle | AuthMethod::OAuthMicrosoft => Ok(Auth::XOAuth2 {
            user: account.email.clone(),
            token: engine
                .tokens
                .access_token(account.id, force_refresh)
                .await?,
        }),
    }
}

/// Connects an account, unless its server wants a break.
pub(crate) async fn connect(engine: &Engine, account: &AccountRow) -> Result<Client> {
    if engine.breaks.left(account.id).is_some() {
        return Err(Error::Imap(envelope_imap::Error::NotNow {
            command: "LOGIN".into(),
            text: "the break is not over".into(),
        }));
    }
    let client = sign_in(engine, account).await;
    match &client {
        Ok(_) => engine.end_break(account.id),
        Err(Error::Imap(envelope_imap::Error::NotNow { text, .. })) => {
            engine.begin_break(account.id, text);
        }
        Err(_) => {}
    }
    client
}

/// Connects an account, retrying once with a refreshed OAuth token.
async fn sign_in(engine: &Engine, account: &AccountRow) -> Result<Client> {
    let server = account
        .config
        .imap
        .clone()
        .ok_or_else(|| Error::Invalid("no IMAP server configured".into()))?;
    let auth = imap_auth(engine, account, false).await?;
    match connect_with(&server, &account.config, &auth).await {
        Err(e) if e.is_auth() && account.config.auth != AuthMethod::Password => {
            let auth = imap_auth(engine, account, true).await?;
            connect_with(&server, &account.config, &auth).await
        }
        other => other,
    }
}

/// How long it waits before it connects again: after trouble with the network,
/// and after a refusal, which mostly comes again. Each time twice as long.
const SOON: Duration = Duration::from_secs(2);
const LATER: Duration = Duration::from_secs(30);
const LATEST: Duration = Duration::from_secs(300);
/// Trouble has nothing to do with what was before a connection that lasted as
/// long as this.
const SOUND: Duration = Duration::from_secs(10 * 60);

/// Runs the sync loop for an IMAP account until stopped.
pub async fn run(engine: Engine, account_id: i64, wake: Arc<Notify>, stop: CancellationToken) {
    let mut backoff = SOON;
    let mut every = ROUNDS;
    // So many times in a row the server ended the wait early.
    let mut early = 0;
    let mut unnoticed = false;
    loop {
        let began = Instant::now();
        if stop.is_cancelled() {
            return;
        }
        let account = match engine.account_row(account_id) {
            Ok(a) => a,
            Err(_) => return,
        };
        let quietly = std::mem::take(&mut unnoticed);
        if !quietly {
            engine.set_sync_state(account_id, SyncState::Connecting);
        }
        let mut waited = false;
        let result = crate::heavy::guarded(async {
            let client = connect(&engine, &account).await?;
            let account = recognized(&engine, account, &client)?;
            let mut session = Session::new(engine.clone(), account, client);
            session.every = every;
            let result = session.run(&wake, &stop).await;
            waited = session.waits;
            result
        })
        .await;
        let lasted = began.elapsed();
        match result {
            Ok(()) => return,
            // More came at once than there was room for.
            Err(Error::Full) => {
                super::wait_for_room(&engine, account_id, &wake, &stop, super::AFTER_FULL).await;
            }
            Err(e) if e.is_not_now() => {
                // All was here, and is again before anybody would miss it.
                unnoticed = (quietly || waited) && engine.breaks.is_first(account_id);
                if !unnoticed {
                    wants_a_break(&engine, account_id, &e);
                }
                take_a_break(&engine, account_id, &stop).await;
            }
            Err(e) if e.is_auth() => {
                tracing::warn!(account_id, "the server did not take the sign-in: {e}");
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
            // Nothing was going on. Every server ends such a connection some
            // time: that is no trouble, and nobody has to hear of it.
            Err(e) if waited && e.is_transient() => {
                early = if lasted < SOUND { early + 1 } else { 0 };
                let seconds = lasted.as_secs();
                tracing::info!(account_id, seconds, early, "the server ended the wait: {e}");
                backoff = SOON;
                unnoticed = true;
                match early {
                    0 => {}
                    1 => every = SOONER,
                    // It was not for the silence.
                    _ => {
                        every = ROUNDS;
                        until_next_visit(&engine, account_id, began, &wake, &stop).await;
                    }
                }
            }
            Err(e) => {
                tracing::warn!(account_id, "sync error: {e}");
                let state = SyncState::failed(e.to_string(), e.is_transient());
                engine.set_sync_state(account_id, state);
                let first = if e.is_transient() { SOON } else { LATER };
                if lasted >= SOUND {
                    backoff = first;
                }
                backoff = backoff.max(first);
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => {
                        if e.is_transient() {
                            backoff = SOON;
                            continue;
                        }
                        // Each of these is a sign-in, and servers count them.
                        tokio::select! {
                            _ = stop.cancelled() => return,
                            _ = tokio::time::sleep(SOON) => {}
                        }
                    }
                    _ = tokio::time::sleep(backoff) => {}
                }
                backoff = (backoff * 2).min(LATEST);
            }
        }
    }
}

/// Waits until it is time to sign in again at a server that lets nobody stay,
/// somebody looks, or there is something to do.
async fn until_next_visit(
    engine: &Engine,
    account_id: i64,
    last: Instant,
    wake: &Notify,
    stop: &CancellationToken,
) {
    let again = VISITS.saturating_sub(last.elapsed());
    engine.looks_again(account_id, again);
    let due = engine.db.read(|c| misc::next_op_time(c, account_id));
    let due = due.unwrap_or_default().map(|at| at - now_ms());
    let due = due.map_or(VISITS, |ms| Duration::from_millis(ms.max(0) as u64));
    let seen = async {
        engine.somebody_looks().await;
        tokio::time::sleep(WHILE_SEEN.saturating_sub(last.elapsed())).await;
    };
    tokio::select! {
        _ = stop.cancelled() => {}
        _ = wake.notified() => {}
        _ = seen => {}
        _ = tokio::time::sleep(again.min(due)) => {}
    }
}

/// Tells the person that the server wants a break.
fn wants_a_break(engine: &Engine, account_id: i64, why: &Error) {
    let state = SyncState::failed(why.to_string(), true);
    engine.set_sync_state(account_id, state);
}

/// Waits until the break is over. What the person does meanwhile does not make
/// it shorter.
async fn take_a_break(engine: &Engine, account_id: i64, stop: &CancellationToken) {
    while let Some(left) = engine.breaks.left(account_id) {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(left) => {}
        }
    }
}

/// An account that was added with a password, for any server, may be Gmail's.
/// From now on it is treated as such.
fn recognized(engine: &Engine, account: AccountRow, client: &Client) -> Result<AccountRow> {
    if account.kind != AccountKind::Imap || !client.is_gmail() {
        return Ok(account);
    }
    let id = account.id;
    engine.db.write(|tx| mail::becomes_gmail(tx, id))?;
    tracing::info!(account_id = id, "this account is at Gmail");
    engine.emit(EngineEvent::AccountsChanged);
    engine.account_row(id)
}

/// A message that was left out.
#[derive(Clone, Copy, Debug, Default)]
struct LeftOut {
    /// How often it was asked for in vain.
    times: usize,
    /// When it is asked for once more.
    again: Option<Instant>,
}

struct Session {
    engine: Engine,
    account: AccountRow,
    client: Client,
    /// The server is Gmail's.
    gmail: bool,
    /// Gmail has every message once, in All Mail, and says by labels where it
    /// is. Its owner can hide that folder from other apps, though. Then the
    /// labels are folders like those of any server.
    by_label: bool,
    folders: Vec<FolderRow>,
    /// Gmail label name → folder id.
    labels: HashMap<String, i64>,
    last_full: Option<Instant>,
    last_folder_list: Option<Instant>,
    initial_done: bool,
    /// What is still to come of folders, by folder.
    history: HashMap<i64, History>,
    /// Messages the server names but does not tell of in a way that can be
    /// read, by folder. Asking for them every time would get no further.
    left_out: HashMap<i64, HashMap<u32, LeftOut>>,
    /// What the server said of the inbox (the next number, and how many there
    /// are) when it was looked at once more before waiting.
    looked_at: Option<(Option<u32>, u32)>,
    /// How much of the history is here, while it comes.
    coming: super::Coming,
    /// How many messages the server says are in folders not looked at yet.
    sizes: HashMap<String, u32>,
    /// Folders the server did not let us read, and what it said.
    refused: HashMap<i64, String>,
    /// It offers to tell what changed, but does not do so.
    silent: bool,
    /// All folders are looked at, not only the one that something came to.
    round: bool,
    /// How far down the flags of older messages were read, by folder.
    older: HashMap<i64, u32>,
    /// The server asked this connection for a break.
    hurried: bool,
    /// How often all folders are looked at.
    every: Duration,
    /// It waits for something to do.
    waits: bool,
}

/// Messages of a folder that are not here yet, the oldest first. Asking for
/// them anew with every portion would take longer than the portion.
struct History {
    /// The folder they are missing from: UIDVALIDITY, UIDNEXT and size. As
    /// long as these are the same, so is the list.
    of: (u32, Option<u32>, u32),
    missing: Vec<u32>,
}

/// Messages of a folder that a queued move or delete takes out of it: seeing
/// them there again before the server catches up must not bring them back as
/// new mail.
struct Leaving {
    uids: HashSet<u32>,
    /// Those whose number in the folder is not known, by their names.
    names: HashSet<String>,
    /// Likewise everything in a folder being emptied, up to where it was.
    emptied: Option<u32>,
}

impl Leaving {
    fn of(c: &Connection, account_id: i64, remote_id: &str) -> Result<Leaving> {
        let mut leaving = Leaving {
            uids: HashSet::new(),
            names: HashSet::new(),
            emptied: None,
        };
        misc::each_queued_op(c, account_id, |op| match op {
            PendingOp::EmptyFolder {
                folder, max_uid, ..
            } if folder == remote_id => leaving.emptied = leaving.emptied.max(max_uid),
            PendingOp::Move { items, .. } | PendingOp::Expunge { items } => {
                for item in items.into_iter().filter(|i| i.folder == remote_id) {
                    match item.uid {
                        Some(uid) => leaving.uids.extend([uid]),
                        None => leaving.names.extend(item.remote_id),
                    }
                }
            }
            _ => {}
        })?;
        Ok(leaving)
    }

    fn has(&self, uid: u32) -> bool {
        self.uids.contains(&uid) || self.emptied.is_some_and(|max| uid <= max)
    }

    fn named(&self, meta: &MessageMeta) -> bool {
        let name = meta.remote_id.as_ref().or(meta.message_id.as_ref());
        name.is_some_and(|name| self.names.contains(name))
    }
}

/// What a sync changed.
#[derive(Default)]
struct Touched {
    threads: BTreeSet<i64>,
    /// Folders whose numbers have to be counted again.
    folders: BTreeSet<i64>,
    /// Conversations that new mail came to the inbox for, with the newest
    /// message of each: the person has to be told of them.
    fresh: BTreeMap<i64, i64>,
}

impl Touched {
    /// Brings the conversations of changed messages up to date. This belongs
    /// into the transaction that changes the messages: a sync can end at any
    /// moment, and the next one finds the messages here and passes them over.
    fn refresh(tx: &Transaction<'_>, threads: BTreeSet<i64>) -> Result<Touched> {
        let folders = mail::refresh_threads(tx, &threads)?;
        Ok(Touched {
            threads,
            folders,
            ..Touched::default()
        })
    }

    fn add(&mut self, other: Touched) {
        self.threads.extend(other.threads);
        self.folders.extend(other.folders);
        self.fresh.extend(other.fresh);
    }
}

impl Session {
    fn new(engine: Engine, account: AccountRow, client: Client) -> Session {
        let gmail = client.is_gmail() || account.kind == AccountKind::Gmail;
        Session {
            engine,
            account,
            client,
            gmail,
            by_label: false,
            folders: Vec::new(),
            labels: HashMap::new(),
            last_full: None,
            last_folder_list: None,
            initial_done: false,
            looked_at: None,
            history: HashMap::new(),
            left_out: HashMap::new(),
            coming: super::Coming::default(),
            sizes: HashMap::new(),
            refused: HashMap::new(),
            silent: false,
            round: false,
            older: HashMap::new(),
            hurried: false,
            every: ROUNDS,
            waits: false,
        }
    }

    fn id(&self) -> i64 {
        self.account.id
    }

    async fn run(&mut self, wake: &Notify, stop: &CancellationToken) -> Result<()> {
        // What waits to be done names folders by what they are for: a draft, or
        // the copy of a sent message, would have nowhere to go.
        self.reload_folders()?;
        while !stop.is_cancelled() {
            match self.turn(wake, stop).await {
                // Not one that a second sign-in was told to take: that this
                // connection works says nothing about the next.
                Ok(()) if self.hurried => {
                    self.hurried = false;
                    self.engine.end_break(self.id());
                }
                Ok(()) => {}
                Err(e) if e.is_not_now() => {
                    self.hurried = true;
                    if let Error::Imap(envelope_imap::Error::NotNow { text, .. }) = &e {
                        self.engine.begin_break(self.id(), text);
                    }
                    if self.client.is_broken() {
                        return Err(e);
                    }
                    // It stays signed in: doing that anew would be asking for
                    // even more.
                    self.client.rest();
                    wants_a_break(&self.engine, self.id(), &e);
                    take_a_break(&self.engine, self.id(), stop).await;
                    if !stop.is_cancelled() {
                        self.client.noop().await?;
                    }
                    self.last_full = None;
                }
                Err(e) => return Err(e),
            }
        }
        let _ = self.client.logout().await;
        Ok(())
    }

    /// Does what there is to do, and waits until there is more.
    async fn turn(&mut self, wake: &Notify, stop: &CancellationToken) -> Result<()> {
        if self.folders.is_empty() {
            self.sync_folder_list().await?;
        }
        self.process_ops().await?;
        if !super::has_room(&self.engine)? {
            self.client.rest();
            super::wait_for_room(&self.engine, self.id(), wake, stop, super::AT_ONCE).await;
            if !stop.is_cancelled() {
                // Keep the connection alive.
                self.client.noop().await?;
                self.last_full = None;
            }
            return Ok(());
        }
        if self.engine.take_folders_changed(self.id()) {
            self.sync_folder_list().await?;
        }
        let full_due = self.last_full.is_none_or(|t| t.elapsed() >= self.every);
        let mut more = false;
        if full_due {
            if self
                .last_folder_list
                .is_none_or(|t| t.elapsed() > Duration::from_secs(15 * 60))
            {
                self.sync_folder_list().await?;
            }
            more |= self.sync_all().await?;
            self.last_full = Some(Instant::now());
        } else if let Some(folder) = self.idle_folder() {
            more |= self.visit(&folder).await?;
        }
        let coming = more;
        more |= self.prefetch_bodies(if more { 50 } else { 150 }).await?;
        self.process_ops().await?;
        // Every message is in the lists. Their texts come unnoticed.
        if !coming {
            self.initial_done = true;
            self.settle().await?;
            self.coming.over(self.id());
            self.engine.set_sync_state(self.id(), self.outcome());
        }

        if more {
            // Keep downloading history, but stay responsive to local changes.
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(50)) => { self.last_full = None; }
            }
            return Ok(());
        }
        self.wait_for_changes(wake, stop).await
    }

    /// How the account is after a round. New mail comes to the inbox: a server
    /// that does not let us read it leaves little of the account.
    fn outcome(&self) -> SyncState {
        let inbox = self.idle_folder().map(|folder| folder.id);
        match inbox.and_then(|id| self.refused.get(&id)) {
            Some(why) => SyncState::failed(why.clone(), false),
            None => SyncState::Idle,
        }
    }

    /// Folder watched with IDLE: INBOX (or All Mail on Gmail).
    fn idle_folder(&self) -> Option<FolderRow> {
        let role = if self.by_label {
            FolderRole::All
        } else {
            FolderRole::Inbox
        };
        self.folders.iter().find(|f| f.role == Some(role)).cloned()
    }

    async fn wait_for_changes(&mut self, wake: &Notify, stop: &CancellationToken) -> Result<()> {
        let remaining = self
            .every
            .saturating_sub(self.last_full.map(|t| t.elapsed()).unwrap_or_default());
        // Changes queued with an undo window (or a retry delay) must go out when
        // they come due, even if nothing else wakes us.
        let account_id = self.id();
        let op_due = self
            .engine
            .db
            .read(|c| misc::next_op_time(c, account_id))?
            .map(|at| Duration::from_millis((at - now_ms()).max(0) as u64 + 50));
        // So does a new message that could not be read yet.
        let again = self
            .idle_folder()
            .filter(|f| !self.refused.contains_key(&f.id))
            .and_then(|f| {
                self.left_out
                    .get(&f.id)?
                    .values()
                    .filter_map(|m| m.again)
                    .min()
            })
            .map(|at| at.saturating_duration_since(Instant::now()));
        let due = op_due.into_iter().chain(again).min();
        if due.is_some_and(|d| d <= Duration::from_millis(50)) {
            return Ok(());
        }
        self.client.rest();
        self.engine.looks_again(account_id, self.every);
        if self.client.has_cap("IDLE")
            && let Some(folder) = self.idle_folder()
            && !self.refused.contains_key(&folder.id)
        {
            // Also when it is the selected one. What came while the other folders
            // and texts were fetched was said among those answers, if at all, and
            // no server says it again as we begin to wait.
            let now = self.client.select(&folder.remote_id, None).await?;
            let now = (now.uid_next, now.exists);
            let seen = self
                .engine
                .db
                .read(|c| mail::get_folder(c, folder.id))?
                .sync_state;
            // Once for the same numbers: those of some servers may never agree
            // with what a look at the inbox finds.
            if (now.0, Some(now.1)) != (seen.uid_next, seen.message_count)
                && self.looked_at.replace(now) != Some(now)
            {
                tokio::time::sleep(SETTLES).await;
                return Ok(());
            }
            let idle_max = remaining.max(self.every.min(Duration::from_secs(30)));
            let max = due.map_or(idle_max, |d| d.min(idle_max));
            let sooner = max < idle_max;
            let interrupt = async {
                tokio::select! {
                    _ = wake.notified() => {}
                    _ = stop.cancelled() => {}
                }
            };
            self.waits = true;
            // It said just now what there is.
            self.engine.is_in_step(self.id(), true);
            let ended = self.client.idle(max, interrupt).await;
            self.engine.is_told_no_more(self.id());
            let (end, _) = ended?;
            self.engine.is_in_step(self.id(), false);
            self.waits = false;
            match end {
                IdleEnd::Changed => {
                    tokio::time::sleep(SETTLES).await;
                }
                IdleEnd::Timeout if sooner => {}
                IdleEnd::Timeout => self.last_full = None,
                IdleEnd::Interrupted => {
                    if !stop.is_cancelled() {
                        self.last_full = None;
                    }
                }
            }
        } else {
            let poll = remaining.max(self.every.min(Duration::from_secs(60)));
            self.waits = true;
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = wake.notified() => { self.last_full = None; }
                _ = tokio::time::sleep(due.map_or(poll, |d| d.min(poll))) => {
                    if due.is_none_or(|d| d >= poll) {
                        self.last_full = None;
                    }
                }
            }
            // Keep the connection alive.
            self.client.noop().await?;
            self.waits = false;
        }
        Ok(())
    }

    // ----- folders -----------------------------------------------------------

    async fn sync_folder_list(&mut self) -> Result<()> {
        // A folder the user creates or renames meanwhile must not be undone by
        // a listing taken just before.
        let lock = self.engine.folder_lock(self.id());
        let _guard = lock.lock().await;
        if self.folders.is_empty() {
            self.reload_folders()?;
        }
        // Gmail has few folders to ask for one by one.
        let sizes = !self.gmail && self.sizes.is_empty() && !self.all_here();
        let (mut entries, statuses) = self.client.list(sizes).await?;
        let sizes = statuses.into_iter();
        self.sizes
            .extend(sizes.filter_map(|s| Some((s.mailbox, s.messages?))));
        let mut by_label = self.gmail && has_all_mail(&entries);
        if self.by_label && !by_label {
            // Everything that is archived would go: this has to be so.
            entries = self.client.list(false).await?.0;
            by_label = has_all_mail(&entries);
        }
        let other_way = self.gmail && !self.folders.is_empty() && by_label != self.by_label;
        if other_way {
            tracing::info!(
                account_id = self.id(),
                by_label,
                "All Mail came or went at Gmail"
            );
        }
        let has_archive = entries.iter().any(|e| {
            e.special_use() == Some("\\Archive") || e.name.eq_ignore_ascii_case("archive")
        });
        if !by_label && !has_archive && !entries.is_empty() {
            // Archiving needs a destination; create the conventional folder.
            let delim = entries
                .iter()
                .find_map(|e| e.delimiter.clone())
                .unwrap_or_else(|| "/".into());
            let inbox_parent = entries
                .iter()
                .any(|e| e.name.starts_with(&format!("INBOX{delim}")))
                && !entries.iter().any(|e| {
                    e.name.eq_ignore_ascii_case("Sent")
                        || e.special_use() == Some("\\Sent") && !e.name.starts_with("INBOX")
                });
            let name = if inbox_parent {
                format!("INBOX{delim}Archive")
            } else {
                "Archive".to_string()
            };
            if self.client.create(&name).await.is_ok() {
                let _ = self.client.subscribe(&name).await;
                entries = self.client.list(false).await?.0;
            }
        }
        let upserts = folder_upserts(&entries, self.gmail, by_label);
        let account_id = self.id();
        let changed = self
            .engine
            .db
            .write_async(move |tx| {
                let before = tx.total_changes();
                if other_way {
                    go_other_way(tx, account_id, by_label)?;
                }
                let folders = mail::sync_folders(tx, account_id, &upserts)?;
                // A sync that was cut off has not counted what it stored.
                mail::refresh_folder_counts(tx, &folders.into_values().collect())?;
                Ok(tx.total_changes() != before)
            })
            .await?;
        self.reload_folders()?;
        self.last_folder_list = Some(Instant::now());
        if changed {
            self.engine.emit(EngineEvent::FoldersChanged { account_id });
        }
        Ok(())
    }

    fn reload_folders(&mut self) -> Result<()> {
        self.folders = self
            .engine
            .db
            .read(|c| mail::list_folder_rows(c, self.account.id))?;
        self.labels = self
            .folders
            .iter()
            .map(|f| (f.remote_id.clone(), f.id))
            .collect();
        self.by_label = self.gmail && self.role_folder(FolderRole::All).is_some();
        Ok(())
    }

    /// Whether the whole history of every folder is here.
    fn all_here(&self) -> bool {
        !self.folders.is_empty() && self.synced_folders().iter().all(|f| f.sync_state.complete)
    }

    fn role_folder(&self, role: FolderRole) -> Option<&FolderRow> {
        self.folders.iter().find(|f| f.role == Some(role))
    }

    /// Folders that hold real message copies (Gmail: All Mail, Trash, Spam;
    /// without All Mail its labels do).
    fn synced_folders(&self) -> Vec<FolderRow> {
        let mut list: Vec<FolderRow> = self
            .folders
            .iter()
            .filter(|f| f.selectable)
            .filter(|f| {
                !self.by_label
                    || matches!(
                        f.role,
                        Some(FolderRole::All | FolderRole::Trash | FolderRole::Junk)
                    )
            })
            .cloned()
            .collect();
        list.sort_by_key(|f| folder_priority(f.role));
        list
    }

    async fn sync_all(&mut self) -> Result<bool> {
        self.round = true;
        let more = self.visit_all().await;
        self.round = false;
        more
    }

    async fn visit_all(&mut self) -> Result<bool> {
        let folders = self.synced_folders();
        self.count(&folders).await?;
        let total = folders.len().max(1);
        let mut more = false;
        for (i, folder) in folders.iter().enumerate() {
            // Full: the next cycle says so.
            if !super::has_room(&self.engine)? {
                return Ok(true);
            }
            if self.coming.is_over() && !self.initial_done {
                let state = SyncState::looking(&folder.name, i as f32 / total as f32);
                self.engine.set_sync_state(self.id(), state);
            }
            self.tell(folder);
            more |= self.visit(folder).await?;
        }
        Ok(more)
    }

    /// Brings a folder up to date, and returns whether more of it is to come.
    /// One that the server does not let us read is left out: the others must
    /// come all the same.
    async fn visit(&mut self, folder: &FolderRow) -> Result<bool> {
        match self.sync_folder(folder, BACKFILL_PER_CYCLE).await {
            Ok(more) => {
                self.refused.remove(&folder.id);
                Ok(more)
            }
            Err(Error::Imap(e @ envelope_imap::Error::No { .. })) => {
                // Folder vanished or is inaccessible; the next LIST fixes it.
                self.last_folder_list = None;
                tracing::debug!("skipping folder {}: {e}", folder.remote_id);
                if self.refused.insert(folder.id, e.to_string()).is_none() {
                    tracing::warn!(
                        account_id = self.id(),
                        folder_id = folder.id,
                        role = folder.role.map(|r| r.as_str()),
                        code = e.code(),
                        "the server does not let us read a folder"
                    );
                }
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Counts what is here and what there is, as long as a part of the history
    /// is missing.
    async fn count(&mut self, folders: &[FolderRow]) -> Result<()> {
        let ids: Vec<i64> = folders.iter().map(|f| f.id).collect();
        let here = self
            .engine
            .db
            .read_async(move |c| {
                let count = |id: i64| {
                    let state = mail::get_folder(c, id)?.sync_state;
                    Ok((mail::count_uids(c, id)?, state))
                };
                ids.into_iter().map(count).collect::<Result<Vec<_>>>()
            })
            .await?;
        let of: Vec<_> = folders
            .iter()
            .zip(here)
            .filter(|(folder, _)| !self.refused.contains_key(&folder.id))
            .collect();
        if of.iter().all(|(_, (_, state))| state.complete) {
            return Ok(());
        }
        let began = Instant::now();
        let mut counted = BTreeMap::new();
        for (folder, (here, state)) in of {
            let known = self.sizes.get(&folder.remote_id).copied();
            let there = match known.or(state.message_count) {
                Some(n) => n,
                None if began.elapsed() < SIZING => {
                    use envelope_imap::Error as E;
                    let there = match self.client.status(&folder.remote_id).await {
                        Ok(status) => status.messages.unwrap_or(0),
                        Err(E::No { .. } | E::Bad { .. } | E::Protocol(_)) => 0,
                        Err(e) => return Err(e.into()),
                    };
                    self.sizes.insert(folder.remote_id.clone(), there);
                    there
                }
                None => 0,
            };
            counted.insert(folder.id, (here as u64, u64::from(there)));
        }
        self.coming.count(self.account.id, counted);
        Ok(())
    }

    /// Says how much is here by now, unless that was said a moment ago.
    fn tell(&mut self, folder: &FolderRow) {
        if let Some(news) = self.coming.news(&folder.name) {
            self.engine.set_sync_state(self.id(), news);
        }
    }

    /// Everything the server has was looked at once since All Mail came or
    /// went. What it did not name in the places where mail is now is gone.
    async fn settle(&mut self) -> Result<()> {
        let (account_id, by_label) = (self.id(), self.by_label);
        let key = unsettled(account_id);
        if !self.gmail || !self.refused.is_empty() {
            return Ok(());
        }
        let due: Option<bool> = self.engine.db.read(|c| misc::kv_get(c, &key))?;
        if due.is_none() {
            return Ok(());
        }
        let mut touched = Touched::default();
        loop {
            let (gone, now) = self
                .engine
                .db
                .write_async(move |tx| drop_unnamed(tx, account_id, by_label))
                .await?;
            touched.add(now);
            if gone < ROWS {
                break;
            }
        }
        let folder_ids = touched.folders.iter().copied().collect();
        self.engine
            .db
            .write_async(move |tx| {
                mail::refresh_folder_counts(tx, &touched.folders)?;
                misc::kv_delete(tx, &key)
            })
            .await?;
        self.engine.emit(EngineEvent::MailChanged {
            account_id,
            folder_ids,
            thread_ids: Vec::new(),
        });
        Ok(())
    }

    /// Synchronizes one folder; returns true when older history remains.
    async fn sync_folder(&mut self, folder: &FolderRow, budget: usize) -> Result<bool> {
        // Re-read state: an earlier step in this cycle may have changed it.
        let folder = self.engine.db.read(|c| mail::get_folder(c, folder.id))?;
        let mut touched = Touched::default();
        let result = self.sync_messages(&folder, budget, &mut touched).await;
        let (state, result) = match result {
            Ok((state, more)) => (Some(state), Ok(more)),
            Err(e) => (None, Err(e)),
        };
        // Nothing is written when nothing is new: each write of a server is
        // stored elsewhere, too, and most mailboxes rest most of the time.
        let state = state.filter(|state| *state != folder.sync_state);
        if state.is_none() && touched.threads.is_empty() {
            return result;
        }
        // What is stored by now counts, also when the rest did not come.
        let Touched {
            threads,
            mut folders,
            fresh,
        } = touched;
        folders.insert(folder.id);
        let folder_ids = folders.iter().copied().collect();
        let saved = self
            .engine
            .db
            .write_async(move |tx| {
                if let Some(mut state) = state {
                    state.last_sync = Some(now_ms());
                    mail::set_folder_sync_state(tx, folder.id, &state)?;
                }
                mail::refresh_folder_counts(tx, &folders)
            })
            .await;
        if !threads.is_empty() {
            let told = threads.len() <= TOLD;
            self.engine.emit(EngineEvent::MailChanged {
                account_id: self.id(),
                folder_ids,
                thread_ids: threads.into_iter().filter(|_| told).collect(),
            });
        }
        self.announce(&fresh).await;
        let more = result?;
        saved?;
        Ok(more)
    }

    /// Tells of new mail in the inbox. What is told of a single message says
    /// how it begins, and servers do not send that with the headers: it is
    /// fetched first.
    async fn announce(&mut self, fresh: &BTreeMap<i64, i64>) {
        if fresh.is_empty() {
            return;
        }
        if let Some((_, message)) = fresh.iter().next().filter(|_| fresh.len() == 1)
            && !self.client.is_broken()
            && super::ahead_since(&self.engine, &self.account.config).is_ok_and(|at| at.is_some())
            && let Err(e) = self.fetch_ahead(&[*message]).await
        {
            // It is asked for again with all others.
            tracing::debug!("no first line of a new message: {e}");
        }
        let inbox = self.role_folder(FolderRole::Inbox).map(|f| f.id);
        let threads = self.engine.db.read(|c| {
            let ids: Vec<i64> = fresh.keys().copied().collect();
            let mut list = mail::thread_summaries(c, &ids)?;
            // Only those that are in the inbox still.
            if let Some(inbox) = inbox {
                list.retain(|t| t.folder_ids.contains(&inbox) || t.folder_ids.is_empty());
            }
            for thread in &mut list {
                // As long as the text of the newest is missing, a conversation
                // shows that of the one before.
                thread.snippet = mail::snippet(c, fresh[&thread.id])?;
            }
            Ok(list)
        });
        match threads {
            Ok(threads) if threads.is_empty() => {}
            Ok(threads) => self.engine.emit(EngineEvent::NewMail {
                account_id: self.id(),
                threads,
            }),
            Err(e) => tracing::warn!("new mail could not be told of: {e}"),
        }
    }

    /// Brings the messages of a folder up to date. Returns how far it is now,
    /// and whether older history remains.
    async fn sync_messages(
        &mut self,
        folder: &FolderRow,
        budget: usize,
        touched: &mut Touched,
    ) -> Result<(FolderSyncState, bool)> {
        let mut state = folder.sync_state.clone();
        let qresync = match (
            self.client.is_enabled("QRESYNC"),
            state.uid_validity,
            state.highest_modseq,
        ) {
            (true, Some(v), Some(m)) if m > 0 => Some(QresyncParams {
                uid_validity: v,
                modseq: m,
                known_uids: None,
            }),
            _ => None,
        };
        let sel = self
            .client
            .select(&folder.remote_id, qresync.as_ref())
            .await?;
        self.sizes.insert(folder.remote_id.clone(), sel.exists);
        self.coming.are_there(folder.id, sel.exists);
        let uid_validity = sel.uid_validity.unwrap_or(0);
        if state.uid_validity.is_some_and(|v| v != uid_validity) {
            tracing::info!("UIDVALIDITY changed for {}, resyncing", folder.remote_id);
            self.wipe_folder(folder.id, touched).await?;
            self.left_out.remove(&folder.id);
            state = FolderSyncState::default();
        }
        let fresh = state.uid_validity.is_none();

        // Flag changes and expunges, reported by QRESYNC during SELECT or
        // asked for.
        if !fresh {
            let same = state.highest_modseq.is_some() && state.highest_modseq == sel.highest_modseq;
            let changes = match (state.highest_modseq, sel.highest_modseq) {
                _ if qresync.is_some() => Some(sel.changes),
                (Some(old), Some(_)) if !same => self.changed_since(old).await?,
                _ => None,
            };
            if let Some(changes) = changes {
                self.apply_vanished(folder, &changes.vanished, touched)
                    .await?;
                self.apply_flags(folder, &changes, touched).await?;
            } else {
                // The newest, unless nothing is new. Then those before them,
                // some at a time: each has its turn.
                let from = sel.uid_next.unwrap_or(1).saturating_sub(NEWEST).max(1);
                if !same {
                    self.read_newest_flags(folder, from, touched).await?;
                }
                if self.round && state.complete && !self.tells_changes() {
                    self.read_older_flags(folder, from, touched).await?;
                }
            }
            if self.by_label && !state.labels_read {
                self.read_labels(folder, touched).await?;
            }
        }
        state.labels_read = self.by_label;

        // New messages since last time: a few at once, many like history.
        let mut missing = Vec::new();
        if let (Some(prev_next), Some(next)) = (state.uid_next, sel.uid_next)
            && next > prev_next
            && state.complete
        {
            let few = if (next - prev_next) as usize <= HEADER_CHUNK {
                let set = format!("{prev_next}:*");
                self.headers(&folder.remote_id, &set).await?
            } else {
                None
            };
            if let Some(mut items) = few {
                items.retain(|i| i.uid.is_some_and(|u| u >= prev_next));
                self.store_headers(folder, items, !fresh, touched).await?;
            } else {
                missing = self
                    .client
                    .uid_search(&format!("UID {prev_next}:*"))
                    .await?;
                // `*` is the last message, however old it is.
                missing.retain(|u| *u >= prev_next);
                missing.sort_unstable();
                missing.dedup();
            }
        }

        // Full reconciliation when history is incomplete or counts disagree.
        let of = (uid_validity, sel.uid_next, sel.exists);
        let history = self.history.remove(&folder.id);
        let folder_id = folder.id;
        let here = self
            .engine
            .db
            .read_async(move |c| mail::count_uids(c, folder_id))
            .await?;
        let left_out = self.left_out.get(&folder_id).map_or(0, HashMap::len);
        if !state.complete || here + missing.len() + left_out != sel.exists as usize {
            missing = match history {
                Some(h) if h.of == of && of.1.is_some() && !state.complete => h.missing,
                _ => self.compare(folder, sel.exists, touched).await?,
            };
        }
        if !missing.is_empty() {
            let (account_id, remote_id) = (self.id(), folder.remote_id.clone());
            let leaving = self
                .engine
                .db
                .read_async(move |c| Leaving::of(c, account_id, &remote_id))
                .await?;
            missing.retain(|u| !leaving.has(*u));
        }

        // What was only just arriving a while ago can be read by now.
        let again = self.due_again(folder_id);
        if !again.is_empty() {
            missing.extend(again);
            missing.sort_unstable();
            missing.dedup();
        }

        let notify = !fresh && state.complete;
        state.uid_validity = Some(uid_validity);
        state.uid_next = sel.uid_next;
        state.highest_modseq = sel.highest_modseq;
        state.message_count = Some(sel.exists);
        if fresh && !missing.is_empty() {
            // However this ends, what others change in the messages stored by
            // then is asked for next time.
            state.complete = false;
            let state = state.clone();
            self.engine
                .db
                .write_async(move |tx| mail::set_folder_sync_state(tx, folder_id, &state))
                .await?;
        }
        let mut budget = budget;
        while budget > 0 && !missing.is_empty() {
            let take = missing.len().min(HEADER_CHUNK).min(budget);
            let chunk = missing.split_off(missing.len() - take);
            budget -= take;
            state.oldest_synced_uid = chunk.first().copied();
            let mut chunks = vec![chunk];
            while let Some(mut some) = chunks.pop() {
                let set = envelope_imap::uid_set_string(&some);
                let Some(items) = self.headers(&folder.remote_id, &set).await? else {
                    // Too much together. One that is too much alone is left out.
                    if some.len() > 1 {
                        let newer = some.split_off(some.len() / 2);
                        chunks.extend([some, newer]);
                    } else {
                        self.leave_out(folder_id, some, true);
                    }
                    continue;
                };
                let came: HashSet<u32> = items.iter().filter_map(|i| i.uid).collect();
                some.retain(|uid| !came.contains(uid));
                self.leave_out(folder_id, some, false);
                if let Some(left_out) = self.left_out.get_mut(&folder_id) {
                    left_out.retain(|uid, _| !came.contains(uid));
                }
                self.store_headers(folder, items, notify, touched).await?;
                self.coming.came(folder_id, came.len());
                self.tell(folder);
            }
        }
        let more = !missing.is_empty();
        state.complete = !more;
        if more {
            self.history.insert(folder_id, History { of, missing });
        }
        Ok((state, more))
    }

    /// The headers of some messages, or `None` if they are more than a server
    /// of ours takes in at once.
    async fn headers(&mut self, folder: &str, set: &str) -> Result<Option<Vec<FetchItem>>> {
        let items = header_items(self.gmail, self.by_label);
        match self.client.uid_fetch(set, &items).await {
            Err(envelope_imap::Error::TooLarge) => {
                reconnect(&self.engine, &self.account, &mut self.client, folder).await?;
                Ok(None)
            }
            items => Ok(Some(items?)),
        }
    }

    /// Goes on without some messages. What is too large stays so. Any other may
    /// only just be arriving, and is asked for again.
    fn leave_out(&mut self, folder_id: i64, uids: Vec<u32>, too_large: bool) {
        if uids.is_empty() {
            return;
        }
        tracing::warn!(
            folder_id,
            too_large,
            "left out what cannot be read: {uids:?}"
        );
        let left_out = self.left_out.entry(folder_id).or_default();
        for uid in uids {
            let one = left_out.entry(uid).or_default();
            let wait = AGAIN.get(one.times).filter(|_| !too_large);
            one.again = wait.map(|wait| Instant::now() + *wait);
            one.times += 1;
        }
    }

    /// The messages of a folder that were left out and are asked for again now.
    fn due_again(&self, folder_id: i64) -> Vec<u32> {
        let now = Instant::now();
        let left_out = self.left_out.get(&folder_id).into_iter().flatten();
        left_out
            .filter(|(_, one)| one.again.is_some_and(|at| at <= now))
            .map(|(uid, _)| *uid)
            .collect()
    }

    /// Whether the server says what changed when it is asked for that.
    fn tells_changes(&self) -> bool {
        self.client.tells_changes() && !self.silent
    }

    /// What changed in the open folder since then; nothing if the server does
    /// not say.
    async fn changed_since(&mut self, modseq: u64) -> Result<Option<Changes>> {
        if !self.tells_changes() {
            return Ok(None);
        }
        let items = flag_items(self.by_label);
        match self
            .client
            .uid_fetch_flags("1:*", items, Some(modseq))
            .await
        {
            // It never will. After any other refusal it is asked again: what
            // changed until now would be missed for good.
            Err(e @ (envelope_imap::Error::No { .. } | envelope_imap::Error::Bad { .. }))
                if matches!(e, envelope_imap::Error::Bad { .. }) || e.code() == Some("CANNOT") =>
            {
                tracing::warn!(
                    account_id = self.id(),
                    "the server offers to say what changed, and refuses: {e}"
                );
                self.silent = true;
                Ok(None)
            }
            changes => Ok(Some(changes?)),
        }
    }

    /// Reads the flags of the messages from this number on.
    async fn read_newest_flags(
        &mut self,
        folder: &FolderRow,
        from: u32,
        touched: &mut Touched,
    ) -> Result<()> {
        if self.client.message_limit().is_some() {
            // It would leave some out without a word.
            let mut newest = self
                .numbers_below(folder.id, u32::MAX, NEWEST as usize)
                .await?;
            newest.retain(|uid| *uid >= from);
            return self.read_flags(folder, &newest, touched).await;
        }
        let flags = self
            .client
            .uid_fetch_flags(&format!("{from}:*"), flag_items(self.by_label), None)
            .await?;
        self.apply_flags(folder, &flags, touched).await
    }

    /// Reads the flags of some messages before this number: those that are next.
    async fn read_older_flags(
        &mut self,
        folder: &FolderRow,
        before: u32,
        touched: &mut Touched,
    ) -> Result<()> {
        let below = self.older.remove(&folder.id).unwrap_or(before);
        let some = self.numbers_below(folder.id, below, OLDER).await?;
        self.read_flags(folder, &some, touched).await?;
        if some.len() == OLDER {
            self.older.insert(folder.id, some[OLDER - 1]);
        }
        Ok(())
    }

    /// The numbers of messages that are here, the highest below this one.
    async fn numbers_below(&self, folder_id: i64, below: u32, most: usize) -> Result<Vec<u32>> {
        self.engine
            .db
            .read_async(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT uid FROM message_folders WHERE folder_id = ? AND uid < ? ORDER BY uid DESC LIMIT ?",
                )?;
                let uids = st.query_map(params![folder_id, below, most as i64], |r| r.get(0))?;
                Ok(uids.collect::<rusqlite::Result<_>>()?)
            })
            .await
    }

    /// Reads the flags (and Gmail's labels) of these messages, the newest first.
    async fn read_flags(
        &mut self,
        folder: &FolderRow,
        uids: &[u32],
        touched: &mut Touched,
    ) -> Result<()> {
        for set in self.client.sets(uids).iter().rev() {
            let flags = self
                .client
                .uid_fetch_flags(set, flag_items(self.by_label), None)
                .await?;
            self.apply_flags(folder, &flags, touched).await?;
        }
        Ok(())
    }

    /// Asks for the list of messages and compares it with those here. Returns
    /// the ones that are missing, the oldest first; those that are here only
    /// go.
    async fn compare(
        &mut self,
        folder: &FolderRow,
        exists: u32,
        touched: &mut Touched,
    ) -> Result<Vec<u32>> {
        let mut there = if exists == 0 {
            Vec::new()
        } else {
            self.client.uid_search_all().await?
        };
        // A server with limits does not name everything it has. Only of what
        // is newer than this it is sure that it is gone.
        let sure = match self.client.message_limit() {
            None => 0,
            Some(_) if there.len() < exists as usize => u32::MAX,
            Some(_) if exists >= OPENS => there.iter().copied().min().unwrap_or(0),
            Some(_) => 0,
        };
        let folder_id = folder.id;
        let mut left_out = self.left_out.remove(&folder_id).unwrap_or_default();
        let (missing, gone, left_out) = self
            .engine
            .db
            .read_async(move |c| {
                there.sort_unstable();
                there.dedup();
                left_out.retain(|uid, _| there.binary_search(uid).is_ok());
                there.retain(|uid| !left_out.contains_key(uid));
                let mut st = c.prepare_cached(
                    "SELECT uid FROM message_folders WHERE folder_id = ? AND uid IS NOT NULL ORDER BY uid",
                )?;
                let here = st.query_map([folder_id], |r| r.get(0))?;
                let mut gone = differences(&mut there, here)?;
                gone.retain_mut(|uids| {
                    *uids = sure.max(*uids.start())..=*uids.end();
                    !uids.is_empty()
                });
                Ok((there, gone, left_out))
            })
            .await?;
        if !left_out.is_empty() {
            self.left_out.insert(folder_id, left_out);
        }
        self.apply_vanished(folder, &gone, touched).await?;
        Ok(missing)
    }

    /// Removes local copies of UIDs that no longer exist on the server.
    async fn apply_vanished(
        &self,
        folder: &FolderRow,
        gone: &[RangeInclusive<u32>],
        touched: &mut Touched,
    ) -> Result<()> {
        let folder_id = folder.id;
        for some in gone.chunks(ROWS) {
            let mut ranges = some.to_vec();
            // A range can name more messages than are to go at once.
            while !ranges.is_empty() {
                let (rest, now) = self
                    .engine
                    .db
                    .write_async(move |tx| {
                        let ids = mail::take_uid_ranges(tx, folder_id, &mut ranges, ROWS)?;
                        let mut threads = BTreeSet::new();
                        for id in ids {
                            threads.extend(mail::remove_from_folder(tx, folder_id, id)?);
                        }
                        Ok((ranges, Touched::refresh(tx, threads)?))
                    })
                    .await?;
                ranges = rest;
                touched.add(now);
            }
        }
        Ok(())
    }

    /// Applies flag (and Gmail label) updates, the newest messages first.
    async fn apply_flags(
        &self,
        folder: &FolderRow,
        changes: &Changes,
        touched: &mut Touched,
    ) -> Result<()> {
        let sets: Vec<(i64, Option<Vec<i64>>)> = changes
            .sets
            .iter()
            .map(|set| {
                let labels = set.labels.as_ref().map(|l| self.gmail_label_folders(l));
                (mime::flags_from_imap(&set.flags).0, labels)
            })
            .collect();
        let sets = Arc::new(sets);
        let folder_id = folder.id;
        for some in changes.messages.rchunks(ROWS) {
            let (some, sets) = (some.to_vec(), sets.clone());
            let now = self
                .engine
                .db
                .write_async(move |tx| {
                    let mut threads = BTreeSet::new();
                    let mut find = tx.prepare_cached(
                        "SELECT m.id, m.thread_id, m.flags FROM message_folders mf JOIN messages m ON m.id = mf.message_id
                         WHERE mf.folder_id = ? AND mf.uid = ?",
                    )?;
                    for (uid, set) in some {
                        let row: Option<(i64, i64, i64)> = find
                            .query_row(params![folder_id, uid], |r| {
                                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                            })
                            .optional()?;
                        let Some((id, thread, old)) = row else { continue };
                        let (bits, labels) = &sets[set as usize];
                        if old != *bits {
                            mail::set_message_flags(tx, id, *bits)?;
                            threads.insert(thread);
                        }
                        if let Some(labels) = labels
                            && mail::set_message_labels(tx, id, labels)?
                        {
                            threads.insert(thread);
                        }
                    }
                    Touched::refresh(tx, threads)
                })
                .await?;
            touched.add(now);
        }
        Ok(())
    }

    /// Asks for the labels of everything that is here, the newest first.
    async fn read_labels(&mut self, folder: &FolderRow, touched: &mut Touched) -> Result<()> {
        let folder_id = folder.id;
        let here: Vec<u32> = self
            .engine
            .db
            .read_async(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT uid FROM message_folders WHERE folder_id = ? AND uid IS NOT NULL",
                )?;
                let uids = st.query_map([folder_id], |r| r.get(0))?;
                Ok(uids.collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        tracing::info!(folder_id, "reading the labels of {} messages", here.len());
        self.read_flags(folder, &here, touched).await?;
        Ok(())
    }

    fn gmail_label_folders(&self, labels: &[String]) -> Vec<i64> {
        labels
            .iter()
            .filter_map(|l| {
                let role = match l.to_ascii_lowercase().as_str() {
                    "\\inbox" | "inbox" => Some(FolderRole::Inbox),
                    "\\sent" => Some(FolderRole::Sent),
                    "\\draft" | "\\drafts" => Some(FolderRole::Drafts),
                    "\\starred" => Some(FolderRole::Starred),
                    "\\important" => Some(FolderRole::Important),
                    "\\trash" | "\\spam" | "\\junk" | "\\all" => return None,
                    _ => None,
                };
                match role {
                    Some(r) => self.role_folder(r).map(|f| f.id),
                    None => self.labels.get(l).copied(),
                }
            })
            .collect()
    }

    /// Stores freshly fetched headers.
    async fn store_headers(
        &self,
        folder: &FolderRow,
        items: Vec<FetchItem>,
        notify_new: bool,
        touched: &mut Touched,
    ) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let mut prepared: Vec<(
            u32,
            MessageMeta,
            Vec<mail::AttachmentMeta>,
            Option<Vec<i64>>,
        )> = Vec::with_capacity(items.len());
        for item in items {
            let Some(uid) = item.uid else { continue };
            let header = item
                .header
                .clone()
                .or_else(|| item.sections.first().map(|(_, d)| d.clone()))
                .unwrap_or_default();
            let mut meta = mime::meta_from_headers(&header);
            if meta.date == 0 {
                meta.date = item
                    .internal_date
                    .map(|d| d.timestamp_millis())
                    .unwrap_or_else(now_ms);
            }
            let (bits, keywords) = mime::flags_from_imap(item.flags.as_deref().unwrap_or(&[]));
            meta.flags = bits;
            meta.keywords = keywords;
            meta.size = item.size.unwrap_or(0) as i64;
            let mut attachments = Vec::new();
            if let Some(bs) = &item.bodystructure {
                let plan = mime::body_plan(bs);
                if let Some(cal) = plan.calendar {
                    meta.calendar_method = Some(
                        cal.param("method")
                            .unwrap_or("REQUEST")
                            .to_ascii_uppercase(),
                    );
                }
                attachments = plan.attachments;
                meta.has_attachments = attachments.iter().any(|a| !a.inline);
                meta.structure = serde_json::to_string(bs).ok();
            }
            if self.gmail {
                meta.remote_id = item.gm_msgid.map(|m| m.to_string());
                meta.remote_thread_id = item.gm_thrid.map(|t| t.to_string());
            }
            let labels = item.gm_labels.as_ref().map(|l| self.gmail_label_folders(l));
            prepared.push((uid, meta, attachments, labels));
        }
        let account_id = self.id();
        let folder_id = folder.id;
        let is_inbox_like = matches!(folder.role, Some(FolderRole::Inbox | FolderRole::All));
        let is_inbox = folder.role == Some(FolderRole::Inbox);
        let inbox = self.role_folder(FolderRole::Inbox).map(|f| f.id);
        let is_junk = folder.role == Some(FolderRole::Junk);
        let folder_remote = folder.remote_id.clone();
        let my_email = self.account.email.to_lowercase();
        let (stored, mut fresh, arrivals) = self
            .engine
            .db
            .write_async(move |tx| {
                let leaving = Leaving::of(tx, account_id, &folder_remote)?;
                let mut threads = BTreeSet::new();
                let mut fresh = BTreeMap::new();
                let mut arrivals = Vec::new();
                let mine = crate::crypto::my_emails(tx)?;
                for (uid, meta, attachments, labels) in prepared {
                    if leaving.has(uid) || leaving.named(&meta) {
                        continue;
                    }
                    let stored = mail::upsert_message(tx, account_id, folder_id, Some(uid), &meta)?;
                    if stored.is_new {
                        if !attachments.is_empty() {
                            mail::replace_attachments(tx, stored.message_id, &attachments)?;
                        }
                        if !is_junk {
                            crate::crypto::on_headers(tx, &meta, &mine)?;
                        }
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
                        if meta.flags & Flags::SEEN == 0 && !from_me {
                            fresh.insert(stored.thread_id, stored.message_id);
                        }
                        let in_inbox = is_inbox
                            || labels
                                .as_ref()
                                .is_some_and(|l| inbox.is_some_and(|inbox| l.contains(&inbox)));
                        if notify_new && in_inbox && !from_me && meta.flags & Flags::DRAFT == 0 {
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
                    if let Some(labels) = labels {
                        mail::set_message_labels(tx, stored.message_id, &labels)?;
                    }
                    threads.insert(stored.thread_id);
                }
                Ok((Touched::refresh(tx, threads)?, fresh, arrivals))
            })
            .await?;
        touched.add(stored);
        // The user's rules run on new inbox mail before anyone is notified.
        let quiet = crate::rules::apply(&self.engine, &arrivals);
        if notify_new && is_inbox_like {
            fresh.retain(|thread, _| !quiet.contains(thread));
            touched.fresh.extend(fresh);
        }
        Ok(())
    }

    async fn wipe_folder(&self, folder_id: i64, touched: &mut Touched) -> Result<()> {
        loop {
            let (gone, now) = self
                .engine
                .db
                .write_async(move |tx| {
                    let ids: Vec<i64> = tx
                        .prepare_cached(
                            "SELECT message_id FROM message_folders WHERE folder_id = ? LIMIT ?",
                        )?
                        .query_map(params![folder_id, ROWS as i64], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    let mut threads = BTreeSet::new();
                    for id in &ids {
                        threads.extend(mail::remove_from_folder(tx, folder_id, *id)?);
                    }
                    Ok((ids.len(), Touched::refresh(tx, threads)?))
                })
                .await?;
            touched.add(now);
            if gone < ROWS {
                return Ok(());
            }
        }
    }

    // ----- bodies ---------------------------------------------------------------

    /// Downloads bodies of recent messages. Returns true if more are waiting.
    async fn prefetch_bodies(&mut self, limit: i64) -> Result<bool> {
        let Some(since) = super::ahead_since(&self.engine, &self.account.config)? else {
            return Ok(false);
        };
        self.ask_again_for_bodies().await?;
        let account_id = self.id();
        let ids = self
            .engine
            .db
            .read(|c| mail::messages_without_body(c, account_id, Some(since), false, limit + 1))?;
        if ids.is_empty() {
            return Ok(false);
        }
        let more = ids.len() as i64 > limit;
        let ids: Vec<i64> = ids.into_iter().take(limit as usize).collect();
        self.fetch_ahead(&ids).await?;
        Ok(more)
    }

    /// Fetches the bodies of these messages, and shows them in the lists.
    async fn fetch_ahead(&mut self, ids: &[i64]) -> Result<()> {
        let account_id = self.id();
        let fetched = fetch_bodies(&self.engine, &self.account, &mut self.client, ids).await?;
        if fetched > 0 {
            let threads: Vec<i64> = self.engine.db.read(|c| {
                let placeholders = vec!["?"; ids.len()].join(",");
                let mut st = c.prepare(&format!(
                    "SELECT DISTINCT thread_id FROM messages WHERE id IN ({placeholders})"
                ))?;
                let rows = st.query_map(rusqlite::params_from_iter(ids.iter()), |r| r.get(0))?;
                Ok(rows.collect::<rusqlite::Result<Vec<i64>>>()?)
            })?;
            let set: BTreeSet<i64> = threads.iter().copied().collect();
            let folders = self
                .engine
                .db
                .write_async(move |tx| mail::refresh_threads(tx, &set))
                .await?;
            self.engine.emit(EngineEvent::MailChanged {
                account_id,
                folder_ids: folders.into_iter().collect(),
                thread_ids: threads,
            });
        }
        Ok(())
    }

    /// Once a day the bodies of the last days that could not be had count as
    /// missing again.
    async fn ask_again_for_bodies(&self) -> Result<()> {
        let (account_id, now) = (self.id(), now_ms());
        let key = format!("bodies.askedAgain:{account_id}");
        let last: Option<i64> = self.engine.db.read(|c| misc::kv_get(c, &key))?;
        if last.is_some_and(|at| (at..at + DAY_MS).contains(&now)) {
            return Ok(());
        }
        self.engine
            .db
            .write_async(move |tx| {
                mail::retry_failed_bodies(tx, account_id, now - CHANCES * DAY_MS)?;
                misc::kv_set(tx, &key, &now)
            })
            .await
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
                    Err(e) if e.is_transient() => return Err(e),
                    Err(e) => {
                        let broken = self.client.is_broken();
                        tracing::warn!("operation failed ({} attempts): {e}", op.attempts + 1);
                        // A draft with large files, say: it only stays here.
                        let too_big = matches!(&e, Error::Imap(e) if e.code() == Some("TOOBIG"));
                        if op.attempts >= 4 || too_big {
                            self.engine.db.write(|tx| misc::complete_op(tx, op.id))?;
                            // Re-read server state to undo our optimistic change.
                            self.last_full = None;
                        } else {
                            let delay = 5_000 * (1 << op.attempts.min(6));
                            self.engine
                                .db
                                .write(|tx| misc::fail_op(tx, op.id, &e.to_string(), delay))?;
                        }
                        if broken {
                            return Err(e);
                        }
                    }
                }
            }
            // Ops that are delayed (undo window) stay queued; stop when nothing is due.
            let due = self.engine.db.read(|c| misc::due_ops(c, account_id))?;
            if due.is_empty() {
                return Ok(());
            }
        }
    }

    async fn select(&mut self, folder: &str) -> Result<()> {
        if self.client.selected() != Some(folder) {
            self.client.select(folder, None).await?;
        }
        Ok(())
    }

    /// The numbers of messages in the folders that keep them, by folder.
    async fn group_by_folder(&mut self, message_ids: &[i64]) -> Result<HashMap<String, Vec<u32>>> {
        let locations = self.engine.db.read(|c| mail::locations(c, message_ids))?;
        let places = crate::mail_api::places(self.by_label, &self.folders, &locations);
        let items = places.iter().map(mail::Location::item).collect();
        let mut groups: HashMap<String, Vec<u32>> = HashMap::new();
        for (item, uid) in self.numbered(items).await? {
            groups.entry(item.folder).or_default().push(uid);
        }
        Ok(groups)
    }

    /// Messages with their numbers. Some were not told: a server moved the
    /// message and did not say where it is now, or All Mail has just come or
    /// gone at Gmail. The server knows them by their names then. What it does
    /// not find is not where we thought.
    async fn numbered(&mut self, items: Vec<OpItem>) -> Result<Vec<(OpItem, u32)>> {
        let began = Instant::now();
        let mut numbered = Vec::with_capacity(items.len());
        for item in items {
            let uid = match (item.uid, &item.remote_id) {
                (Some(uid), _) => Some(uid),
                (None, Some(name)) if began.elapsed() < SEARCHING => {
                    self.look_for(&item.folder, name).await?
                }
                _ => None,
            };
            numbered.extend(uid.map(|uid| (item, uid)));
        }
        Ok(numbered)
    }

    async fn look_for(&mut self, folder: &str, name: &str) -> Result<Option<u32>> {
        let criteria = match name.parse::<u64>() {
            Ok(id) if self.gmail => format!("X-GM-MSGID {id}"),
            _ => match envelope_imap::client::quote(&format!("<{name}>")) {
                Some(quoted) => format!("HEADER Message-ID {quoted}"),
                None => return Ok(None),
            },
        };
        self.select(folder).await?;
        match self.client.uid_search(&criteria).await {
            Ok(uids) => Ok(uids.into_iter().max()),
            Err(envelope_imap::Error::No { .. } | envelope_imap::Error::Bad { .. }) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn apply_op(&mut self, op: &PendingOp) -> Result<()> {
        match op {
            PendingOp::Flags {
                message_ids,
                add,
                remove,
            } => {
                for (folder, uids) in self.group_by_folder(message_ids).await? {
                    self.select(&folder).await?;
                    let add: Vec<&str> = add.iter().map(String::as_str).collect();
                    let remove: Vec<&str> = remove.iter().map(String::as_str).collect();
                    if !add.is_empty() {
                        self.client.uid_store(&uids, "+FLAGS.SILENT", &add).await?;
                    }
                    if !remove.is_empty() {
                        self.client
                            .uid_store(&uids, "-FLAGS.SILENT", &remove)
                            .await?;
                    }
                }
                Ok(())
            }
            PendingOp::Labels {
                message_ids,
                add,
                remove,
            } => {
                for (folder, uids) in self.group_by_folder(message_ids).await? {
                    self.select(&folder).await?;
                    let add: Vec<&str> = add.iter().map(String::as_str).collect();
                    let remove: Vec<&str> = remove.iter().map(String::as_str).collect();
                    self.client.gmail_store_labels(&uids, true, &add).await?;
                    self.client
                        .gmail_store_labels(&uids, false, &remove)
                        .await?;
                }
                Ok(())
            }
            PendingOp::Move { items, dest_folder } => {
                let moving = items.iter().filter(|i| i.folder != *dest_folder);
                let mut by_folder: HashMap<String, Vec<(u32, i64)>> = HashMap::new();
                for (item, uid) in self.numbered(moving.cloned().collect()).await? {
                    let there = by_folder.entry(item.folder).or_default();
                    there.push((uid, item.message_id));
                }
                for (folder, items) in by_folder {
                    self.select(&folder).await?;
                    let uids: Vec<u32> = items.iter().map(|(uid, _)| *uid).collect();
                    self.mark_junk(&folder, dest_folder, &uids).await;
                    let pairs = self.client.uid_move(&uids, dest_folder).await?;
                    // Record new UIDs so the next sync does not download them again.
                    if !pairs.is_empty() {
                        let dest = dest_folder.clone();
                        let account_id = self.id();
                        let ids: HashMap<u32, i64> = items.into_iter().collect();
                        let map: Vec<(i64, u32)> = pairs
                            .iter()
                            .filter_map(|(src, dst)| Some((*ids.get(src)?, *dst)))
                            .collect();
                        let moved = map.clone();
                        self.engine.db.write(|tx| {
                            if let Some(f) = mail::folder_by_remote(tx, account_id, &dest)? {
                                for (mid, uid) in map {
                                    tx.execute(
                                        "UPDATE message_folders SET uid = ? WHERE folder_id = ? AND message_id = ? AND uid IS NULL",
                                        rusqlite::params![uid, f.id, mid],
                                    )?;
                                }
                            }
                            Ok(())
                        })?;
                        // Read/star changes made while the move was queued could not reach
                        // the old location; carry them over to the new one.
                        let (seen, flagged) = self.engine.db.read(|c| {
                            let mut seen = Vec::new();
                            let mut flagged = Vec::new();
                            for (mid, uid) in &moved {
                                let flags: i64 =
                                    rusqlite::OptionalExtension::optional(c.query_row(
                                        "SELECT flags FROM messages WHERE id = ?",
                                        [mid],
                                        |r| r.get(0),
                                    ))?
                                    .unwrap_or(0);
                                if flags & Flags::SEEN != 0 {
                                    seen.push(*uid);
                                }
                                if flags & Flags::FLAGGED != 0 {
                                    flagged.push(*uid);
                                }
                            }
                            Ok((seen, flagged))
                        })?;
                        if !seen.is_empty() || !flagged.is_empty() {
                            self.select(dest_folder).await?;
                            if !seen.is_empty() {
                                self.client
                                    .uid_store(&seen, "+FLAGS.SILENT", &["\\Seen"])
                                    .await?;
                            }
                            if !flagged.is_empty() {
                                self.client
                                    .uid_store(&flagged, "+FLAGS.SILENT", &["\\Flagged"])
                                    .await?;
                            }
                        }
                    }
                }
                Ok(())
            }
            PendingOp::Expunge { items } => {
                let mut by_folder: HashMap<String, Vec<u32>> = HashMap::new();
                for (item, uid) in self.numbered(items.clone()).await? {
                    by_folder.entry(item.folder).or_default().push(uid);
                }
                for (folder, uids) in by_folder {
                    self.select(&folder).await?;
                    self.client.uid_delete(&uids).await?;
                }
                Ok(())
            }
            PendingOp::SaveDraft { draft_id } => self.save_draft(*draft_id).await,
            PendingOp::DeleteDraft {
                remote_uid,
                message_id,
                ..
            } => {
                self.delete_server_draft(*remote_uid, message_id.as_deref())
                    .await
            }
            PendingOp::AppendSent { outbox_id } => {
                let id = *outbox_id;
                let Some(row) = self.engine.db.read(|c| misc::outbox_get(c, id))? else {
                    return Ok(());
                };
                if let Some(sent) = self.role_folder(FolderRole::Sent).cloned()
                    && !self.has_sent(&sent.remote_id, &row).await?
                {
                    self.client
                        .append(&sent.remote_id, &["\\Seen"], None, &row.mime)
                        .await?;
                }
                self.engine
                    .db
                    .write(|tx| misc::outbox_delete(tx, id).map(|_| ()))?;
                Ok(())
            }
            PendingOp::EmptyFolder {
                folder,
                max_uid,
                subfolders,
            } => {
                if let Some(max) = max_uid {
                    match self.select(folder).await {
                        Ok(()) => {
                            let uids = self.client.uid_search(&format!("UID 1:{max}")).await?;
                            self.client.uid_delete(&uids).await?;
                        }
                        // Gone already: nothing is left to delete.
                        Err(Error::Imap(envelope_imap::Error::No { .. })) => {}
                        Err(e) => return Err(e),
                    }
                }
                for sub in subfolders {
                    if self.client.selected() == Some(sub.as_str()) {
                        self.client.unselect().await?;
                    }
                    match self.client.delete(sub).await {
                        Ok(()) | Err(envelope_imap::Error::No { .. }) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                Ok(())
            }
        }
    }

    /// Whether the copy of a sent message is in Sent already: Envelope may
    /// have stopped right after it was put there, or the mailbox may be a copy
    /// from before that. Some servers also file one themselves.
    async fn has_sent(&mut self, folder: &str, row: &misc::OutboxRow) -> Result<bool> {
        let id = row.meta.message_id.trim().trim_matches(['<', '>']);
        let Some(quoted) = envelope_imap::client::quote(&format!("<{id}>")) else {
            return Ok(false);
        };
        self.select(folder).await?;
        // It arrived a moment ago: servers that go through the messages one by
        // one need not look at years of them.
        let since = chrono::DateTime::from_timestamp_millis(row.send_at.min(now_ms()))
            .unwrap_or_default()
            - chrono::Duration::days(2);
        let criteria = format!(
            "SINCE {} HEADER Message-ID {quoted}",
            since.format("%-d-%b-%Y")
        );
        match self.client.uid_search(&criteria).await {
            Ok(uids) => Ok(!uids.is_empty()),
            // Rather two copies than none.
            Err(envelope_imap::Error::No { .. } | envelope_imap::Error::Bad { .. }) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Tells the server's spam filter what the user decided: `$Junk` on mail
    /// moved to Spam, `$NotJunk` on mail taken out of it (not into Trash).
    /// Gmail learns from the move itself; servers without keywords refuse,
    /// which must not stop the move.
    async fn mark_junk(&mut self, source: &str, dest: &str, uids: &[u32]) {
        if self.gmail || uids.is_empty() {
            return;
        }
        let role = |role| self.role_folder(role).map(|f| f.remote_id.clone());
        let (Some(junk), trash) = (role(FolderRole::Junk), role(FolderRole::Trash)) else {
            return;
        };
        let (add, remove) = if dest == junk {
            ("$Junk", "$NotJunk")
        } else if source == junk && trash.as_deref() != Some(dest) {
            ("$NotJunk", "$Junk")
        } else {
            return;
        };
        if let Err(e) = self.client.uid_store(uids, "+FLAGS.SILENT", &[add]).await {
            tracing::debug!(account = self.id(), "{add} not stored: {e}");
            return;
        }
        let _ = self
            .client
            .uid_store(uids, "-FLAGS.SILENT", &[remove])
            .await;
    }

    async fn save_draft(&mut self, draft_id: i64) -> Result<()> {
        let Ok(draft) = self.engine.db.read(|c| misc::draft_get(c, draft_id)) else {
            return Ok(()); // already sent or discarded
        };
        let Some(drafts) = self.role_folder(FolderRole::Drafts).cloned() else {
            return Ok(());
        };
        let rendered = crate::sync::render_draft(&self.engine, &draft.data, true).await?;
        let appended = self
            .client
            .append(
                &drafts.remote_id,
                &["\\Draft", "\\Seen"],
                None,
                &rendered.mime,
            )
            .await?;
        let uid = appended.map(|(_, uid)| uid);
        let message_id = rendered.message_id.clone();
        let kept = self.engine.db.write(|tx| {
            // The draft may have been sent or discarded during the upload.
            if misc::draft_get(tx, draft_id).is_err() {
                return Ok(None);
            }
            misc::draft_uploaded(tx, draft_id, uid, None, &message_id, draft.updated_at).map(Some)
        })?;
        // The copy this one replaces; or this one, when the draft is gone.
        let (stale_uid, stale_id) = match &kept {
            Some(_) => (draft.remote_uid, draft.message_id.clone()),
            None => (uid, Some(message_id)),
        };
        if (stale_uid.is_some() || stale_id.is_some())
            && let Err(e) = self
                .delete_server_draft(stale_uid, stale_id.as_deref())
                .await
        {
            tracing::debug!("deleting the old draft failed, retrying later: {e}");
            let account_id = self.id();
            let op = PendingOp::DeleteDraft {
                remote_uid: stale_uid,
                remote_id: None,
                message_id: stale_id,
            };
            self.engine
                .db
                .write(|tx| misc::queue_op(tx, account_id, &op, 30_000).map(|_| ()))?;
        }
        if let Some(threads) = kept.filter(|t| !t.is_empty()) {
            self.engine.emit(EngineEvent::MailChanged {
                account_id: self.id(),
                folder_ids: vec![drafts.id],
                thread_ids: threads.into_iter().collect(),
            });
        }
        // List the new copy in Drafts now rather than at the next full sync
        // (Gmail's drafts arrive through All Mail, which is watched).
        if !self.by_label
            && let Err(e) = self.sync_folder(&drafts, BACKFILL_PER_CYCLE).await
        {
            tracing::debug!("syncing drafts after an upload failed: {e}");
        }
        Ok(())
    }

    /// Deletes a draft's server copy from the Drafts folder, found by UID or,
    /// when that is unknown, by Message-ID.
    async fn delete_server_draft(
        &mut self,
        uid: Option<u32>,
        message_id: Option<&str>,
    ) -> Result<()> {
        let Some(drafts) = self.role_folder(FolderRole::Drafts).cloned() else {
            return Ok(());
        };
        self.select(&drafts.remote_id).await?;
        let uids = match (uid, message_id) {
            (Some(uid), _) => vec![uid],
            (None, Some(id)) => match envelope_imap::client::quote(&format!("<{id}>")) {
                Some(quoted) => {
                    self.client
                        .uid_search(&format!("HEADER Message-ID {quoted}"))
                        .await?
                }
                None => Vec::new(),
            },
            (None, None) => Vec::new(),
        };
        self.client.uid_delete(&uids).await?;
        Ok(())
    }
}

/// Leaves in `there` what is not among `here`, and returns what is only
/// there. Both are sorted, and either can be a million.
fn differences(
    there: &mut Vec<u32>,
    here: impl Iterator<Item = rusqlite::Result<u32>>,
) -> Result<Vec<RangeInclusive<u32>>> {
    let mut only_here = Vec::new();
    let (mut kept, mut at) = (0, 0);
    for uid in here {
        let uid = uid?;
        while at < there.len() && there[at] < uid {
            there[kept] = there[at];
            kept += 1;
            at += 1;
        }
        if there.get(at) == Some(&uid) {
            at += 1;
        } else {
            only_here.push(uid..=uid);
        }
    }
    there.drain(kept..at);
    there.shrink_to_fit();
    Ok(only_here)
}

pub(crate) fn folder_priority(role: Option<FolderRole>) -> u8 {
    match role {
        Some(FolderRole::Inbox) => 0,
        Some(FolderRole::All) => 1,
        Some(FolderRole::Sent) => 2,
        Some(FolderRole::Drafts) => 3,
        Some(FolderRole::Archive) => 4,
        None => 5,
        Some(FolderRole::Starred | FolderRole::Important) => 6,
        Some(FolderRole::Junk) => 7,
        Some(FolderRole::Trash) => 8,
    }
}

fn role_by_name(name: &str) -> Option<FolderRole> {
    let n = name.to_lowercase();
    let last = n.rsplit(['/', '.']).next().unwrap_or(&n).trim().to_string();
    const SENT: &[&str] = &[
        "sent",
        "sent items",
        "sent messages",
        "sent mail",
        "gönderilmiş öğeler",
        "gönderilenler",
        "gesendet",
        "gesendete elemente",
        "envoyés",
        "éléments envoyés",
        "enviados",
        "elementos enviados",
        "inviata",
        "posta inviata",
        "verzonden",
    ];
    const DRAFTS: &[&str] = &[
        "drafts",
        "draft",
        "taslaklar",
        "entwürfe",
        "brouillons",
        "borradores",
        "bozze",
        "concepten",
    ];
    const TRASH: &[&str] = &[
        "trash",
        "deleted",
        "deleted items",
        "deleted messages",
        "bin",
        "çöp",
        "çöp kutusu",
        "silinmiş öğeler",
        "papierkorb",
        "gelöschte elemente",
        "corbeille",
        "papelera",
        "cestino",
        "prullenbak",
    ];
    const JUNK: &[&str] = &[
        "junk",
        "spam",
        "junk e-mail",
        "junk email",
        "bulk mail",
        "önemsiz",
        "önemsiz e-posta",
        "spam klasörü",
        "courrier indésirable",
        "correo no deseado",
        "posta indesiderata",
    ];
    const ARCHIVE: &[&str] = &[
        "archive", "archives", "arşiv", "archiv", "archivo", "archivio", "archief",
    ];
    if n == "inbox" {
        Some(FolderRole::Inbox)
    } else if SENT.contains(&last.as_str()) {
        Some(FolderRole::Sent)
    } else if DRAFTS.contains(&last.as_str()) {
        Some(FolderRole::Drafts)
    } else if TRASH.contains(&last.as_str()) {
        Some(FolderRole::Trash)
    } else if JUNK.contains(&last.as_str()) {
        Some(FolderRole::Junk)
    } else if ARCHIVE.contains(&last.as_str()) {
        Some(FolderRole::Archive)
    } else {
        None
    }
}

/// Whether Gmail shows All Mail to other apps.
fn has_all_mail(entries: &[envelope_imap::ListEntry]) -> bool {
    entries
        .iter()
        .any(|e| e.special_use() == Some("\\All") && e.is_selectable())
}

/// In `kv`: All Mail came or went, and not everything was looked at since.
fn unsettled(account_id: i64) -> String {
    format!("gmail.unsettled:{account_id}")
}

/// Gmail's All Mail came or went, so its labels are labels from now on, or
/// folders. The messages stay: they are known by Gmail's own numbers in both.
fn go_other_way(tx: &Transaction<'_>, account_id: i64, by_label: bool) -> Result<()> {
    if by_label {
        const LABELS: &str = "SELECT id FROM folders WHERE account_id = ?
             AND coalesce(role, '') NOT IN ('all', 'trash', 'junk')";
        tx.execute(
            &format!("UPDATE message_folders SET uid = NULL WHERE folder_id IN ({LABELS})"),
            [account_id],
        )?;
        tx.execute(
            &format!("UPDATE folders SET sync_state = '{{}}' WHERE id IN ({LABELS})"),
            [account_id],
        )?;
    }
    misc::kv_set(tx, &unsettled(account_id), &true)
}

/// Takes up to [`ROWS`] messages out of places where only we say that they are,
/// but for those that are on their way there. Returns how many it took.
fn drop_unnamed(tx: &Transaction<'_>, account_id: i64, by_label: bool) -> Result<(usize, Touched)> {
    let mut on_their_way: HashSet<i64> = HashSet::new();
    misc::each_queued_op(tx, account_id, |op| match op {
        PendingOp::Move { items, .. } | PendingOp::Expunge { items } => {
            on_their_way.extend(items.iter().map(|i| i.message_id));
        }
        PendingOp::Labels { message_ids, .. } => on_their_way.extend(message_ids),
        _ => {}
    })?;
    let unnamed: Vec<(i64, i64)> = tx
        .prepare_cached(if by_label {
            // The labels of a message count when All Mail, Trash or Spam has it.
            "SELECT mf.folder_id, mf.message_id FROM messages m JOIN message_folders mf ON mf.message_id = m.id
             WHERE m.account_id = ? AND NOT EXISTS
               (SELECT 1 FROM message_folders at WHERE at.message_id = m.id AND at.uid IS NOT NULL)"
        } else {
            "SELECT mf.folder_id, mf.message_id FROM folders f JOIN message_folders mf ON mf.folder_id = f.id
             WHERE f.account_id = ? AND mf.uid IS NULL"
        })?
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter(|row| !matches!(row, Ok((_, message)) if on_their_way.contains(message)))
        .take(ROWS)
        .collect::<rusqlite::Result<_>>()?;
    let mut threads = BTreeSet::new();
    for (folder, message) in &unnamed {
        threads.extend(mail::remove_from_folder(tx, *folder, *message)?);
    }
    Ok((unnamed.len(), Touched::refresh(tx, threads)?))
}

fn folder_upserts(
    entries: &[envelope_imap::ListEntry],
    gmail: bool,
    by_label: bool,
) -> Vec<FolderUpsert> {
    let mut used_roles: HashSet<FolderRole> = HashSet::new();
    let mut out = Vec::new();
    // Special-use attributes take precedence over name heuristics.
    let mut sorted: Vec<&envelope_imap::ListEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| (e.special_use().is_none(), e.name.len()));
    for e in sorted {
        let role = if e.name.eq_ignore_ascii_case("INBOX") {
            Some(FolderRole::Inbox)
        } else {
            match e.special_use() {
                Some("\\Sent") => Some(FolderRole::Sent),
                Some("\\Drafts") => Some(FolderRole::Drafts),
                Some("\\Trash") => Some(FolderRole::Trash),
                Some("\\Junk") => Some(FolderRole::Junk),
                Some("\\Archive") => Some(FolderRole::Archive),
                Some("\\All") => Some(FolderRole::All),
                Some("\\Flagged") if gmail => Some(FolderRole::Starred),
                _ if gmail && e.has_attr("\\Important") => Some(FolderRole::Important),
                // What is archived has its own folder where All Mail is not.
                _ if gmail => {
                    role_by_name(&e.name).filter(|r| !by_label && *r == FolderRole::Archive)
                }
                _ => role_by_name(&e.name),
            }
        };
        // Mail is starred or important wherever it is: as folders of their own
        // these would only have it twice.
        if gmail && !by_label && matches!(role, Some(FolderRole::Starred | FolderRole::Important)) {
            continue;
        }
        let role = role.filter(|r| used_roles.insert(*r));
        let delim = e.delimiter.clone();
        let (parent, name) = match &delim {
            Some(d) if !d.is_empty() && e.name.contains(d.as_str()) => {
                let (p, n) = e.name.rsplit_once(d.as_str()).unwrap_or(("", &e.name));
                (Some(p.to_string()), n.to_string())
            }
            _ => (None, e.name.clone()),
        };
        // Gmail's "[Gmail]" container is not a real folder.
        let parent = parent
            .filter(|p| !(gmail && p.starts_with("[Gmail]") || p.starts_with("[Google Mail]")));
        let selectable = e.is_selectable();
        if gmail && !selectable && (e.name == "[Gmail]" || e.name == "[Google Mail]") {
            continue;
        }
        let kind = if by_label && role.is_none() {
            "label"
        } else {
            "folder"
        };
        let display_name = match role {
            Some(FolderRole::Inbox) => "Inbox".to_string(),
            _ => name,
        };
        out.push(FolderUpsert {
            remote_id: e.name.clone(),
            name: display_name,
            path: e.name.clone(),
            parent_remote_id: parent,
            role,
            kind: kind.into(),
            delimiter: delim,
            selectable,
            sort_order: folder_priority(role) as i64,
            color: None,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Body downloads (shared by the sync worker and interactive fetches)

struct BodyTarget {
    message_id: i64,
    folder: String,
    uid: u32,
    size: u32,
    structure: Option<BodyPart>,
}

/// How many of these messages to fetch at once: up to 20 of up to 32 MB
/// together. Signed and encrypted ones come whole, however large.
fn batch_len(targets: &[&BodyTarget]) -> usize {
    let mut size = 0;
    let fitting = targets.iter().take(20).take_while(|t| {
        size += u64::from(t.size);
        size <= 32 * 1024 * 1024
    });
    fitting.count().max(1)
}

/// Fetches and stores the bodies of the given messages. Returns how many succeeded.
///
/// One that is more than a server of ours takes in at once is marked as such.
/// It must not keep the others from coming, or stop the mailbox for good.
pub(crate) async fn fetch_bodies(
    engine: &Engine,
    account: &AccountRow,
    client: &mut Client,
    message_ids: &[i64],
) -> Result<usize> {
    let locations = engine.db.read(|c| mail::locations(c, message_ids))?;
    let mut targets: Vec<BodyTarget> = Vec::new();
    let mut seen = HashSet::new();
    // Prefer non-trash locations.
    let mut locations = locations;
    locations.sort_by_key(|l| matches!(l.role, Some(FolderRole::Trash | FolderRole::Junk)));
    for l in locations {
        let Some(uid) = l.uid else { continue };
        if !seen.insert(l.message_id) {
            continue;
        }
        let (structure, size) = engine
            .db
            .read(|c| mail::message_structure(c, l.message_id))?;
        targets.push(BodyTarget {
            message_id: l.message_id,
            folder: l.folder_remote,
            uid,
            size: size as u32,
            structure: structure.and_then(|s| serde_json::from_str(&s).ok()),
        });
    }
    let mut by_folder: HashMap<String, Vec<BodyTarget>> = HashMap::new();
    for t in targets {
        by_folder.entry(t.folder.clone()).or_default().push(t);
    }
    let mut done = 0;
    let most = envelope_net::answer_limit();
    // One after the other, once a server sent more than it had said.
    let mut wary = false;
    for (folder, targets) in by_folder {
        // See `fetch_one`.
        let mut fresh = client.selected() != Some(folder.as_str());
        if fresh {
            client.select(&folder, None).await?;
        }
        let (small, large): (Vec<&BodyTarget>, Vec<&BodyTarget>) = targets.iter().partition(|t| {
            t.size <= FULL_BODY_LIMIT || t.structure.as_ref().is_none_or(mime::has_protection)
        });
        // Small messages: whole message in batches.
        let mut rest = small.as_slice();
        while !rest.is_empty() {
            let (chunk, later) = rest.split_at(if wary { 1 } else { batch_len(rest) });
            if chunk[0].size as usize >= most {
                engine
                    .db
                    .write(|tx| mail::mark_too_large(tx, chunk[0].message_id))?;
                rest = later;
                continue;
            }
            let uids: Vec<u32> = chunk.iter().map(|t| t.uid).collect();
            let set = envelope_imap::uid_set_string(&uids);
            let mut items = match client.uid_fetch(&set, "UID BODY.PEEK[]").await {
                Err(envelope_imap::Error::TooLarge) => {
                    if let [one] = chunk {
                        engine
                            .db
                            .write(|tx| mail::mark_too_large(tx, one.message_id))?;
                        rest = later;
                    }
                    wary = true;
                    reconnect(engine, account, client, &folder).await?;
                    fresh = true;
                    continue;
                }
                items => items?,
            };
            let mut results = Vec::new();
            for t in chunk {
                let raw = items
                    .iter_mut()
                    .find(|i| i.uid == Some(t.uid))
                    .and_then(|i| i.body.take());
                results.push((t.message_id, t.structure.clone(), raw));
            }
            if !fresh && results.iter().any(|(_, _, raw)| raw.is_none()) {
                client.select(&folder, None).await?;
                fresh = true;
                continue;
            }
            rest = later;
            done += store_full_bodies(engine, results).await?;
        }
        // Large messages: only the displayable parts.
        for t in large {
            let Some(structure) = &t.structure else {
                continue;
            };
            let plan = mime::body_plan(structure);
            let mut sections = Vec::new();
            let mut size = 0;
            for p in [plan.html, plan.text, plan.calendar].into_iter().flatten() {
                sections.push(format!("BODY.PEEK[{}]", p.part_id));
                size += p.size as usize;
            }
            if size >= most {
                engine
                    .db
                    .write(|tx| mail::mark_too_large(tx, t.message_id))?;
                continue;
            }
            if sections.is_empty() {
                engine
                    .db
                    .write(|tx| mail::store_body(tx, t.message_id, None, Some(""), "", None))?;
                done += 1;
                continue;
            }
            let parts = format!("UID {}", sections.join(" "));
            let this = |i: FetchItem| (i.uid == Some(t.uid)).then_some(i);
            let item = match fetch_one(client, &folder, t.uid, &parts, this).await {
                Err(envelope_imap::Error::TooLarge) => {
                    engine
                        .db
                        .write(|tx| mail::mark_too_large(tx, t.message_id))?;
                    reconnect(engine, account, client, &folder).await?;
                    continue;
                }
                item => item?,
            };
            let Some(item) = item else {
                continue;
            };
            let hosted = engine.is_hosted();
            let read = || texts_of_large(&plan, &item, hosted);
            let (html, text, snippet) = crate::uploads::blocking(read);
            let id = t.message_id;
            engine.db.write(|tx| {
                mail::store_body(tx, id, html.as_deref(), text.as_deref(), &snippet, None)
            })?;
            done += 1;
        }
    }
    Ok(done)
}

/// Fetches something of one message. A connection does not know the mail that
/// came since it opened the folder, so when it finds nothing there it opens the
/// folder again and looks once more.
async fn fetch_one<T>(
    client: &mut Client,
    folder: &str,
    uid: u32,
    items: &str,
    take: impl Fn(FetchItem) -> Option<T>,
) -> envelope_imap::Result<Option<T>> {
    let mut fresh = client.selected() != Some(folder);
    loop {
        if fresh {
            client.select(folder, None).await?;
        }
        let answer = client.uid_fetch(&uid.to_string(), items).await?;
        let found = answer.into_iter().find_map(&take);
        if found.is_some() || fresh {
            return Ok(found);
        }
        fresh = true;
    }
}

/// The HTML, the text and the first words of a large message, from the parts of
/// it that were fetched. Reading one makes copies that can be longer than what
/// was sent, and a server keeps the beginning only: it reads no more than that.
fn texts_of_large(
    plan: &mime::BodyPlan<'_>,
    item: &FetchItem,
    hosted: bool,
) -> (Option<String>, Option<String>, String) {
    let most = if hosted { mime::MAX_SENT } else { usize::MAX };
    let read = |part: Option<&BodyPart>| {
        let part = part?;
        let sent = item.section(&part.part_id)?;
        let sent = &sent[..sent.len().min(most)];
        Some(mime::decode_text_part(sent, part))
    };
    let (mut html, mut text) = (read(plan.html), read(plan.text));
    if text.is_none()
        && let Some(h) = &html
    {
        text = Some(mime::html_to_text(h));
    }
    if hosted {
        mime::shorten_body(&mut html, &mut text);
    }
    let snippet = mime::make_snippet(text.as_deref().unwrap_or(""));
    (html, text, snippet)
}

/// Leaves a connection with an answer nobody reads to its end for a new one.
async fn reconnect(
    engine: &Engine,
    account: &AccountRow,
    client: &mut Client,
    folder: &str,
) -> Result<()> {
    *client = connect(engine, account).await?;
    client.select(folder, None).await?;
    Ok(())
}

async fn store_full_bodies(
    engine: &Engine,
    results: Vec<(i64, Option<BodyPart>, Option<Vec<u8>>)>,
) -> Result<usize> {
    let hosted = engine.is_hosted();
    let (n, encrypted) = engine
        .db
        .write_async(move |tx| {
            let mut n = 0;
            let mut encrypted = Vec::new();
            for (id, structure, raw) in results {
                let parsed = raw
                    .as_deref()
                    .and_then(|r| mime::parse_full(r).map(|p| (r, p)));
                match parsed {
                    Some((raw, (meta, mut body))) => {
                        let pgp = crate::crypto::on_source(tx, id, raw, &meta, &mut body)?;
                        if pgp.is_some_and(|k| k.is_encrypted()) {
                            encrypted.push(id);
                        }
                        // Attachments with IMAP part ids came from BODYSTRUCTURE
                        // already, and their sizes are known now (an encrypted
                        // message's are only known after decryption).
                        let atts = if pgp.is_some_and(|k| k.is_encrypted()) {
                            Some(&[][..])
                        } else if let Some(structure) = &structure {
                            let sizes = mime::measure(raw, structure);
                            mail::set_attachment_sizes(tx, id, &sizes)?;
                            None
                        } else {
                            Some(body.attachments.as_slice())
                        };
                        if hosted {
                            mime::shorten_body(&mut body.html, &mut body.text);
                        }
                        mail::store_body(
                            tx,
                            id,
                            body.html.as_deref(),
                            body.text.as_deref(),
                            &body.snippet,
                            atts,
                        )?;
                        n += 1;
                    }
                    None => mail::mark_body_failed(tx, id)?,
                }
            }
            Ok((n, encrypted))
        })
        .await?;
    engine.decrypt_later(encrypted);
    Ok(n)
}

/// Downloads an attachment part.
pub(crate) async fn fetch_part(
    client: &mut Client,
    folder: &str,
    uid: u32,
    part_id: &str,
    encoding: &str,
) -> Result<Vec<u8>> {
    if let Some(index) = part_id.strip_prefix("mp:") {
        let raw = fetch_raw(client, folder, uid).await?;
        return mime::extract_part(&raw, &format!("mp:{index}"))
            .ok_or_else(|| Error::NotFound("attachment".into()));
    }
    let part = format!("UID BODY.PEEK[{part_id}]");
    let raw = fetch_one(client, folder, uid, &part, |i| {
        i.section(part_id).map(<[u8]>::to_vec)
    })
    .await?
    .ok_or_else(|| Error::NotFound("attachment".into()))?;
    Ok(mime::decode_binary(&raw, encoding))
}

/// Downloads the raw message (view source / export).
pub(crate) async fn fetch_raw(client: &mut Client, folder: &str, uid: u32) -> Result<Vec<u8>> {
    fetch_one(client, folder, uid, "UID BODY.PEEK[]", |i| i.body)
        .await?
        .ok_or_else(|| Error::NotFound("message".into()))
}

#[cfg(test)]
mod tests;
