//! One situation each, where the numbers matter or chance would rarely go.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use futures::TryStreamExt;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutMode};
use rusqlite::Connection;
use tokio::time::Instant;

use super::model::gone;
use super::support::{
    Dice, Faults, Flaky, Folder, Setup, TestDb, can_run_out, connect, no_room, now,
};
use crate::entry::{CLAIM, Place};
use crate::hooks::Hooks;
use crate::local::StateFile;
use crate::log::{beside, path_of};
use crate::store::numbered;
use crate::{Config, Error, Replica, erase, restore, restore_at};

const DOWN: Faults = Faults {
    refuse: 100,
    ..Faults::NONE
};

pub fn prefix() -> ObjectPath {
    ObjectPath::from("somebody/mailbox")
}

fn flaky() -> Flaky {
    Flaky::new(Dice::new(1))
}

/// Restores if there is something, and starts.
async fn start(store: &Flaky, path: &Path, config: Config) -> (Arc<TestDb>, Replica) {
    restore(store, &prefix(), path).await.unwrap();
    let db = TestDb::simple(path);
    let replica = Replica::attach(store.arc(), prefix(), db.clone(), config)
        .await
        .unwrap();
    (db, replica)
}

pub fn table(db: &TestDb) {
    db.run("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, x)");
}

pub fn add(db: &TestDb, x: &str) {
    db.run(&format!("INSERT INTO t (x) VALUES ('{x}')"));
}

/// What is in the table, one after the other.
pub fn rows(conn: &Connection) -> String {
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    conn.query_row("SELECT group_concat(x, ' ' ORDER BY id) FROM t", [], |r| {
        r.get::<_, Option<String>>(0)
    })
    .unwrap()
    .unwrap_or_default()
}

async fn stored(store: &dyn ObjectStore) -> String {
    let folder = Folder::new("stored");
    let path = folder.join("mail.db");
    assert!(restore(store, &prefix(), &path).await.unwrap());
    rows(&connect(&path, &Setup::default()))
}

#[tokio::test(start_paused = true)]
async fn changes_go_together_and_an_idle_database_asks_for_nothing() {
    let (store, folder) = (flaky(), Folder::new("idle"));
    let (db, replica) = start(&store, &folder.join("mail.db"), Config::default()).await;
    table(&db);
    replica.flush().await.unwrap();
    let day = Duration::from_secs(24 * 60 * 60);
    let quiet = store.counts().all();
    tokio::time::sleep(day).await;
    assert_eq!(store.counts().all(), quiet, "an idle database costs money");
    assert_eq!(replica.behind(), Duration::ZERO);

    for i in 0..50 {
        add(&db, &format!("lazy{i}"));
        replica.changed();
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(store.counts().all(), quiet);
    assert!(replica.behind() >= Duration::from_secs(50));
    tokio::time::sleep(Duration::from_secs(69)).await;
    assert_eq!(store.counts().all(), quiet);
    tokio::time::sleep(Duration::from_secs(2)).await;
    // After so long, it also looks whether somebody else went on.
    assert_eq!(store.counts().all(), quiet + 2);
    assert_eq!(replica.behind(), Duration::ZERO);

    // What the person did takes the rest along.
    add(&db, "lazy");
    replica.changed();
    tokio::time::sleep(Duration::from_secs(1)).await;
    for i in 0..5 {
        add(&db, &format!("urgent{i}"));
        replica.urgent();
    }
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(store.counts().all(), quiet + 3);
    assert_eq!(replica.behind(), Duration::ZERO);
    tokio::time::sleep(day).await;
    assert_eq!(store.counts().all(), quiet + 3);

    // Much at once does not wait for minutes.
    db.run("INSERT INTO t (x) SELECT hex(randomblob(3000000)) FROM t LIMIT 1");
    replica.changed();
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(replica.behind(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn an_hour_costs_few_requests() {
    // How often syncing brings something, and how often the person does
    // something, in seconds; and what that may cost at most.
    let hours = [
        ("nothing happens", 0, 0, 0),
        ("some mail", 600, 0, 6),
        ("much mail", 10, 0, 32),
        ("much mail, and somebody works with it", 10, 30, 125),
        ("no rest at all", 1, 1, 760),
    ];
    for (what, synced, done, most) in hours {
        let (store, folder) = (flaky(), Folder::new("hour"));
        let (db, replica) = start(&store, &folder.join("mail.db"), Config::default()).await;
        table(&db);
        replica.flush().await.unwrap();
        let before = store.counts().all();
        let sent = store.counts().sent.load(Ordering::SeqCst);
        for second in 0..3600 {
            if synced > 0 && second % synced == 0 {
                db.run("INSERT INTO t (x) SELECT hex(randomblob(100))");
                replica.changed();
            }
            if done > 0 && second % done == 0 {
                add(&db, "done");
                replica.urgent();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(replica.behind(), Duration::ZERO);
        let asked = store.counts().all() - before;
        let sent = (store.counts().sent.load(Ordering::SeqCst) - sent) / 1024;
        eprintln!("{what}: {asked} requests an hour, {sent} KB");
        assert!(asked <= most, "{what}: {asked}");
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_never_rests_can_be_followed() {
    for far in [5, 60, 1000] {
        let (store, folder) = (flaky(), Folder::new("rest"));
        let (db, replica) = start(&store, &folder.join("old.db"), Config::default()).await;
        table(&db);
        store.set(Faults {
            far,
            ..Faults::NONE
        });
        let began = Instant::now();
        let old = async {
            for i in 0..2000 {
                add(&db, &i.to_string());
                match replica.flush().await {
                    Ok(()) => {}
                    Err(Error::Fenced) => return i,
                    Err(e) => panic!("{e}"),
                }
            }
            panic!("nobody gets it from one that never rests");
        };
        let new = async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let path = folder.join("new.db");
            for tries in 1.. {
                restore(&store, &prefix(), &path).await.unwrap();
                let db = TestDb::simple(&path);
                match Replica::attach(store.arc(), prefix(), db.clone(), Config::default()).await {
                    Ok(replica) => return (db, replica, tries, began.elapsed()),
                    Err(Error::Fenced) => {}
                    Err(e) => panic!("{e}"),
                }
            }
            unreachable!()
        };
        let (stored, (db, replica, tries, took)) = tokio::join!(old, new);
        let took = took - Duration::from_secs(10);
        eprintln!("{far} ms away: after {stored} changes, {tries} tries and {took:?}");
        // Once it is too late for what was written meanwhile, but not again.
        assert!(tries <= 2);
        assert!(took < Duration::from_secs(1) + Duration::from_millis(40 * far));
        let all: Vec<String> = (0..stored).map(|i| i.to_string()).collect();
        assert_eq!(rows(&db.conn.lock().unwrap()), all.join(" "));
        replica.flush().await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn those_that_wait_for_the_store_share_what_it_takes() {
    let (store, folder) = (flaky(), Folder::new("flush"));
    let hooks = Hooks::new(|at| at == "checkpoint: noted");
    let config = Config {
        log_bytes: 60_000,
        hooks: hooks.clone(),
        ..Config::default()
    };
    let (db, replica) = start(&store, &folder.join("mail.db"), config).await;
    table(&db);
    replica.flush().await.unwrap();
    let puts = || store.counts().now().0;
    let flushes = |n: usize| futures::future::join_all((0..n).map(|_| replica.flush()));

    let before = store.counts().all();
    replica.flush().await.unwrap();
    assert_eq!(store.counts().all(), before, "it was stored already");
    add(&db, "a");
    assert!(flushes(50).await.iter().all(Result::is_ok));
    assert_eq!(store.counts().all(), before + 1);

    // What is committed while one is on its way goes with the next.
    let slow = Faults {
        slow: 100,
        ..Faults::NONE
    };
    store.set(slow);
    add(&db, "b");
    let before = puts();
    let (first, later) = futures::join!(replica.flush(), async {
        while puts() == before {
            tokio::task::yield_now().await;
        }
        add(&db, "c");
        flushes(50).await
    });
    assert!(first.is_ok() && later.iter().all(Result::is_ok));
    assert_eq!(puts(), before + 2);

    // Without a store all of them hear of it after one try.
    store.set(DOWN);
    add(&db, "d");
    let before = store.counts().all();
    for result in flushes(50).await {
        assert!(matches!(result, Err(Error::Store(_))));
    }
    assert_eq!(store.counts().all(), before + 1);
    // Whoever does not wait for the end of it changes nothing.
    store.set(slow);
    let hurry = tokio::time::timeout(Duration::from_millis(1), replica.flush());
    assert!(hurry.await.is_err());
    store.set(Faults::default());
    replica.flush().await.unwrap();
    assert_eq!(stored(&store).await, "a b c d");

    // The answer does not wait for a checkpoint, which stops it all here.
    let mut n = 0;
    while !hooks.dead() {
        n += 1;
        assert!(n < 100, "there was no checkpoint");
        add(&db, "e");
        replica.flush().await.unwrap();
        assert_eq!(stored(&store).await.split(' ').count(), 4 + n);
    }
}

#[tokio::test(start_paused = true)]
async fn it_says_how_long_changes_have_been_waiting() {
    let (store, folder) = (flaky(), Folder::new("behind"));
    let (db, replica) = start(&store, &folder.join("mail.db"), Config::default()).await;
    table(&db);
    replica.flush().await.unwrap();
    assert_eq!(replica.behind(), Duration::ZERO);

    let hour = Duration::from_secs(60 * 60);
    store.set(DOWN);
    add(&db, "a");
    replica.urgent();
    for _ in 0..60 {
        tokio::time::sleep(hour / 60).await;
        add(&db, "b");
        replica.changed();
    }
    let behind = replica.behind();
    assert!(behind >= hour && behind < hour + Duration::from_secs(1));
    assert!(replica.flush().await.is_err());
    assert!(replica.behind() >= hour);

    // A checkpoint in between does not make it forget.
    store.set(Faults::default());
    replica.flush().await.unwrap();
    assert_eq!(replica.behind(), Duration::ZERO);
    add(&db, "c");
    replica.changed();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(replica.behind().as_secs(), 10);

    // Somebody else took over: what is here never gets there.
    let elsewhere = Folder::new("behind-other");
    let (_other, second) = start(&store, &elsewhere.join("mail.db"), Config::default()).await;
    assert_eq!(second.behind(), Duration::ZERO);
    assert!(matches!(replica.flush().await, Err(Error::Fenced)));
    replica.fenced().await;
    tokio::time::sleep(hour).await;
    assert!(replica.behind() >= hour);
}

#[tokio::test(start_paused = true)]
async fn opening_it_where_it_was_open_copies_nothing() {
    let (store, folder) = (flaky(), Folder::new("reopen"));
    let path = folder.join("mail.db");
    let (db, replica) = start(&store, &path, Config::default()).await;
    table(&db);
    db.run("INSERT INTO t (x) SELECT hex(randomblob(200000))");
    replica.close().await.unwrap();
    drop(db);
    let before = store.counts().now();
    let (db, replica) = start(&store, &path, Config::default()).await;
    let after = store.counts().now();
    let asked = (after.0 - before.0, after.1 - before.1, after.2 - before.2);
    assert_eq!(asked, (1, 1, 1), "puts, gets, lists");

    // The same after a crash: what was not stored yet is in the log, and goes
    // with the next entry.
    add(&db, "kept");
    drop((replica, db));
    let before = store.counts().sent.load(Ordering::SeqCst);
    let (db, replica) = start(&store, &path, Config::default()).await;
    assert!(rows(&db.conn.lock().unwrap()).ends_with(" kept"));
    replica.flush().await.unwrap();
    let sent = store.counts().sent.load(Ordering::SeqCst) - before;
    assert!(sent < 50_000, "{sent} bytes for one row");
    assert!(stored(&store).await.ends_with(" kept"));
}

#[tokio::test(start_paused = true)]
async fn what_is_here_is_brought_forward() {
    let store = flaky();
    let (one, two) = (Folder::new("forward-1"), Folder::new("forward-2"));
    let (one, two) = (one.join("mail.db"), two.join("mail.db"));
    let (db, replica) = start(&store, &one, Config::default()).await;
    table(&db);
    db.run("INSERT INTO t (x) SELECT hex(randomblob(500000))");
    replica.close().await.unwrap();
    drop(db);
    let (db, replica) = start(&store, &two, Config::default()).await;
    add(&db, "more");
    replica.close().await.unwrap();
    drop(db);
    let received = |before: (u64, u64, u64)| store.counts().now().1 - before.1;
    let before = store.counts().now();
    let (db, replica) = start(&store, &one, Config::default()).await;
    assert!(rows(&db.conn.lock().unwrap()).ends_with(" more"));
    // The end of the last entry known here, the new last one, and what there
    // is between them, the first of it to see whether it fits.
    assert!(received(before) <= 7, "{}", received(before));
    replica.close().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_older_state_can_be_brought_back() {
    let (store, folder) = (flaky(), Folder::new("time"));
    let config = Config {
        log_bytes: 20_000,
        snapshot_bytes: 40_000,
        ..Config::default()
    };
    let (db, replica) = start(&store, &folder.join("mail.db"), config).await;
    let before = now();
    tokio::time::sleep(Duration::from_millis(5)).await;
    table(&db);
    let mut states = Vec::new();
    for i in 0..30 {
        add(&db, &format!("state{i}"));
        replica.flush().await.unwrap();
        states.push((now(), rows(&db.conn.lock().unwrap())));
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let place = Place::new(&prefix());
    assert!(
        !numbered(&store, &place.snapshots, None)
            .await
            .unwrap()
            .is_empty()
    );
    let there = folder.join("old.db");
    assert!(!restore_at(&store, &prefix(), &there, before).await.unwrap());
    assert!(!there.exists());
    for (time, state) in states {
        assert!(restore_at(&store, &prefix(), &there, time).await.unwrap());
        assert_eq!(rows(&connect(&there, &Setup::default())), state);
        // It does not write over anything.
        assert!(matches!(
            restore_at(&store, &prefix(), &there, time).await,
            Err(Error::Io(_))
        ));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(beside(&there, suffix));
        }
    }
}

async fn all(store: &Flaky) -> Vec<object_store::ObjectMeta> {
    store.inside().list(None).try_collect().await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn old_copies_go_and_fences_stay() {
    let (store, folder) = (flaky(), Folder::new("clean"));
    let path = folder.join("mail.db");
    let config = Config {
        log_bytes: 10_000,
        snapshot_bytes: 30_000,
        keep: Duration::ZERO,
        ..Config::default()
    };
    let mut most = 0;
    for session in 0..5 {
        let (db, replica) = start(&store, &path, config.clone()).await;
        table(&db);
        for i in 0..40 {
            db.run("DELETE FROM t WHERE x LIKE 'z%'");
            db.run("INSERT INTO t (x) SELECT 'z' || hex(randomblob(9000))");
            add(&db, &format!("{session}.{i}"));
            replica.flush().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5 * 60)).await;
            let entries = numbered(store.inside(), &Place::new(&prefix()).log, None).await;
            let kept = entries.unwrap().iter().filter(|e| e.size != CLAIM).count();
            most = most.max(kept);
        }
        replica.close().await.unwrap();
    }
    assert!(most < 30, "{most} entries were there at once");
    let place = Place::new(&prefix());
    let fences = all(&store)
        .await
        .iter()
        .filter(|o| o.size == CLAIM && o.location.prefix_matches(&place.log))
        .count();
    assert_eq!(fences, 5);
    assert_eq!(stored(&store).await.split(' ').count(), 201);
    erase(&store, &prefix()).await.unwrap();
    assert!(all(&store).await.is_empty());
    assert!(
        !restore(&store, &prefix(), &folder.join("new.db"))
            .await
            .unwrap()
    );
}

/// Opens, works for `days` and closes, with a copy to be deleted now and then.
async fn work(store: &Flaky, path: &Path, name: &str, days: u64) {
    let config = Config {
        log_bytes: 10_000,
        snapshot_bytes: 30_000,
        keep: Duration::ZERO,
        ..Config::default()
    };
    let (db, replica) = start(store, path, config).await;
    table(&db);
    for i in 0..days * 24 {
        db.run("DELETE FROM t WHERE x LIKE 'z%'");
        db.run("INSERT INTO t (x) SELECT 'z' || hex(randomblob(9000))");
        if i % 24 == 0 {
            add(&db, &format!("{name}{}", i / 24));
        }
        replica.changed();
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
    db.run("DELETE FROM t WHERE x LIKE 'z%'");
    replica.close().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_place_that_is_free_again_is_not_the_end() {
    // Restored, and attached only after others have worked on it for long: the
    // entries that came next are gone, so their places are free.
    let (store, folder) = (flaky(), Folder::new("late"));
    work(&store, &folder.join("one.db"), "a", 1).await;
    let late = folder.join("late.db");
    assert!(restore(&store, &prefix(), &late).await.unwrap());
    let db = TestDb::simple(&late);
    work(&store, &folder.join("one.db"), "b", 50).await;
    let place = Place::new(&prefix());
    let first = numbered(&store, &place.log, None).await.unwrap()[0];
    let seen = StateFile::open(&late).unwrap().1.unwrap().seen.unwrap();
    assert!(first.seq > seen.header.seq + 1, "nothing was deleted");
    let config = Config::default();
    let late_one = Replica::attach(store.arc(), prefix(), db.clone(), config.clone()).await;
    assert!(matches!(late_one, Err(Error::Fenced)));
    drop((late_one, db));

    // Open all the time, and cut off for so long that even the claim of the
    // next one is gone.
    let (db, cut_off) = start(&store, &late, config).await;
    assert_eq!(rows(&db.conn.lock().unwrap()).split(' ').count(), 51);
    add(&db, "last");
    cut_off.flush().await.unwrap();
    let last = numbered(&store, &place.log, None).await.unwrap();
    work(&store, &folder.join("two.db"), "c", 50).await;
    let next = place.entry(last.last().unwrap().seq + 1);
    assert!(store.get(&next).await.is_err(), "its place is not free");
    add(&db, "too late");
    assert!(matches!(cut_off.flush().await, Err(Error::Fenced)));
    cut_off.fenced().await;
    drop((cut_off, db));
    let now = stored(&store).await;
    assert_eq!(now.split(' ').count(), 102);
    assert!(!now.contains("late"));
}

async fn damage(store: &Flaky, path: &ObjectPath) {
    let mut bytes = store
        .inside()
        .get(path)
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap()
        .to_vec();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    store
        .inside()
        .put_opts(path, bytes.into(), PutMode::Overwrite.into())
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn damage_is_got_around_or_reported() {
    let (store, folder) = (flaky(), Folder::new("damage"));
    let config = Config {
        log_bytes: 10_000,
        snapshot_bytes: 200_000,
        ..Config::default()
    };
    let (db, replica) = start(&store, &folder.join("mail.db"), config).await;
    table(&db);
    for i in 0..40 {
        db.run("INSERT INTO t (x) SELECT hex(randomblob(9000))");
        add(&db, &format!("row{i}"));
        replica.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let state = rows(&db.conn.lock().unwrap());
    let place = Place::new(&prefix());
    let snapshots = numbered(&store, &place.snapshots, None).await.unwrap();
    assert!(snapshots.len() > 1);
    let pages: Vec<ObjectPath> = all(&store)
        .await
        .into_iter()
        .map(|o| o.location)
        .filter(|p| p.prefix_matches(&place.pages))
        .collect();
    assert!(!pages.is_empty(), "nothing was large");

    // The newest snapshot, in what it says and in its pages; an older one, or
    // in the end the first entry, leads to the same.
    let newest = snapshots.last().unwrap().seq;
    for path in pages
        .iter()
        .filter(|p| crate::entry::number(p) == Some(newest))
    {
        damage(&store, path).await;
    }
    assert_eq!(stored(&store).await, state);
    for snapshot in &snapshots {
        damage(&store, &place.snapshot(snapshot.seq)).await;
        assert_eq!(stored(&store).await, state);
    }

    // An entry that all ways lead through cannot be done without. An older
    // state is never passed off as the newest.
    let entries = numbered(&store, &place.log, None).await.unwrap();
    let there = folder.join("there.db");
    let middle = place.entry(entries[entries.len() - 2].seq);
    let bytes = store.inside().get(&middle).await.unwrap().bytes().await;
    store.inside().delete(&middle).await.unwrap();
    let result = restore(&store, &prefix(), &there).await;
    assert!(matches!(result, Err(Error::Damaged(_))), "{result:?}");
    store
        .inside()
        .put(&middle, bytes.unwrap().into())
        .await
        .unwrap();
    assert_eq!(stored(&store).await, state);
    damage(&store, &place.entry(entries.last().unwrap().seq)).await;
    let result = restore(&store, &prefix(), &there).await;
    assert!(matches!(result, Err(Error::Damaged(_))), "{result:?}");
    assert!(!there.exists() && !beside(&there, "-restoring").exists());
}

#[tokio::test(start_paused = true)]
async fn a_database_that_shrinks_and_one_large_transaction() {
    let (store, folder) = (flaky(), Folder::new("sizes"));
    let path = folder.join("mail.db");
    let (db, replica) = start(&store, &path, Config::default()).await;
    table(&db);
    // Many parts, and a store that loses some of them.
    store.set(Faults {
        refuse: 2,
        forget: 2,
        ..Faults::NONE
    });
    db.run(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400)
         INSERT INTO t (x) SELECT hex(randomblob(3000)) FROM n",
    );
    while replica.flush().await.is_err() {}
    store.set(Faults::default());
    let state = rows(&db.conn.lock().unwrap());
    assert_eq!(stored(&store).await, state);

    db.run("DELETE FROM t WHERE id > 3; VACUUM");
    replica.flush().await.unwrap();
    let there = folder.join("there.db");
    restore(&store, &prefix(), &there).await.unwrap();
    assert!(std::fs::metadata(&there).unwrap().len() < 100_000);
    assert_eq!(
        rows(&connect(&there, &Setup::default())),
        rows(&db.conn.lock().unwrap())
    );
}

#[tokio::test(start_paused = true)]
async fn readers_hold_up_neither_writers_nor_copying() {
    let (store, folder) = (flaky(), Folder::new("readers"));
    let path = folder.join("mail.db");
    let config = Config {
        log_bytes: 10_000,
        snapshot_bytes: 20_000,
        ..Config::default()
    };
    let (db, replica) = start(&store, &path, config).await;
    table(&db);
    add(&db, "first");
    let reader = connect(&path, &Setup::default());
    reader.execute_batch("BEGIN").unwrap();
    assert_eq!(rows(&reader), "first");
    for i in 0..60 {
        add(&db, &format!("later{i}"));
        replica.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    // It was tried, but the log had to stay.
    assert!(std::fs::metadata(path_of(&path)).unwrap().len() > 60 * 4096);
    assert_eq!(rows(&reader), "first");
    // The connection itself would wait for five seconds.
    let held = Duration::from_micros(db.held.load(Ordering::Relaxed));
    assert!(
        held < Duration::from_millis(2500),
        "writers waited {held:?}"
    );
    let state = rows(&db.conn.lock().unwrap());
    assert_eq!(stored(&store).await, state);
    drop(reader);
    tokio::time::sleep(Duration::from_secs(120)).await;
    add(&db, "last");
    // The checkpoint comes after the answer, and so before the next one.
    replica.flush().await.unwrap();
    replica.flush().await.unwrap();
    assert!(std::fs::metadata(path_of(&path)).unwrap().len() < 10 * 4096);
    assert_eq!(stored(&store).await, state + " last");
}

#[tokio::test(start_paused = true)]
async fn a_checkpoint_by_somebody_else_loses_nothing() {
    let (store, folder) = (flaky(), Folder::new("foreign"));
    let path = folder.join("mail.db");
    let (db, replica) = start(&store, &path, Config::default()).await;
    table(&db);
    add(&db, "a");
    replica.flush().await.unwrap();
    add(&db, "b");
    // The log starts over with other changes than the ones not yet seen.
    db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    add(&db, "c");
    replica.flush().await.unwrap();
    assert_eq!(stored(&store).await, "a b c");
    add(&db, "d");
    db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    replica.flush().await.unwrap();
    assert_eq!(stored(&store).await, "a b c d");
    // Nor when there was no log before, and is none after.
    replica.close().await.unwrap();
    drop(db);
    let (db, replica) = start(&store, &path, Config::default()).await;
    add(&db, "e");
    db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    replica.flush().await.unwrap();
    assert_eq!(stored(&store).await, "a b c d e");
    add(&db, "f");
    replica.close().await.unwrap();
    assert_eq!(stored(&store).await, "a b c d e f");
}

#[tokio::test(start_paused = true)]
async fn only_another_machine_makes_it_fenced() {
    let (store, folder) = (flaky(), Folder::new("broken"));
    let path = folder.join("mail.db");
    let (db, replica) = start(&store, &path, Config::default()).await;
    table(&db);
    add(&db, "a");
    replica.flush().await.unwrap();
    // Nobody else has it, so what is here must not be thrown away.
    add(&db, "b");
    replica.changed();
    store.set(Faults {
        panic: true,
        ..Faults::NONE
    });
    assert!(matches!(replica.flush().await, Err(Error::Broken(_))));
    replica.fenced().await;
    assert!(matches!(replica.flush().await, Err(Error::Broken(_))));
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(replica.behind() >= Duration::from_secs(60));
    assert!(matches!(replica.close().await, Err(Error::Broken(_))));
    drop(db);

    store.set(Faults::NONE);
    let (db, replica) = start(&store, &path, Config::default()).await;
    store.set(Faults {
        panic: true,
        ..Faults::NONE
    });
    assert!(matches!(replica.close().await, Err(Error::Broken(_))));
    drop(db);

    store.set(Faults::NONE);
    let (db, replica) = start(&store, &path, Config::default()).await;
    replica.flush().await.unwrap();
    assert_eq!(stored(&store).await, "a b");

    // Whoever asks late hears the same.
    let (there, other) = start(&store, &folder.join("other.db"), Config::default()).await;
    add(&db, "c");
    for _ in 0..3 {
        assert!(matches!(replica.flush().await, Err(Error::Fenced)));
        replica.fenced().await;
    }
    assert!(matches!(replica.close().await, Err(Error::Fenced)));
    other.close().await.unwrap();
    assert_eq!(rows(&there.conn.lock().unwrap()), "a b");
}

#[tokio::test(start_paused = true)]
async fn a_checkpoint_that_never_ran_is_not_taken_for_a_later_one() {
    for more in [false, true] {
        let (store, folder) = (flaky(), Folder::new("noted"));
        let path = folder.join("mail.db");
        let config = Config {
            log_bytes: 1,
            hooks: Hooks::new(|at| at == "checkpoint: noted"),
            ..Config::default()
        };
        let (db, replica) = start(&store, &path, config).await;
        table(&db);
        add(&db, "a");
        replica.flush().await.unwrap();
        replica.fenced().await;
        drop((replica, db));
        // It was going to make the file what is stored. Somebody else makes it
        // more than that, and then this machine stops again.
        let (db, replica) = start(&store, &path, Config::default()).await;
        add(&db, "b");
        db.run("PRAGMA wal_checkpoint(TRUNCATE)");
        if more {
            add(&db, "c");
        }
        drop((replica, db));
        let (db, replica) = start(&store, &path, Config::default()).await;
        add(&db, "d");
        replica.flush().await.unwrap();
        let here = rows(&db.conn.lock().unwrap());
        assert_eq!(stored(&store).await, here);
        assert!(here.starts_with('a') && here.ends_with('d'));
    }
}

#[tokio::test(start_paused = true)]
async fn a_log_that_lost_what_a_checkpoint_took_is_not_put_over_the_file() {
    // A checkpoint that a reader kept from emptying the log, and one that the
    // machine stopped in.
    for torn in [false, true] {
        let (store, folder) = (flaky(), Folder::new("shorter"));
        let path = folder.join("mail.db");
        let config = Config {
            log_bytes: 1,
            ..Config::default()
        };
        let (db, replica) = start(&store, &path, Config::default()).await;
        table(&db);
        for i in 0..40 {
            add(&db, &format!("{i}{}", "x".repeat(900)));
        }
        replica.close().await.unwrap();
        drop(db);
        let (db, replica) = start(&store, &path, config).await;
        for i in 0..40 {
            add(&db, &format!("{i}{}", "y".repeat(900)));
        }
        let all = rows(&db.conn.lock().unwrap());
        let reader = connect(&path, &Setup::default());
        reader.execute_batch("BEGIN").unwrap();
        assert_eq!(rows(&reader), all);
        db.tear.store(torn, Ordering::SeqCst);
        replica.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        drop((reader, replica));
        gone(&path, &db).await;
        assert_eq!(db.torn.lock().unwrap().is_some(), torn);
        if let Some(torn) = db.torn.lock().unwrap().take() {
            torn.write(&path);
        }
        drop(db);
        let log = path_of(&path);
        let length = std::fs::metadata(&log).unwrap().len();
        assert!(length > 40 * 4096);

        // It goes on where it was, and then a part of the log is gone that
        // was synced long ago.
        let (db, replica) = start(&store, &path, Config::default()).await;
        assert_eq!(rows(&db.conn.lock().unwrap()), all);
        drop(replica);
        gone(&path, &db).await;
        drop(db);
        assert_eq!(std::fs::metadata(&log).unwrap().len(), length);
        let file = std::fs::OpenOptions::new().write(true).open(&log).unwrap();
        file.set_len(32 + 20 * (24 + 4096)).unwrap();
        drop(file);
        let (db, replica) = start(&store, &path, Config::default()).await;
        assert_eq!(rows(&db.conn.lock().unwrap()), all);
        replica.close().await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_log_that_is_back_without_its_end_is_not_put_over_the_file() {
    // It was emptied after a checkpoint. But when the power went, the disk had
    // not come to that, and had lost the end of it, too.
    let (store, folder) = (flaky(), Folder::new("back"));
    let path = folder.join("mail.db");
    let log = path_of(&path);
    let hooks = Hooks::default();
    let config = Config {
        log_bytes: 1,
        hooks: hooks.clone(),
        ..Config::default()
    };
    let db = TestDb::open(&path, &Setup::default(), hooks, Dice::new(0));
    let replica = Replica::attach(store.arc(), prefix(), db.clone(), config)
        .await
        .unwrap();
    table(&db);
    for i in 0..40 {
        add(&db, &format!("{i}{}", "x".repeat(900)));
    }
    replica.flush().await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);
    for i in 0..40 {
        add(&db, &format!("{i}{}", "y".repeat(900)));
    }
    let stored = rows(&db.conn.lock().unwrap());
    *db.late.lock().unwrap() = Some("UPDATE t SET x = 'late' || x WHERE id % 8 = 1");
    db.tear.store(true, Ordering::SeqCst);
    replica.flush().await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    drop(replica);
    gone(&path, &db).await;
    let mut torn = db.torn.lock().unwrap().take().unwrap();
    torn.early = false;
    torn.write(&path);
    drop(db);

    let other = folder.join("other.db");
    assert!(restore(&store, &prefix(), &other).await.unwrap());
    let there = rows(&connect(&other, &Setup::default()));
    assert!(there == stored, "what was written last is stored");

    // With all of the log nothing is lost.
    let (db, replica) = start(&store, &path, Config::default()).await;
    assert!(rows(&db.conn.lock().unwrap()).contains("late"));
    drop(replica);
    gone(&path, &db).await;
    drop(db);

    let file = std::fs::OpenOptions::new().write(true).open(&log).unwrap();
    let length = file.metadata().unwrap().len();
    file.set_len(length - 24 - 4096).unwrap();
    drop(file);
    let (db, replica) = start(&store, &path, Config::default()).await;
    assert_eq!(rows(&db.conn.lock().unwrap()), stored);
    replica.close().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn what_sqlite_gave_up_does_not_come_back() {
    // Pages of the log reach the disk in any order. When power goes, a
    // transaction can be missing while later ones are there, and SQLite stops
    // at the gap. Then it writes the same transaction once more, as whatever
    // happens on opening tends to be the same, and the later ones fit again.
    for key in [Some(7), None] {
        let setup = Setup {
            key,
            ..Setup::default()
        };
        let (store, folder) = (flaky(), Folder::new("gap"));
        let (path, other) = (folder.join("mail.db"), folder.join("other.db"));
        let open = async |path: &Path| {
            restore(&store, &prefix(), path).await.unwrap();
            TestDb::open(path, &setup, Hooks::default(), Dice::new(0))
        };
        let attach = async |db: &Arc<TestDb>| {
            Replica::attach(store.arc(), prefix(), db.clone(), Config::default())
                .await
                .unwrap()
        };
        let db = open(&path).await;
        let replica = attach(&db).await;
        table(&db);
        add(&db, "first");
        replica.close().await.unwrap();
        drop(db);
        let db = open(&path).await;
        let replica = attach(&db).await;
        for x in ["second", "a", "b", "c", "d", "e"] {
            add(&db, x);
        }
        drop(replica);
        gone(&path, &db).await;
        drop(db);
        let log = path_of(&path);
        let mut bytes = std::fs::read(&log).unwrap();
        let gap = 32 + (24 + 4096) + 24 + 1000;
        bytes[gap..gap + 512].fill(0x5a);
        std::fs::write(&log, bytes).unwrap();

        let db = open(&path).await;
        assert_eq!(rows(&db.conn.lock().unwrap()), "first second");
        add(&db, "a");
        let replica = attach(&db).await;
        replica.flush().await.unwrap();
        add(&db, "f");
        replica.flush().await.unwrap();
        let here = rows(&db.conn.lock().unwrap());
        assert_eq!(here, "first second a f");
        assert!(restore(&store, &prefix(), &other).await.unwrap());
        assert_eq!(rows(&connect(&other, &setup)), here, "with key {key:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_stored_is_not_given_up_for_less() {
    let (store, folder) = (flaky(), Folder::new("less"));
    let path = folder.join("mail.db");
    let count = Arc::new(AtomicU64::new(0));
    let seen = count.clone();
    let config = Config {
        // It has read everything a second time, not knowing that it is stored.
        hooks: Hooks::new(move |at| {
            at == "whole: read" && seen.fetch_add(1, Ordering::SeqCst) == 2
        }),
        ..Config::default()
    };
    let (db, replica) = start(&store, &path, config).await;
    table(&db);
    add(&db, "a");
    add(&db, "b");
    store.set(Faults {
        forget: 100,
        ..Faults::NONE
    });
    assert!(matches!(replica.flush().await, Err(Error::Store(_))));
    store.set(Faults::NONE);
    replica.fenced().await;
    assert_eq!(count.load(Ordering::SeqCst), 3);
    drop(replica);
    gone(&path, &db).await;
    drop(db);
    assert_eq!(stored(&store).await, "a b");
    // The machine comes back without the last change.
    let log = std::fs::OpenOptions::new().write(true).open(path_of(&path));
    let log = log.unwrap();
    let length = log.metadata().unwrap().len();
    log.set_len(length - (24 + 4096)).unwrap();
    drop(log);
    let (db, replica) = start(&store, &path, Config::default()).await;
    assert_eq!(rows(&db.conn.lock().unwrap()), "a b");
    replica.close().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_transaction_that_failed_last_thing_is_not_the_end_of_the_log() {
    // All of it is in the log and looks good, and then the disk is full and
    // SQLite takes it back. The next one is written over it, and is shorter.
    const FRAME: u64 = 24 + 512;
    let setup = Setup {
        page_size: 512,
        ..Setup::default()
    };
    // With a checkpoint after the one that failed, and without.
    for log_bytes in [4060 * FRAME, 1 << 30] {
        let (store, folder) = (flaky(), Folder::new("failed"));
        let (path, other) = (folder.join("mail.db"), folder.join("other.db"));
        let config = Config {
            log_bytes,
            batch_bytes: 1 << 30,
            snapshot_bytes: 1 << 30,
            ..Config::default()
        };
        let db = TestDb::open(&path, &setup, Hooks::default(), Dice::new(0));
        can_run_out(&db.conn.lock().unwrap());
        table(&db);
        let replica = Replica::attach(store.arc(), prefix(), db.clone(), config)
            .await
            .unwrap();
        let frames = || std::fs::metadata(path_of(&path)).unwrap().len() / FRAME;
        while frames() < 4040 {
            add(&db, &"x".repeat(300));
        }
        replica.flush().await.unwrap();
        no_room(true);
        let many = "INSERT INTO t (x) SELECT 'lost' || x FROM t LIMIT 60";
        let failed = db.conn.lock().unwrap().execute_batch(many);
        no_room(false);
        assert!(failed.is_err() && frames() > 4070, "{failed:?}");
        replica.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        add(&db, "next");
        replica.flush().await.unwrap();
        let here = rows(&db.conn.lock().unwrap());
        assert!(here.ends_with("next") && !here.contains("lost"));
        assert!(restore(&store, &prefix(), &other).await.unwrap());
        assert!(rows(&connect(&other, &setup)) == here, "it is not the same");
        replica.close().await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn half_a_restore_is_never_taken_for_a_database() {
    let store = flaky();
    let (one, two) = (Folder::new("half-1"), Folder::new("half-2"));
    let (one, two) = (one.join("mail.db"), two.join("mail.db"));
    let (db, replica) = start(&store, &one, Config::default()).await;
    table(&db);
    add(&db, "a");
    replica.close().await.unwrap();
    drop(db);
    let (db, replica) = start(&store, &two, Config::default()).await;
    add(&db, "b");
    replica.close().await.unwrap();
    drop(db);
    let hooks = Hooks::new(|at| at == "restore: brought forward");
    let result = crate::restore::restore_with(&store, &prefix(), &one, &hooks).await;
    assert!(result.is_err());
    // Attached as it is, it would replace what is good.
    let db = TestDb::simple(&one);
    let result = Replica::attach(store.arc(), prefix(), db.clone(), Config::default()).await;
    assert!(matches!(result, Err(Error::Fenced)));
    drop((result, db));
    assert_eq!(stored(&store).await, "a b");
    // And when nothing is stored any more, it is nothing.
    let hooks = Hooks::new(|at| at == "restore: torn");
    let result = crate::restore::restore_with(&store, &prefix(), &one, &hooks).await;
    assert!(result.is_err());
    erase(&store, &prefix()).await.unwrap();
    let db = TestDb::simple(&one);
    let result = Replica::attach(store.arc(), prefix(), db.clone(), Config::default()).await;
    assert!(matches!(result, Err(Error::Damaged(_))));
    drop((result, db));
    assert!(!restore(&store, &prefix(), &one).await.unwrap());
    assert!(!one.exists());
}

#[tokio::test]
async fn a_database_in_use_is_not_replaced() {
    let (store, folder) = (flaky(), Folder::new("in-use"));
    let path = folder.join("mail.db");
    let (db, replica) = start(&store, &path, Config::default()).await;
    table(&db);
    let result = restore(&store, &prefix(), &path).await;
    let Err(Error::Io(e)) = result else {
        panic!("{result:?}");
    };
    assert_eq!(e.kind(), std::io::ErrorKind::ResourceBusy);
    replica.close().await.unwrap();
    assert!(restore(&store, &prefix(), &path).await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn an_encrypted_database_stays_so() {
    let (store, folder) = (flaky(), Folder::new("cipher"));
    let setup = Setup {
        key: Some(7),
        ..Setup::default()
    };
    let path = folder.join("mail.db");
    let db = TestDb::open(&path, &setup, Hooks::default(), Dice::new(0));
    let config = Config {
        log_bytes: 10_000,
        snapshot_bytes: 20_000,
        ..Config::default()
    };
    // Without a log first: then its size is asked of the connection.
    let replica = Replica::attach(store.arc(), prefix(), db.clone(), config)
        .await
        .unwrap();
    replica.flush().await.unwrap();
    table(&db);
    for i in 0..50 {
        add(&db, &format!("secret{i}"));
        replica.flush().await.unwrap();
    }
    let state = rows(&db.conn.lock().unwrap());
    replica.close().await.unwrap();
    for object in all(&store).await {
        let bytes = store
            .inside()
            .get(&object.location)
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        for word in [&b"secret"[..], b"SQLite format", b"CREATE TABLE"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word));
        }
    }
    let there = folder.join("there.db");
    assert!(restore(&store, &prefix(), &there).await.unwrap());
    assert_eq!(rows(&connect(&there, &setup)), state);
    let other = Setup {
        key: Some(8),
        ..setup
    };
    let conn = Connection::open(&there).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "08".repeat(32)))
        .unwrap();
    assert!(
        conn.query_row("SELECT count(*) FROM t", [], |_| Ok(()))
            .is_err(),
        "{other:?}"
    );
}

#[test]
fn what_others_write_meanwhile_is_not_cut_off() {
    let folder = Folder::new("others");
    let path = folder.join("mail.db");
    let db = TestDb::simple(&path);
    table(&db);
    // They go on until it was cut a few times between their rows, however busy the computer is.
    let enough = Arc::new(AtomicBool::new(false));
    let others = std::thread::spawn({
        let (path, enough) = (path.clone(), enough.clone());
        move || {
            let conn = connect(&path, &Setup::default());
            let mut written = 0;
            while written < 3000 || (written < 20_000 && !enough.load(Ordering::Relaxed)) {
                conn.execute("INSERT INTO t (x) VALUES (randomblob(9000))", [])
                    .unwrap();
                written += 1;
                if written >= 3000 {
                    // On a crowded core nobody else may have had a turn so far.
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            written
        }
    });
    let conn = db.conn.lock().unwrap();
    let count = || {
        conn.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let mut times = 0;
    while !others.is_finished() {
        crate::raw::only_what_counts(&conn, &path).unwrap();
        times += 1;
        enough.store(times > 1, Ordering::Relaxed);
    }
    let written = others.join().unwrap();
    assert!(times > 1);
    assert!(count() >= written, "only {} are there", count());
    let sound: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sound, "ok");
}
