//! Keeps the copy of an open database current.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bytes::Bytes;
use futures::TryStreamExt;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;
use uuid::Uuid;

use crate::entry::{CLAIM, Digest, Header, PART, Place, encode, number};
use crate::hooks::Hooks;
use crate::local::{Ahead, FileIs, Local, Moving, Stamp, State, StateFile, Tail, sync_log};
use crate::log::{Log, Position, path_of};
use crate::store::{UPLOADS, create, delete, numbered, read, room, tail};
use crate::{Config, Error, Result, Source, blocking, raw, unix_ms};

/// How long an entry that only says who goes on is kept: a machine that comes
/// back must run into the one that followed its own last entry.
const KEEP_CLAIMS: u64 = 30 * 24 * 60 * 60 * 1000;
/// An entry that was deleted leaves its place free. So one that is stored where
/// it could be that old may come too late without running into anything, and
/// has to look at what is after it. That is when the newest entry was seen
/// longer ago than this; nothing is deleted until it is much older.
const SEEN_FOR: u64 = 10 * 60 * 1000;
/// And when the entry before was made longer ago than this by ourselves: what
/// somebody else stored after it begins with a claim.
const QUIET_FOR: u64 = 24 * 60 * 60 * 1000;
/// Nothing is deleted before it is this old, however little is to be kept.
const KEEP_AT_LEAST: u64 = 60 * 60 * 1000;
/// Parts of one upload that are on their way at once.
const PARTS_AT_ONCE: usize = 3;
/// What a writer waits for at once while the database file is read.
const READ_AT_ONCE: usize = 1024 * 1024;
/// How long a checkpoint, and with it the writer, waits for a reader.
const WAIT_FOR_READERS: Duration = Duration::from_millis(20);
/// After this many entries one right after the other there is a pause, and how
/// long that is at least and at most.
const IN_A_ROW: u32 = 16;
const PAUSE: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(10));

const NOTHING: u8 = 0;
const LAZY: u8 = 1;
const URGENT: u8 = 2;

/// Keeps the copy of one database current while it is open here.
///
/// Dropping it without [`Replica::close`] stops replication where it is, as a
/// crash would: what was not copied yet stays in the database's log.
pub struct Replica {
    shared: Arc<Shared>,
    requests: mpsc::UnboundedSender<Request>,
    worker: Option<JoinHandle<()>>,
    unused: oneshot::Receiver<Infallible>,
}

/// The database, for as long as anything here uses it: reading a file cannot
/// be called off, so a little of that can outlast the worker.
struct Used {
    source: Arc<dyn Source>,
    /// Goes with this, which whoever closes the database waits for.
    _last: oneshot::Sender<Infallible>,
}

impl std::ops::Deref for Used {
    type Target = dyn Source;

    fn deref(&self) -> &(dyn Source + 'static) {
        &*self.source
    }
}

struct Shared {
    /// What was committed since the log was last read: the most urgent of it.
    wanted: AtomicU8,
    wake: Notify,
    log: PathBuf,
    /// Up to where the log file is stored.
    stored: AtomicU64,
    batch: u64,
    /// What `behind` goes by. When the first change since the log was last read
    /// was made, and the first one that was read but is not stored: in
    /// milliseconds of `now`, 0 when there is none.
    unread: AtomicU64,
    unstored: AtomicU64,
    start: Instant,
    /// Another machine has it. Set before `fenced`, which says only that
    /// nothing is copied any more, for whatever reason.
    lost: AtomicBool,
    fenced: watch::Sender<bool>,
}

impl Shared {
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64 + 1
    }
}

type Answer = oneshot::Sender<Result<()>>;

enum Request {
    Flush(Answer),
    Close(Answer),
}

impl Replica {
    /// Starts replicating a database (one just restored, or a new one) under
    /// `prefix`. From here on, another machine's replica of it is fenced off.
    ///
    /// Fails with [`Error::Fenced`] when the store has changes that this
    /// database does not, because somebody else wrote them after it was
    /// restored. They cannot any more, so closing it, restoring and attaching
    /// again gets everything.
    pub async fn attach(
        store: Arc<dyn ObjectStore>,
        prefix: ObjectPath,
        source: Arc<dyn Source>,
        config: Config,
    ) -> Result<Replica> {
        let (last, unused) = oneshot::channel();
        let source = Arc::new(Used {
            source,
            _last: last,
        });
        let worker = Worker::start(store, prefix, source, config).await?;
        let shared = worker.shared.clone();
        let (requests, received) = mpsc::unbounded_channel();
        Ok(Replica {
            shared,
            requests,
            worker: Some(tokio::spawn(worker.run(received))),
            unused,
        })
    }

    /// Something was committed; it is copied within [`Config::lazy`].
    pub fn changed(&self) {
        // Much at once does not wait that long.
        if self.shared.wanted.load(Ordering::Acquire) < URGENT {
            let length = std::fs::metadata(&self.shared.log).map_or(0, |m| m.len());
            let waiting = length.saturating_sub(self.shared.stored.load(Ordering::Relaxed));
            let how = if waiting >= self.shared.batch {
                URGENT
            } else {
                LAZY
            };
            self.want(how);
        }
    }

    /// Something the person did was committed; it is copied within
    /// [`Config::quick`].
    pub fn urgent(&self) {
        self.want(URGENT);
    }

    fn want(&self, how: u8) {
        let shared = &self.shared;
        if shared.unread.load(Ordering::Acquire) == 0 {
            let first = (Ordering::AcqRel, Ordering::Relaxed);
            let _ = shared
                .unread
                .compare_exchange(0, shared.now(), first.0, first.1);
        }
        if self.shared.wanted.fetch_max(how, Ordering::AcqRel) < how {
            self.shared.wake.notify_one();
        }
    }

    /// How long the oldest change that is not in the store has been waiting;
    /// zero when nothing waits. It costs nothing to ask.
    ///
    /// Only storing it ends the wait: while the store fails this grows, and so
    /// it does for changes made after another machine took over, which never
    /// get there from here.
    pub fn behind(&self) -> Duration {
        let shared = &self.shared;
        // In this order: what is read goes from one to the other, and must not
        // be missed on the way.
        let unread = shared.unread.load(Ordering::Acquire);
        let unstored = shared.unstored.load(Ordering::Acquire);
        let oldest = [unread, unstored].into_iter().filter(|t| *t != 0).min();
        oldest.map_or(Duration::ZERO, |oldest| {
            Duration::from_millis(shared.now().saturating_sub(oldest))
        })
    }

    /// Copies everything committed so far, and returns once it is stored. That
    /// is one request to the store, or none when it is there already, and those
    /// that ask while another one is on its way share the next. After sixteen
    /// of them without a rest it takes a quarter of a second more, once.
    ///
    /// When it fails with [`Error::Store`], nobody knows whether it was stored.
    /// Copying goes on being tried, and this can be called again. That takes
    /// until the store's client gives up, which can be minutes. Whoever does
    /// not want to wait that long may drop this at any time.
    pub async fn flush(&self) -> Result<()> {
        self.ask(Request::Flush).await
    }

    /// Copies what is left and stops. The database may be closed after. If the
    /// store fails, what is left stays in the database's log, and is copied
    /// when it is attached again on this machine.
    pub async fn close(mut self) -> Result<()> {
        let result = self.ask(Request::Close).await;
        if let Some(worker) = &mut self.worker {
            // It lets go of the files here before it ends.
            let _ = worker.await;
        }
        let _ = (&mut self.unused).await;
        result
    }

    async fn ask(&self, request: impl FnOnce(Answer) -> Request) -> Result<()> {
        let (answer, answered) = oneshot::channel();
        if self.requests.send(request(answer)).is_ok()
            && let Ok(result) = answered.await
        {
            return result;
        }
        // Whoever hears that it is somebody else's deletes what is here. So
        // that has to be known, not only that nobody answers.
        Err(match self.shared.lost.load(Ordering::Acquire) {
            true => Error::Fenced,
            false => Error::Broken("there was no answer".into()),
        })
    }

    /// Resolves when another machine has taken the database over, or when it
    /// cannot be replicated any more for another reason. Either way it must
    /// not be used on, and can be restored and attached again. Which of the two
    /// it is, [`Replica::flush`] says: only after [`Error::Fenced`] is what is
    /// here worth nothing.
    pub async fn fenced(&self) {
        let mut fenced = self.shared.fenced.subscribe();
        // The sender is in `shared`, so this ends only when it is true.
        let _ = fenced.wait_for(|fenced| *fenced).await;
    }
}

impl Drop for Replica {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

/// What is remembered on the disk.
struct Disk {
    file: StateFile,
    state: State,
}

impl Disk {
    fn change(&mut self, change: impl FnOnce(&mut State)) -> Result<()> {
        let mut state = self.state.clone();
        change(&mut state);
        self.file.write(&state)?;
        self.state = state;
        Ok(())
    }
}

/// Up to where the store has everything.
#[derive(Debug, Clone, Copy)]
enum At {
    /// The file has it all: what comes next is at the start of a log.
    File,
    /// This position in the log, where what was read last began at `from`, or
    /// at the start of the log. `moved` when the file has all of it too, and
    /// SQLite may start the log over.
    Log {
        from: Option<Position>,
        to: Position,
        moved: bool,
    },
    /// Not known. The whole database has to go.
    Unclear,
}

/// An entry on its way.
#[derive(Debug, Clone)]
struct Made {
    header: Header,
    digest: Digest,
    bytes: Bytes,
    /// Of page data in an object of its own.
    parts: Vec<Digest>,
}

/// What the log has after what is stored.
enum Next {
    Nothing,
    /// What the log has between two places in it.
    Entry {
        made: Made,
        from: Position,
        to: Position,
        more: bool,
    },
    /// One transaction too large to keep in memory.
    Large {
        log: Log,
        pages: Vec<(u32, u32)>,
        size: u32,
        from: Position,
        to: Position,
    },
    /// It is not the log that was read before.
    Unclear,
}

/// Page data that is too much to be in memory at once.
trait Pages: Send + Sync + 'static {
    fn read(&self, offset: u64, to: &mut [u8]) -> Result<()>;
}

/// The pages of a large transaction, in the log.
struct InLog {
    log: Mutex<Log>,
    pages: Vec<(u32, u32)>,
}

impl Pages for InLog {
    fn read(&self, offset: u64, to: &mut [u8]) -> Result<()> {
        let log = lock(&self.log);
        let first = (offset / log.page_size as u64) as usize;
        for (page, to) in self.pages[first..].iter().zip(to.chunks_mut(log.page_size)) {
            log.read(*page, to)?;
        }
        Ok(())
    }
}

/// The database file, under what the log has.
struct InFile {
    source: Arc<Used>,
    page_size: usize,
    log: Option<(Mutex<Log>, HashMap<u32, u32>)>,
}

impl Pages for InFile {
    fn read(&self, offset: u64, to: &mut [u8]) -> Result<()> {
        let mut at = offset;
        for to in to.chunks_mut(READ_AT_ONCE) {
            // Through SQLite's own handle: closing one of ours would drop the
            // locks that this process has on the file.
            writer(&self.source, |conn| raw::read_file(conn, at, to))?;
            at += to.len() as u64;
        }
        let Some((log, pages)) = &self.log else {
            return Ok(());
        };
        let log = lock(log);
        let first = (offset / self.page_size as u64) as u32 + 1;
        for (page, to) in (first..).zip(to.chunks_mut(self.page_size)) {
            if let Some(frame) = pages.get(&page) {
                log.read((page, *frame), to)?;
            }
        }
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `f` with the connection that writes.
fn writer<T>(source: &Used, f: impl FnOnce(&rusqlite::Connection) -> Result<T>) -> Result<T> {
    let mut f = Some(f);
    let mut result = None;
    source.with_writer(&mut |conn| {
        if let Some(f) = f.take() {
            result = Some(f(conn));
        }
    });
    result.unwrap_or_else(|| Err(Error::Damaged("the database is closed".into())))
}

/// What reading the log needs to know.
#[derive(Clone)]
struct Reading {
    source: Arc<Used>,
    log: PathBuf,
    at: At,
    /// The file has only been written by us if it still looks like this.
    stamp: Option<Stamp>,
    /// The entry that would come next, without what depends on the pages.
    next: Header,
}

impl Reading {
    /// Reads what was committed after `at`.
    fn next(&self) -> Result<Next> {
        let next = self.in_log()?;
        // Only checkpoints write to the file, and only we make them. After one
        // by somebody else, the log may have started over with changes in the
        // file that we have not seen, or be empty.
        if Stamp::of(self.source.path())? != self.stamp {
            return Ok(Next::Unclear);
        }
        Ok(next)
    }

    fn in_log(&self) -> Result<Next> {
        let Some(log) = Log::open(&self.log)? else {
            return Ok(match self.at {
                At::File | At::Log { moved: true, .. } => Next::Nothing,
                _ => Next::Unclear,
            });
        };
        let from = match self.at {
            At::File => log.start(),
            At::Log { from, to, .. } if to.salt == log.salt() => {
                // A transaction can fail when all of it is written already,
                // because the index of the log cannot grow. It looks good until
                // the next one is written over it, and that may be shorter.
                if !log.leads(from.unwrap_or_else(|| log.start()), &to)? {
                    return Ok(Next::Unclear);
                }
                to
            }
            // Started over, as it may be once all of it is in the file.
            At::Log { moved: true, .. } => log.start(),
            At::Log { .. } | At::Unclear => return Ok(Next::Unclear),
        };
        let limit = PART / log.page_size;
        let found = log.committed(from, limit)?;
        Ok(if found.to == from {
            Next::Nothing
        } else if found.pages.len() > limit {
            Next::Large {
                log,
                pages: found.pages,
                size: found.size,
                from,
                to: found.to,
            }
        } else {
            let header = Header {
                page_size: log.page_size as u32,
                size: found.size,
                count: found.pages.len() as u32,
                log: Some(found.to),
                ..self.next.clone()
            };
            let numbers: Vec<u32> = found.pages.iter().map(|(page, _)| *page).collect();
            let made = Made::new(header, Vec::new(), &numbers, |data| {
                for (page, to) in found.pages.iter().zip(data.chunks_mut(log.page_size)) {
                    log.read(*page, to)?;
                }
                Ok(())
            })?;
            // The log starts over only with a new header, so if this is still
            // the old one, no frame was overwritten while we read.
            if !log.unchanged()? {
                return Err(Error::Damaged("the log changed while it was read".into()));
            }
            Next::Entry {
                made,
                from,
                to: found.to,
                more: found.more,
            }
        })
    }
}

impl Made {
    fn new(
        mut header: Header,
        parts: Vec<Digest>,
        pages: &[u32],
        fill: impl FnOnce(&mut [u8]) -> Result<()>,
    ) -> Result<Made> {
        if header.count > 0 {
            header.changed = header.seq;
            header.since += header.bytes();
        }
        let (bytes, digest) = encode(&header, &parts, pages, fill)?;
        Ok(Made {
            header,
            digest,
            bytes,
            parts,
        })
    }
}

/// How a checkpoint went.
enum Moved {
    /// More was written than fits into one entry; it has to be stored first.
    NotNow,
    Done {
        /// What was committed in the meantime. The file may have it already,
        /// so it has to be stored exactly as it is.
        made: Option<Box<Made>>,
        to: Position,
        /// All of the log is in the file.
        complete: bool,
        /// And the log is empty.
        emptied: bool,
        stamp: Option<Stamp>,
    },
    Failed(Error, Option<Stamp>),
}

struct Worker {
    store: Arc<dyn ObjectStore>,
    place: Place,
    source: Arc<Used>,
    config: Config,
    hooks: Hooks,
    shared: Arc<Shared>,
    disk: Arc<Mutex<Disk>>,
    epoch: Uuid,
    copy: Uuid,
    /// The newest entry, which is ours.
    tail: Tail,
    at: At,
    stamp: Option<Stamp>,
    unsent: Option<Made>,
    pace: Pace,
    waiting: Waiting,
    /// When this began, until the log was read once: what is in it by then has
    /// been waiting since before.
    began: Option<u64>,
    /// The entry whose state the database file is.
    file: Option<Tail>,
    /// The newest snapshot, the bytes of entries since, and when to clean up.
    snapshot: u64,
    since: u64,
    clean_at: u64,
    /// Pages of the database, in bytes; 0 until it is known.
    page_size: u32,
    /// What goes on beside copying: a snapshot, or deleting old ones. While it
    /// does there are no checkpoints, so the file does not change.
    jobs: JoinSet<Result<Job>>,
    /// No checkpoint before; readers kept the last one from finishing.
    checkpoint_after: Option<Instant>,
    checkpoint_wait: Duration,
    /// The store fails; not before.
    retry_at: Option<Instant>,
    failures: u32,
    closing: bool,
}

/// Since when changes have been waiting that are not stored. The log has what
/// waits, but not since when, so each reading of it leaves a mark here.
#[derive(Default)]
struct Waiting {
    /// How long the log was, and when the first change was made that is before
    /// that and after the mark before.
    marks: VecDeque<(u64, u64)>,
    /// Of the first change in an entry that was made already, or in a database
    /// that has to go as a whole; 0: there is none.
    held: u64,
}

impl Waiting {
    fn oldest(&self) -> u64 {
        let first = self.marks.front().map_or(0, |(_, since)| *since);
        match (first, self.held) {
            (0, one) | (one, 0) => one,
            (a, b) => a.min(b),
        }
    }

    fn mark(&mut self, length: u64, since: u64) {
        self.marks.push_back((length, since));
        // While the store fails there is one more with every try.
        if self.marks.len() > 64
            && let (Some(last), Some(other)) = (self.marks.pop_back(), self.marks.pop_back())
        {
            self.marks.push_back((last.0.max(other.0), other.1));
        }
    }

    /// Everything read so far goes in one entry, made at `now`.
    fn hold(&mut self, now: u64) {
        self.held = match self.oldest() {
            0 => now,
            since => since,
        };
        self.marks.clear();
    }
}

/// Leaves room for another machine that wants to take over. That one has to
/// read the newest entry before it can store the next, so while ours come one
/// right after the other it would always be too late.
#[derive(Default)]
struct Pace {
    /// When the last entry was stored.
    last: Option<Instant>,
    in_a_row: u32,
    /// What storing those took, all together.
    took: Duration,
}

impl Pace {
    /// Until when to wait before the next entry.
    fn pause(&mut self) -> Option<Instant> {
        // It takes the other one three or four requests.
        let pause = (self.took * 5 / self.in_a_row.max(1)).clamp(PAUSE.0, PAUSE.1);
        let until = self.last? + pause;
        let rested = until <= Instant::now();
        if !rested && self.in_a_row < IN_A_ROW {
            return None;
        }
        self.in_a_row = 0;
        self.took = Duration::ZERO;
        (!rested).then_some(until)
    }

    fn stored(&mut self, began: Instant) {
        self.last = Some(Instant::now());
        self.in_a_row += 1;
        self.took += began.elapsed();
    }
}

/// A job that is done.
enum Job {
    /// There is a snapshot of entry `seq`, up to which `since` bytes had been
    /// stored after the one before.
    Snapshot { seq: u64, since: u64 },
    /// Old copies are gone, and the next ones can go at this time.
    Cleaned(u64),
}

/// Tells whoever uses the database when nothing copies it any more, however
/// that came about.
struct Ends(Arc<Shared>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.fenced.send_replace(true);
    }
}

impl Worker {
    async fn start(
        store: Arc<dyn ObjectStore>,
        prefix: ObjectPath,
        source: Arc<Used>,
        config: Config,
    ) -> Result<Worker> {
        let place = Place::new(&prefix);
        let database = source.path().to_path_buf();
        let writes = source.clone();
        let (mut disk, local) = blocking(move || {
            let (file, state) = StateFile::open(&database)?;
            // After the power went, a transaction can be missing in the log
            // while later ones are there. SQLite stops at the gap. But when it
            // happens to write the same into it again, and what is done on
            // opening is often the same, the checksums of the later ones are
            // right once more. SQLite does not look there; we would.
            writer(&writes, |conn| raw::only_what_counts(conn, &database))?;
            let local = Local::look(&database, state.as_ref())?;
            let state = state.unwrap_or_else(State::new);
            Ok((Disk { file, state }, local))
        })
        .await?;
        let copy = disk.state.copy;
        let epoch = Uuid::now_v7();
        let hooks = config.hooks();
        hooks.point("attach: looked")?;

        // What restoring saw a moment ago saves asking again. If it is not the
        // newest any more, there is an entry in the place of ours.
        let seen = disk.state.seen.clone();
        let mut seen_at = disk.state.seen_at.saturating_mul(1000);
        let mut newest = match seen {
            Some(seen) if recent(seen_at) => Some(seen),
            seen => {
                seen_at = unix_ms();
                tail(&*store, &place, seen.as_ref()).await?
            }
        };
        let local = Arc::new(Mutex::new(local));
        let (tail, at) = loop {
            let (ahead, unclear) = match newest.clone() {
                // Nothing is stored, so it has to be all of it.
                None => {
                    if let Some(local) = &*lock(&local) {
                        local.sound()?;
                    }
                    (Some(Ahead::Unclear), true)
                }
                Some(newest) => {
                    let local = local.clone();
                    blocking(move || {
                        Ok(match &*lock(&local) {
                            Some(local) => match local.ahead_of(&newest)? {
                                None => (None, false),
                                // Without its log, there would be only this
                                // file with more in it than the store has.
                                ahead => (
                                    ahead,
                                    ahead == Some(Ahead::Unclear) || local.file_after(&newest),
                                ),
                            },
                            // New here, and so far nowhere else.
                            None => match newest.header.changed {
                                0 => (Some(Ahead::Unclear), true),
                                _ => (None, false),
                            },
                        })
                    })
                    .await?
                }
            };
            let old = newest.as_ref().map(|t| &t.header);
            let claim = Header {
                whole: false,
                page_size: old.map_or(0, |h| h.page_size),
                size: old.map_or(0, |h| h.size),
                count: 0,
                seq: old.map_or(0, |h| h.seq) + 1,
                time: old.map_or(0, |h| h.time).max(unix_ms()),
                epoch,
                copy,
                before: newest.as_ref().map(|t| t.digest).unwrap_or_default(),
                changed: old.map_or(0, |h| h.changed),
                log: match ahead {
                    Some(Ahead::Log(position)) => Some(position),
                    _ => None,
                },
                snapshot: old.map_or(0, |h| h.snapshot),
                since: old.map_or(0, |h| h.since),
                clean_at: old.map_or(0, |h| h.clean_at),
                outside: None,
            };
            let made = Made::new(claim, Vec::new(), &[], |_| Ok(()))?;
            // The entry names this copy, so the copy has to know its name, and
            // whether it is of any use to find out more from that entry.
            let unclear = unclear.then_some(made.header.seq);
            let database = source.path().to_path_buf();
            disk = blocking(move || {
                if unclear.is_some() {
                    sync_log(&database)?;
                }
                disk.change(|state| {
                    state.seen = newest;
                    state.unclear = unclear.unwrap_or(state.unclear);
                })?;
                Ok(disk)
            })
            .await?;
            hooks.point("attach: named")?;
            let seq = made.header.seq;
            let path = place.entry(seq);
            if !create(&*store, &path, made.bytes.clone()).await? {
                // It may be from somebody who still writes, and only sometimes
                // leaves the time to look at the newest and to come next.
                let now = unix_ms();
                let (there, later) = futures::try_join!(
                    read(&*store, &path),
                    numbered(&*store, &place.log, Some(seq))
                )?;
                // An answer that got lost is as good as one that did not.
                if there.as_ref().is_none_or(|e| e.digest != made.digest) {
                    let there = match later.last() {
                        Some(last) => read(&*store, &place.entry(last.seq)).await?,
                        None => there,
                    };
                    newest = match there {
                        Some(e) => Some(Tail {
                            header: e.header,
                            digest: e.digest,
                        }),
                        None => tail(&*store, &place, None).await?,
                    };
                    seen_at = now;
                    continue;
                }
            }
            if !recent(seen_at) {
                let now = unix_ms();
                if !numbered(&*store, &place.log, Some(seq)).await?.is_empty() {
                    newest = tail(&*store, &place, None).await?;
                    seen_at = now;
                    continue;
                }
            }
            hooks.point("attach: claimed")?;
            let claimed = Tail {
                header: made.header,
                digest: made.digest,
            };
            let (name, seq) = (&place.prefix, claimed.header.seq);
            tracing::debug!("{name}: claimed with entry {seq}, new here is {ahead:?}");
            match ahead {
                // From now on nobody else writes, so this is final.
                None => return Err(Error::Fenced),
                Some(ahead) => break (claimed, ahead),
            }
        };

        let local = lock(&local).take();
        let page_size = local.as_ref().map_or(0, Local::page_size);
        // Entries without pages do not change what it is.
        let file_is = (at == Ahead::File).then(|| tail.clone());
        let shared = Arc::new(Shared {
            wanted: AtomicU8::new(NOTHING),
            wake: Notify::new(),
            log: path_of(source.path()),
            stored: AtomicU64::new(0),
            batch: config.batch_bytes,
            unread: AtomicU64::new(0),
            unstored: AtomicU64::new(0),
            start: Instant::now(),
            lost: AtomicBool::new(false),
            fenced: watch::Sender::new(false),
        });
        let mut waiting = Waiting::default();
        if matches!(at, Ahead::Unclear) {
            waiting.held = shared.now();
            shared.unstored.store(waiting.held, Ordering::Release);
        }
        let file = local.and_then(|l| l.file);
        let stamp = {
            let database = source.path().to_path_buf();
            let known = file.as_ref().map(|f| f.stamp);
            blocking(move || Ok(known.map_or_else(|| Stamp::of(&database), |s| Ok(Some(s)))?))
                .await?
        };
        let began = shared.now();
        // The state on the disk as it was found, not as it was written down.
        let disk = blocking(move || {
            if disk.state.file != file || disk.state.moving.is_some() {
                disk.change(|state| {
                    state.file = file;
                    state.moving = None;
                })?;
            }
            Ok(disk)
        })
        .await?;
        Ok(Worker {
            store,
            place,
            source,
            shared,
            disk: Arc::new(disk.into()),
            epoch,
            copy,
            at: match at {
                Ahead::File => At::File,
                Ahead::Log(to) => At::Log {
                    from: Some(to),
                    to,
                    moved: false,
                },
                Ahead::Unclear => At::Unclear,
            },
            stamp,
            unsent: None,
            pace: Pace::default(),
            waiting,
            began: Some(began),
            file: file_is,
            snapshot: tail.header.snapshot,
            since: tail.header.since,
            clean_at: tail.header.clean_at,
            tail,
            page_size,
            jobs: JoinSet::new(),
            checkpoint_after: None,
            checkpoint_wait: Duration::from_secs(1),
            retry_at: None,
            failures: 0,
            closing: false,
            config,
            hooks,
        })
    }

    async fn run(mut self, mut requests: mpsc::UnboundedReceiver<Request>) {
        let _ends = Ends(self.shared.clone());
        // Opening the database may have written to it, and what the last crash
        // left in its log is waiting too.
        let mut due = Some(Instant::now() + self.config.quick);
        loop {
            let now = self.retry_at.or(due);
            tokio::select! {
                request = requests.recv() => match request {
                    None => return,
                    Some(Request::Flush(answer)) => {
                        due = None;
                        // What the others mean was committed as well by now.
                        let mut asking = vec![answer];
                        let mut close = None;
                        while let Ok(request) = requests.try_recv() {
                            match request {
                                Request::Flush(answer) => asking.push(answer),
                                Request::Close(answer) => {
                                    close = Some(answer);
                                    break;
                                }
                            }
                        }
                        if self.go(asking).await {
                            return;
                        }
                        if let Some(answer) = close {
                            return self.end(answer).await;
                        }
                    }
                    Some(Request::Close(answer)) => return self.end(answer).await,
                },
                () = self.shared.wake.notified() => {
                    let wait = match self.shared.wanted.load(Ordering::Acquire) {
                        NOTHING => continue,
                        LAZY => self.config.lazy,
                        _ => self.config.quick,
                    };
                    let at = Instant::now() + wait;
                    due = Some(due.map_or(at, |due| due.min(at)));
                }
                () = tokio::time::sleep_until(now.unwrap_or_else(Instant::now)), if now.is_some() => {
                    due = None;
                    if self.go(Vec::new()).await {
                        return;
                    }
                }
                Some(done) = self.jobs.join_next() => self.done(done),
            }
        }
    }

    /// Stores what was committed and says so to those that asked, and only then
    /// does what is due now and then. True when there is no going on.
    async fn go(&mut self, asking: Vec<Answer>) -> bool {
        let stored = self.ship().await;
        self.settle(&stored);
        if self.over(&stored) || stored.is_err() {
            let over = self.over(&stored);
            tell(asking, stored);
            return over;
        }
        tell(asking, stored);
        let tidied = self.tidy().await;
        self.settle(&tidied);
        self.over(&tidied)
    }

    async fn end(mut self, answer: Answer) {
        let result = self.finish().await;
        self.settle(&result);
        let _ = answer.send(result);
    }

    /// Whether there is nothing more to do here.
    fn over(&self, result: &Result<()>) -> bool {
        matches!(result, Err(Error::Fenced)) || self.hooks.dead()
    }

    fn settle(&mut self, result: &Result<()>) {
        let name = &self.place.prefix;
        match result {
            Ok(()) => {
                if self.failures > 0 {
                    tracing::info!("{name} is replicated again");
                }
                self.failures = 0;
                self.retry_at = None;
            }
            Err(Error::Fenced) => {
                self.shared.lost.store(true, Ordering::Release);
                tracing::warn!("{name} was taken over by another machine");
            }
            Err(e) => {
                if self.failures == 0 {
                    tracing::warn!("{name} could not be replicated, trying again: {e}");
                }
                // Twice as long each time, up to a minute, and not everybody
                // at the same moment.
                let wait =
                    Duration::from_secs(1 << self.failures.min(6)).min(Duration::from_secs(60));
                let spread = wait.mul_f64(f64::from(Uuid::new_v4().as_bytes()[0]) / 512.0);
                self.retry_at = Some(Instant::now() + wait - spread);
                self.failures += 1;
            }
        }
    }

    /// The header of the entry that comes next.
    fn next_header(&self) -> Header {
        Header {
            whole: false,
            page_size: self.tail.header.page_size,
            size: self.tail.header.size,
            count: 0,
            seq: self.tail.header.seq + 1,
            time: self.tail.header.time.max(unix_ms()),
            epoch: self.epoch,
            copy: self.copy,
            before: self.tail.digest,
            changed: self.tail.header.changed,
            log: None,
            snapshot: self.snapshot,
            since: self.since,
            clean_at: self.clean_at,
            outside: None,
        }
    }

    fn reading(&self) -> Reading {
        Reading {
            source: self.source.clone(),
            log: self.shared.log.clone(),
            at: self.at,
            stamp: self.stamp,
            next: self.next_header(),
        }
    }

    /// Stores everything that was committed before this was called.
    async fn ship(&mut self) -> Result<()> {
        // Before the log is read, so that nothing committed later is missed.
        self.shared.wanted.store(NOTHING, Ordering::Release);
        self.send().await?;
        while self.copy_log().await? {
            self.send().await?;
        }
        Ok(())
    }

    /// Does what is due now and then, once everything is stored.
    async fn tidy(&mut self) -> Result<()> {
        if self.checkpoint_due() {
            self.move_log().await?;
        }
        // One at a time. Deleting is due less often, so it goes first.
        self.clean();
        self.take_snapshot();
        Ok(())
    }

    /// Moves the log into the file, and stores what was new in it.
    async fn move_log(&mut self) -> Result<()> {
        for _ in 0..3 {
            if self.checkpoint().await? {
                return self.send().await;
            }
            // So much was written meanwhile that it has to be stored first.
            self.ship().await?;
        }
        Ok(())
    }

    /// Before the log is read: from here on this knows since when it waits,
    /// what is in it now. Returns how long the log is.
    fn look(&mut self) -> u64 {
        // Nobody else changes it while it is not 0.
        let since = self.shared.unread.load(Ordering::Acquire);
        if since != 0 {
            // First here, then gone there, and only then the length: whatever
            // is committed from now on says so again.
            if self.waiting.oldest() == 0 {
                self.shared.unstored.store(since, Ordering::Release);
            }
            self.shared.unread.store(0, Ordering::Release);
        }
        let length = std::fs::metadata(&self.shared.log).map_or(0, |m| m.len());
        if since != 0 {
            self.waiting.mark(length, since);
        }
        length
    }

    /// Lets `behind` know.
    fn say(&self) {
        let oldest = self.waiting.oldest();
        self.shared.unstored.store(oldest, Ordering::Release);
    }

    /// Stores the next entry from the log. True when there may be more.
    async fn copy_log(&mut self) -> Result<bool> {
        if matches!(self.at, At::Unclear) {
            return self.whole().await;
        }
        // What it takes in memory, which is known only after reading it.
        let length = self.look();
        let waiting = length.saturating_sub(self.shared.stored.load(Ordering::Relaxed));
        let room = room(&UPLOADS, waiting.min(PART as u64) as usize).await;
        let reading = self.reading();
        let next = blocking(move || reading.next()).await?;
        self.hooks.point("ship: read")?;
        let began = self.began.take();
        if matches!(next, Next::Entry { .. } | Next::Large { .. }) && self.waiting.oldest() == 0 {
            // Left from before, or nobody had the time to say so yet.
            let since = began.unwrap_or_else(|| self.shared.now());
            self.waiting.mark(length, since);
            self.say();
        }
        match next {
            Next::Nothing => {
                self.waiting.marks.clear();
                self.say();
                Ok(false)
            }
            Next::Entry {
                made,
                from,
                to,
                more,
            } => {
                let stored = self.store(&made).await?;
                drop(room);
                if stored {
                    self.advance(Some(from), to, made.header.page_size);
                }
                if stored && !more {
                    self.waiting.marks.clear();
                    self.say();
                }
                Ok(more || !stored)
            }
            Next::Large {
                log,
                pages,
                size,
                from,
                to,
            } => {
                drop(room);
                let id = Uuid::new_v4();
                let page_size = log.page_size as u32;
                let header = Header {
                    page_size,
                    size,
                    count: pages.len() as u32,
                    log: Some(to),
                    outside: Some(id),
                    ..self.next_header()
                };
                let numbers: Vec<u32> = pages.iter().map(|(page, _)| *page).collect();
                let pages = Arc::new(InLog {
                    log: log.into(),
                    pages,
                });
                let path = self.place.data(header.seq, id);
                let parts = upload(&*self.store, &path, header.bytes(), pages.clone()).await?;
                self.hooks.point("ship: large uploaded")?;
                let reading = self.reading();
                blocking(move || {
                    let same = lock(&pages.log).unchanged()?
                        && Stamp::of(reading.source.path())? == reading.stamp;
                    same.then_some(())
                        .ok_or_else(|| Error::Damaged("the log changed while it was read".into()))
                })
                .await?;
                let made = Made::new(header, parts, &numbers, |_| Ok(()))?;
                if self.store(&made).await? {
                    self.advance(Some(from), to, page_size);
                }
                Ok(true)
            }
            Next::Unclear => {
                tracing::warn!(
                    "{}: something else wrote to the database; all of it is copied again",
                    self.place.prefix
                );
                self.at = At::Unclear;
                Ok(true)
            }
        }
    }

    /// Everything up to `to` in the log is stored.
    fn advance(&mut self, from: Option<Position>, to: Position, page_size: u32) {
        self.at = At::Log {
            from,
            to,
            moved: false,
        };
        self.page_size = page_size;
        let end = end(&to, page_size);
        self.shared.stored.store(end, Ordering::Relaxed);
        while self.waiting.marks.front().is_some_and(|m| m.0 <= end) {
            self.waiting.marks.pop_front();
        }
        self.say();
    }

    /// Stores the entry that has to come first, if there is one.
    async fn send(&mut self) -> Result<()> {
        if let Some(made) = self.unsent.clone() {
            self.hooks.point("ship: sending")?;
            if !self.store(&made).await? {
                // The file has what never got into an entry.
                self.at = At::Unclear;
                self.file = None;
            } else {
                self.waiting.held = 0;
                self.say();
            }
            self.unsent = None;
        }
        Ok(())
    }

    /// Stores an entry in its place. False when one of ours is there already,
    /// from a try whose answer got lost, and what was to be stored has grown
    /// since: then that is the newest one, and the rest has to follow it.
    async fn store(&mut self, made: &Made) -> Result<bool> {
        if let Some(until) = self.pace.pause() {
            tokio::time::sleep_until(until).await;
        }
        let began = Instant::now();
        let path = self.place.entry(made.header.seq);
        let mut same = true;
        if !create(&*self.store, &path, made.bytes.clone()).await? {
            let there = read(&*self.store, &path)
                .await?
                .ok_or_else(|| Error::Damaged(format!("{path} vanished")))?;
            if there.header.epoch != self.epoch {
                return Err(Error::Fenced);
            }
            if there.digest != made.digest {
                same = false;
                self.since = there.header.since;
                if let Some(to) = there.header.log {
                    self.advance(None, to, there.header.page_size);
                }
                self.tail = Tail {
                    header: there.header,
                    digest: there.digest,
                };
            }
        }
        if unix_ms().saturating_sub(self.tail.header.time) > QUIET_FOR {
            let after = numbered(&*self.store, &self.place.log, Some(made.header.seq)).await?;
            if !after.is_empty() {
                return Err(Error::Fenced);
            }
        }
        self.hooks.point("ship: stored")?;
        self.pace.stored(began);
        if same {
            self.since = made.header.since;
            self.tail = Tail {
                header: made.header.clone(),
                digest: made.digest,
            };
        }
        let Header { seq, count, .. } = self.tail.header;
        tracing::debug!("{}: entry {seq} with {count} pages", self.place.prefix);
        Ok(same)
    }

    fn checkpoint_due(&self) -> bool {
        let At::Log {
            to, moved: false, ..
        } = self.at
        else {
            return false;
        };
        // A snapshot is made of the file, so the log has to be in it.
        (end(&to, self.page_size) >= self.config.log_bytes || self.snapshot_due())
            && self.jobs.is_empty()
            && self.checkpoint_after.is_none_or(|t| Instant::now() >= t)
    }

    /// Whether so much has come after the last snapshot that restoring takes
    /// longer than it should.
    fn snapshot_due(&self) -> bool {
        let Header {
            seq,
            size,
            page_size,
            ..
        } = self.tail.header;
        let size = u64::from(size) * u64::from(page_size);
        self.since >= self.config.snapshot_bytes.max(size / 2)
            || seq.saturating_sub(self.snapshot)
                >= self.config.snapshot_entries + size / PART as u64
    }

    /// Moves the log into the database file and starts a new one.
    ///
    /// Everything in the file must be in the store, or at least known, so that
    /// it can still be told what the file is. While the last entry was on its
    /// way more may have been committed; waiting for a moment when that is not
    /// so could take forever. So what is new is made into an entry here, with
    /// the writer held, and stored after. False when that would be too much.
    async fn checkpoint(&mut self) -> Result<bool> {
        let At::Log { to: from, .. } = self.at else {
            return Ok(true);
        };
        self.look();
        let (reading, disk, tail) = (self.reading(), self.disk.clone(), self.tail.clone());
        let hooks = self.hooks.clone();
        let source = self.source.clone();
        let moved = blocking(move || {
            writer(&source, |conn| {
                // It must not be written down that the file has what SQLite
                // does not put there.
                if let Err(e) = raw::only_what_counts(conn, source.path()) {
                    return Ok(Moved::Failed(e, Stamp::of(source.path())?));
                }
                let (made, to) = match reading.next()? {
                    Next::Nothing => (None, from),
                    Next::Entry {
                        made,
                        to,
                        more: false,
                        ..
                    } => (Some(Box::new(made)), to),
                    _ => return Ok(Moved::NotNow),
                };
                let (seq, digest, changed) = match &made {
                    Some(made) => (made.header.seq, made.digest, made.header.changed),
                    None => (tail.header.seq, tail.digest, tail.header.changed),
                };
                lock(&disk).change(|state| {
                    state.file = None;
                    state.moving = Some(Moving {
                        seq,
                        digest,
                        changed,
                        log: to,
                    });
                    state.used = Some(to);
                    state.seen = Some(tail.clone());
                    state.seen_at = 0;
                })?;
                hooks.point("checkpoint: noted")?;
                let result = raw::checkpoint(conn, WAIT_FOR_READERS);
                hooks.point("checkpoint: moved")?;
                let stamp = Stamp::of(source.path())?;
                let complete = matches!(result, Ok((true, _)));
                // Before the writer goes on. What a crash leaves after that
                // could be from a checkpoint by somebody else too, with more
                // in the file. If not all is in it, the log still has it all.
                lock(&disk).change(|state| {
                    state.file = stamp.filter(|_| complete).map(|stamp| FileIs {
                        seq,
                        digest,
                        changed,
                        stamp,
                    });
                    // `used` stays, even if the log is empty now: only the
                    // same log counts, and that one could be back after the
                    // power went, without its end.
                    state.moving = None;
                })?;
                Ok(match result {
                    Ok((complete, emptied)) => Moved::Done {
                        made,
                        to,
                        complete,
                        emptied,
                        stamp,
                    },
                    Err(e) => Moved::Failed(e, stamp),
                })
            })
        })
        .await?;
        if let Moved::Failed(e, stamp) = moved {
            // The log still has everything, so that is not lost, and what was
            // new in it is read again.
            tracing::warn!("{}: no checkpoint: {e}", self.place.prefix);
            self.stamp = stamp;
            self.file = None;
            self.checkpoint_later();
            return Ok(true);
        }
        let Moved::Done {
            made,
            to,
            complete,
            emptied,
            stamp,
        } = moved
        else {
            return Ok(false);
        };
        self.hooks.point("checkpoint: done")?;
        self.stamp = stamp;
        self.at = match emptied {
            true => At::File,
            false => At::Log {
                from: Some(to),
                to,
                moved: complete,
            },
        };
        let stored = match emptied {
            true => 0,
            false => end(&to, self.page_size),
        };
        self.shared.stored.store(stored, Ordering::Relaxed);
        let is = made.as_ref().map_or_else(
            || self.tail.clone(),
            |made| Tail {
                header: made.header.clone(),
                digest: made.digest,
            },
        );
        match &made {
            Some(_) => self.waiting.hold(self.shared.now()),
            None => self.waiting.marks.clear(),
        }
        self.say();
        self.unsent = made.map(|made| *made);
        if emptied {
            self.checkpoint_after = None;
            self.checkpoint_wait = Duration::from_secs(1);
        } else {
            self.checkpoint_later();
        }
        self.file = complete.then_some(is);
        Ok(true)
    }

    /// Somebody has been reading for long, or the disk is full. The log grows
    /// meanwhile, which does no harm, so it is tried less and less often.
    fn checkpoint_later(&mut self) {
        self.checkpoint_after = Some(Instant::now() + self.checkpoint_wait);
        self.checkpoint_wait = (self.checkpoint_wait * 2).min(Duration::from_secs(60));
    }

    /// Writes down which entry the database file is.
    async fn file_is(&self, is: Tail, stamp: Stamp) -> Result<()> {
        let (disk, tail) = (self.disk.clone(), self.tail.clone());
        blocking(move || {
            lock(&disk).change(|state| {
                state.file = Some(FileIs {
                    seq: is.header.seq,
                    digest: is.digest,
                    changed: is.header.changed,
                    stamp,
                });
                state.moving = None;
                state.seen = Some(tail);
                state.seen_at = 0;
            })
        })
        .await
    }

    /// Stores the whole database: a new one, or one of which it is not known
    /// what the store lacks. True when there may be more after it.
    async fn whole(&mut self) -> Result<bool> {
        self.jobs.shutdown().await;
        self.look();
        self.waiting.hold(self.shared.now());
        self.say();
        let source = self.source.clone();
        let log_path = self.shared.log.clone();
        let (disk, stored) = (self.disk.clone(), self.tail.header.seq);
        let (pages, size, to, stamp) = blocking(move || {
            // If the machine stops before all of it is stored, this has to be
            // done again then.
            if lock(&disk).state.unclear < stored {
                sync_log(source.path())?;
                lock(&disk).change(|state| state.unclear = stored)?;
            }
            let stamp = Stamp::of(source.path())?
                .ok_or_else(|| Error::Damaged("the database is gone".into()))?;
            let page_size = writer(&source, |conn| {
                raw::only_what_counts(conn, source.path())?;
                raw::page_size(conn)
            })?;
            if let Some(log) = Log::open(&log_path)? {
                let found = log.committed(log.start(), usize::MAX)?;
                if found.to.frames > 0 {
                    let pages = InFile {
                        source,
                        page_size: log.page_size,
                        log: Some((log.into(), found.pages.into_iter().collect())),
                    };
                    return Ok((pages, found.size, Some(found.to), stamp));
                }
            }
            let size = (stamp.length() / page_size as u64) as u32;
            let pages = InFile {
                source,
                page_size,
                log: None,
            };
            Ok((pages, size, None, stamp))
        })
        .await?;
        if size == 0 {
            // Nothing was ever written to it.
            self.waiting.held = 0;
            self.say();
            return Ok(false);
        }
        let mut header = Header {
            whole: true,
            page_size: pages.page_size as u32,
            size,
            count: size,
            log: to,
            ..self.next_header()
        };
        let pages = Arc::new(pages);
        let mut made = None;
        let mut parts = Vec::new();
        if header.bytes() <= PART as u64 {
            let _room = room(&UPLOADS, header.bytes() as usize).await;
            let (pages, header) = (pages.clone(), header.clone());
            made = Some(
                blocking(move || Made::new(header, Vec::new(), &[], |data| pages.read(0, data)))
                    .await?,
            );
        } else {
            let id = Uuid::new_v4();
            header.outside = Some(id);
            let path = self.place.data(header.seq, id);
            parts = upload(&*self.store, &path, header.bytes(), pages.clone()).await?;
        }
        let made = match made {
            Some(made) => made,
            None => Made::new(header, parts, &[], |_| Ok(()))?,
        };
        let database = self.source.path().to_path_buf();
        blocking(move || {
            let log = match &pages.log {
                Some((log, _)) => lock(log).unchanged()?,
                None => true,
            };
            (log && Stamp::of(&database)? == Some(stamp))
                .then_some(())
                .ok_or_else(|| Error::Damaged("the database changed while it was read".into()))
        })
        .await?;
        self.hooks.point("whole: read")?;

        // Now it is known what the files are, once that entry is stored.
        self.stamp = Some(stamp);
        self.page_size = made.header.page_size;
        self.at = match to {
            Some(to) => At::Log {
                from: None,
                to,
                moved: false,
            },
            None => At::File,
        };
        let stored = to.map_or(0, |to| end(&to, self.page_size));
        self.shared.stored.store(stored, Ordering::Relaxed);
        let is = Tail {
            header: made.header.clone(),
            digest: made.digest,
        };
        if to.is_none() {
            self.file_is(is.clone(), stamp).await?;
            self.file = Some(is);
        } else {
            let disk = self.disk.clone();
            blocking(move || {
                lock(&disk).change(|state| {
                    state.file = None;
                    state.moving = None;
                })
            })
            .await?;
            self.file = None;
        }
        self.unsent = Some(made.clone());
        if let Err(e) = self.send().await {
            // It can be read again, and while the store is down many of them
            // would be a lot to keep in memory.
            self.unsent = None;
            self.at = At::Unclear;
            return Err(e);
        }

        // What is in an object of its own can be a snapshot as well.
        if made.header.outside.is_some() && self.tail.digest == made.digest {
            let shown = Header {
                before: made.digest,
                log: None,
                ..made.header
            };
            let seq = shown.seq;
            let (bytes, _) = encode(&shown, &made.parts, &[], |_| Ok(()))?;
            match create(&*self.store, &self.place.snapshot(seq), bytes).await {
                Ok(_) => self.new_snapshot(seq, self.since),
                Err(e) => tracing::warn!("{}: no snapshot was made: {e}", self.place.prefix),
            }
        }
        Ok(true)
    }

    /// Starts taking a snapshot if there should be one. The database file is
    /// the state after some entry until the next checkpoint, which waits.
    fn take_snapshot(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        let header = &file.header;
        // One that is not stored yet can still turn out to be somebody else's.
        if !self.snapshot_due()
            || self.closing
            || !self.jobs.is_empty()
            || header.size == 0
            || header.seq <= self.snapshot
            || header.seq > self.tail.header.seq
        {
            return;
        }
        let shown = Header {
            whole: true,
            count: header.size,
            before: file.digest,
            log: None,
            outside: None,
            ..header.clone()
        };
        let (store, place) = (self.store.clone(), self.place.clone());
        let (source, stamp) = (self.source.clone(), self.stamp);
        let (known, hooks) = (self.snapshot, self.hooks.clone());
        self.jobs.spawn(async move {
            // One may have been stored right before the last crash or move, so
            // that no entry says so. Large ones are worth asking.
            if let Some(newer) = numbered(&*store, &place.snapshots, Some(known))
                .await?
                .pop()
                && let Some(there) = read(&*store, &place.snapshot(newer.seq)).await?
            {
                return Ok(Job::Snapshot {
                    seq: newer.seq,
                    since: match there.header.snapshot == known {
                        true => there.header.since,
                        false => u64::MAX,
                    },
                });
            }
            let Header { seq, since, .. } = shown;
            snapshot(&*store, &place, source, stamp, shown, &hooks).await?;
            Ok(Job::Snapshot { seq, since })
        });
    }

    fn done(&mut self, done: Result<Result<Job>, tokio::task::JoinError>) {
        let name = &self.place.prefix;
        match done {
            Ok(Ok(Job::Snapshot { seq, since })) => self.new_snapshot(seq, since),
            Ok(Ok(Job::Cleaned(next))) => self.clean_at = next,
            // Both are tried again, with the next entry or checkpoint.
            Ok(Err(e)) => tracing::warn!("{name}: no snapshot, or no old one deleted: {e}"),
            Err(e) if e.is_cancelled() => {}
            Err(e) => tracing::error!("{name}: no snapshot, or no old one deleted: {e}"),
        }
    }

    /// There is a snapshot of entry `seq`, up to which `since` bytes had been
    /// stored after the one before.
    fn new_snapshot(&mut self, seq: u64, since: u64) {
        self.snapshot = seq;
        self.since = self.since.saturating_sub(since);
        if self.clean_at == 0 {
            // What is older can go when this one is old enough to be the only
            // one needed.
            self.clean_at = unix_ms() + keep(&self.config);
        }
    }

    /// Deletes old copies if there are any. That takes a listing of everything,
    /// so it is known when to do it, and it happens with the next change after:
    /// a database that is idle costs a little space, but no requests.
    fn clean(&mut self) {
        if self.clean_at == 0 || unix_ms() < self.clean_at || self.closing || !self.jobs.is_empty()
        {
            return;
        }
        let (store, place) = (self.store.clone(), self.place.clone());
        let (keep, hooks) = (keep(&self.config), self.hooks.clone());
        self.jobs.spawn(async move {
            let next = clean(&*store, &place, keep).await?;
            hooks.point("cleaned")?;
            Ok(Job::Cleaned(next))
        });
    }

    /// Stores what is left, and leaves the files here tidy.
    async fn finish(&mut self) -> Result<()> {
        // Snapshots can wait until the database is open again.
        self.closing = true;
        self.jobs.shutdown().await;
        self.ship().await?;
        // With the log in the file, there is less to look at when the database
        // is opened again, and it can be brought forward when it was open
        // elsewhere in the meantime.
        if matches!(self.at, At::Log { moved: false, .. }) {
            self.move_log().await?;
        }
        let (disk, tail) = (self.disk.clone(), self.tail.clone());
        blocking(move || {
            lock(&disk).change(|state| {
                state.seen = Some(tail);
                state.seen_at = 0;
            })
        })
        .await
    }
}

/// Tells all of them. An error cannot be copied, but what it says can.
fn tell(asking: Vec<Answer>, result: Result<()>) {
    let mut asking = asking.into_iter();
    let last = asking.next_back();
    for answer in asking {
        let _ = answer.send(match &result {
            Ok(()) => Ok(()),
            Err(Error::Fenced) => Err(Error::Fenced),
            Err(Error::Store(e)) => Err(Error::Store(object_store::Error::Generic {
                store: "replica",
                source: e.to_string().into(),
            })),
            Err(Error::Io(e)) => Err(Error::Io(std::io::Error::new(e.kind(), e.to_string()))),
            Err(Error::Damaged(why)) => Err(Error::Damaged(why.clone())),
            Err(e) => Err(Error::Damaged(e.to_string())),
        });
    }
    if let Some(answer) = last {
        let _ = answer.send(result);
    }
}

/// Deletes what is not needed any more to bring back any state of the time
/// `keep`: everything before the newest snapshot older than that. Returns when
/// there will be more to delete, or 0.
async fn clean(store: &dyn ObjectStore, place: &Place, keep: u64) -> Result<u64> {
    let now = unix_ms();
    let old = now.saturating_sub(keep);
    let mut snapshots = Vec::new();
    let mut found = Vec::new();
    let mut listing = store.list(Some(&place.prefix));
    while let Some(meta) = listing.try_next().await? {
        let Some(seq) = number(&meta.location) else {
            continue;
        };
        let time = meta.last_modified.timestamp_millis().max(0) as u64;
        if meta.location.prefix_matches(&place.snapshots) {
            snapshots.push((seq, time));
        }
        // An entry without pages has a size of its own.
        let claim = meta.size == CLAIM && meta.location.prefix_matches(&place.log);
        let fences = claim && time.saturating_add(KEEP_CLAIMS) > now;
        found.push((seq, meta.location, fences));
    }
    drop(listing);
    snapshots.sort_unstable();
    if let Some((first, _)) = snapshots.iter().rev().find(|(_, time)| *time <= old) {
        let gone: Vec<ObjectPath> = found
            .into_iter()
            .filter(|(seq, _, fences)| seq < first && !fences)
            .map(|(_, path, _)| path)
            .collect();
        tracing::debug!("{}: {} old objects go", place.prefix, gone.len());
        delete(store, gone).await?;
    }
    Ok(snapshots
        .iter()
        .find(|(_, time)| *time > old)
        .map_or(0, |(_, time)| time + keep))
}

/// How long what is not needed any more is kept, in milliseconds.
fn keep(config: &Config) -> u64 {
    (config.keep.as_millis() as u64).max(KEEP_AT_LEAST)
}

/// Whether what was the newest entry then is still sure to be followed by one
/// if it is not the newest any more. A clock that went back does not count.
fn recent(seen_at: u64) -> bool {
    let now = unix_ms();
    seen_at <= now && now - seen_at < SEEN_FOR
}

/// Where in the log file `position` is.
fn end(position: &Position, page_size: u32) -> u64 {
    32 + u64::from(position.frames) * (24 + u64::from(page_size))
}

/// Stores page data in an object of its own, reading it a part at a time.
async fn upload(
    store: &dyn ObjectStore,
    path: &ObjectPath,
    total: u64,
    pages: Arc<dyn Pages>,
) -> Result<Vec<Digest>> {
    let mut upload = store.put_multipart(path).await?;
    let mut parts = Vec::new();
    // Each part goes on by itself, whatever this waits for.
    let mut sending: JoinSet<object_store::Result<()>> = JoinSet::new();
    let sent = async {
        let mut offset = 0;
        while offset < total {
            while sending.len() >= PARTS_AT_ONCE {
                joined(sending.join_next().await)?;
            }
            let length = (total - offset).min(PART as u64) as usize;
            let room = room(&UPLOADS, length).await;
            let pages = pages.clone();
            let (data, digest) = blocking(move || {
                let mut data = vec![0; length];
                pages.read(offset, &mut data)?;
                let digest = Digest::of(&data);
                Ok((Bytes::from(data), digest))
            })
            .await?;
            parts.push(digest);
            let part = upload.put_part(data.into());
            sending.spawn(async move {
                let result = part.await;
                drop(room);
                result
            });
            offset += length as u64;
        }
        while !sending.is_empty() {
            joined(sending.join_next().await)?;
        }
        upload.complete().await?;
        Ok(())
    }
    .await;
    match sent {
        Ok(()) => Ok(parts),
        Err(e) => {
            // Parts that stay cost money; the bucket's own rules catch those
            // that this does not get to.
            sending.shutdown().await;
            let _ = upload.abort().await;
            Err(e)
        }
    }
}

fn joined(part: Option<Result<object_store::Result<()>, tokio::task::JoinError>>) -> Result<()> {
    match part {
        None => Ok(()),
        Some(Ok(result)) => Ok(result?),
        Some(Err(e)) => Err(Error::Io(std::io::Error::other(e))),
    }
}

/// Stores the database file as a snapshot of the entry that `header` is about.
async fn snapshot(
    store: &dyn ObjectStore,
    place: &Place,
    source: Arc<Used>,
    stamp: Option<Stamp>,
    mut header: Header,
    hooks: &Hooks,
) -> Result<()> {
    let pages = Arc::new(InFile {
        source: source.clone(),
        page_size: header.page_size as usize,
        log: None,
    });
    let total = header.bytes();
    let seq = header.seq;
    let _room;
    let bytes = if total <= PART as u64 {
        _room = room(&UPLOADS, total as usize).await;
        blocking(move || Ok(encode(&header, &[], &[], |data| pages.read(0, data))?.0)).await?
    } else {
        let id = Uuid::new_v4();
        header.outside = Some(id);
        let parts = upload(store, &place.data(seq, id), total, pages).await?;
        encode(&header, &parts, &[], |_| Ok(()))?.0
    };
    hooks.point("snapshot: read")?;
    // If anybody wrote to the file meanwhile, this is no state it ever had.
    let same = blocking(move || Ok(Stamp::of(source.path())? == stamp)).await?;
    if !same {
        return Err(Error::Damaged("the database file was written to".into()));
    }
    // If there is one already, it is of the same state.
    create(store, &place.snapshot(seq), bytes).await?;
    hooks.point("snapshot: stored")
}
