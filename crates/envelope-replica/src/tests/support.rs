//! A database to replicate, a store that misbehaves, and dice.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use futures::stream::BoxStream;
use futures::{StreamExt, TryStreamExt};
use object_store::memory::InMemory;
use object_store::path::Path as ObjectPath;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    PutMultipartOptions, PutOptions, PutPayload, PutResult, UploadPart,
};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ffi};

use crate::Source;
use crate::hooks::Hooks;
use crate::log::{beside, path_of};

/// Numbers that only look random (SplitMix64), so a seed repeats a run.
#[derive(Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 up to, not including, `n`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// True once in `n` times.
    pub fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }

    pub fn fork(&mut self) -> Dice {
        Dice(self.next())
    }
}

/// A directory that is gone when this is.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        // Shared memory where there is some: thousands of rounds sync a lot.
        let base = match std::env::var_os("ENVELOPE_REPLICA_DIR") {
            Some(dir) => PathBuf::from(dir),
            None if Path::new("/dev/shm").is_dir() => PathBuf::from("/dev/shm"),
            None => std::env::temp_dir(),
        };
        let path = base.join(format!("envelope-replica-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub page_size: u32,
    pub auto_vacuum: u8,
    /// Pages the connection keeps before it writes uncommitted ones out.
    pub cache: u32,
    pub key: Option<u8>,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            page_size: 4096,
            auto_vacuum: 0,
            cache: 2000,
            key: None,
        }
    }
}

/// Opens a connection the way the engine does on a server.
pub fn connect(path: &Path, setup: &Setup) -> Connection {
    // SQLite says that it is ready a moment before SQLCipher is. The engine starts it alone, too.
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| drop(Connection::open_in_memory()));
    let conn = Connection::open(path).unwrap();
    if let Some(key) = setup.key {
        let key = format!("x'{}'", format!("{key:02x}").repeat(32));
        conn.pragma_update(None, "key", key).unwrap();
        conn.pragma_update(None, "cipher_page_size", setup.page_size)
            .unwrap();
    }
    // First, because setting `auto_vacuum` is a transaction.
    conn.execute_batch(&format!(
        "PRAGMA wal_autocheckpoint = 0;
         PRAGMA page_size = {};
         PRAGMA auto_vacuum = {};
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = {};
         PRAGMA busy_timeout = 5000;",
        setup.page_size, setup.auto_vacuum, setup.cache,
    ))
    .unwrap();
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .unwrap();
    conn
}

/// An open database, with a way to stop in the middle of a checkpoint.
pub struct TestDb {
    path: PathBuf,
    pub conn: Mutex<Connection>,
    /// The next checkpoint is the last thing that happens here.
    pub tear: AtomicBool,
    /// And this is written just before it, after all else was stored.
    pub late: Mutex<Option<&'static str>>,
    /// What it leaves.
    pub torn: Mutex<Option<Torn>>,
    pub dice: Mutex<Dice>,
    pub hooks: Hooks,
    /// The longest that the writer was held, in microseconds.
    pub held: AtomicU64,
    pub synced: Mutex<Synced>,
}

/// The files of a machine that stopped in the middle of a checkpoint.
pub struct Torn {
    /// The database file with some of the pages.
    pages: Vec<u8>,
    log: Vec<u8>,
    /// The last commit in them. Whoever writes does not know that it is over
    /// and may go on, but that did not happen.
    pub last: usize,
    /// It had not come to noting how the checkpoint went.
    pub early: bool,
}

impl Torn {
    pub fn write(&self, path: &Path) {
        std::fs::write(path, &self.pages).unwrap();
        std::fs::write(path_of(path), &self.log).unwrap();
        if self.early {
            // The state is written to two places in turn. Without the last
            // one, what was noted before the checkpoint counts.
            let state = beside(path, "-replica");
            let mut both = std::fs::read(&state).unwrap();
            let last = both.chunks_mut(4096).max_by_key(|one| one[32..40].to_vec());
            last.unwrap()[..32].fill(0);
            std::fs::write(&state, both).unwrap();
        }
    }
}

/// How much of the log a checkpoint synced, and the salt it had: only what is
/// after may be lost with the power.
#[derive(Debug, Clone, Default)]
pub struct Synced {
    salt: Vec<u8>,
    length: u64,
}

impl Synced {
    fn salt(log: &Path) -> Vec<u8> {
        let mut start = std::fs::read(log).unwrap_or_default();
        start.truncate(24);
        start.split_off(start.len().min(16))
    }

    pub fn all(log: &Path) -> Synced {
        Synced {
            salt: Synced::salt(log),
            length: std::fs::metadata(log).map_or(0, |m| m.len()),
        }
    }

    pub fn length(&self, log: &Path) -> u64 {
        match self.salt == Synced::salt(log) {
            true => self.length.max(32),
            false => 32,
        }
    }
}

impl TestDb {
    pub fn open(path: &Path, setup: &Setup, hooks: Hooks, dice: Dice) -> Arc<TestDb> {
        Arc::new(TestDb {
            path: path.to_path_buf(),
            conn: connect(path, setup).into(),
            tear: AtomicBool::new(false),
            late: Mutex::default(),
            torn: Mutex::new(None),
            dice: dice.into(),
            hooks,
            held: AtomicU64::new(0),
            synced: Mutex::default(),
        })
    }

    pub fn simple(path: &Path) -> Arc<TestDb> {
        TestDb::open(path, &Setup::default(), Hooks::default(), Dice::new(0))
    }

    pub fn run(&self, sql: &str) {
        self.conn.lock().unwrap().execute_batch(sql).unwrap();
    }
}

impl Source for TestDb {
    fn path(&self) -> &Path {
        &self.path
    }

    fn with_writer(&self, f: &mut dyn FnMut(&Connection)) {
        if self.tear.load(Ordering::SeqCst) && !self.hooks.dead() {
            // Everything was stored a moment ago. This gives others the time
            // to write something that is not.
            std::thread::sleep(Duration::from_millis(3));
        }
        let conn = self.conn.lock().unwrap();
        let start = std::time::Instant::now();
        let log = path_of(&self.path);
        if !self.tear.load(Ordering::SeqCst) || self.hooks.dead() {
            let written = || std::fs::metadata(&self.path).unwrap().modified().unwrap();
            let before = written();
            f(&conn);
            let held = start.elapsed().as_micros() as u64;
            self.held.fetch_max(held, Ordering::Relaxed);
            if written() != before {
                *self.synced.lock().unwrap() = Synced::all(&log);
            }
            return;
        }
        if let Some(sql) = self.late.lock().unwrap().take() {
            conn.execute_batch(sql).unwrap();
        }
        let others = || {
            conn.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        let seen = others();
        let before = std::fs::read(&self.path).unwrap();
        let frames = std::fs::read(&log).unwrap_or_default();
        f(&conn);
        let after = std::fs::read(&self.path).unwrap();
        if after == before {
            return;
        }
        if others() != seen {
            // Something else was written meanwhile, and is not in `frames`.
            // It was not the last one then.
            *self.synced.lock().unwrap() = Synced::all(&log);
            return;
        }
        // Some of the pages arrived before the machine stopped.
        let mut dice = self.dice.lock().unwrap();
        let share = dice.below(101);
        let mut mixed = after;
        for (new, old) in mixed.chunks_mut(512).zip(before.chunks(512)) {
            if new.len() == old.len() && dice.below(100) >= share {
                new.copy_from_slice(old);
            }
        }
        if dice.one_in(2) {
            // It had not come to setting the size.
            mixed.truncate(before.len().max(512));
        }
        let last = conn.query_row("SELECT n FROM meta", [], |r| r.get::<_, u32>(0));
        *self.torn.lock().unwrap() = Some(Torn {
            pages: mixed,
            log: frames,
            // Not every test counts.
            last: last.unwrap_or_default() as usize,
            early: dice.one_in(2),
        });
        self.hooks.kill();
    }
}

static NO_ROOM: AtomicBool = AtomicBool::new(false);
static GROW: OnceLock<ShmMap> = OnceLock::new();
type ShmMap =
    unsafe extern "C" fn(*mut ffi::sqlite3_file, c_int, c_int, c_int, *mut *mut c_void) -> c_int;

unsafe extern "C" fn grow(
    file: *mut ffi::sqlite3_file,
    region: c_int,
    size: c_int,
    extend: c_int,
    to: *mut *mut c_void,
) -> c_int {
    if region > 0 && NO_ROOM.load(Ordering::SeqCst) {
        return ffi::SQLITE_IOERR_SHMSIZE;
    }
    // SAFETY: it is what SQLite would have called.
    unsafe { GROW.get().unwrap()(file, region, size, extend, to) }
}

/// From now on, while [`no_room`] says so, a transaction fails when it brings
/// the log over 4062 frames: the index of the log would have to grow then, and
/// that is only after the last frame was written. One test at a time.
pub fn can_run_out(conn: &Connection) {
    let mut file: *mut ffi::sqlite3_file = std::ptr::null_mut();
    // SAFETY: SQLite stores a pointer to its file object, whose methods are a
    // table that is never changed or freed. Ours is a copy but for one.
    unsafe {
        let code = ffi::sqlite3_file_control(
            conn.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_FILE_POINTER,
            (&raw mut file).cast(),
        );
        assert_eq!(code, ffi::SQLITE_OK);
        let mut methods = std::ptr::read((*file).pMethods);
        GROW.get_or_init(|| methods.xShmMap.unwrap());
        methods.xShmMap = Some(grow);
        (*file).pMethods = Box::leak(Box::new(methods));
    }
}

pub fn no_room(none: bool) {
    NO_ROOM.store(none, Ordering::SeqCst);
}

/// What time it is, also where time does not really pass.
pub fn now() -> SystemTime {
    static START: LazyLock<(Instant, SystemTime)> =
        LazyLock::new(|| (Instant::now(), SystemTime::now()));
    let (start, time) = *START;
    let now = tokio::time::Instant::now().into_std();
    match now.checked_duration_since(start) {
        Some(since) => time + since,
        None => time - start.duration_since(now),
    }
}

/// How often what goes wrong, in percent.
#[derive(Debug, Clone, Copy, Default)]
pub struct Faults {
    /// Fails without having done anything.
    pub refuse: u64,
    /// Does it, sooner or later, but the answer is lost.
    pub forget: u64,
    pub slow: u64,
    /// Milliseconds that every request takes, there and back.
    pub far: u64,
    /// The client itself has a bug.
    pub panic: bool,
}

impl Faults {
    pub const NONE: Faults = Faults {
        refuse: 0,
        forget: 0,
        slow: 0,
        far: 0,
        panic: false,
    };
}

#[derive(Debug, Default)]
pub struct Counts {
    pub puts: AtomicU64,
    pub gets: AtomicU64,
    pub lists: AtomicU64,
    pub deletes: AtomicU64,
    pub sent: AtomicU64,
}

impl Counts {
    /// Requests that change something or list, each priced the same, and reads.
    pub fn now(&self) -> (u64, u64, u64) {
        (
            self.puts.load(Ordering::SeqCst),
            self.gets.load(Ordering::SeqCst),
            self.lists.load(Ordering::SeqCst),
        )
    }

    pub fn all(&self) -> u64 {
        let (puts, gets, lists) = self.now();
        puts + gets + lists + self.deletes.load(Ordering::SeqCst)
    }
}

struct Inner {
    store: InMemory,
    /// When each object was stored. The one in memory goes by real time.
    times: Mutex<HashMap<ObjectPath, SystemTime>>,
    faults: Mutex<(Faults, Dice)>,
    counts: Counts,
}

/// A store in memory that fails as the network does.
#[derive(Clone)]
pub struct Flaky(Arc<Inner>);

impl std::fmt::Debug for Flaky {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flaky")
    }
}

impl std::fmt::Display for Flaky {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flaky")
    }
}

fn lost(what: &str) -> object_store::Error {
    object_store::Error::Generic {
        store: "Flaky",
        source: what.into(),
    }
}

impl Flaky {
    pub fn new(dice: Dice) -> Flaky {
        Flaky(Arc::new(Inner {
            store: InMemory::new(),
            times: Mutex::default(),
            faults: Mutex::new((Faults::default(), dice)),
            counts: Counts::default(),
        }))
    }

    pub fn arc(&self) -> Arc<dyn ObjectStore> {
        Arc::new(self.clone())
    }

    pub fn set(&self, faults: Faults) {
        self.0.faults.lock().unwrap().0 = faults;
    }

    pub fn counts(&self) -> &Counts {
        &self.0.counts
    }

    pub fn inside(&self) -> &InMemory {
        &self.0.store
    }

    fn roll(&self) -> (bool, bool, Option<Duration>) {
        let mut guard = self.0.faults.lock().unwrap();
        let panic = guard.0.panic;
        if panic {
            drop(guard);
            panic!("the client of the store has a bug");
        }
        let (faults, dice) = &mut *guard;
        let slow = dice.below(100) < faults.slow;
        (
            dice.below(100) < faults.refuse,
            dice.below(100) < faults.forget,
            slow.then(|| Duration::from_millis(dice.below(20_000))),
        )
    }

    /// How long it takes to get there.
    fn way(&self) -> Duration {
        Duration::from_millis(self.0.faults.lock().unwrap().0.far) / 2
    }

    /// The answer needs its time too.
    fn listed(
        &self,
        found: BoxStream<'static, object_store::Result<ObjectMeta>>,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        let way = self.way();
        let this = self.clone();
        futures::stream::once(async move {
            tokio::time::sleep(way * 2).await;
            found
        })
        .flatten()
        .map_ok(move |mut meta| {
            let times = this.0.times.lock().unwrap();
            meta.last_modified = times[&meta.location].into();
            drop(times);
            meta
        })
        .boxed()
    }

    fn note(&self, location: &ObjectPath) {
        let mut times = self.0.times.lock().unwrap();
        times.insert(location.clone(), now());
    }

    async fn trouble<T>(
        &self,
        f: impl Future<Output = object_store::Result<T>>,
    ) -> object_store::Result<T> {
        let (refuse, forget, slow) = self.roll();
        let way = self.way();
        tokio::time::sleep(way + slow.unwrap_or_default()).await;
        if refuse {
            return Err(lost("refused"));
        }
        let result = f.await;
        tokio::time::sleep(way).await;
        if forget && result.is_ok() {
            return Err(lost("the answer was lost"));
        }
        result
    }
}

fn add(count: &AtomicU64, n: u64) {
    count.fetch_add(n, Ordering::SeqCst);
}

#[async_trait::async_trait]
impl ObjectStore for Flaky {
    async fn put_opts(
        &self,
        location: &ObjectPath,
        payload: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        add(&self.0.counts.puts, 1);
        add(&self.0.counts.sent, payload.content_length() as u64);
        let (refuse, forget, slow) = self.roll();
        let way = self.way();
        let (this, location) = (self.clone(), location.clone());
        // Once it is on its way it does not need the sender any more. It
        // arrives when that one has long given up waiting, or has stopped.
        let sent = tokio::spawn(async move {
            tokio::time::sleep(way + slow.unwrap_or_default()).await;
            if refuse {
                return Err(lost("refused"));
            }
            let result = this.0.store.put_opts(&location, payload, opts).await;
            if result.is_ok() {
                this.note(&location);
            }
            result
        });
        if forget {
            tokio::time::sleep(way * 2).await;
            return Err(lost("the answer was lost"));
        }
        let result = sent.await.unwrap();
        tokio::time::sleep(way).await;
        result
    }

    async fn put_multipart_opts(
        &self,
        location: &ObjectPath,
        opts: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        add(&self.0.counts.puts, 1);
        let upload = self
            .trouble(self.0.store.put_multipart_opts(location, opts))
            .await?;
        Ok(Box::new(FlakyUpload(
            self.clone(),
            location.clone(),
            upload,
        )))
    }

    async fn get_opts(
        &self,
        location: &ObjectPath,
        options: GetOptions,
    ) -> object_store::Result<GetResult> {
        add(&self.0.counts.gets, 1);
        self.trouble(self.0.store.get_opts(location, options)).await
    }

    async fn get_ranges(
        &self,
        location: &ObjectPath,
        ranges: &[Range<u64>],
    ) -> object_store::Result<Vec<Bytes>> {
        add(&self.0.counts.gets, 1);
        self.trouble(self.0.store.get_ranges(location, ranges))
            .await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<ObjectPath>>,
    ) -> BoxStream<'static, object_store::Result<ObjectPath>> {
        add(&self.0.counts.deletes, 1);
        let this = self.clone();
        self.0
            .store
            .delete_stream(locations)
            .map(move |deleted| match this.roll().1 {
                true => Err(lost("the answer was lost")),
                false => deleted,
            })
            .boxed()
    }

    fn list(
        &self,
        prefix: Option<&ObjectPath>,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        add(&self.0.counts.lists, 1);
        if self.roll().0 {
            return futures::stream::once(async { Err(lost("refused")) }).boxed();
        }
        self.listed(self.0.store.list(prefix))
    }

    fn list_with_offset(
        &self,
        prefix: Option<&ObjectPath>,
        offset: &ObjectPath,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        add(&self.0.counts.lists, 1);
        if self.roll().0 {
            return futures::stream::once(async { Err(lost("refused")) }).boxed();
        }
        self.listed(self.0.store.list_with_offset(prefix, offset))
    }

    async fn list_with_delimiter(
        &self,
        prefix: Option<&ObjectPath>,
    ) -> object_store::Result<ListResult> {
        add(&self.0.counts.lists, 1);
        self.trouble(self.0.store.list_with_delimiter(prefix)).await
    }

    async fn copy_opts(
        &self,
        from: &ObjectPath,
        to: &ObjectPath,
        options: CopyOptions,
    ) -> object_store::Result<()> {
        self.0.store.copy_opts(from, to, options).await
    }
}

#[derive(Debug)]
struct FlakyUpload(Flaky, ObjectPath, Box<dyn MultipartUpload>);

#[async_trait::async_trait]
impl MultipartUpload for FlakyUpload {
    fn put_part(&mut self, data: PutPayload) -> UploadPart {
        add(&self.0.0.counts.puts, 1);
        add(&self.0.0.counts.sent, data.content_length() as u64);
        let (store, part) = (self.0.clone(), self.2.put_part(data));
        Box::pin(async move { store.trouble(part).await })
    }

    async fn complete(&mut self) -> object_store::Result<PutResult> {
        add(&self.0.0.counts.puts, 1);
        let FlakyUpload(store, location, upload) = self;
        store
            .trouble(async {
                let result = upload.complete().await;
                store.note(location);
                result
            })
            .await
    }

    async fn abort(&mut self) -> object_store::Result<()> {
        self.2.abort().await
    }
}
