//! Random histories: writes, checkpoints, crashes at every step, power cuts,
//! stores that fail, machines that take over from each other. After each
//! change the contents are remembered by a number that is in the database too,
//! so whatever comes back can be compared with what was committed then, and
//! with what was promised to be stored.
//!
//! `ENVELOPE_REPLICA_SECONDS` makes it run longer, `ENVELOPE_REPLICA_SEED`
//! repeats one run and says what it does.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use object_store::path::Path as ObjectPath;
use rusqlite::{Connection, params};

use super::support::{Dice, Faults, Flaky, Folder, Setup, Synced, TestDb, connect};
use crate::entry::Digest;
use crate::hooks::Hooks;
use crate::local::StateFile;
use crate::log::{beside, path_of};
use crate::restore::restore_with;
use crate::{Config, Error, Replica};

fn number(conn: &Connection) -> usize {
    let n: i64 = conn
        .query_row("SELECT n FROM meta", [], |r| r.get(0))
        .unwrap();
    n as usize
}

/// All that is in the database.
fn contents(conn: &Connection) -> Digest {
    let mut all = Vec::new();
    let mut statement = conn
        .prepare_cached("SELECT id, name, body FROM items ORDER BY id")
        .unwrap();
    let mut rows = statement.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        all.extend_from_slice(&row.get::<_, i64>(0).unwrap().to_be_bytes());
        all.extend_from_slice(row.get_ref(1).unwrap().as_bytes().unwrap());
        all.push(0);
        all.extend_from_slice(row.get_ref(2).unwrap().as_blob().unwrap());
        all.push(0);
    }
    Digest::of(&all)
}

fn sound(conn: &Connection) -> bool {
    let answer: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    answer == "ok"
}

struct Open {
    machine: usize,
    db: Arc<TestDb>,
    replica: Replica,
    hooks: Hooks,
    readers: Vec<Connection>,
}

struct World {
    dice: Dice,
    folder: Folder,
    store: Flaky,
    prefix: ObjectPath,
    setup: Setup,
    config: Config,
    /// The contents after each commit of the history that counts.
    states: Vec<Digest>,
    /// The last commit that is promised to be stored.
    durable: Option<usize>,
    /// What the disk of a machine must have, as long as nobody else went on.
    holds: [Option<usize>; 3],
    synced: [Synced; 3],
    /// A machine that others took over from, and that has not found out yet.
    old: Option<Open>,
    /// Somebody else made a checkpoint, and nothing was stored since. After a
    /// crash there is no telling then whether the disk is ahead or behind.
    doubt: bool,
    /// Somebody else made a checkpoint at any time. How far it went is not
    /// written down anywhere.
    foreign: bool,
    /// The disk of a machine lost what it had said it has.
    lied: [bool; 3],
    faulty: bool,
    said: Arc<Mutex<Vec<String>>>,
    talk: bool,
    crashes: Arc<Mutex<BTreeMap<&'static str, u64>>>,
}

/// Where a run stopped for the last time, by name.
type Crashes = Arc<Mutex<BTreeMap<&'static str, u64>>>;

impl World {
    fn new(seed: u64, talk: bool, said: Arc<Mutex<Vec<String>>>, crashes: Crashes) -> World {
        let mut dice = Dice::new(seed);
        let setup = Setup {
            page_size: dice.pick(&[1024, 1024, 4096, 4096, 4096, 8192, 65536]),
            auto_vacuum: dice.pick(&[0, 0, 1, 2]),
            cache: dice.pick(&[2000, 2000, 10]),
            key: (!dice.one_in(3)).then(|| dice.next() as u8),
        };
        let unit = u64::from(setup.page_size);
        let config = Config {
            batch_bytes: unit * dice.pick(&[2, 20, 1000]),
            log_bytes: unit * dice.pick(&[1, 4, 16, 64]),
            snapshot_bytes: unit * dice.pick(&[1, 8, 64]),
            snapshot_entries: dice.pick(&[2, 10, 50]),
            keep: Duration::from_secs(dice.pick(&[0, 0, 3 * 3600, 86_400])),
            ..Config::default()
        };
        let store = Flaky::new(dice.fork());
        let mut world = World {
            dice,
            folder: Folder::new(&format!("model-{seed:x}")),
            store,
            prefix: ObjectPath::from("somebody/mailbox"),
            setup,
            config,
            states: Vec::new(),
            durable: None,
            holds: [None; 3],
            synced: Default::default(),
            old: None,
            doubt: false,
            foreign: false,
            lied: [false; 3],
            faulty: false,
            said,
            talk,
            crashes,
        };
        let about = format!("{:?} {:?}", world.setup, world.config);
        world.say(about);
        world
    }

    fn say(&mut self, what: impl Into<String>) {
        let what = what.into();
        if self.talk {
            eprintln!("{what}");
        }
        self.said.lock().unwrap().push(what);
    }

    fn path(&self, machine: usize) -> PathBuf {
        self.folder.join(&format!("{machine}/mail.db"))
    }

    fn faults(&mut self, faults: Faults) {
        self.faulty = faults.refuse + faults.forget > 0;
        self.store.set(faults);
    }

    /// Something that crashes at some later step, or never.
    fn hooks(&mut self) -> Hooks {
        if self.dice.one_in(2) {
            return Hooks::default();
        }
        let left = AtomicU64::new(self.dice.below(60));
        let crashes = self.crashes.clone();
        Hooks::new(move |at| {
            let now = left.fetch_sub(1, Ordering::SeqCst) == 0;
            if now {
                *crashes.lock().unwrap().entry(at).or_default() += 1;
            }
            now
        })
    }

    /// Restores on a machine and starts there, however many tries it takes.
    /// `old` may still be running somewhere else and go on in the meantime.
    async fn open(&mut self, machine: usize, old: &mut Option<Open>) -> Open {
        let path = self.path(machine);
        if self.old.as_ref().is_some_and(|old| old.machine == machine) {
            self.find_out().await;
        }
        for attempt in 0.. {
            assert!(attempt < 50, "it does not open");
            if attempt > 8 {
                self.faults(Faults::default());
            }
            let hooks = match attempt > 8 {
                true => Hooks::default(),
                false => self.hooks(),
            };
            let found = restore_with(&self.store, &self.prefix, &path, &hooks).await;
            self.say(format!("restore on {machine}: {found:?}"));
            let found = match found {
                Ok(found) => found,
                Err(_) if hooks.dead() => {
                    // Only what gives way to the store is changed.
                    self.holds[machine] = None;
                    continue;
                }
                Err(Error::Store(_)) if self.faulty => continue,
                Err(Error::Damaged(why)) if self.lied[machine] => {
                    // Somebody has to look, and finds nothing to save.
                    assert_eq!(self.durable, None, "{why}");
                    self.holds[machine] = None;
                    self.lied[machine] = false;
                    for suffix in ["", "-wal", "-shm", "-replica"] {
                        let _ = std::fs::remove_file(beside(&path, suffix));
                    }
                    continue;
                }
                Err(e) => panic!("restoring failed: {e}"),
            };
            if !found {
                assert_eq!(self.durable, None, "what was stored is gone");
                if self.holds[machine].is_none() {
                    for suffix in ["", "-wal", "-shm", "-replica"] {
                        let _ = std::fs::remove_file(beside(&path, suffix));
                    }
                }
            }
            let dice = self.dice.fork();
            let db = TestDb::open(&path, &self.setup, hooks.clone(), dice);
            *db.synced.lock().unwrap() = self.synced[machine].clone();
            let n = {
                let conn = db.conn.lock().unwrap();
                let empty = "SELECT count(*) = 0 FROM sqlite_schema";
                if conn.query_row(empty, [], |r| r.get(0)).unwrap() {
                    // Also when power went before anything was synced.
                    assert_eq!(self.durable, None, "what was stored is gone");
                    conn.execute_batch(
                        "BEGIN;
                         CREATE TABLE meta (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
                         INSERT INTO meta VALUES (1, 0);
                         CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, body BLOB NOT NULL);
                         CREATE INDEX items_name ON items(name);
                         COMMIT;",
                    )
                    .unwrap();
                    let contents = contents(&conn);
                    if self.states.is_empty() {
                        self.states.push(contents);
                    }
                    assert_eq!(self.states[0], contents);
                }
                assert!(sound(&conn), "the database is damaged");
                let n = number(&conn);
                assert!(n < self.states.len(), "{n} was never committed");
                assert_eq!(
                    self.states[n],
                    contents(&conn),
                    "commit {n} is not what it was"
                );
                n
            };
            assert!(
                Some(n) >= self.durable,
                "{n}, but {:?} was stored",
                self.durable
            );
            if let Some(holds) = self.holds[machine] {
                assert_eq!(n, holds, "what this machine had was not kept");
            }
            self.say(format!(
                "machine {machine} has {n}, stored is {:?}",
                self.durable
            ));
            let mut behind = false;
            if let Some(old) = old
                && self.dice.one_in(2)
            {
                // The other one goes on, not knowing, sometimes for so long
                // that what it stored first is deleted before this one looks.
                let (times, most) = self.dice.pick(&[(1, 1), (1, 1), (3, 60), (20, 3600)]);
                for _ in 0..times {
                    self.write(old);
                    let now = self.states.len() - 1;
                    if old.replica.flush().await.is_ok() {
                        self.say(format!("the old one stored {now}"));
                        self.durable = Some(now);
                        behind = true;
                    }
                    let wait = Duration::from_secs(self.dice.below(most));
                    tokio::time::sleep(wait).await;
                }
            }
            // From the first try to attach on, the others may be fenced off.
            for (other, holds) in self.holds.iter_mut().enumerate() {
                if other != machine {
                    *holds = None;
                }
            }
            let config = Config {
                hooks: hooks.clone(),
                ..self.config.clone()
            };
            let attached =
                Replica::attach(self.store.arc(), self.prefix.clone(), db.clone(), config).await;
            match attached {
                Ok(replica) => {
                    assert!(!behind, "it missed what the old one stored");
                    self.states.truncate(n + 1);
                    self.holds[machine] = None;
                    self.lied[machine] = false;
                    self.doubt = false;
                    self.say(format!("attached on {machine} at {n}"));
                    return Open {
                        machine,
                        db,
                        replica,
                        hooks,
                        readers: Vec::new(),
                    };
                }
                Err(e) => {
                    self.say(format!("not attached: {e}"));
                    let known = matches!(&e, Error::Fenced)
                        || matches!(&e, Error::Store(_)) && self.faulty
                        || hooks.dead();
                    assert!(known, "attaching failed: {e}");
                    // A fence means that others have written, unless it was one
                    // of our own machines a moment ago.
                    self.holds[machine] = None;
                }
            }
        }
        unreachable!()
    }

    /// One transaction, remembered.
    fn write(&mut self, open: &Open) {
        let conn = open.db.conn.lock().unwrap();
        let n = number(&conn);
        assert_eq!(n + 1, self.states.len());
        change(&conn, &mut self.dice, Some(n + 1));
        self.states.push(contents(&conn));
        drop(conn);
        match self.dice.one_in(3) {
            true => open.replica.urgent(),
            false => open.replica.changed(),
        }
    }

    /// The machine stops. With `power` lost, so may be what was not synced.
    async fn crash(&mut self, open: Open, power: bool) {
        let Open {
            machine,
            db,
            replica,
            readers,
            ..
        } = open;
        let n = self.states.len() - 1;
        let path = self.path(machine);
        drop(replica);
        drop(readers);
        gone(&path, &db).await;
        let torn = db.torn.lock().unwrap().take();
        let synced = db.synced.lock().unwrap().clone();
        drop(db);
        self.holds[machine] = (!self.doubt).then_some(n);
        self.doubt = false;
        let log = path_of(&path);
        self.synced[machine] = synced.clone();
        if let Some(torn) = torn {
            let n = torn.last;
            self.say(format!("machine {machine} stopped in a checkpoint at {n}"));
            torn.write(&path);
            // All of the log was synced before the first page was written.
            self.synced[machine] = Synced::all(&log);
            self.holds[machine] = self.holds[machine].map(|_| n);
            return;
        }
        self.say(format!(
            "machine {machine} stopped at {n}, power lost: {power}"
        ));
        if power {
            let mut frames = std::fs::read(&log).unwrap_or_default();
            // Some disks lose even what they said they have. And the crate
            // syncs the log too at times, which nobody here knows of.
            let lies = !self.foreign && self.dice.one_in(4);
            let from = match lies {
                true => 32,
                false => synced.length(&log) as usize,
            };
            if frames.len() > from {
                self.lied[machine] = lies;
                let at = from + self.dice.below((frames.len() - from) as u64) as usize;
                match self.dice.below(3) {
                    0 => frames.truncate(at),
                    1 => frames[at..].fill(0),
                    _ => {
                        let end = frames.len().min(at + 512);
                        frames[at..end].fill(0x5a);
                    }
                }
                std::fs::write(&log, frames).unwrap();
                self.holds[machine] = None;
            }
        }
        let _ = std::fs::remove_file(beside(&path, "-shm"));
    }

    /// Restores into a new place and compares.
    async fn elsewhere(&mut self) {
        let folder = Folder::new("elsewhere");
        let path = folder.join("mail.db");
        let found = loop {
            match crate::restore(&self.store, &self.prefix, &path).await {
                Ok(found) => break found,
                Err(Error::Store(_)) if self.faulty => self.faults(Faults::default()),
                Err(e) => panic!("restoring elsewhere failed: {e}"),
            }
        };
        if !found {
            assert_eq!(self.durable, None, "what was stored is gone");
            return;
        }
        let conn = connect(&path, &self.setup);
        assert!(sound(&conn), "the copy is damaged");
        let n = number(&conn);
        assert!(n < self.states.len(), "{n} was never committed");
        assert_eq!(
            self.states[n],
            contents(&conn),
            "commit {n} is not what it was"
        );
        assert!(
            Some(n) >= self.durable,
            "{n}, but {:?} was stored",
            self.durable
        );
        self.say(format!(
            "elsewhere there is {n}, stored is {:?}",
            self.durable
        ));
    }

    async fn run(&mut self) {
        let mut open = self.open(0, &mut None).await;
        let steps = 20 + self.dice.below(120);
        for _ in 0..steps {
            let mut stop = None;
            match self.dice.below(100) {
                0..40 => {
                    for _ in 0..=self.dice.below(4) {
                        self.write(&open);
                    }
                    self.say(format!("wrote up to {}", self.states.len() - 1));
                }
                40..56 => {
                    self.wait().await;
                }
                56..66 => {
                    let n = self.states.len() - 1;
                    let result = open.replica.flush().await;
                    self.say(format!("flush at {n}: {result:?}"));
                    match result {
                        Ok(()) => {
                            self.durable = Some(n);
                            self.doubt = false;
                            assert_eq!(open.replica.behind(), Duration::ZERO);
                        }
                        Err(_) if self.faulty || open.hooks.dead() => {}
                        Err(e) => panic!("flushing failed: {e}"),
                    }
                }
                66..70 => {
                    let conn = open.db.conn.lock().unwrap();
                    let sql = self.dice.pick(&["VACUUM", "PRAGMA incremental_vacuum(5)"]);
                    // Where somebody reads it can fail, and changes nothing.
                    conn.busy_timeout(Duration::from_millis(1)).unwrap();
                    let _ = conn.execute_batch(sql);
                    conn.busy_timeout(Duration::from_secs(5)).unwrap();
                    drop(conn);
                    open.replica.changed();
                    self.say(sql);
                }
                70..72 => {
                    let conn = open.db.conn.lock().unwrap();
                    // Readers can keep it from finishing. Waiting for them
                    // takes real time, and they do not go away meanwhile.
                    conn.busy_timeout(Duration::from_millis(1)).unwrap();
                    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
                    conn.busy_timeout(Duration::from_secs(5)).unwrap();
                    drop(conn);
                    let log = path_of(&self.path(open.machine));
                    *open.db.synced.lock().unwrap() = Synced::all(&log);
                    self.doubt = true;
                    self.foreign = true;
                    self.say("somebody else makes a checkpoint");
                }
                72..73 => {
                    let conn = open.db.conn.lock().unwrap();
                    change(&conn, &mut self.dice, None);
                    drop(conn);
                    self.say("rolled back");
                }
                73..78 => {
                    if open.readers.len() < 3 {
                        let conn = connect(&self.path(open.machine), &self.setup);
                        conn.execute_batch("BEGIN").unwrap();
                        number(&conn);
                        open.readers.push(conn);
                        self.say("somebody starts reading");
                    } else {
                        open.readers.clear();
                        self.say("nobody reads any more");
                    }
                }
                78..83 => {
                    let faults = match self.dice.below(4) {
                        0 => Faults {
                            refuse: 100,
                            ..Faults::NONE
                        },
                        1 => Faults {
                            refuse: 20,
                            forget: 30,
                            slow: 30,
                            far: 40,
                            ..Faults::NONE
                        },
                        2 => Faults {
                            slow: 80,
                            ..Faults::NONE
                        },
                        _ => Faults::default(),
                    };
                    self.faults(faults);
                    self.say(format!("{faults:?}"));
                }
                83..88 => self.elsewhere().await,
                88..91 => {
                    open.db.tear.store(true, Ordering::SeqCst);
                    self.say("the next checkpoint is the last");
                }
                91..93 => stop = Some(false),
                93..95 => stop = Some(true),
                95..97 => {
                    let (machine, n) = (open.machine, self.states.len() - 1);
                    let Open {
                        db,
                        replica,
                        hooks,
                        readers,
                        ..
                    } = open;
                    drop(readers);
                    let result = replica.close().await;
                    assert_eq!(Arc::strong_count(&db), 1, "something still uses it");
                    self.say(format!("closed on {machine} at {n}: {result:?}"));
                    match result {
                        Ok(()) => self.durable = Some(n),
                        Err(_) => assert!(self.faulty || hooks.dead()),
                    }
                    // What a checkpoint synced stays so, whoever opens it next.
                    self.synced[machine] = db.synced.lock().unwrap().clone();
                    if let Some(torn) = db.torn.lock().unwrap().take() {
                        let path = self.path(machine);
                        torn.write(&path);
                        self.synced[machine] = Synced::all(&path_of(&path));
                    }
                    drop(db);
                    self.holds[machine] = (result.is_ok() || !self.doubt).then_some(n);
                    self.doubt = false;
                    let next = self.next(machine);
                    open = self.open(next, &mut None).await;
                }
                _ => {
                    // Another machine takes over from one that still runs.
                    let mut old = Some(open);
                    let next = (old.as_ref().unwrap().machine + 1) % 3;
                    self.say(format!("machine {next} takes over"));
                    open = self.open(next, &mut old).await;
                    // It finds out now, or much later.
                    self.find_out().await;
                    self.old = old;
                    if self.dice.one_in(2) {
                        self.find_out().await;
                    }
                }
            }
            if open.hooks.dead() {
                // Whatever it did after that did not happen.
                stop = stop.or(Some(self.dice.one_in(3)));
            }
            if let Some(power) = stop {
                let machine = open.machine;
                self.crash(open, power).await;
                let next = self.next(machine);
                open = self.open(next, &mut None).await;
            }
        }

        // In the end everything is stored, and is what it was.
        self.find_out().await;
        self.faults(Faults::default());
        self.say("the end");
        loop {
            let n = self.states.len() - 1;
            open.readers.clear();
            match open.replica.flush().await {
                Ok(()) => self.durable = Some(n),
                Err(_) if open.hooks.dead() => {
                    let machine = open.machine;
                    self.crash(open, false).await;
                    open = self.open(machine, &mut None).await;
                    continue;
                }
                Err(e) => panic!("flushing failed: {e}"),
            }
            break;
        }
        self.elsewhere().await;
        let machine = open.machine;
        let n = self.states.len() - 1;
        let result = open.replica.close().await;
        assert!(result.is_ok() || open.hooks.dead(), "{result:?}");
        drop(open.db);
        self.holds[machine] = result.is_ok().then_some(n);
        if result.is_ok() {
            // Then nothing is left in the log, and nothing has to be fetched.
            let before = self.store.counts().now();
            assert!(
                crate::restore(&self.store, &self.prefix, &self.path(machine))
                    .await
                    .unwrap()
            );
            let after = self.store.counts().now();
            assert_eq!(
                (after.0 - before.0, after.1 - before.1, after.2 - before.2),
                (0, 1, 1)
            );
        }
        let other = (machine + 1) % 3;
        let last = self.open(other, &mut None).await;
        assert_eq!(number(&last.db.conn.lock().unwrap()), n);
    }

    async fn wait(&mut self) {
        let most = self.dice.pick(&[
            100,
            6_000,
            6_000,
            130_000,
            130_000,
            400_000,
            10_000_000,
            200_000_000,
            5_000_000_000,
        ]);
        let mut wait = Duration::from_millis(self.dice.below(most));
        if self.faulty {
            // With a try every minute, weeks of that would take minutes.
            wait = wait.min(Duration::from_secs(1000));
        }
        self.say(format!("wait {wait:?}"));
        tokio::time::sleep(wait).await;
    }

    /// The one that others took over from goes on, and has to notice.
    async fn find_out(&mut self) {
        let Some(old) = self.old.take() else {
            return;
        };
        if !old.hooks.dead() {
            self.faults(Faults::default());
            {
                let conn = old.db.conn.lock().unwrap();
                change(&conn, &mut self.dice, None);
                conn.execute_batch("UPDATE meta SET n = 1000000").unwrap();
            }
            old.replica.urgent();
            let result = old.replica.flush().await;
            self.say(format!("the old one: {result:?}"));
            if !old.hooks.dead() {
                assert!(matches!(result, Err(Error::Fenced)));
                old.replica.fenced().await;
                tokio::time::sleep(Duration::from_secs(60)).await;
                assert!(old.replica.behind() >= Duration::from_secs(60));
            }
        }
        let path = self.path(old.machine);
        drop(old.replica);
        gone(&path, &old.db).await;
        let torn = old.db.torn.lock().unwrap().take();
        self.synced[old.machine] = old.db.synced.lock().unwrap().clone();
        drop((old.db, old.readers));
        if let Some(torn) = torn {
            torn.write(&path);
            self.synced[old.machine] = Synced::all(&path_of(&path));
        }
    }

    fn next(&mut self, machine: usize) -> usize {
        match self.dice.one_in(3) {
            true => self.dice.below(3) as usize,
            false => machine,
        }
    }
}

/// Waits until nothing uses a database's files any more.
pub async fn gone(path: &Path, db: &Arc<TestDb>) {
    while Arc::strong_count(db) > 1 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || drop(StateFile::open(&path).unwrap()))
        .await
        .unwrap();
}

/// Changes something: as commit `n`, or else rolled back.
fn change(conn: &Connection, dice: &mut Dice, n: Option<usize>) {
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    for _ in 0..=dice.below(6) {
        let id = dice.below(120) as i64;
        match dice.below(10) {
            0..6 => {
                let length = match dice.below(10) {
                    0 => dice.below(60_000),
                    1..4 => dice.below(6_000),
                    _ => dice.below(200),
                };
                let mut body = vec![0; length as usize];
                let mut dice = dice.fork();
                for chunk in body.chunks_mut(8) {
                    chunk.copy_from_slice(&dice.next().to_be_bytes()[..chunk.len()]);
                }
                conn.prepare_cached("INSERT OR REPLACE INTO items VALUES (?1, ?2, ?3)")
                    .unwrap()
                    .execute(params![id, format!("name {}", dice.below(1000)), body])
                    .unwrap();
            }
            6 => {
                conn.execute("DELETE FROM items WHERE id > ?1 AND id < ?1 + 40", [id])
                    .unwrap();
            }
            7 => {
                conn.execute(
                    "UPDATE items SET name = name || 'x' WHERE id < ?1",
                    [id / 4],
                )
                .unwrap();
            }
            _ => {
                // Part of a transaction that is taken back.
                conn.execute_batch("SAVEPOINT s").unwrap();
                conn.execute(
                    "INSERT INTO items (name, body) SELECT 'gone', randomblob(9000) FROM items LIMIT 9",
                    [],
                )
                .unwrap();
                conn.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
            }
        }
    }
    match n {
        Some(n) => {
            conn.execute("UPDATE meta SET n = ?1", [n as i64]).unwrap();
            conn.execute_batch("COMMIT").unwrap();
        }
        None => conn.execute_batch("ROLLBACK").unwrap(),
    }
}

fn run(seed: u64, talk: bool, crashes: &Crashes) -> Result<(), String> {
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = said.clone();
    let crashes = crashes.clone();
    let result = std::panic::catch_unwind(AssertUnwindSafe(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(async {
            World::new(seed, talk, said, crashes).run().await;
        });
    }));
    result.map_err(|e| {
        let why = e
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        let said = heard.lock().unwrap();
        let last = said.len().saturating_sub(25);
        format!(
            "ENVELOPE_REPLICA_SEED={seed} fails: {why}\n{}",
            said[last..].join("\n")
        )
    })
}

fn setting(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

#[test]
fn whatever_happens_what_comes_back_was_committed() {
    let crashes = Crashes::default();
    if let Some(seed) = setting("ENVELOPE_REPLICA_SEED") {
        // With RUST_LOG=envelope_replica=debug it says more.
        let filter = tracing_subscriber::EnvFilter::from_default_env();
        let log = tracing_subscriber::fmt().with_env_filter(filter);
        log.with_test_writer().init();
        run(seed, true, &crashes).unwrap_or_else(|e| panic!("{e}"));
        return;
    }
    // As many rounds as four threads do in twenty seconds, or for as long as asked.
    let time = setting("ENVELOPE_REPLICA_SECONDS").map(Duration::from_secs);
    let threads = setting("ENVELOPE_REPLICA_THREADS").unwrap_or_else(|| {
        // Each of them waits half of the time.
        let processors = std::thread::available_parallelism().map_or(4, |n| n.get() as u64);
        (processors * 2).clamp(8, 16)
    });
    // Other ones each time; a failure says which it was.
    let first = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64;
    eprintln!("seeds from {first}");
    let start = Instant::now();
    let next = AtomicU64::new(0);
    let failed = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while failed.lock().unwrap().is_empty() {
                    let round = next.fetch_add(1, Ordering::Relaxed);
                    if time.map_or(round >= 450, |time| start.elapsed() >= time) {
                        break;
                    }
                    let seed = first + round;
                    if let Err(e) = run(seed, false, &crashes) {
                        failed.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    // Each thread took one more, and left it.
    let rounds = next.load(Ordering::Relaxed).saturating_sub(threads);
    eprintln!("{rounds} rounds, stopped at {:#?}", crashes.lock().unwrap());
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}
