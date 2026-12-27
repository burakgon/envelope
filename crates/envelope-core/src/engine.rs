//! The engine: owns storage, account workers and background schedulers, and
//! exposes the operations the UI calls.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use parking_lot::Mutex;
use serde_json::value::RawValue;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::Instrument;

use crate::db::mail::{self, AccountRow};
use crate::db::{Db, DbOptions};
use crate::error::{Error, Result};
use crate::model::*;
use crate::oauth::TokenManager;
use crate::secrets::{self, Secrets, SecretsKey};
use crate::shared::SharedMailbox;
use crate::sync::dav;

/// Receives engine events (implemented by the UI shell).
pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: EngineEvent);
}

/// How an engine is set up: on a server for somebody elsewhere (see
/// docs/CLOUD.md), or to try things out with.
#[derive(Debug, Clone)]
pub struct Options {
    pub paths: Paths,
    pub db: DbOptions,
    /// Seals passwords, tokens and private keys.
    pub secrets: SecretsKey,
    /// Runs on a server, for somebody elsewhere: files outside its own are
    /// out of reach, and nothing is looked for on this computer. Where the
    /// process may connect to has to be said first ([`crate::set_reach`]).
    pub hosted: bool,
    /// The person's time zone until [`Engine::set_time_zone`] says otherwise;
    /// the computer's when unset.
    pub time_zone: Option<chrono_tz::Tz>,
}

impl Options {
    /// An engine for tests, examples and measurements: on the computer of
    /// whoever tries it, with nothing encrypted that they could not read. The
    /// key of its secrets is this one.
    pub fn local(paths: Paths) -> Options {
        Options {
            paths,
            db: DbOptions::default(),
            secrets: SecretsKey::new([0; 32]),
            hosted: false,
            time_zone: None,
        }
    }
}

/// Knows when what was written to the mailbox has arrived where it outlives
/// this machine: on a server, in the store that the database is copied to.
///
/// What cannot be taken back waits for it. A message is only handed to a mail
/// server once it is known there that this is about to happen, and stopping
/// one is only confirmed once it is known there that it was stopped. Whoever
/// opens a copy of the mailbox then never sends either.
#[derive(Clone)]
pub struct Durable(Arc<dyn Fn() -> BoxFuture<'static, Result<()>> + Send + Sync>);

impl Durable {
    /// `stored` resolves once everything committed before it was called is
    /// stored. With an error nobody knows. It is never called from within a
    /// write.
    pub fn new<F, S>(stored: F) -> Durable
    where
        F: Fn() -> S + Send + Sync + 'static,
        S: Future<Output = Result<()>> + Send + 'static,
    {
        Durable(Arc::new(move || Box::pin(stored())))
    }
}

impl std::fmt::Debug for Durable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Durable")
    }
}

/// Where Envelope keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Database and persistent data.
    pub data: PathBuf,
    /// Downloaded attachments and other disposable files.
    pub cache: PathBuf,
}

/// When an account had all that its server has, the last time it was known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InStep {
    /// The end of the last look at the server, in milliseconds. Not kept over
    /// a restart.
    pub at: i64,
    /// The server says at once when something is new, and has not since then.
    pub told: bool,
    /// How long it is until Envelope looks again by itself, as long as nothing
    /// goes wrong. Known once it waits for that.
    pub again: Option<Duration>,
}

pub(crate) struct Worker {
    pub wake: Arc<Notify>,
    pub stop: CancellationToken,
}

pub type ImapSlot = Arc<tokio::sync::Mutex<Option<envelope_imap::Client>>>;

pub struct Inner {
    pub db: Db,
    pub secrets: Arc<Secrets>,
    pub tokens: TokenManager,
    pub paths: Paths,
    /// Runs on a server, for somebody elsewhere ([`Options::hosted`]).
    pub(crate) hosted: bool,
    /// The person's time zone, when it is not the computer's.
    pub(crate) time_zone: Mutex<Option<chrono_tz::Tz>>,
    /// The languages the person reads ([`Engine::languages`]).
    languages: Mutex<Vec<String>>,
    events: Box<dyn EventSink>,
    pub(crate) workers: Mutex<HashMap<i64, Worker>>,
    sync_states: Mutex<HashMap<i64, SyncState>>,
    /// Sync attempts in a row that failed, per account.
    sync_failures: Mutex<HashMap<i64, u32>>,
    in_step: Mutex<HashMap<i64, InStep>>,
    /// Connections used for user-initiated fetches (bodies, attachments).
    pub(crate) interactive: Mutex<HashMap<i64, ImapSlot>>,
    pub(crate) breaks: crate::sync::Breaks,
    /// When the person last looked at Envelope ([`Engine::seen`]).
    seen: tokio::sync::watch::Sender<Option<Instant>>,
    /// Per account: held while the folder list is read from the server or
    /// changed by the user, so neither undoes the other.
    folder_locks: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// Accounts whose folders changed here: their worker lists them again.
    folders_dirty: Mutex<std::collections::HashSet<i64>>,
    pub(crate) outbox_wake: Notify,
    /// Messages in the outbox may have been sent: it wants to know what
    /// arrives in Sent.
    pub(crate) outbox_checks: AtomicBool,
    /// Drafts of messages that were stopped, by their id in the outbox, until
    /// that is stored ([`Engine::stop_send`]).
    pub(crate) stopped: Mutex<HashMap<i64, Option<i64>>>,
    durable: Option<Durable>,
    pub(crate) calendar_wake: Notify,
    /// Wakes the contacts sync (local edits, account changes, manual sync).
    pub(crate) contacts_wake: Notify,
    /// Wakes the contact photo worker.
    pub(crate) photos_wake: Notify,
    /// Wakes the task sync (local edits, account changes, manual sync).
    pub(crate) tasks_wake: Notify,
    /// OpenPGP session state: unlocked passphrases, decrypted messages.
    pub(crate) crypto: crate::crypto::Session,
    /// One piece of long work at a time for each person ([`Engine::heavy`]).
    pub(crate) turn: tokio::sync::Mutex<()>,
    /// Held while a large file or message is in memory ([`Engine::large`]).
    pub(crate) large: tokio::sync::Mutex<()>,
    /// Folders being exported to files: cancelling one stops its export.
    pub(crate) exports: Mutex<HashMap<i64, CancellationToken>>,
    /// Exchange: connections, and what is known about the servers.
    pub(crate) ews: crate::sync::ews::Shared,
    /// Up to when reminders were looked for (unix ms).
    pub(crate) reminded: Mutex<i64>,
    /// Hosted: calendars changed, the next reminder may be another one.
    pub(crate) reminders_wake: Notify,
    /// Hosted: tasks changed, the next one due may be another one.
    pub(crate) due_wake: Notify,
    /// Hosted: mail changed, and with it snoozes and follow-ups.
    pub(crate) chores_wake: Notify,
    /// Hosted: the cache grew, files may have to go.
    pub(crate) tidy_wake: Notify,
    /// Bytes added to the cache since files were last deleted.
    pub(crate) cache_added: AtomicU64,
    pub(crate) shutdown: CancellationToken,
    /// Everything the engine started; [`Engine::close`] waits for it.
    background: TaskTracker,
    /// Drops what is still at work when [`Engine::close`] has waited enough.
    abandon: CancellationToken,
    /// The same for the outbox, which gets longer.
    sending: TaskTracker,
    abandon_sending: CancellationToken,
    /// Whose connections this engine makes: a mailbox has its share of the
    /// room for what other servers answer.
    owner: envelope_net::Owner,
    /// Where this engine was started: what its tasks write into the log says
    /// so. On a server that is whose mailbox it is.
    span: tracing::Span,
    /// Tests: Microsoft Graph at this address (a mock server), with a fixed token.
    #[cfg(test)]
    pub(crate) api_base: Mutex<Option<String>>,
}

/// Where the database keeps the person's time zone.
const TIME_ZONE_KEY: &str = "timeZone";
/// Where it keeps the languages the person reads.
const LANGUAGES_KEY: &str = "languages";
/// Where it keeps the time zone events without one of their own were placed
/// in ([`Engine::apply_time_zone`]).
const EVENTS_ZONE_KEY: &str = "calendar.timeZone";

/// How much the settings of one person may take on a server, all together.
/// Templates with pictures are the largest.
const SETTINGS_SIZE: usize = 16 << 20;

/// For so long it holds that the person looks at Envelope ([`Engine::seen`]).
const LOOKS: Duration = Duration::from_secs(150);

/// How long [`Engine::close`] lets work under way come to its end (a token
/// being renewed) before it is dropped.
const CLOSE_PATIENCE: Duration = Duration::from_secs(4);
/// How long it lets a message come to its end that is being handed to a
/// server: cut off, nobody would know whether it went out.
const SEND_PATIENCE: Duration = Duration::from_secs(20);
/// How long to wait for the store ([`Durable`]) before something that cannot
/// be taken back. It answers in a moment, or it is out of reach.
pub(crate) const STORE_PATIENCE: Duration = Duration::from_secs(10);
/// How long it then waits for that, and for the database.
const CLOSE_LIMIT: Duration = Duration::from_secs(3);

/// Time between two accounts of a server's engines that connect at its
/// start: it opens hundreds of mailboxes at once.
const START_GAP: Duration = Duration::from_millis(20);
/// Rounds of syncing (calendars, contacts, tasks) of a server's engines that
/// run at once.
const ROUNDS: usize = 48;
/// A round that takes longer (a slow server) no longer keeps others waiting.
const ROUND_LIMIT: Duration = Duration::from_secs(20);

/// Cheaply cloneable engine handle.
#[derive(Clone)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
    /// See [`Engine::mail_later`].
    mail_later: Option<Arc<MailLater>>,
}

/// Mail of the calendar that waits before it goes out.
struct MailLater {
    delay: Duration,
    /// Ids in the outbox.
    queued: Mutex<Vec<i64>>,
    /// See [`Engine::told_by_server`].
    by_server: AtomicBool,
}

impl std::ops::Deref for Engine {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl Engine {
    /// [`Engine::start_with`] to try things out ([`Options::local`]).
    pub fn start(paths: Paths, events: impl EventSink) -> Result<Engine> {
        Engine::start_with(Options::local(paths), events)
    }

    /// Opens storage as `options` say and starts background work for all
    /// enabled accounts.
    pub fn start_with(options: Options, events: impl EventSink) -> Result<Engine> {
        Engine::open(options, None, events)
    }

    /// [`Engine::start_with`] for a mailbox that may be opened somewhere else
    /// next, from a copy: `durable` knows what that has. It is not asked
    /// before this returns.
    pub fn start_durable(
        options: Options,
        durable: Durable,
        events: impl EventSink,
    ) -> Result<Engine> {
        Engine::open(options, Some(durable), events)
    }

    fn open(options: Options, durable: Option<Durable>, events: impl EventSink) -> Result<Engine> {
        let Options {
            paths,
            db: db_options,
            secrets,
            hosted,
            time_zone,
        } = options;
        // A server that forgot to say it would connect strangers to whatever
        // runs beside it, and nobody would notice.
        if hosted && !envelope_net::reach_is_set() {
            return Err(Error::Invalid(
                "a server has to say where it may connect to (set_reach) before engines start"
                    .into(),
            ));
        }
        std::fs::create_dir_all(&paths.data)?;
        std::fs::create_dir_all(&paths.cache)?;
        // One person's files: not for other users of the server.
        #[cfg(unix)]
        if hosted {
            use std::os::unix::fs::PermissionsExt;
            for dir in [&paths.data, &paths.cache] {
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        // Attachments of encrypted messages opened in an earlier session.
        let _ = std::fs::remove_dir_all(paths.cache.join("decrypted"));
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let db = Db::open_with(&paths.data.join("envelope.db"), &db_options)?;
        let secrets = Arc::new(Secrets::new(db.clone(), &secrets));
        let kept: Option<String> = db.read(|c| crate::db::misc::kv_get(c, TIME_ZONE_KEY))?;
        let time_zone = kept.and_then(|name| name.parse().ok()).or(time_zone);
        let languages: Option<Vec<String>> =
            db.read(|c| crate::db::misc::kv_get(c, LANGUAGES_KEY))?;
        let engine = Engine {
            inner: Arc::new(Inner {
                db,
                tokens: TokenManager::new(secrets.clone()),
                secrets,
                paths,
                hosted,
                time_zone: Mutex::new(time_zone),
                languages: Mutex::new(languages.unwrap_or_default()),
                events: Box::new(events),
                workers: Mutex::new(HashMap::new()),
                sync_states: Mutex::new(HashMap::new()),
                sync_failures: Mutex::new(HashMap::new()),
                in_step: Mutex::new(HashMap::new()),
                interactive: Mutex::new(HashMap::new()),
                breaks: Default::default(),
                seen: Default::default(),
                folder_locks: Mutex::new(HashMap::new()),
                folders_dirty: Mutex::new(Default::default()),
                outbox_wake: Notify::new(),
                outbox_checks: AtomicBool::new(false),
                stopped: Mutex::new(HashMap::new()),
                durable,
                calendar_wake: Notify::new(),
                contacts_wake: Notify::new(),
                photos_wake: Notify::new(),
                tasks_wake: Notify::new(),
                crypto: crate::crypto::Session::default(),
                turn: tokio::sync::Mutex::default(),
                large: tokio::sync::Mutex::default(),
                exports: Mutex::new(HashMap::new()),
                ews: Default::default(),
                reminded: Mutex::new(crate::db::now_ms()),
                reminders_wake: Notify::new(),
                due_wake: Notify::new(),
                chores_wake: Notify::new(),
                tidy_wake: Notify::new(),
                cache_added: AtomicU64::new(0),
                shutdown: CancellationToken::new(),
                background: TaskTracker::new(),
                abandon: CancellationToken::new(),
                sending: TaskTracker::new(),
                abandon_sending: CancellationToken::new(),
                owner: envelope_net::Owner::new(),
                span: tracing::Span::current(),
                #[cfg(test)]
                api_base: Mutex::new(None),
            }),
            mail_later: None,
        };
        if engine.hosted {
            engine.resume_reminders()?;
            engine.apply_time_zone()?;
            crate::uploads::spawn(&engine);
        }
        for account in engine.db.read(mail::list_accounts)? {
            engine.breaks.resume(account.id, &account.state);
            if account.enabled {
                engine.start_worker_at(account.id, engine.next_start());
            }
        }
        crate::sync::outbox::spawn_scheduler(engine.clone());
        crate::sync::calendar::spawn_scheduler(engine.clone());
        crate::sync::contacts::spawn_scheduler(engine.clone());
        crate::sync::tasks::spawn_scheduler(engine.clone());
        crate::sync::spawn_housekeeping(engine.clone());
        Ok(engine)
    }

    /// This engine, for someone whose changes to calendars may have to be
    /// taken back: the mail that they cause (invitations, answers,
    /// cancellations) waits for `delay` in the outbox, where
    /// [`Engine::stop_send`] stops it. Google and Microsoft mail their guests
    /// themselves, at once.
    pub fn mail_later(&self, delay: Duration) -> Engine {
        Engine {
            inner: self.inner.clone(),
            mail_later: Some(Arc::new(MailLater {
                delay,
                queued: Mutex::default(),
                by_server: AtomicBool::new(false),
            })),
        }
    }

    /// The mail that this handle of [`Engine::mail_later`] has put into the
    /// outbox, by id.
    pub fn mail_queued(&self) -> Vec<i64> {
        let later = self.mail_later.as_ref();
        later.map(|m| m.queued.lock().clone()).unwrap_or_default()
    }

    /// Whether the server of a CalDAV calendar has told people itself, at
    /// once, about what this handle of [`Engine::mail_later`] did.
    pub fn told_by_server(&self) -> bool {
        let later = self.mail_later.as_ref();
        later.is_some_and(|later| later.by_server.load(Ordering::Relaxed))
    }

    /// The server of a calendar tells people about what this handle did.
    pub(crate) fn server_told(&self) {
        if let Some(later) = &self.mail_later {
            later.by_server.store(true, Ordering::Relaxed);
        }
    }

    /// How long mail that the calendar sends for this handle waits.
    pub(crate) fn mail_delay(&self) -> Duration {
        self.mail_later
            .as_ref()
            .map_or(Duration::ZERO, |later| later.delay)
    }

    /// The calendar has put a mail into the outbox for this handle.
    pub(crate) fn mail_was_queued(&self, outbox_id: i64) {
        if let Some(later) = &self.mail_later {
            later.queued.lock().push(outbox_id);
        }
    }

    /// Whether the engine runs on a server, for somebody elsewhere.
    pub fn is_hosted(&self) -> bool {
        self.hosted
    }

    /// The person's time zone.
    pub fn time_zone(&self) -> chrono_tz::Tz {
        self.time_zone
            .lock()
            .unwrap_or_else(crate::calendar::system_time_zone)
    }

    /// The person is in this time zone now (the device used last says so).
    /// All-day events, times without a zone, reminders and what is due today
    /// follow.
    pub fn set_time_zone(&self, tz: chrono_tz::Tz) -> Result<()> {
        if *self.time_zone.lock() == Some(tz) {
            return Ok(());
        }
        self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            crate::db::misc::kv_set(tx, TIME_ZONE_KEY, &tz.name())?;
            // Still in the write: of two changes at once, the last one counts
            // here as well.
            *self.time_zone.lock() = Some(tz);
            Ok(())
        })?;
        self.apply_time_zone()
    }

    /// The languages the person reads, the one they like best first: tags such
    /// as `pt-BR`. None are known until a device has said so.
    pub fn languages(&self) -> Vec<String> {
        self.languages.lock().clone()
    }

    /// The device used last is set to these languages. What is written for the
    /// person goes by them where their settings say "System".
    pub fn set_languages(&self, languages: Vec<String>) -> Result<()> {
        if *self.languages.lock() == languages {
            return Ok(());
        }
        self.db.write(|tx| {
            crate::db::use_reserve(tx)?;
            crate::db::misc::kv_set(tx, LANGUAGES_KEY, &languages)?;
            *self.languages.lock() = languages;
            Ok(())
        })
    }

    /// Places events that have no time zone of their own (all-day ones, and
    /// times as clocks show them) and the days of tasks in the person's zone,
    /// if they are in another one. Reminders are then looked for again.
    fn apply_time_zone(&self) -> Result<()> {
        let moved = crate::uploads::blocking(|| {
            self.db.write(|tx| {
                // The zone of this moment: two changes may cross.
                let tz = self.time_zone();
                let placed: Option<String> = crate::db::misc::kv_get(tx, EVENTS_ZONE_KEY)?;
                if placed.as_deref() == Some(tz.name()) {
                    return Ok(None);
                }
                // A full mailbox has to open as well.
                crate::db::use_reserve(tx)?;
                let moved = crate::calendar::place_events(tx, tz)?;
                crate::db::misc::kv_set(tx, EVENTS_ZONE_KEY, &tz.name())?;
                // What is shown was worked out in the other zone, moved or not.
                Ok(Some(moved).filter(|m| placed.is_some() || !m.is_empty()))
            })
        })?;
        if let Some(calendar_ids) = moved {
            self.emit(EngineEvent::CalendarChanged { calendar_ids });
        }
        self.follow_time_zone()?;
        self.reminders_wake.notify_one();
        self.due_wake.notify_one();
        Ok(())
    }

    /// Starts a task of this engine: [`Engine::close`] waits for it, and none
    /// starts after that.
    pub(crate) fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) -> JoinHandle<()> {
        self.spawn_in(&self.background, &self.abandon, task)
    }

    /// Starts a task that hands messages to servers. Once the engine closes it
    /// must not begin with another one.
    pub(crate) fn spawn_sending(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.spawn_in(&self.sending, &self.abandon_sending, task);
    }

    fn spawn_in(
        &self,
        tasks: &TaskTracker,
        abandon: &CancellationToken,
        task: impl Future<Output = ()> + Send + 'static,
    ) -> JoinHandle<()> {
        if self.shutdown.is_cancelled() {
            return tokio::spawn(async {});
        }
        let abandon = abandon.clone();
        tasks.spawn(self.own(async move {
            tokio::select! {
                biased;
                _ = abandon.cancelled() => {}
                _ = task => {}
            }
        }))
    }

    /// Ends everything that runs in the background, and leaves the database
    /// open: for tests that do each round themselves.
    #[cfg(test)]
    pub(crate) async fn end_background(&self) {
        self.abandon.cancel();
        self.shutdown.cancel();
        self.background.close();
        self.background.wait().await;
    }

    /// Runs `task` for this mailbox: whoever calls the engine from a task of
    /// their own does so in here. What other servers answer then takes of the
    /// mailbox's share of the memory that a server has for it.
    pub fn own<F: Future>(&self, task: F) -> impl Future<Output = F::Output> + use<F> {
        self.owner.clone().run(task).instrument(self.span.clone())
    }

    /// Waits until everything written so far is stored where it outlives this
    /// machine ([`Durable`]); on a computer that is its disk, and done.
    pub(crate) async fn stored(&self, patience: Duration) -> Result<()> {
        let Some(Durable(stored)) = &self.durable else {
            return Ok(());
        };
        match tokio::time::timeout(patience, stored()).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                tracing::warn!("a mailbox is not stored: {e}");
                Err(e)
            }
            Err(_) => {
                tracing::warn!("a mailbox is not stored: the store does not answer");
                Err(Error::Network("the store does not answer".into()))
            }
        }
    }

    /// Lets a burst of changes settle, unless the engine is closing.
    pub(crate) async fn settle(&self, time: Duration) {
        tokio::select! {
            _ = self.shutdown.cancelled() => {}
            _ = tokio::time::sleep(time) => {}
        }
    }

    /// How long a loop that pulls from servers waits until the next time: a
    /// hosted engine without accounts rests until one is added.
    pub(crate) fn pull_interval(&self, usual: Duration) -> Duration {
        let any = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS (SELECT 1 FROM accounts WHERE enabled = 1)",
                [],
                |r| r.get::<_, bool>(0),
            )?)
        });
        if self.hosted && matches!(any, Ok(false)) {
            crate::sync::RESTING
        } else {
            usual
        }
    }

    /// When the next account of an engine that starts may connect.
    fn next_start(&self) -> Option<tokio::time::Instant> {
        static NEXT: Mutex<Option<tokio::time::Instant>> = Mutex::new(None);
        if !self.hosted {
            return None;
        }
        let now = tokio::time::Instant::now();
        let mut next = NEXT.lock();
        let at = next.map_or(now, |t| t.max(now));
        *next = Some(at + START_GAP);
        Some(at)
    }

    /// Runs a round of syncing. On a server only so many run at once, of all
    /// its engines. A round needs tens of kilobytes; in a box it has them only
    /// while it runs, and not while the loop that started it rests.
    pub(crate) async fn round<T>(&self, mut work: Pin<Box<impl Future<Output = T>>>) -> T {
        static RUNNING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(ROUNDS);
        if !self.hosted {
            return work.await;
        }
        let turn = RUNNING.acquire().await;
        match tokio::time::timeout(ROUND_LIMIT, &mut work).await {
            Ok(done) => done,
            Err(_) => {
                drop(turn);
                work.await
            }
        }
    }

    /// Stops all background work, and returns once it has ended (or was
    /// dropped, after a few seconds): nothing touches the database after.
    /// What still asks for something gets [`Error::Closed`]; only
    /// [`Db::with_writer`] goes on working, to copy what was written last.
    ///
    /// A message that is being handed to a server gets longer, 20 seconds in
    /// all; no other one leaves any more.
    pub async fn close(&self) {
        let sent_by = tokio::time::Instant::now() + SEND_PATIENCE;
        self.shutdown();
        for export in self.exports.lock().values() {
            export.cancel();
        }
        self.background.close();
        self.sending.close();
        if tokio::time::timeout(CLOSE_PATIENCE, self.background.wait())
            .await
            .is_err()
        {
            tracing::warn!("background work is dropped: it did not end in time");
            self.abandon.cancel();
            let _ = tokio::time::timeout(CLOSE_LIMIT, self.background.wait()).await;
        }
        if tokio::time::timeout_at(sent_by, self.sending.wait())
            .await
            .is_err()
        {
            tracing::warn!("a message is cut off while it is being sent");
            self.abandon_sending.cancel();
            let _ = tokio::time::timeout(CLOSE_LIMIT, self.sending.wait()).await;
        }
        let engine = self.clone();
        let closed = tokio::task::spawn_blocking(move || {
            if engine.hosted
                && let Err(e) = engine.keep_reminded()
            {
                tracing::debug!("reminders: {e}");
            }
            engine.db.close();
        });
        if tokio::time::timeout(CLOSE_LIMIT, closed).await.is_err() {
            tracing::warn!("the database is still being used by what was asked for before");
        }
        // Connections, passphrases and decrypted mail.
        self.interactive.lock().clear();
        self.ews.clear();
        self.crypto_lock();
    }

    /// Stops all background work.
    pub fn shutdown(&self) {
        self.shutdown.cancel();
        for (_, w) in self.workers.lock().drain() {
            w.stop.cancel();
        }
    }

    pub fn emit(&self, event: EngineEvent) {
        // What a hosted engine sleeps for may come sooner now.
        match &event {
            EngineEvent::CalendarChanged { .. } => self.reminders_wake.notify_one(),
            EngineEvent::TasksChanged { .. } => self.due_wake.notify_one(),
            EngineEvent::MailChanged { .. } => {
                self.chores_wake.notify_one();
                if self.outbox_checks.load(Ordering::Relaxed) {
                    self.outbox_wake.notify_one();
                }
            }
            EngineEvent::OutboxChanged => self.chores_wake.notify_one(),
            EngineEvent::AccountsChanged => {
                self.reminders_wake.notify_one();
                self.due_wake.notify_one();
                self.chores_wake.notify_one();
            }
            _ => {}
        }
        let event = match event {
            // New mail notifies as its account's settings say.
            EngineEvent::NewMail {
                account_id,
                mut threads,
            } => {
                let mode = self
                    .account_row(account_id)
                    .map(|a| a.config.notify)
                    .unwrap_or_default();
                match mode {
                    NotifyMode::All => {}
                    // A VIP's mail is people's mail, however it was sorted.
                    NotifyMode::People => threads.retain(|t| {
                        t.category.as_deref().is_none_or(|c| c == "people") || self.sent_by_vip(t)
                    }),
                    NotifyMode::Vips => threads.retain(|t| self.sent_by_vip(t)),
                    NotifyMode::None => threads.clear(),
                }
                if threads.is_empty() {
                    return;
                }
                EngineEvent::NewMail {
                    account_id,
                    threads,
                }
            }
            other => other,
        };
        self.events.emit(event);
    }

    pub(crate) fn set_sync_state(&self, account_id: i64, mut state: SyncState) {
        // That the mailbox is full is said once. It stays until there is something else to say:
        // trying again for what the person changed meanwhile is not.
        let full = Error::Full.to_string();
        let says_full =
            |s: &SyncState| matches!(s, SyncState::Error { message, .. } if *message == full);
        if self
            .sync_states
            .lock()
            .get(&account_id)
            .is_some_and(says_full)
            && (says_full(&state)
                || matches!(state, SyncState::Connecting | SyncState::Syncing { .. }))
        {
            return;
        }
        // Count failed attempts in a row, so the interface can tell a blip
        // from an account that keeps failing.
        match &mut state {
            SyncState::Offline { failures, .. } | SyncState::Error { failures, .. } => {
                let mut counts = self.sync_failures.lock();
                let count = counts.entry(account_id).or_default();
                *count += 1;
                *failures = *count;
            }
            SyncState::Idle | SyncState::Syncing { .. } => {
                // Back after trouble: what could not be sent meanwhile goes now, not at its next try.
                if self.sync_failures.lock().remove(&account_id).is_some() {
                    self.retry_waiting(account_id);
                }
            }
            SyncState::Connecting | SyncState::AuthError { .. } => {}
        }
        if state == SyncState::Idle {
            self.is_in_step(account_id, false);
        }
        let changed = {
            let mut states = self.sync_states.lock();
            let prev = states.insert(account_id, state.clone());
            prev.as_ref() != Some(&state)
        };
        if changed {
            self.emit(EngineEvent::SyncStatus {
                account_id,
                sync: state,
            });
        }
    }

    /// Messages of the account that wait in the outbox for the server go now.
    fn retry_waiting(&self, account_id: i64) {
        let due = self
            .db
            .write(|tx| crate::db::misc::outbox_retry_waiting(tx, account_id, crate::db::now_ms()));
        if matches!(due, Ok(n) if n > 0) {
            self.outbox_wake.notify_one();
        }
    }

    /// The account has all that its server has. `told`: the server says so when
    /// that changes, until [`Engine::is_told_no_more`].
    pub(crate) fn is_in_step(&self, account_id: i64, told: bool) {
        let at = crate::db::now_ms();
        let mut all = self.in_step.lock();
        let again = all.get(&account_id).and_then(|before| before.again);
        all.insert(account_id, InStep { at, told, again });
    }

    /// The account waits, and is looked at again after so long at the latest.
    pub(crate) fn looks_again(&self, account_id: i64, after: Duration) {
        if let Some(step) = self.in_step.lock().get_mut(&account_id) {
            step.again = Some(after);
        }
    }

    pub(crate) fn is_told_no_more(&self, account_id: i64) {
        if let Some(step) = self.in_step.lock().get_mut(&account_id) {
            step.told = false;
        }
    }

    /// When the account was last in step with its server; nothing where it was
    /// not since the engine started.
    pub fn in_step(&self, account_id: i64) -> Option<InStep> {
        self.in_step.lock().get(&account_id).copied()
    }

    pub fn sync_state(&self, account_id: i64) -> SyncState {
        self.sync_states
            .lock()
            .get(&account_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn start_worker(&self, account_id: i64) {
        self.start_worker_at(account_id, None);
    }

    /// Starts the worker of an account, which connects at `at`.
    fn start_worker_at(&self, account_id: i64, at: Option<tokio::time::Instant>) {
        let mut workers = self.workers.lock();
        if workers.contains_key(&account_id) || self.shutdown.is_cancelled() {
            return;
        }
        let worker = Worker {
            wake: Arc::new(Notify::new()),
            stop: self.shutdown.child_token(),
        };
        let engine = self.clone();
        let wake = worker.wake.clone();
        let stop = worker.stop.clone();
        workers.insert(account_id, worker);
        self.spawn(async move {
            if let Some(at) = at {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = wake.notified() => {}
                    _ = tokio::time::sleep_until(at) => {}
                }
            }
            crate::sync::run_account(engine, account_id, wake, stop).await;
        });
    }

    /// Closes the connections opened for what the person asked for (bodies,
    /// attachments), except those in use. The next one asked for connects again.
    pub(crate) fn hang_up(&self) {
        for slot in self.interactive.lock().values() {
            if let Ok(mut connection) = slot.try_lock() {
                connection.take();
            }
        }
    }

    pub(crate) fn stop_worker(&self, account_id: i64) {
        if let Some(w) = self.workers.lock().remove(&account_id) {
            w.stop.cancel();
        }
        self.interactive.lock().remove(&account_id);
        self.in_step.lock().remove(&account_id);
        // Whatever starts again does so with another password or server.
        self.end_break(account_id);
    }

    /// The lock that keeps folder changes and folder listings of an account apart.
    pub(crate) fn folder_lock(&self, account_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        self.folder_locks
            .lock()
            .entry(account_id)
            .or_default()
            .clone()
    }

    /// Asks the account's worker to list its folders again soon.
    pub(crate) fn folders_changed(&self, account_id: i64) {
        self.folders_dirty.lock().insert(account_id);
        self.emit(EngineEvent::FoldersChanged { account_id });
        self.wake(account_id);
    }

    /// Whether the folders of an account changed here since the worker last asked.
    pub(crate) fn take_folders_changed(&self, account_id: i64) -> bool {
        self.folders_dirty.lock().remove(&account_id)
    }

    /// Wakes an account worker (new local changes or a manual refresh).
    /// The person looks at Envelope. To be said again every minute while they do.
    pub fn seen(&self) {
        self.seen.send_replace(Some(Instant::now()));
    }

    /// Waits until the person looks at Envelope; not at all when they do.
    pub async fn somebody_looks(&self) {
        let looks = |at: &Option<Instant>| at.is_some_and(|at| at.elapsed() < LOOKS);
        let _ = self.seen.subscribe().wait_for(looks).await;
    }

    pub fn wake(&self, account_id: i64) {
        if let Some(w) = self.workers.lock().get(&account_id) {
            w.wake.notify_one();
        }
    }

    pub fn sync_now(&self, account_id: Option<i64>) {
        self.calendar_wake.notify_one();
        self.contacts_wake.notify_one();
        self.tasks_wake.notify_one();
        match account_id {
            Some(id) => self.wake(id),
            None => {
                for w in self.workers.lock().values() {
                    w.wake.notify_one();
                }
            }
        }
    }

    // ----- accounts --------------------------------------------------------

    fn account_view(&self, row: AccountRow) -> Account {
        let everything = row.has_everything();
        let has_calendar = everything || row.config.caldav_url.is_some();
        let has_contacts = everything || row.config.carddav_url.is_some();
        Account {
            dav_sign_in: dav::offered(&row).map(str::to_owned),
            dav_refused: dav::is_refused(&row),
            keeps_aliases: crate::sync::graph::keeps_aliases(&row),
            sync: self.sync_state(row.id),
            id: row.id,
            kind: row.kind,
            provider: row.provider,
            email: row.email,
            name: row.name,
            label: row.label,
            color: row.color,
            sort_order: row.sort_order,
            enabled: row.enabled,
            config: row.config,
            has_calendar,
            has_contacts,
        }
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let rows = self.db.read(mail::list_accounts)?;
        Ok(rows.into_iter().map(|r| self.account_view(r)).collect())
    }

    pub fn account(&self, id: i64) -> Result<Account> {
        let row = self.db.read(|c| mail::get_account(c, id))?;
        Ok(self.account_view(row))
    }

    pub(crate) fn account_row(&self, id: i64) -> Result<AccountRow> {
        self.db.read(|c| mail::get_account(c, id))
    }

    pub(crate) fn next_color(&self) -> Result<String> {
        const PALETTE: [&str; 8] = [
            "#3e72d8", "#d48a1c", "#1a9b8c", "#d0453b", "#8a5bd6", "#3e9a4a", "#cc4f8e", "#6b7686",
        ];
        let n = self.db.read(|c| {
            Ok(c.query_row("SELECT count(*) FROM accounts", [], |r| r.get::<_, i64>(0))?)
        })?;
        Ok(PALETTE[(n as usize) % PALETTE.len()].to_string())
    }

    /// Verifies credentials and adds an IMAP/SMTP account.
    pub async fn add_password_account(&self, input: NewAccount) -> Result<Account> {
        let email = input.email.trim().to_string();
        if !email.contains('@') {
            return Err(Error::Invalid("Enter a valid e-mail address".into()));
        }
        let mut config = input.config.clone();
        config.auth = AuthMethod::Password;
        dav::tidy(&mut config);
        let imap = config
            .imap
            .clone()
            .ok_or_else(|| Error::Invalid("Incoming (IMAP) server is required".into()))?;
        let mut provider = if input.provider.is_empty() {
            "generic".to_string()
        } else {
            input.provider.clone()
        };

        // Verify IMAP login. Some providers (iCloud) want just the local part.
        let mut user = if imap.username.is_empty() {
            email.clone()
        } else {
            imap.username.clone()
        };
        let attempt = crate::sync::imap::connect_with(
            &imap,
            &config,
            &envelope_imap::Auth::Password {
                user: user.clone(),
                password: input.password.clone(),
            },
        )
        .await;
        let mut kind = AccountKind::Imap;
        match attempt {
            Ok(mut c) => {
                if c.is_gmail() {
                    kind = AccountKind::Gmail;
                    provider = "gmail".into();
                }
                let _ = c.logout().await;
            }
            Err(e) if e.is_auth() && provider == "icloud" && user.contains('@') => {
                let local = email.split('@').next().unwrap_or_default().to_string();
                let mut c = crate::sync::imap::connect_with(
                    &imap,
                    &config,
                    &envelope_imap::Auth::Password {
                        user: local.clone(),
                        password: input.password.clone(),
                    },
                )
                .await?;
                let _ = c.logout().await;
                user = local;
            }
            Err(e) => {
                return Err(explain_setup_error(
                    "incoming (IMAP)",
                    &imap.host,
                    imap.port,
                    e,
                ));
            }
        }
        if let Some(imap_cfg) = config.imap.as_mut() {
            imap_cfg.username = if user == email { String::new() } else { user };
        }
        if let Some(smtp) = &config.smtp {
            let smtp_user = if smtp.username.is_empty() {
                email.clone()
            } else {
                smtp.username.clone()
            };
            crate::smtp::test(
                smtp,
                &crate::smtp::SmtpAuth::Password {
                    user: smtp_user,
                    password: input.password.clone(),
                },
                config.accept_invalid_certs,
            )
            .await
            .map_err(|e| explain_setup_error("outgoing (SMTP)", &smtp.host, smtp.port, e))?;
        }
        let dav_password = config.dav_username.as_ref();
        let dav_password = dav_password.map(|_| input.dav_password.unwrap_or_default());
        if let Some(password) = &dav_password {
            dav::try_sign_in(&config, password).await?;
        }

        let color = self.next_color()?;
        let name = if input.name.trim().is_empty() {
            email.split('@').next().unwrap_or(&email).to_string()
        } else {
            input.name.trim().to_string()
        };
        let id = self.db.write(|tx| {
            mail::insert_account(tx, kind, &provider, &email, &name, &color, &config)
        })?;
        self.secrets
            .set(&secrets::password_key(id), &input.password)
            .await?;
        if let Some(password) = &dav_password {
            let key = secrets::dav_password_key(id);
            self.secrets.set(&key, password).await?;
        }
        self.start_worker(id);
        self.calendar_wake.notify_one();
        self.contacts_wake.notify_one();
        self.tasks_wake.notify_one();
        self.emit(EngineEvent::AccountsChanged);
        self.account(id)
    }

    /// Starts a Google or Microsoft sign-in whose answer comes to
    /// `redirect_uri`, a page of the server. With `mailbox` it is to open that
    /// shared mailbox as well ([`Engine::add_shared_mailbox`]).
    pub fn begin_sign_in(
        &self,
        provider: crate::oauth::Provider,
        redirect_uri: &str,
        login_hint: Option<&str>,
        mailbox: Option<SharedMailbox>,
    ) -> Result<crate::oauth::SignIn> {
        let opens = |hint: &str| -> Result<bool> {
            let all = self.db.read(mail::list_accounts)?;
            let account = all.iter().find(|a| a.email.eq_ignore_ascii_case(hint));
            Ok(match account {
                Some(account) => !self.shared_with(account.id)?.is_empty(),
                None => false,
            })
        };
        // An account that opens some goes on doing so.
        let shared = mailbox.is_some() || login_hint.map(opens).transpose()?.unwrap_or(false);
        let client = provider.client();
        let mut sign_in = crate::oauth::begin(provider, client, redirect_uri, login_hint, shared)?;
        sign_in.mailbox = mailbox;
        Ok(sign_in)
    }

    /// Ends a sign-in with the `code` its redirect brought, and adds the
    /// account (or renews the access of one that is here).
    pub async fn finish_sign_in(
        &self,
        sign_in: crate::oauth::SignIn,
        code: &str,
    ) -> Result<Account> {
        let mailbox = sign_in.mailbox.clone();
        let auth = crate::oauth::finish(sign_in, code).await?;
        match mailbox {
            None => self.add_authorized(auth).await,
            Some(mailbox) => self.add_authorized_mailbox(auth, &mailbox).await,
        }
    }

    /// Adds the account a sign-in was for.
    pub(crate) async fn add_authorized(&self, auth: crate::oauth::Authorized) -> Result<Account> {
        let provider = auth.tokens.provider;
        let email = auth.email.to_lowercase();
        // Re-authorizing an existing account just refreshes its tokens.
        if let Some(existing) = self
            .db
            .read(mail::list_accounts)?
            .into_iter()
            .find(|a| a.email.eq_ignore_ascii_case(&email))
        {
            let with_password = existing.config.auth == AuthMethod::Password;
            let to_google = with_password
                && provider == crate::oauth::Provider::Google
                && existing.is_at_gmail();
            if with_password && !to_google {
                // An address can be with one provider and have its mail at another.
                return Err(Error::Invalid(format!(
                    "{email} is in Envelope already, with another mail server. Remove that account first to sign in with {}.",
                    provider.name()
                )));
            }
            self.tokens.store(existing.id, &auth.tokens).await?;
            self.stop_worker(existing.id);
            if to_google {
                self.move_to_google(&existing).await?;
            }
            if existing.is_shared() {
                self.has_own_sign_in(&existing)?;
            }
            if existing.enabled {
                self.start_worker(existing.id);
            }
            self.open_shared_again(existing.id)?;
            return self.account(existing.id);
        }
        let (kind, preset_id, auth_method) = match provider {
            crate::oauth::Provider::Google => {
                (AccountKind::Gmail, "gmail", AuthMethod::OAuthGoogle)
            }
            crate::oauth::Provider::Microsoft => (
                AccountKind::Microsoft,
                "outlook",
                AuthMethod::OAuthMicrosoft,
            ),
        };
        let (imap, smtp) = preset_servers(preset_id);
        let config = AccountConfig {
            auth: auth_method,
            imap,
            smtp,
            ..Default::default()
        };
        let color = self.next_color()?;
        let name = auth
            .name
            .clone()
            .unwrap_or_else(|| email.split('@').next().unwrap_or(&email).to_string());
        let id = self.db.write(|tx| {
            mail::insert_account(tx, kind, preset_id, &email, &name, &color, &config)
        })?;
        self.tokens.store(id, &auth.tokens).await?;
        self.start_worker(id);
        self.calendar_wake.notify_one();
        self.contacts_wake.notify_one();
        self.tasks_wake.notify_one();
        self.emit(EngineEvent::AccountsChanged);
        self.account(id)
    }

    /// An account of Gmail that was added with an app password signs in at
    /// Google from now on, which opens its calendars, contacts and tasks as
    /// well. Its mail stays as it is. The tokens are stored already.
    async fn move_to_google(&self, account: &AccountRow) -> Result<()> {
        let id = account.id;
        let (imap, smtp) = preset_servers("gmail");
        let config = AccountConfig {
            auth: AuthMethod::OAuthGoogle,
            imap,
            smtp,
            caldav_url: None,
            carddav_url: None,
            dav_username: None,
            ..account.config.clone()
        };
        self.db.write(|tx| {
            mail::becomes_gmail(tx, id)?;
            tx.execute(
                "UPDATE accounts SET config = ? WHERE id = ?",
                rusqlite::params![serde_json::to_string(&config)?, id],
            )?;
            dav::moved(tx, id, &config)
        })?;
        self.secrets.delete(&secrets::password_key(id)).await?;
        self.secrets.delete(&secrets::dav_password_key(id)).await?;
        tracing::info!(account_id = id, "this account signs in at Google now");
        self.calendar_wake.notify_one();
        self.contacts_wake.notify_one();
        self.tasks_wake.notify_one();
        self.emit(EngineEvent::AccountsChanged);
        self.emit(EngineEvent::TasksChanged {
            list_ids: Vec::new(),
        });
        Ok(())
    }

    /// Somebody may have signed in at Google with an account added with an app
    /// password when that did not change anything yet: now it does.
    pub(crate) async fn signed_in_since(&self, account: &AccountRow) -> Result<bool> {
        let id = account.id;
        if account.config.auth != AuthMethod::Password
            || !account.is_at_gmail()
            || self.tokens.tasks_granted(id).await.is_none()
            || self.tokens.access_token(id, false).await.is_err()
        {
            return Ok(false);
        }
        self.move_to_google(account).await?;
        Ok(true)
    }

    /// Signs in to an account's calendars and contacts, which want another
    /// user name and password than its mail, and brings them from now on.
    pub async fn sign_in_to_calendars(
        &self,
        id: i64,
        username: &str,
        password: String,
    ) -> Result<Account> {
        let config = dav::sign_in(&self.account_row(id)?, username, &password).await?;
        let patch = AccountPatch {
            config: Some(config),
            dav_password: Some(password),
            ..AccountPatch::default()
        };
        self.update_account(id, patch).await
    }

    /// Updates editable account fields.
    pub async fn update_account(&self, id: i64, mut patch: AccountPatch) -> Result<Account> {
        let current = self.account_row(id)?;
        if let Some(config) = &mut patch.config {
            dav::tidy(config);
            config.shared_through = current.config.shared_through;
        }
        let config = patch.config.as_ref().unwrap_or(&current.config);
        let moved = !dav::same(config, &current.config);
        let signs_in_anew = moved || patch.password.is_some() || patch.dav_password.is_some();
        // Its mail goes on when nothing changes for it.
        let restart = patch.password.is_some()
            || patch.enabled.is_some()
            || !dav::same_mail(config, &current.config);
        self.db.write(|tx| {
            if let Some(name) = &patch.name {
                tx.execute(
                    "UPDATE accounts SET name = ? WHERE id = ?",
                    rusqlite::params![name, id],
                )?;
            }
            if let Some(label) = &patch.label {
                let label = Some(label.trim()).filter(|l| !l.is_empty());
                tx.execute(
                    "UPDATE accounts SET label = ? WHERE id = ?",
                    rusqlite::params![label, id],
                )?;
            }
            if let Some(color) = &patch.color {
                tx.execute(
                    "UPDATE accounts SET color = ? WHERE id = ?",
                    rusqlite::params![color, id],
                )?;
            }
            if let Some(enabled) = patch.enabled {
                tx.execute(
                    "UPDATE accounts SET enabled = ? WHERE id = ?",
                    rusqlite::params![enabled as i64, id],
                )?;
            }
            if let Some(config) = &patch.config {
                tx.execute(
                    "UPDATE accounts SET config = ? WHERE id = ?",
                    rusqlite::params![serde_json::to_string(config)?, id],
                )?;
            }
            Ok(())
        })?;
        if let Some(pw) = &patch.password {
            self.secrets.set(&secrets::password_key(id), pw).await?;
        }
        let dav_password = secrets::dav_password_key(id);
        if config.dav_username.is_none() {
            if current.config.dav_username.is_some() {
                self.secrets.delete(&dav_password).await?;
            }
        } else if let Some(pw) = &patch.dav_password {
            self.secrets.set(&dav_password, pw).await?;
        }
        if signs_in_anew {
            self.db.write(|tx| match moved {
                true => dav::moved(tx, id, config),
                false => dav::start_over(tx, id),
            })?;
        }
        if restart {
            self.stop_worker(id);
            if patch.enabled.unwrap_or(current.enabled) {
                self.start_worker(id);
            }
        }
        if restart || signs_in_anew {
            self.calendar_wake.notify_one();
            self.contacts_wake.notify_one();
            self.tasks_wake.notify_one();
            // The account's lists show or hide with it.
            self.emit(EngineEvent::TasksChanged {
                list_ids: Vec::new(),
            });
        }
        self.emit(EngineEvent::AccountsChanged);
        self.account(id)
    }

    /// Checks changed connection settings of an account before they are
    /// saved: signs in to its IMAP and SMTP servers (Exchange: its EWS
    /// server) with `password`, or the stored one when none is given, and to
    /// its calendars and contacts with `dav_password` in the same way when
    /// they have a user name of their own.
    /// Google and Microsoft accounts sign in on their own pages.
    pub async fn verify_account_settings(
        &self,
        id: i64,
        config: &AccountConfig,
        password: Option<String>,
        dav_password: Option<String>,
    ) -> Result<()> {
        let account = self.account_row(id)?;
        let password = match password.filter(|p| !p.is_empty()) {
            Some(p) => p,
            None => self
                .secrets
                .get(&secrets::password_key(id))
                .await?
                .ok_or_else(|| Error::Auth("Enter the password of this account.".into()))?,
        };
        match account.kind {
            AccountKind::Exchange => {
                self.verify_exchange_settings(&account.email, config, password)
                    .await
            }
            AccountKind::Microsoft => Ok(()),
            AccountKind::Gmail if config.auth == AuthMethod::OAuthGoogle => Ok(()),
            AccountKind::Imap | AccountKind::Gmail => {
                let imap = config
                    .imap
                    .clone()
                    .ok_or_else(|| Error::Invalid("Incoming (IMAP) server is required".into()))?;
                let user = |username: &str| {
                    if username.is_empty() {
                        account.email.clone()
                    } else {
                        username.to_string()
                    }
                };
                let mut c = crate::sync::imap::connect_with(
                    &imap,
                    config,
                    &envelope_imap::Auth::Password {
                        user: user(&imap.username),
                        password: password.clone(),
                    },
                )
                .await
                .map_err(|e| explain_setup_error("incoming (IMAP)", &imap.host, imap.port, e))?;
                let _ = c.logout().await;
                if let Some(smtp) = &config.smtp {
                    crate::smtp::test(
                        smtp,
                        &crate::smtp::SmtpAuth::Password {
                            user: user(&smtp.username),
                            password,
                        },
                        config.accept_invalid_certs,
                    )
                    .await
                    .map_err(|e| {
                        explain_setup_error("outgoing (SMTP)", &smtp.host, smtp.port, e)
                    })?;
                }
                let mut config = config.clone();
                dav::tidy(&mut config);
                if config.dav_username.is_some() {
                    let password = match dav_password.filter(|p| !p.is_empty()) {
                        Some(p) => Some(p),
                        None => self.secrets.get(&secrets::dav_password_key(id)).await?,
                    };
                    dav::try_sign_in(&config, &password.unwrap_or_default()).await?;
                }
                Ok(())
            }
        }
    }

    /// Removes an account and all of its local data, and with it the shared
    /// mailboxes that open with its sign-in.
    pub async fn remove_account(&self, id: i64) -> Result<()> {
        for shared in self.shared_with(id)? {
            self.remove_one(shared).await?;
        }
        self.remove_one(id).await
    }

    async fn remove_one(&self, id: i64) -> Result<()> {
        self.stop_worker(id);
        self.ews.forget(id);
        self.db.write_async(move |tx| {
            crate::db::use_reserve(tx)?;
            tx.execute("DELETE FROM message_fts WHERE rowid IN (SELECT id FROM messages WHERE account_id = ?)", [id])?;
            tx.execute("DELETE FROM accounts WHERE id = ?", [id])?;
            Ok(())
        })
        .await?;
        self.secrets
            .delete_prefix(&secrets::account_prefix(id))
            .await?;
        let _ = std::fs::remove_dir_all(self.paths.cache.join(format!("account-{id}")));
        self.emit(EngineEvent::AccountsChanged);
        self.emit(EngineEvent::TasksChanged {
            list_ids: Vec::new(),
        });
        Ok(())
    }

    pub fn reorder_accounts(&self, ids: &[i64]) -> Result<()> {
        self.db.write(|tx| {
            for (i, id) in ids.iter().enumerate() {
                tx.execute(
                    "UPDATE accounts SET sort_order = ? WHERE id = ?",
                    rusqlite::params![i as i64, id],
                )?;
            }
            Ok(())
        })?;
        self.emit(EngineEvent::AccountsChanged);
        Ok(())
    }

    // ----- settings ----------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        self.db
            .read(|c| crate::db::misc::kv_get(c, &format!("ui.{key}")))
    }

    /// `value` is anything that becomes JSON, or is JSON already ([`RawValue`]).
    pub fn set_setting(&self, key: &str, value: &(impl serde::Serialize + ?Sized)) -> Result<()> {
        let key = format!("ui.{key}");
        let value = serde_json::value::to_raw_value(value)?;
        self.db.write(|tx| {
            // They are all read whenever the interface starts.
            if self.is_hosted() {
                let others: i64 = tx.query_row(
                    "SELECT COALESCE(sum(octet_length(key) + octet_length(value)), 0) FROM kv
                     WHERE key LIKE 'ui.%' AND key <> ?",
                    [&key],
                    |r| r.get(0),
                )?;
                if others as usize + key.len() + value.get().len() > SETTINGS_SIZE {
                    return Err(Error::Invalid(
                        "This is too large to be kept with the settings.".into(),
                    ));
                }
            }
            crate::db::misc::kv_set(tx, &key, &value)
        })
    }

    /// All UI settings by name, each as its JSON: taken apart, a long list
    /// needs many times the memory of its text.
    pub fn settings(&self) -> Result<BTreeMap<String, Box<RawValue>>> {
        self.db.read(|c| {
            let mut st = c.prepare("SELECT key, value FROM kv WHERE key LIKE 'ui.%'")?;
            let rows =
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut all = BTreeMap::new();
            for row in rows {
                let (key, value) = row?;
                if let Ok(value) = RawValue::from_string(value) {
                    all.insert(key.trim_start_matches("ui.").to_string(), value);
                }
            }
            Ok(all)
        })
    }
}

/// Editable account fields.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountPatch {
    pub name: Option<String>,
    pub label: Option<String>,
    pub color: Option<String>,
    pub enabled: Option<bool>,
    pub config: Option<AccountConfig>,
    pub password: Option<String>,
    /// The one of its calendars and contacts, when they have a user name of
    /// their own.
    pub dav_password: Option<String>,
}

/// The servers for mail of a provider we know: incoming and outgoing.
fn preset_servers(id: &str) -> (Option<ServerConfig>, Option<ServerConfig>) {
    let server = |s: Option<(&'static str, u16, Security)>| {
        s.map(|(host, port, security)| ServerConfig {
            host: host.into(),
            port,
            security,
            username: String::new(),
        })
    };
    let preset = crate::providers::preset(id);
    (
        preset.and_then(|p| server(p.imap)),
        preset.and_then(|p| server(p.smtp)),
    )
}

/// Turns a connection or login failure while adding an account into advice
/// that says which server failed and what to check.
pub(crate) fn explain_setup_error(server: &str, host: &str, port: u16, e: Error) -> Error {
    if e.is_auth() {
        return Error::Auth(format!(
            "The {server} server rejected the e-mail and password. Check them, or use an app password if your provider requires one."
        ));
    }
    if e.is_not_now() {
        return Error::Invalid(format!(
            "{host} lets nobody sign in for now: there were too many attempts. It can take an hour or more until it does again."
        ));
    }
    let detail = e.to_string();
    let lower = detail.to_lowercase();
    let message = if lower.contains("refused") {
        format!(
            "Nothing answered at {host}:{port}. Check the {server} server name, port and security."
        )
    } else if lower.contains(envelope_net::NOT_PUBLIC) {
        format!(
            "{host} is not on the public internet, so the {server} server can't be reached from here."
        )
    } else if lower.contains("certificate")
        || lower.contains("unknownissuer")
        || lower.contains("invalid peer")
    {
        format!(
            "The {server} server's certificate isn't trusted. If this is your own server, tick “Accept self-signed certificates”."
        )
    } else if lower.contains("lookup")
        || lower.contains("resolve")
        || lower.contains("name or service")
        || lower.contains("could not be found")
        || lower.contains("dns")
    {
        format!("Couldn't find the {server} server {host}. Check its name.")
    } else if lower.contains("timed out") || lower.contains("timeout") {
        format!(
            "The {server} server {host}:{port} didn't answer in time. Check the port and security, or try again."
        )
    } else if lower.contains("tls")
        || lower.contains("handshake")
        || lower.contains("wrong version")
    {
        format!(
            "Couldn't start a secure connection with {host}:{port}. The {server} security setting (SSL/TLS or STARTTLS) may not match the port."
        )
    } else {
        return e;
    };
    Error::Invalid(message)
}

#[cfg(test)]
mod tests;
