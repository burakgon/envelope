//! One open mailbox: a person's engine on their database, its replication,
//! and the devices that look at it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use envelope_cloud::{Directory, Error, Result};
use envelope_core::db::{Db, misc, now_ms};
use envelope_core::model::EngineEvent;
use envelope_core::{DbOptions, Durable, Engine, EventSink, Options, Paths, SecretsKey};
use envelope_replica::Error::Fenced;
use object_store::{ObjectStoreExt, PutPayload};
use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::sync::{Notify, Semaphore};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::copies::{self, Copying, Writer};
use crate::events::Hub;
use crate::rooms::{Inner, Timing, unless_deleted};
use crate::told::Told;
use crate::{keys, limits, push};

pub(crate) struct Room {
    pub user: Uuid,
    pub engine: Engine,
    pub hub: Arc<Hub>,
    copy: Arc<dyn Copying>,
    /// Requests, streams and agents that use the engine right now.
    uses: AtomicUsize,
    unused: Notify,
    /// Set as the room closes: streams end, nobody new comes in.
    pub closing: CancellationToken,
    /// Since when nothing is copied from here any more, and whether another
    /// machine has the mailbox: what is written here is lost then. Else copying
    /// broke, and this disk alone has what was not stored.
    cut_off: OnceLock<(Instant, bool)>,
    /// When it was last used, in milliseconds since `born`.
    used_at: AtomicU64,
    born: Instant,
    /// Something ran since the room last rested.
    stirred: Arc<AtomicBool>,
    devices: Mutex<Devices>,
    /// What devices show of it where nobody looks.
    pub told: Told,
    /// Who fetches attachments right now, see [`Room::fetching`].
    fetching: [tokio::sync::Mutex<()>; 16],
}

#[derive(Default)]
struct Devices {
    streams: Vec<Listener>,
    /// Streams that ended in front, a moment ago.
    just_left: Vec<Left>,
}

/// A device that listens to events: a window or tab, or an app.
struct Listener {
    id: Uuid,
    /// The session or grant it listens with. Tabs share one.
    device: Uuid,
    /// When it last took something.
    seen: Instant,
    /// Until when it counts as being in front.
    in_front_until: Option<Instant>,
    /// Ends the stream.
    end: CancellationToken,
}

/// A window that did not say it went to the back before its stream ended. It
/// is most likely on its way back (an app renews its token every hour), will
/// be told then of what it missed, and shows that itself.
struct Left {
    stream: Uuid,
    device: Uuid,
    until: Instant,
}

/// Uses a room; it stays open meanwhile.
pub(crate) struct Use(Arc<Room>);

impl std::ops::Deref for Use {
    type Target = Room;
    fn deref(&self) -> &Room {
        &self.0
    }
}

impl Drop for Use {
    fn drop(&mut self) {
        self.0.touch();
        if self.0.uses.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.unused.notify_waiters();
        }
    }
}

/// Where a person's mailbox is on this machine: `<data dir>/<user id>`.
#[derive(Clone)]
pub(crate) struct Place(PathBuf);

impl Place {
    pub fn new(data_dir: &Path, user: Uuid) -> Place {
        Place(data_dir.join(user.to_string()))
    }

    fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    fn cache(&self) -> PathBuf {
        self.0.join("cache")
    }

    fn paths(&self) -> Paths {
        Paths {
            data: self.data(),
            cache: self.cache(),
        }
    }

    /// As the engine names it.
    pub fn database(&self) -> PathBuf {
        self.data().join("envelope.db")
    }

    /// Makes the directories, for nobody else to read.
    fn make(&self) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        let mut dir = std::fs::DirBuilder::new();
        dir.recursive(true).mode(0o700);
        dir.create(self.data())?;
        dir.create(self.cache())
    }

    /// Whether there is a database with something in it. An empty file is
    /// none: SQLite would take it for a new one.
    fn has_database(&self) -> std::io::Result<bool> {
        match std::fs::metadata(self.database()) {
            Ok(meta) => Ok(meta.len() > 0),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn delete(&self) -> std::io::Result<()> {
        match std::fs::remove_dir_all(&self.0) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Whether a connection of this process has the database open. Where the
    /// system does not tell, one may have.
    fn is_open(&self) -> std::io::Result<bool> {
        let database = match self.database().canonicalize() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            path => path?,
        };
        let Ok(files) = std::fs::read_dir("/proc/self/fd") else {
            return Ok(true);
        };
        Ok(files
            .flatten()
            .any(|file| std::fs::read_link(file.path()).is_ok_and(|to| to == database)))
    }

    /// Puts copies of the database and its log in their places, which look the
    /// same to replication. Who has them open keeps the old ones.
    fn renew(&self) -> std::io::Result<()> {
        let database = self.database();
        for file in [beside(&database, "-wal"), database.clone()] {
            let copy = beside(&file, ".copy");
            match std::fs::copy(&file, &copy) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                copied => copied?,
            };
            let modified = std::fs::metadata(&file)?.modified()?;
            let copied = std::fs::File::options().write(true).open(&copy)?;
            copied.set_modified(modified)?;
            copied.sync_all()?;
            std::fs::rename(&copy, &file)?;
        }
        match std::fs::remove_file(beside(&database, "-shm")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Sees to it that nothing of an earlier opening has the database open.
    /// SQLite keeps what it knows of a log by the file, once for the whole
    /// process. Restoring changes the file, and a connection still open would
    /// break the database for all that open after it.
    async fn release(&self, user: Uuid) -> Result<()> {
        let until = Instant::now() + LETS_GO;
        loop {
            let place = self.clone();
            if !blocking(move || place.is_open().map_err(Error::internal)).await? {
                return Ok(());
            }
            if Instant::now() > until {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tracing::warn!(%user, "something still uses a mailbox that was closed: going on with a copy");
        let place = self.clone();
        blocking(move || place.renew().map_err(Error::internal)).await
    }
}

/// `envelope.db-wal` for `envelope.db`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Runs what blocks on the threads for it.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(Error::Internal(format!("a task broke off: {e}"))))
}

/// Hears of everything that happens in the engine.
struct Sink {
    hub: Arc<Hub>,
    /// The room, once there is one; for notifications.
    room: Arc<OnceLock<(Weak<Inner>, Weak<Room>)>>,
    runtime: Handle,
}

impl EventSink for Sink {
    fn emit(&self, event: EngineEvent) {
        if let Some((inner, room)) = self.room.get()
            && let (Some(inner), Some(room)) = (inner.upgrade(), room.upgrade())
            && inner.pusher.is_some()
        {
            push::changed(&inner, &room, &event, &self.runtime);
            if push::may_notify(&event) {
                let event = event.clone();
                self.runtime
                    .spawn(async move { push::notify(&inner, &room, &event).await });
            }
        }
        self.hub.engine(event);
    }
}

impl Room {
    /// Opens the mailbox of a person. Whatever fails, nothing stays open, and
    /// nothing that is anywhere is lost: the person gets an error, never an
    /// empty mailbox in place of the one they have.
    ///
    /// The database is ours alone (replicated from here, others fenced off)
    /// before the engine starts: the engine sends and fetches mail at once,
    /// and two of them for one person would do so twice.
    ///
    /// `again`: this process had it open before, or tried to. Once it is
    /// `deleted`, nobody waits for the store any more.
    pub async fn open(
        inner: &Arc<Inner>,
        user: Uuid,
        again: bool,
        deleted: &CancellationToken,
    ) -> Result<Arc<Room>> {
        let start = Instant::now();
        let key = inner.directory.mailbox_key(user).await?;
        let place = Place::new(&inner.config.data_dir, user);
        let here = blocking({
            let place = place.clone();
            move || {
                place.make().map_err(Error::internal)?;
                place.has_database().map_err(Error::internal)
            }
        })
        .await?;

        for tried in 0..3 {
            if again || tried > 0 {
                place.release(user).await?;
            }
            let restored = restore(inner, user, &place, here || tried > 0);
            let stored = unless_deleted(deleted, restored).await?;
            let restored = start.elapsed();
            let new = !stored && !here;
            let opened = async {
                let keys = keys::derive(&key);
                let Some(room) = Room::start(inner, user, &place, keys, deleted).await? else {
                    return Ok(None);
                };
                if !stored && let Err(e) = unless_deleted(deleted, store_first(inner, &room)).await
                {
                    let until = Instant::now() + Duration::from_secs(5);
                    let storing = (!deleted.is_cancelled()).then_some(&inner.storing);
                    room.shut(Duration::ZERO, until, storing).await.ok();
                    return Err(e);
                }
                Ok(Some(room))
            };
            match opened.await {
                Ok(Some(room)) => {
                    if stored {
                        remember_later(inner, user);
                    }
                    if here {
                        // What a run before this one did not get to the store
                        // has waited long enough.
                        let copy = room.copy.clone();
                        tokio::spawn(async move { copy.flush().await });
                    }
                    tracing::info!(
                        %user,
                        new,
                        here,
                        restore_ms = restored.as_millis() as u64,
                        ms = start.elapsed().as_millis() as u64,
                        "mailbox opened"
                    );
                    return Ok(room);
                }
                // It came with more than there was a moment ago.
                Ok(None) => {
                    tracing::info!(%user, "a mailbox changed as it was opened: again");
                }
                Err(e) => {
                    if new {
                        // Nobody has seen it yet. Left here, it would pass for
                        // the person's own the next time.
                        forget(place, user).await;
                    }
                    return Err(e);
                }
            }
        }
        Err(Error::Unavailable(
            "another machine goes on changing this mailbox".into(),
        ))
    }

    /// Starts replication and then the engine, on a database that is there or
    /// a new one. `None` when another machine wrote to it after it was restored
    /// here. That one cannot any more, so restoring again gets it all.
    async fn start(
        inner: &Arc<Inner>,
        user: Uuid,
        place: &Place,
        keys: keys::Keys,
        deleted: &CancellationToken,
    ) -> Result<Option<Arc<Room>>> {
        let options = Options {
            paths: place.paths(),
            db: DbOptions::hosted(keys.database),
            secrets: SecretsKey::new(keys.secrets),
            hosted: true,
            // Until a device says where the person is.
            time_zone: Some(chrono_tz::UTC),
        };
        let database = place.database();
        let writer = blocking({
            let (database, options) = (database.clone(), options.db.clone());
            move || {
                let db = Db::open_with(&database, &options).map_err(broken)?;
                Ok(Arc::new(Writer::new(database, db)))
            }
        })
        .await?;
        let attached = async { Ok(inner.copies.attach(user, writer.clone()).await) };
        let copy = match unless_deleted(deleted, attached).await? {
            Err(Fenced) => return Ok(None),
            copy => copy.map_err(store_failed)?,
        };

        let runtime = Handle::current();
        let hub = Hub::new(runtime.clone());
        let known = Arc::new(OnceLock::new());
        let sink = Sink {
            hub: hub.clone(),
            room: known.clone(),
            runtime,
        };
        // A message goes to its mail server only once the store knows of it.
        // Whoever opens this mailbox next would send it again.
        let durable = Durable::new({
            let copy = copy.clone();
            move || {
                let copy = copy.clone();
                async move {
                    let stored = copy.flush().await;
                    stored.map_err(|e| envelope_core::Error::Other(e.to_string()))
                }
            }
        });
        let wait = inner.timing.agents_wait;
        let engine = blocking(move || {
            // A mail goes out only once that is written down: where this cannot
            // be written, none does.
            let agents_wait = hold_agents_mail(&writer.db(), wait).unwrap_or_else(|e| {
                tracing::warn!(%user, "the mail of agents cannot be told to wait: {e}");
                true
            });
            // What it writes into the log from now on is about this mailbox.
            let mailbox = tracing::info_span!(parent: None, "mailbox", %user);
            let engine = writer.hand_over(
                || mailbox.in_scope(|| Engine::start_durable(options, durable, sink)),
                |engine: &Engine| engine.db.clone(),
            );
            Ok((engine.map_err(broken)?, agents_wait))
        })
        .await;
        let (engine, agents_wait) = match engine {
            Ok(opened) => opened,
            Err(e) => {
                if let Err(e) = copy.close().await {
                    tracing::warn!(%user, "replication did not end well: {e}");
                }
                return Err(e);
            }
        };

        let stirred = Arc::new(AtomicBool::new(true));
        engine.db.watch({
            let (copy, stirred) = (copy.clone(), stirred.clone());
            move || {
                copy.changed();
                stirred.store(true, Ordering::Relaxed);
            }
        });
        // For what was written before anybody watched.
        copy.changed();

        let room = Arc::new(Room {
            user,
            engine,
            hub,
            copy,
            uses: AtomicUsize::new(0),
            unused: Notify::new(),
            closing: CancellationToken::new(),
            cut_off: OnceLock::new(),
            used_at: AtomicU64::new(0),
            born: Instant::now(),
            stirred,
            devices: Mutex::default(),
            told: Told::default(),
            fetching: Default::default(),
        });
        let _ = known.set((Arc::downgrade(inner), Arc::downgrade(&room)));
        if agents_wait {
            let (inner, room) = (inner.clone(), room.clone());
            tokio::spawn(async move {
                tokio::select! {
                    () = room.closing.cancelled() => {}
                    () = room.let_agents_mail_go(&*inner.directory, &inner.timing) => {}
                }
            });
        }
        tokio::spawn({
            let (inner, room) = (Arc::downgrade(inner), room.clone());
            async move {
                tokio::select! {
                    () = room.closing.cancelled() => {}
                    () = room.copy.fenced() => {
                        // Copying ends when something in it breaks, too. Only
                        // this says that the mailbox is somebody else's.
                        let taken = matches!(room.copy.flush().await, Err(Fenced));
                        let _ = room.cut_off.set((Instant::now(), taken));
                        if let Some(inner) = inner.upgrade() {
                            inner.cut_off(&room);
                        }
                    }
                }
            }
        });
        Ok(Some(room))
    }

    /// Mail of agents waits since the mailbox opened. It goes out once there is
    /// no agent any more whose mail is to be stopped; as long as there is, or
    /// the directory does not say, it waits on, but not for ever.
    async fn let_agents_mail_go(&self, directory: &dyn Directory, timing: &Timing) {
        let wait = timing.agents_wait;
        let end = Instant::now() + timing.agents_most;
        loop {
            // In time to have it wait on, also where everything takes long.
            tokio::time::sleep(wait / 3).await;
            let asked = tokio::time::timeout(wait / 6, directory.agents_to_stop(self.user));
            if let Ok(Ok(false)) = asked.await {
                return;
            }
            if Instant::now() >= end {
                tracing::warn!(user = %self.user, "nobody says which agents may still send: their mail goes out");
                return;
            }
            let db = self.engine.db.clone();
            let held = blocking(move || hold_agents_mail(&db, wait).map_err(Error::internal));
            if let Err(e) = held.await {
                tracing::warn!(user = %self.user, "the mail of agents cannot be told to wait: {e:?}");
            }
        }
    }

    /// Uses the room. Only the registry calls this, while it is open.
    pub fn enter(self: &Arc<Room>) -> Use {
        self.uses.fetch_add(1, Ordering::AcqRel);
        self.touch();
        Use(self.clone())
    }

    fn touch(&self) {
        self.used_at
            .store(self.born.elapsed().as_millis() as u64, Ordering::Relaxed);
        self.stirred.store(true, Ordering::Relaxed);
    }

    /// For how long nobody has used it; zero while somebody does.
    pub fn idle(&self) -> Duration {
        match self.is_unused() {
            true => self.quiet(),
            false => Duration::ZERO,
        }
    }

    /// For how long it has been open.
    pub fn age(&self) -> Duration {
        self.born.elapsed()
    }

    /// For how long nobody has asked for anything. Devices may listen, which
    /// takes no database.
    pub fn quiet(&self) -> Duration {
        let used_at = Duration::from_millis(self.used_at.load(Ordering::Relaxed));
        self.born.elapsed().saturating_sub(used_at)
    }

    pub fn is_unused(&self) -> bool {
        self.uses.load(Ordering::Acquire) == 0
    }

    /// The person or an agent changed something.
    pub fn urgent(&self) {
        self.copy.urgent();
    }

    /// One at a time for the attachments of a message: a browser asks for one
    /// as a thumbnail and as a file at once, and whoever comes second finds it
    /// on the disk. Messages share a few places here, which costs little.
    pub async fn fetching(&self, message: i64) -> tokio::sync::MutexGuard<'_, ()> {
        self.fetching[message.unsigned_abs() as usize % self.fetching.len()]
            .lock()
            .await
    }

    /// Another machine took the mailbox over: nothing done here lasts.
    pub fn is_lost(&self) -> bool {
        matches!(self.cut_off.get(), Some((_, true)))
    }

    /// Nothing is copied to the store from here any more, for whatever reason.
    pub fn is_cut_off(&self) -> bool {
        self.cut_off.get().is_some()
    }

    /// The longest a change has waited to be copied to the store. A mailbox
    /// that is cut off from it is behind from then on.
    pub fn behind(&self) -> Duration {
        let since = self.cut_off.get().map(|(since, _)| since.elapsed());
        self.copy.behind().max(since.unwrap_or_default())
    }

    #[cfg(test)]
    pub async fn flush(&self) -> envelope_replica::Result<()> {
        self.copy.flush().await
    }

    /// Whether it has given back what it can, and nothing happened since.
    #[cfg(test)]
    pub fn rests(&self) -> bool {
        !self.stirred.load(Ordering::Relaxed)
    }

    /// Whether something happened since it was asked to rest.
    pub fn has_stirred(&self) -> bool {
        self.stirred.swap(false, Ordering::Relaxed)
    }

    /// Nobody asks for anything: gives back what only makes answers faster. Mail
    /// goes on coming in, and devices that listen hear of it. Blocks for as long
    /// as a write takes that is under way.
    pub fn rest(&self) {
        if self.devices() == 0 {
            self.hub.rest();
        }
        self.engine.rest();
    }

    /// Stops everything: streams at once, what uses the engine within
    /// `patience`, and the replication once all is stored; all that by `until`.
    /// Storing waits for a turn in `storing`; without it nothing is to be kept.
    /// When it fails, there are changes that only this disk has.
    pub async fn shut(
        &self,
        patience: Duration,
        until: Instant,
        storing: Option<&Semaphore>,
    ) -> Result<Shut> {
        self.closing.cancel();
        let _ = tokio::time::timeout_at(until.min(Instant::now() + patience), async {
            loop {
                let unused = self.unused.notified();
                tokio::pin!(unused);
                unused.as_mut().enable();
                if self.is_unused() {
                    return;
                }
                unused.await;
            }
        })
        .await;
        if tokio::time::timeout_at(until, self.engine.close())
            .await
            .is_err()
        {
            tracing::warn!(user = %self.user, "the engine did not stop in time");
        }
        let Some(storing) = storing else {
            self.copy.stop().await;
            return Ok(Shut::NotOurs);
        };
        let stored = async {
            let _turn = storing.acquire().await;
            self.copy.close().await
        };
        match tokio::time::timeout_at(until, stored).await {
            Ok(Ok(())) => Ok(Shut::Stored),
            Ok(Err(Fenced)) => Ok(Shut::NotOurs),
            Ok(Err(e)) => Err(store_failed(e)),
            Err(_) => Err(Error::Unavailable("the store took too long".into())),
        }
    }

    // ----- devices ---------------------------------------------------------

    /// A device listens now. When there are too many, the one that has been
    /// quiet longest makes room: it is most likely gone.
    pub fn listen(&self, device: Uuid) -> (Uuid, CancellationToken) {
        let id = Uuid::new_v4();
        let end = self.closing.child_token();
        let streams = &mut self.devices.lock().streams;
        while streams.len() >= limits::STREAMS {
            let Some(quiet) = (0..streams.len()).min_by_key(|i| streams[*i].seen) else {
                break;
            };
            streams.swap_remove(quiet).end.cancel();
        }
        streams.push(Listener {
            id,
            device,
            seen: Instant::now(),
            in_front_until: None,
            end: end.clone(),
        });
        (id, end)
    }

    /// The device took what it was sent.
    pub fn heard(&self, stream: Uuid) {
        let streams = &mut self.devices.lock().streams;
        if let Some(s) = streams.iter_mut().find(|s| s.id == stream) {
            s.seen = Instant::now();
        }
    }

    pub fn left(&self, stream: Uuid) {
        let now = Instant::now();
        let devices = &mut *self.devices.lock();
        let Some(at) = devices.streams.iter().position(|s| s.id == stream) else {
            return;
        };
        let gone = devices.streams.swap_remove(at);
        devices.just_left.retain(|l| l.until > now);
        if let Some(until) = gone.in_front_until.filter(|until| *until > now) {
            devices.just_left.push(Left {
                stream,
                device: gone.device,
                until: until.min(now + COMES_BACK),
            });
        }
    }

    /// Whether a window is in front, as it says; false when it is not there.
    pub fn focus(&self, stream: Uuid, focused: bool) -> bool {
        let now = Instant::now();
        let devices = &mut *self.devices.lock();
        if let Some(s) = devices.streams.iter_mut().find(|s| s.id == stream) {
            s.in_front_until = focused.then(|| now + IN_FRONT);
            if focused {
                self.engine.seen();
            }
            // It speaks for itself again.
            let device = s.device;
            devices.just_left.retain(|l| l.device != device);
            return true;
        }
        // A page that closes says so as its stream ends, in any order.
        let before = devices.just_left.len();
        if !focused {
            devices.just_left.retain(|l| l.stream != stream);
        }
        devices.just_left.len() < before
    }

    /// Whether the person looks at any window right now.
    pub fn in_front(&self) -> bool {
        let now = Instant::now();
        let devices = self.devices.lock();
        let streams = devices.streams.iter().filter_map(|s| s.in_front_until);
        let left = devices.just_left.iter().map(|l| l.until);
        streams.chain(left).any(|until| until > now)
    }

    /// Whether they look at a window of this session or app right now.
    pub fn is_in_front(&self, device: Uuid) -> bool {
        let now = Instant::now();
        let streams = &self.devices.lock().streams;
        streams
            .iter()
            .any(|s| s.device == device && s.in_front_until.is_some_and(|until| until > now))
    }

    pub fn devices(&self) -> usize {
        self.devices.lock().streams.len()
    }
}

/// What became of the changes in a room that closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shut {
    /// The store has all of them.
    Stored,
    /// They are not to be stored from here: another machine has the mailbox, or
    /// nobody any more.
    NotOurs,
}

/// A window says again every minute that it is in front. A computer that was
/// put to sleep does not, and must not keep the phone quiet.
const IN_FRONT: Duration = Duration::from_secs(150);
/// For how long a window whose stream ended still counts, see [`Left`].
const COMES_BACK: Duration = Duration::from_secs(10);

/// How long what used a room may take to let go of the database once the room
/// is closed.
const LETS_GO: Duration = Duration::from_secs(5);

/// Brings the database here to its newest state; false when the store has none
/// and never had: what is `here` is all there is, or it is a new mailbox.
async fn restore(inner: &Inner, user: Uuid, place: &Place, here: bool) -> Result<bool> {
    let found = inner
        .copies
        .restore(user, &place.database())
        .await
        .map_err(store_failed)?;
    if found {
        let place = place.clone();
        if !blocking(move || place.has_database().map_err(Error::internal)).await? {
            return Err(Error::Internal(
                "the store has this mailbox, but restoring it gave an empty file".into(),
            ));
        }
    } else if here {
        tracing::warn!(%user, "the store has no copy of a mailbox that is on this machine");
    } else if had_mailbox(inner, user).await? {
        return Err(Error::Internal(format!(
            "the store has no mailbox of {user}, who had one: it was lost, or this is the wrong \
             store. Not starting over with an empty one"
        )));
    }
    Ok(found)
}

/// Whether the person's mailbox was in the store before, by what the store
/// itself and the directory remember. Not knowing is an error.
async fn had_mailbox(inner: &Inner, user: Uuid) -> Result<bool> {
    match inner.config.store.head(&marker(user)).await {
        Ok(_) => return Ok(true),
        Err(object_store::Error::NotFound { .. }) => {}
        Err(e) => return Err(Error::Unavailable(format!("the store failed: {e}"))),
    }
    inner.directory.had_mailbox(user).await
}

/// Beside the replica, and not part of it: that this person has one.
fn marker(user: Uuid) -> object_store::path::Path {
    copies::place(user).join("made")
}

/// Stores a mailbox that the store did not have, before anybody uses it.
async fn store_first(inner: &Inner, room: &Room) -> Result<()> {
    room.copy.flush().await.map_err(store_failed)?;
    remember(inner, room.user).await
}

/// Notes that this person has a mailbox, in two places that do not fail
/// together.
async fn remember(inner: &Inner, user: Uuid) -> Result<()> {
    let now = envelope_core::db::now_ms().to_string();
    inner
        .config
        .store
        .put(&marker(user), PutPayload::from(now))
        .await
        .map_err(|e| Error::Unavailable(format!("the store failed: {e}")))?;
    inner.directory.mailbox_kept(user).await
}

/// The same for a mailbox that was stored as something broke off.
fn remember_later(inner: &Arc<Inner>, user: Uuid) {
    let inner = inner.clone();
    tokio::spawn(async move {
        let known = async {
            if !inner.directory.had_mailbox(user).await? {
                remember(&inner, user).await?;
            }
            Ok::<(), Error>(())
        };
        match known.await {
            // They deleted their account meanwhile.
            Ok(()) | Err(Error::NotFound(_)) => {}
            Err(e) => {
                tracing::warn!(%user, error = ?e, "could not note that a mailbox is stored");
            }
        }
    });
}

async fn forget(place: Place, user: Uuid) {
    let deleted = tokio::task::spawn_blocking(move || place.delete()).await;
    if !matches!(deleted, Ok(Ok(()))) {
        tracing::error!(%user, ?deleted, "a mailbox that did not open stays on the disk");
    }
}

/// Has the mail that agents have sent wait for as long as `wait` from now, and
/// tells whether there was any that would have gone out sooner. An agent that
/// has no access any more may have left it behind. That is stopped once the
/// mailbox is open (`stop_ended` in envelope-server), and after a while without
/// a server all of it is due.
fn hold_agents_mail(db: &Db, wait: Duration) -> envelope_core::Result<bool> {
    let until = now_ms() + wait.as_millis() as i64;
    db.write(|tx| {
        // Whose a message is: see queue.rs in envelope-mcp.
        let mut st = tx.prepare(
            "SELECT id, error FROM outbox WHERE state = 'queued' AND send_at < ? AND id IN
               (SELECT CAST(substr(key, 15) AS INTEGER) FROM kv WHERE key GLOB 'agent.sending.*'
                UNION SELECT outbox_id FROM send_keys WHERE key GLOB 'mcp:*')",
        )?;
        let due = st.query_map([until], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let due: Vec<(i64, Option<String>)> = due.collect::<rusqlite::Result<_>>()?;
        for (id, error) in &due {
            misc::outbox_hold(tx, *id, until, error.as_deref())?;
        }
        Ok(!due.is_empty())
    })
}

/// The store failed: that says nothing about what is in it.
pub(crate) fn store_failed(e: envelope_replica::Error) -> Error {
    use envelope_replica::Error as E;
    match e {
        E::Store(e) => Error::Unavailable(format!("the store failed: {e}")),
        E::Fenced => Error::Unavailable("another machine opened this mailbox".into()),
        // Trying again helps with none of the others: somebody has to look.
        e => Error::Internal(format!("the replica: {e}")),
    }
}

fn broken(e: envelope_core::Error) -> Error {
    Error::Internal(format!("the mailbox does not open: {e}"))
}
