//! Which mailboxes are open. Everything about one person goes through one
//! small state: opening, closing and deleting never overlap, and whoever
//! comes meanwhile waits for what is under way.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use envelope_cloud::{Directory, Error, Result};
use futures::future::{BoxFuture, Shared};
use futures::{FutureExt, StreamExt, TryStreamExt, stream};
use parking_lot::Mutex;
use tokio::sync::{Notify, Semaphore, oneshot};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::commands::Commands;
use crate::copies::{self, Copies};
use crate::disk;
use crate::limits::{self, Limits};
use crate::memory::{self, Memory};
use crate::push::Pusher;
use crate::repeats::Repeats;
use crate::room::{Place, Room, Shut, Use, blocking};
use crate::runs::Runs;
use crate::sign_ins::SignIns;
use crate::{Config, Status};

/// Mailboxes opened at once: restoring one takes the store, the disk and a
/// processor.
const OPENING: usize = 16;
/// Of these, how many the start of the server opens by itself, so that people
/// who come meanwhile find room.
const WAKING: usize = 8;
/// Mailboxes that store their last changes at once as they close.
pub(crate) const STORING: usize = 64;
/// What closes by a time may be this much late.
const LATE: Duration = Duration::from_secs(2);
/// Why somebody does not get in who could at another time; for the log.
pub(crate) const FULL: &str = "no more mailboxes fit in the memory of this server";
/// Threads that have mailboxes rest, for a moment.
const RESTING: usize = 8;
/// Between two tries to store something as the server stops.
const AGAIN: Duration = Duration::from_secs(1);
/// Gives freed memory back to the system. That of the databases comes from the
/// C library, which keeps what is freed in between things that are not: all the
/// mailboxes would take for good what each took when it was used most.
fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: takes no pointers, and any thread may call it at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Does something on a thread of its own and not on one of those for requests:
/// just when memory runs out these may all be at work, and many more wait.
async fn aside(work: impl FnOnce() + Send + 'static) {
    let (done, wait) = oneshot::channel::<()>();
    let started = std::thread::Builder::new()
        .name("rest".into())
        .spawn(move || {
            work();
            drop(done);
        });
    match started {
        Ok(_) => drop(wait.await),
        Err(e) => tracing::error!("no thread to make room with: {e}"),
    }
}

/// How long things take and what they leave, so that tests need not wait.
#[derive(Clone)]
pub(crate) struct Timing {
    /// A room with nobody in it rests after this.
    pub rest: Duration,
    /// How often rooms are looked over: opened and closed…
    pub round: Duration,
    /// …and how soon again when something went wrong with one.
    pub soon: Duration,
    /// After a mailbox did not open, the next requests get the same answer for
    /// this long, instead of asking a store in trouble again and again.
    pub pause: Duration,
    /// A mailbox nobody wants running is closed when it was not used this long.
    pub let_go: Duration,
    /// Closing waits this long for requests under way…
    pub patience: Duration,
    /// …and this long for everything, the last copy to the store included.
    /// All mailboxes together have no longer when the server stops.
    pub closing: Duration,
    /// A command that takes longer than this gets its answer in a stream…
    pub plain: Duration,
    /// …with a sign of life this often.
    pub alive: Duration,
    /// Between comments on an event stream, and looks at its session.
    pub heartbeat: Duration,
    /// A request whose body does not go on for this long has broken off, and
    /// so has an answer that nobody takes any more of.
    pub stalls: Duration,
    /// A command that only reads may go on for this long after everybody who
    /// asked for it left.
    pub goes_on: Duration,
    /// How long what came with a key is not done again.
    pub remembers: Duration,
    /// What stays free on the volume of the mailboxes, by its size.
    pub kept_free: fn(u64) -> u64,
    /// After the server broke off again and again, no mailbox is opened by
    /// itself for this long.
    pub quiet: Duration,
    /// After it broke off just as it had opened some, they are opened this far
    /// apart.
    pub apart: Duration,
    /// One that has been open for this long has gone well.
    pub well: Duration,
    /// How full the memory is, looked at this often.
    pub memory: fn() -> Option<Memory>,
    pub measured: Duration,
    /// When it is tight, a mailbox rests as soon as nobody asked for anything
    /// for this long.
    pub rest_early: Duration,
    /// Mail of agents that is due as a mailbox opens waits for this long, and
    /// once more as long as that of some may still be to be stopped…
    pub agents_wait: Duration,
    /// …but no longer than this.
    pub agents_most: Duration,
    /// How long after a change to look at what notifications nobody needs any
    /// more: who goes through their mail reads several in a row.
    pub quietly: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            rest: Duration::from_secs(60),
            round: Duration::from_secs(60 * 60),
            soon: Duration::from_secs(15),
            pause: Duration::from_secs(2),
            let_go: Duration::from_secs(60 * 60),
            patience: Duration::from_secs(8),
            closing: Duration::from_secs(40),
            plain: Duration::from_secs(10),
            alive: Duration::from_secs(15),
            heartbeat: Duration::from_secs(20),
            stalls: Duration::from_secs(30),
            goes_on: Duration::from_secs(60),
            remembers: Duration::from_secs(10 * 60),
            kept_free: disk::kept_free,
            quiet: Duration::from_secs(15 * 60),
            apart: Duration::from_secs(1),
            well: Duration::from_secs(60),
            memory: Memory::now,
            measured: Duration::from_millis(500),
            rest_early: Duration::from_secs(5),
            agents_wait: Duration::from_secs(30),
            agents_most: Duration::from_secs(5 * 60),
            quietly: Duration::from_secs(3),
        }
    }
}

pub(crate) struct Inner {
    pub config: Config,
    pub directory: Arc<dyn Directory>,
    pub copies: Arc<dyn Copies>,
    pub commands: Arc<dyn Commands>,
    pub pusher: Option<Pusher>,
    pub sign_ins: SignIns,
    pub timing: Timing,
    people: Mutex<HashMap<Uuid, Arc<Person>>>,
    openings: Semaphore,
    /// See [`STORING`].
    pub storing: Semaphore,
    /// What all people together have in memory, see [`limits`]: large bodies,
    /// whole messages, and answers.
    pub large: Arc<Semaphore>,
    pub messages: Arc<Semaphore>,
    pub answers: Arc<Semaphore>,
    /// The server stops: nothing opens any more.
    stopping: CancellationToken,
    /// Rings when a mailbox closed and the store did not take its last changes.
    not_stored: Notify,
    /// Memory was given back since [`give_back_memory`] last ran.
    freed: AtomicBool,
    /// Mailboxes that are open, or on the way to or from there.
    there: AtomicUsize,
    /// The memory is full: only those get in whose mailbox is open.
    full: AtomicBool,
    /// How often somebody did not get in for that, see [`Rooms::refused`].
    ///
    /// [`Rooms::refused`]: crate::Rooms::refused
    pub refused: AtomicU64,
    /// What the next run of the server is to know. It goes to the disk: see
    /// [`Inner::note`].
    runs: Arc<Mutex<Runs>>,
    /// Held as long as this process uses the directory.
    _lock: File,
}

/// Somebody this process knows of.
pub(crate) struct Person {
    pub user: Uuid,
    pub limits: Limits,
    /// What they asked for with a key, lately.
    pub repeats: Arc<Repeats>,
    /// Held for moments only: what takes time runs beside it.
    state: Mutex<State>,
    /// Since when their last changes are on this disk only, because the store
    /// did not take them as the mailbox closed.
    unstored: Mutex<Option<Instant>>,
    /// This process had the mailbox open, or tried to.
    opened: AtomicBool,
    /// They deleted their account: from then on nothing opens the mailbox, and
    /// what is opening it stops.
    deleted: CancellationToken,
    /// Held while the mailbox is deleted, so that two who do it take turns.
    deleting: tokio::sync::Mutex<()>,
}

enum State {
    Closed,
    /// Did not open; the next try is not before this.
    Failed(Instant, Arc<Error>),
    Opening(Opening),
    Open(Arc<Room>),
    /// The room is there until its last changes are stored.
    Closing(Closing, Weak<Room>),
    /// Deleted: never opens again.
    Gone,
}

/// Why a room closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The server stops, and all mailboxes together have until then.
    Stopping(Instant),
    NobodyComes,
    /// Others need the memory. It opens again when there is some, or when its
    /// person comes.
    NoMemory,
    /// Nothing is copied to the store from it any more.
    CutOff,
    Deleted,
}

type Opening = Shared<BoxFuture<'static, Result<Arc<Room>, Arc<Error>>>>;
type Closing = Shared<BoxFuture<'static, ()>>;

/// An error for one more of those who waited for the same thing.
fn again(e: &Error) -> Error {
    match e {
        Error::SignedOut => Error::SignedOut,
        Error::Forbidden(why) => Error::Forbidden(why.clone()),
        Error::NotFound(what) => Error::NotFound(what.clone()),
        Error::Invalid(why) => Error::Invalid(why.clone()),
        Error::TooMany => Error::TooMany,
        Error::Unavailable(why) => Error::Unavailable(why.clone()),
        Error::Internal(why) => Error::Internal(why.clone()),
    }
}

/// Waits for this, but not once the mailbox is deleted.
pub(crate) async fn unless_deleted<T>(
    deleted: &CancellationToken,
    done: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        done = done => done,
        () = deleted.cancelled() => Err(Error::SignedOut),
    }
}

fn stopping() -> Error {
    Error::Unavailable("the server is stopping".into())
}

/// Holds the directory of mailboxes for this process. Two of them on the same
/// databases would each take the other's writes away.
fn lock(config: &Config) -> Result<File> {
    std::fs::create_dir_all(&config.data_dir)
        .and_then(|()| File::create(config.data_dir.join(".lock")))
        .map_err(|e| Error::Internal(format!("{}: {e}", config.data_dir.display())))
        .and_then(|file| match file.try_lock() {
            Ok(()) => Ok(file),
            Err(e) => Err(Error::Internal(format!(
                "{} is used by another envelope-server: {e}",
                config.data_dir.display()
            ))),
        })
}

impl Inner {
    pub fn new(
        config: Config,
        directory: Arc<dyn Directory>,
        copies: Arc<dyn Copies>,
        commands: Arc<dyn Commands>,
        pusher: Option<Pusher>,
        timing: Timing,
    ) -> Result<Arc<Inner>> {
        let lock = lock(&config)?;
        let runs = Runs::begin(&config.data_dir, envelope_core::db::now_ms());
        Ok(Arc::new(Inner {
            config,
            directory,
            copies,
            commands,
            pusher,
            sign_ins: SignIns::default(),
            timing,
            people: Mutex::new(HashMap::new()),
            openings: Semaphore::new(OPENING),
            storing: Semaphore::new(STORING),
            large: Arc::new(Semaphore::new(limits::LARGE_FOR_ALL)),
            messages: Arc::new(Semaphore::new(limits::MESSAGES_FOR_ALL)),
            answers: Arc::new(Semaphore::new(limits::ANSWERS_FOR_ALL)),
            stopping: CancellationToken::new(),
            not_stored: Notify::new(),
            freed: AtomicBool::new(false),
            there: AtomicUsize::new(0),
            full: AtomicBool::new(false),
            refused: AtomicU64::new(0),
            runs: Arc::new(Mutex::new(runs)),
            _lock: lock,
        }))
    }

    /// What this process keeps about a person. Only for people the directory
    /// vouched for: this stays for as long as the process runs.
    pub fn person(&self, user: Uuid) -> Arc<Person> {
        self.people
            .lock()
            .entry(user)
            .or_insert_with(|| {
                Arc::new(Person {
                    user,
                    limits: Limits::default(),
                    repeats: Repeats::new(self.timing.remembers),
                    state: Mutex::new(State::Closed),
                    unstored: Mutex::new(None),
                    opened: AtomicBool::new(false),
                    deleted: CancellationToken::new(),
                    deleting: tokio::sync::Mutex::new(()),
                })
            })
            .clone()
    }

    /// Whether there is room for files that people send or have made.
    pub fn has_room(&self) -> bool {
        disk::has_room(&self.config.data_dir, self.timing.kept_free)
    }

    /// The room of a person, opened when it is not open yet.
    pub async fn enter(self: &Arc<Inner>, user: Uuid) -> Result<Use> {
        let person = self.person(user);
        loop {
            // What to wait for, decided in one go.
            let (opening, closing) = {
                let mut state = person.state.lock();
                if self.stopping.is_cancelled() {
                    return Err(stopping());
                }
                if person.deleted.is_cancelled() {
                    return Err(Error::SignedOut);
                }
                match &*state {
                    State::Open(room) => return Ok(room.enter()),
                    State::Gone => return Err(Error::SignedOut),
                    State::Failed(until, e) if *until > Instant::now() => return Err(again(e)),
                    State::Opening(opening) => (Some(opening.clone()), None),
                    State::Closing(closing, _) => (None, Some(closing.clone())),
                    State::Closed | State::Failed(..) if self.is_full() => {
                        self.refused.fetch_add(1, Ordering::Relaxed);
                        return Err(Error::Unavailable(FULL.into()));
                    }
                    State::Closed | State::Failed(..) => {
                        let opening = self.start_opening(&person);
                        *state = State::Opening(opening.clone());
                        (Some(opening), None)
                    }
                }
            };
            if let Some(opening) = opening {
                opening.await.map_err(|e| again(&e))?;
            }
            if let Some(closing) = closing {
                closing.await;
            }
        }
    }

    /// The room of a person when it is open anyway. Looking does not use it.
    pub fn if_open(&self, user: Uuid) -> Option<Arc<Room>> {
        let person = self.people.lock().get(&user).cloned()?;
        match &*person.state.lock() {
            State::Open(room) => Some(room.clone()),
            _ => None,
        }
    }

    /// Whether what takes much of it has to wait.
    pub fn has_no_memory(&self) -> bool {
        (self.timing.memory)().is_some_and(|m| m.share() >= memory::FULL)
    }

    /// Whether nobody gets in any more whose mailbox is not open. Once it was
    /// full there has to be some room again, for more than one.
    fn is_full(&self) -> bool {
        let share = (self.timing.memory)().map_or(0, Memory::share);
        let there = self.there.load(Ordering::Relaxed);
        let was = self.full.load(Ordering::Relaxed);
        let full =
            share >= if was { memory::SHORT } else { memory::FULL } || there >= memory::mailboxes();
        if self.full.swap(full, Ordering::Relaxed) != full {
            if full {
                tracing::error!(
                    share,
                    mailboxes = there,
                    "this server is full: nobody else gets in"
                );
            } else {
                tracing::info!(share, mailboxes = there, "there is room for others again");
            }
        }
        full
    }

    /// Opening runs by itself: somebody who asks and goes away does not stop
    /// it half way, and all who ask meanwhile wait for the same one.
    fn start_opening(self: &Arc<Inner>, person: &Arc<Person>) -> Opening {
        self.there.fetch_add(1, Ordering::Relaxed);
        let task = tokio::spawn({
            let (inner, person) = (self.clone(), person.clone());
            async move {
                let user = person.user;
                let open = async {
                    let turn = async { inner.openings.acquire().await.map_err(Error::internal) };
                    let _turn = unless_deleted(&person.deleted, turn).await?;
                    let again = person.opened.swap(true, Ordering::Relaxed);
                    Room::open(&inner, user, again, &person.deleted).await
                };
                let result = AssertUnwindSafe(open)
                    .catch_unwind()
                    .await
                    .unwrap_or_else(|_| Err(Error::Internal("opening a mailbox panicked".into())));
                let mut state = person.state.lock();
                match result {
                    Ok(room) => {
                        *state = State::Open(room.clone());
                        // It is the replica's business again.
                        *person.unstored.lock() = None;
                        // Already? Then nobody found it here to close it.
                        if room.is_cut_off() {
                            inner.start_closing(&person, &mut state, Why::CutOff);
                        }
                        Ok(room)
                    }
                    Err(e) => {
                        if matches!(e, Error::SignedOut | Error::NotFound(_)) {
                            tracing::info!(%user, "a mailbox was not opened: nobody has it any more");
                        } else {
                            tracing::error!(%user, error = ?e, "a mailbox did not open");
                        }
                        inner.there.fetch_sub(1, Ordering::Relaxed);
                        let e = Arc::new(e);
                        *state = State::Failed(Instant::now() + inner.timing.pause, e.clone());
                        Err(e)
                    }
                }
            }
        });
        async move {
            task.await
                .unwrap_or_else(|e| Err(Arc::new(Error::Internal(e.to_string()))))
        }
        .boxed()
        .shared()
    }

    /// Closes the room that is open. The person's next request opens it again
    /// once this is done.
    fn start_closing(
        self: &Arc<Inner>,
        person: &Arc<Person>,
        state: &mut State,
        why: Why,
    ) -> Option<Closing> {
        let State::Open(room) = &*state else {
            return None;
        };
        let room = room.clone();
        let there = Arc::downgrade(&room);
        let task = tokio::spawn({
            let (inner, person) = (self.clone(), person.clone());
            async move {
                let user = person.user;
                let patience = match why {
                    // What is done there now lasts nowhere.
                    _ if why == Why::Deleted || room.is_lost() => Duration::ZERO,
                    _ => inner.timing.patience,
                };
                let until = match why {
                    Why::Stopping(until) => until,
                    _ => Instant::now() + inner.timing.closing,
                };
                let storing = (why != Why::Deleted).then_some(&inner.storing);
                let shut = AssertUnwindSafe(room.shut(patience, until, storing));
                let shut = shut
                    .catch_unwind()
                    .await
                    .unwrap_or_else(|_| Err(Error::Internal("closing a mailbox panicked".into())));
                if let Err(e) = &shut {
                    // It is all on this disk still, and goes to the store as
                    // the mailbox opens here again.
                    tracing::error!(%user, error = ?e, "the last changes of a mailbox were not stored");
                }
                // How long they have waited already is not to be forgotten.
                *person.unstored.lock() = shut.is_err().then(|| Instant::now() - room.behind());
                if shut.is_err() {
                    inner.not_stored.notify_one();
                }
                let unused = room.is_unused();
                drop(room);
                inner.there.fetch_sub(1, Ordering::Relaxed);
                inner.freed.store(true, Ordering::Relaxed);
                if why == Why::NobodyComes && matches!(shut, Ok(Shut::Stored)) && unused {
                    // The store has everything, and somebody else needs the disk.
                    let place = Place::new(&inner.config.data_dir, user);
                    let deleted = blocking(move || place.delete().map_err(Error::internal)).await;
                    if let Err(e) = deleted {
                        tracing::warn!(%user, error = ?e, "a mailbox stays on the disk");
                    }
                }
                *person.state.lock() = match why {
                    Why::Deleted => State::Gone,
                    _ => State::Closed,
                };
            }
        });
        let closing: Closing = async move {
            let _ = task.await;
        }
        .boxed()
        .shared();
        *state = State::Closing(closing.clone(), there);
        Some(closing)
    }

    /// Another machine has the mailbox of `room` now, or copying it broke.
    pub fn cut_off(self: &Arc<Inner>, room: &Arc<Room>) {
        let person = self.person(room.user);
        let mut state = person.state.lock();
        if matches!(&*state, State::Open(open) if Arc::ptr_eq(open, room)) {
            let taken = room.is_lost();
            tracing::warn!(user = %room.user, taken, "a mailbox is not replicated from here any more: closing");
            self.start_closing(&person, &mut state, Why::CutOff);
        }
    }

    // ----- keeping mailboxes running -----------------------------------------

    /// Opens the mailboxes that should run and keeps them running, lets go of
    /// those nobody wants any more, and has rooms rest. Runs until it is
    /// dropped.
    pub async fn keep(self: &Arc<Inner>) {
        let mut resting = tokio::time::interval(self.timing.rest);
        let all_tried = Notify::new();
        let look = async {
            let mut left_here = self.left_here().await;
            let again_and_again = self.runs.lock().in_a_loop();
            if let Some(times) = again_and_again {
                tracing::error!(
                    times,
                    "the server broke off again and again: for a while mailboxes open only when somebody comes"
                );
                tokio::time::sleep(self.timing.quiet).await;
            }
            // Soon again after trouble, a little later each time.
            let soon = self.timing.soon.min(self.timing.round);
            let mut pause = soon;
            loop {
                let fine = self.look(&mut left_here).await;
                all_tried.notify_one();
                if fine {
                    pause = soon;
                    // Changes that are only on this disk do not wait that long.
                    let trouble = self.not_stored.notified();
                    if tokio::time::timeout(self.timing.round, trouble)
                        .await
                        .is_err()
                    {
                        continue;
                    }
                }
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(self.timing.round);
            }
        };
        let rest = async {
            loop {
                resting.tick().await;
                // The last of the disk is for the databases. What somebody opens
                // is fetched as they do.
                envelope_core::set_fetch_ahead(self.has_room());
                self.rest(self.timing.rest).await;
                self.note_what_went_well().await;
            }
        };
        let memory = async {
            let mut measured = tokio::time::interval(self.timing.measured);
            measured.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                measured.tick().await;
                self.make_room().await;
            }
        };
        let suspects = async {
            all_tried.notified().await;
            self.open_suspects().await;
        };
        futures::join!(look, rest, memory, suspects);
    }

    /// Notes something for the next run of the server.
    async fn note(&self, what: impl FnOnce(&mut Runs) + Send + 'static) {
        let runs = self.runs.clone();
        let _ = tokio::task::spawn_blocking(move || what(&mut runs.lock())).await;
    }

    /// Opens the mailboxes that had just been opened when the server broke off,
    /// one at a time: should it happen again, it is known which one it was.
    async fn open_suspects(self: &Arc<Inner>) {
        let of_last_time = self.runs.lock().suspects();
        let mut left: VecDeque<Uuid> = of_last_time
            .into_iter()
            .filter_map(|(user, by_itself)| by_itself.then_some(user))
            .collect();
        if left.is_empty() {
            return;
        }
        let well = self.timing.well;
        // Until the others are out of it.
        tokio::time::sleep(well).await;
        while let Some(user) = left.pop_front() {
            if self.if_open(user).is_none() {
                tracing::warn!(%user, "opening a mailbox that had just been opened when the server broke off");
            }
            self.note(move |runs| {
                runs.went_well(Duration::ZERO);
                runs.tries([user]);
            })
            .await;
            let opened = self.enter(user).await.map(drop);
            tokio::time::sleep(well).await;
            match opened {
                Ok(()) | Err(Error::SignedOut | Error::NotFound(_)) => {
                    self.note(move |runs| runs.trusts(user)).await;
                }
                Err(_) => left.push_back(user),
            }
        }
    }

    fn all(&self) -> Vec<Arc<Person>> {
        self.people.lock().values().cloned().collect()
    }

    /// Whose mailboxes an earlier run of the server left on this disk. There may
    /// be changes in them that the store has not got, and once those are there
    /// and nobody comes, somebody else needs the disk.
    async fn left_here(&self) -> Vec<Uuid> {
        let dir = self.config.data_dir.clone();
        let found = blocking(move || {
            let names = std::fs::read_dir(dir).map_err(Error::internal)?;
            let names = names.flatten().map(|file| file.file_name());
            Ok(names.filter_map(|n| n.to_str()?.parse().ok()).collect())
        });
        found.await.unwrap_or_else(|e| {
            tracing::warn!(error = ?e, "cannot tell which mailboxes are on this disk");
            Vec::new()
        })
    }

    /// Gives back the disk of somebody the directory does not know. When the
    /// store does not either, they deleted their account, and the server broke
    /// off in the middle of it. When it does, [`Inner::erase`] is still to come,
    /// or one of the two is the wrong one. False when the store did not say.
    async fn forget(&self, user: Uuid) -> bool {
        let store = &self.config.store;
        match store.list(Some(&copies::place(user))).next().await {
            None => self.sweep(user).await,
            Some(Ok(_)) => {
                tracing::warn!(%user, "there is a mailbox of somebody whom the directory does not know");
            }
            Some(Err(e)) => {
                tracing::warn!(%user, "cannot tell whether a mailbox was deleted: {e}");
                return false;
            }
        }
        true
    }

    /// Deletes what there is on this disk of a deleted mailbox.
    async fn sweep(&self, user: Uuid) {
        let place = Place::new(&self.config.data_dir, user);
        if let Err(e) = blocking(move || place.delete().map_err(Error::internal)).await {
            tracing::error!(%user, error = ?e, "something of a deleted mailbox stays on the disk");
        }
    }

    /// One round; false when something failed and should be tried again soon.
    /// Those of `also` are opened as well, and stay in it until that worked.
    async fn look(self: &Arc<Inner>, also: &mut Vec<Uuid>) -> bool {
        let wanted = match self.directory.mailboxes().await {
            Ok(wanted) => wanted,
            Err(e) => {
                tracing::error!(error = ?e, "cannot tell which mailboxes should run");
                return false;
            }
        };
        let start = Instant::now();
        // Also those with changes that the store has not got.
        let people = self.all();
        let unstored = people.iter().filter(|p| p.unstored.lock().is_some());
        let mut open: HashSet<Uuid> = unstored.map(|p| p.user).collect();
        open.extend(&*also);
        open.extend(&wanted);
        let (suspects, careful) = {
            let runs = self.runs.lock();
            (runs.suspects(), runs.careful())
        };
        let closed: Vec<Uuid> = open
            .into_iter()
            .filter(|user| {
                let state = &self.person(*user).state;
                let closed = !matches!(*state.lock(), State::Open(_) | State::Gone);
                closed && !suspects.contains_key(user)
            })
            .collect();
        let left_out = AtomicUsize::new(0);
        let open = async |user: Uuid| {
            // What is left is for those who come.
            if (self.timing.memory)().is_some_and(|m| m.share() >= memory::TIGHT) {
                left_out.fetch_add(1, Ordering::Relaxed);
                return Some(user);
            }
            match self.enter(user).await {
                Ok(_) | Err(Error::SignedOut) => None,
                // Nobody has the key any more: trying again is no use.
                Err(Error::NotFound(_)) => (!self.forget(user).await).then_some(user),
                Err(_) => Some(user),
            }
        };
        let mut failed = HashSet::new();
        if careful {
            for user in closed.iter().copied() {
                // The last such line names the one, should it break off again.
                tracing::info!(%user, "opening a mailbox");
                self.note(move |runs| runs.tries([user])).await;
                failed.extend(open(user).await);
                tokio::time::sleep(self.timing.apart).await;
            }
        } else if !closed.is_empty() {
            let all = closed.clone();
            self.note(move |runs| runs.tries(all)).await;
            failed = stream::iter(closed.clone())
                .map(open)
                .buffer_unordered(WAKING)
                .filter_map(std::future::ready)
                .collect()
                .await;
        }
        also.retain(|user| failed.contains(user));
        if !closed.is_empty() {
            tracing::info!(
                opened = closed.len() - failed.len(),
                failed = failed.len(),
                without_memory = left_out.into_inner(),
                ms = start.elapsed().as_millis() as u64,
                "mailboxes woken"
            );
        }

        let wanted: HashSet<Uuid> = wanted.into_iter().collect();
        for person in self.all() {
            let mut state = person.state.lock();
            if let State::Open(room) = &*state
                && !wanted.contains(&person.user)
                && room.idle() >= self.timing.let_go
            {
                tracing::info!(user = %person.user, "nobody was here for long: closing");
                self.start_closing(&person, &mut state, Why::NobodyComes);
            }
        }
        failed.is_empty()
    }

    /// Has mailboxes rest that nobody asked for anything `lately`.
    pub async fn rest(&self, lately: Duration) {
        let (mut stirred, mut gone) = (Vec::new(), Vec::new());
        for person in self.all() {
            match &*person.state.lock() {
                State::Open(room) if room.quiet() >= lately && room.has_stirred() => {
                    stirred.push(room.clone());
                }
                State::Gone => gone.push(person.user),
                _ => {}
            }
        }
        if !stirred.is_empty() {
            self.freed.store(true, Ordering::Relaxed);
        }
        let each = stirred.len().div_ceil(RESTING).max(1);
        let resting = stirred.chunks(each).map(|some| {
            let some = some.to_vec();
            aside(move || some.iter().for_each(|room| room.rest()))
        });
        futures::future::join_all(resting).await;
        self.give_back().await;
        // What was still being fetched as it was deleted may have been put there
        // after.
        for user in gone {
            self.sweep(user).await;
        }
    }

    /// Notes for the next run which mailboxes have been open for a while, and
    /// did no harm.
    async fn note_what_went_well(&self) {
        let well = self.timing.well;
        let (any, suspects) = {
            let runs = self.runs.lock();
            (runs.tries_any(), runs.suspects())
        };
        if any {
            self.note(move |runs| runs.went_well(well)).await;
        }
        for user in suspects.into_keys() {
            // Its person came, and nothing happened.
            if self.if_open(user).is_some_and(|room| room.age() >= well) {
                self.note(move |runs| runs.trusts(user)).await;
            }
        }
    }

    /// Gives the system back what was freed, if anything was.
    async fn give_back(&self) {
        if self.freed.swap(false, Ordering::Relaxed) {
            aside(give_back_memory).await;
        }
    }

    /// Makes room in memory before there is none left, when the system would
    /// slow down everybody.
    async fn make_room(self: &Arc<Inner>) {
        let over = |share| (self.timing.memory)().filter(|m| m.share() >= share);
        let Some(memory) = over(memory::TIGHT) else {
            return;
        };
        // When all devices come back at once, it fills up within seconds.
        let lately = match memory.share() >= memory::SHORT {
            true => Duration::ZERO,
            false => self.timing.rest_early,
        };
        self.rest(lately).await;
        let Some(memory) = over(memory::SHORT) else {
            return;
        };
        // Those that were used longest ago go first.
        let mut unused: Vec<(Duration, Arc<Person>)> = self
            .all()
            .into_iter()
            .filter_map(|person| {
                let quiet = match &*person.state.lock() {
                    State::Open(room) if room.is_unused() => room.quiet(),
                    _ => return None,
                };
                Some((quiet, person))
            })
            .collect();
        unused.sort_by_key(|(quiet, _)| std::cmp::Reverse(*quiet));
        unused.truncate(memory.too_many(self.there.load(Ordering::Relaxed)));
        let closing: Vec<Closing> = unused
            .iter()
            .filter_map(|(_, person)| {
                self.start_closing(person, &mut person.state.lock(), Why::NoMemory)
            })
            .collect();
        if closing.is_empty() {
            return;
        }
        tracing::error!(
            share = memory.share(),
            mailboxes = closing.len(),
            "memory is short: mailboxes that nobody looks at close, and get no mail until there is room"
        );
        futures::future::join_all(closing).await;
        self.give_back().await;
    }

    /// Closes every room, for the server to stop. Streams end at once, and
    /// whoever asks for something from here on is told to come back.
    ///
    /// All of them at the same time: what is under way in one, such as a
    /// message on its way to a mail server, gets the time it needs and not
    /// what the others before it have left. Only storing goes by turns.
    pub async fn close(self: &Arc<Inner>) {
        let start = Instant::now();
        // Not each: when the store does not answer, they come in many rounds.
        let until = start + self.timing.closing;
        self.stopping.cancel();
        self.note(Runs::end).await;
        if (self.timing.memory)().is_some_and(|m| m.share() >= memory::TIGHT) {
            // Everything takes for ever once there is none left: first what
            // costs nothing to give back.
            let rest = self.rest(Duration::ZERO);
            let _ = tokio::time::timeout(self.timing.closing / 8, rest).await;
        }
        let open = AtomicUsize::new(0);
        let close = |person: Arc<Person>| {
            let open = &open;
            async move {
                let mut tries = 0;
                loop {
                    let waiting: BoxFuture<'static, ()> = {
                        let mut state = person.state.lock();
                        match &*state {
                            State::Open(room) => {
                                room.closing.cancel();
                                if tries == 0 {
                                    open.fetch_add(1, Ordering::Relaxed);
                                }
                                let why = Why::Stopping(until);
                                match self.start_closing(&person, &mut state, why) {
                                    Some(closing) => closing.boxed(),
                                    None => return,
                                }
                            }
                            State::Opening(opening) => opening.clone().map(drop).boxed(),
                            State::Closing(closing, _) => closing.clone().boxed(),
                            // The store has not got all of it, and the next
                            // server may be on a machine without this disk: it
                            // opens again and closes like the others, as often
                            // as there is time.
                            State::Closed | State::Failed(..)
                                if person.unstored.lock().is_some() && Instant::now() < until =>
                            {
                                tries += 1;
                                let opening = self.start_opening(&person);
                                *state = State::Opening(opening.clone());
                                let pause = if tries > 1 { AGAIN } else { Duration::ZERO };
                                opening.then(move |_| tokio::time::sleep(pause)).boxed()
                            }
                            State::Closed | State::Failed(..) | State::Gone => return,
                        }
                    };
                    // One that opens may take longer than there is time.
                    if tokio::time::timeout_at(until + LATE, waiting)
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        };
        let people = self.all();
        futures::future::join_all(people.iter().cloned().map(close)).await;
        let unstored = people.iter().filter(|p| p.unstored.lock().is_some());
        let unstored = unstored.count();
        if unstored > 0 {
            tracing::error!(
                mailboxes = unstored,
                "changes are only on this disk: the store did not take them. Do not throw it away"
            );
        }
        tracing::info!(
            mailboxes = open.into_inner(),
            ms = start.elapsed().as_millis() as u64,
            "mailboxes closed"
        );
    }

    /// Deletes the mailbox of a person, here and in the store. It closes at
    /// once, whatever is under way in it, and nothing opens it from here on.
    /// When something of it could not be deleted this is to be called again,
    /// as often as it takes, and by two at the same time as well.
    pub async fn erase(self: &Arc<Inner>, user: Uuid) -> Result<()> {
        let person = self.person(user);
        person.deleted.cancel();
        let _alone = person.deleting.lock().await;
        loop {
            let waiting: BoxFuture<'static, ()> = {
                let mut state = person.state.lock();
                match &*state {
                    State::Opening(opening) => opening.clone().map(drop).boxed(),
                    State::Closing(closing, _) => closing.clone().boxed(),
                    State::Open(_) => match self.start_closing(&person, &mut state, Why::Deleted) {
                        Some(closing) => closing.boxed(),
                        None => continue,
                    },
                    State::Closed | State::Failed(..) | State::Gone => {
                        *state = State::Gone;
                        break;
                    }
                }
            };
            waiting.await;
        }
        self.sign_ins.forget(user);
        self.note(move |runs| runs.trusts(user)).await;
        *person.unstored.lock() = None;
        // Both, also when one of them fails.
        let here = Place::new(&self.config.data_dir, user);
        let here = blocking(move || here.delete().map_err(Error::internal)).await;
        self.erase_stored(user).await?;
        here?;
        tracing::info!(%user, "mailbox deleted");
        Ok(())
    }

    async fn erase_stored(&self, user: Uuid) -> Result<()> {
        let failed = crate::room::store_failed;
        self.copies.erase(user).await.map_err(failed)?;
        let store = &self.config.store;
        let place = copies::place(user);
        let left = store.list(Some(&place)).map_ok(|o| o.location).boxed();
        store
            .delete_stream(left)
            .try_for_each(|_| std::future::ready(Ok(())))
            .await
            .map_err(|e| Error::Unavailable(format!("the store failed: {e}")))
    }

    /// Asked once a minute, and never waits for a mailbox that opens or closes.
    pub fn status(&self) -> Status {
        let mut status = Status::default();
        for person in self.all() {
            // Both at once, and in this order: as a mailbox opens or closes one
            // leaves it to the other to say what is not stored.
            let state = person.state.lock();
            let room = match &*state {
                State::Open(room) => {
                    status.mailboxes += 1;
                    status.streams += room.devices();
                    Some(room.clone())
                }
                State::Closing(_, room) => room.upgrade(),
                _ => None,
            };
            let unstored = person.unstored.lock().map(|since| since.elapsed());
            drop(state);
            let behind = room.map(|room| room.behind()).max(unstored);
            status.behind = status.behind.max(behind.unwrap_or_default());
        }
        status
    }

    /// The person or an agent changed something.
    pub fn touched(&self, user: Uuid) {
        if let Some(room) = self.if_open(user) {
            room.urgent();
        }
    }
}
