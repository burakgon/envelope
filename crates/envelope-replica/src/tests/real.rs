//! In real time and with a real store: a directory, or S3 when
//! `ENVELOPE_REPLICA_STORE` says `s3://<bucket>/<prefix>`. Then it takes the
//! credentials from the environment, writes only below that prefix, and deletes
//! what it wrote there.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::TryStreamExt;
use futures::future::join_all;
use object_store::local::LocalFileSystem;
use object_store::path::Path as ObjectPath;
use object_store::prefix::PrefixStore;
use object_store::{GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutMode};
use url::Url;
use uuid::Uuid;

use super::cases::{add, prefix, rows, table};
use super::support::{Dice, Folder, Setup, TestDb, connect};
use crate::{Config, Error, Replica, erase, restore};

const STORE: &str = "ENVELOPE_REPLICA_STORE";

/// A place of its own in the store that is asked for, or a directory.
fn place(folder: &Folder) -> Url {
    match std::env::var(STORE) {
        Ok(url) => Url::parse(&format!("{url}/{}", Uuid::new_v4())).unwrap(),
        Err(_) => {
            let path = folder.join("store");
            std::fs::create_dir_all(&path).unwrap();
            Url::from_directory_path(path).unwrap()
        }
    }
}

fn open(place: &Url) -> Arc<dyn ObjectStore> {
    if place.scheme() == "file" {
        let path = place.to_file_path().unwrap();
        return Arc::new(LocalFileSystem::new_with_prefix(path).unwrap());
    }
    let (store, path) = object_store::parse_url_opts(place, std::env::vars()).unwrap();
    Arc::new(PrefixStore::new(store, path))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_does_what_this_relies_on() {
    let folder = Folder::new("rules");
    let place = place(&folder);
    let store = open(&place);

    // Of those that create the same object at once, one succeeds.
    let mut reasons = std::collections::BTreeMap::<String, u32>::new();
    for round in 0..10 {
        let path = ObjectPath::from(format!("race/{round:016x}"));
        let tries = join_all((0..8_u8).map(|i| {
            let (store, path) = (store.clone(), path.clone());
            tokio::spawn(async move {
                let content = vec![i; 1000 + usize::from(i)];
                store
                    .put_opts(&path, content.into(), PutMode::Create.into())
                    .await
            })
        }))
        .await;
        let mut won = Vec::new();
        for (i, result) in tries.into_iter().enumerate() {
            match result.unwrap() {
                Ok(_) => won.push(i),
                Err(object_store::Error::AlreadyExists { source, .. }) => {
                    let why = format!("{source:?}");
                    let known = ["412", "409", "304", "AlreadyExists"];
                    let known = known.iter().find(|w| why.contains(*w)).unwrap_or(&"other");
                    *reasons.entry(known.to_string()).or_default() += 1;
                }
                Err(e) => panic!("creating fails otherwise: {e}"),
            }
        }
        assert_eq!(won.len(), 1, "{won:?} succeeded");
        let there = store.get(&path).await.unwrap().bytes().await.unwrap();
        assert_eq!(there, vec![won[0] as u8; 1000 + won[0]]);
    }
    eprintln!("creating what exists: {reasons:?}");

    // What was stored is seen at once, in lists too, and in part.
    let race = ObjectPath::from("race");
    let after = ObjectPath::from(format!("race/{:016x}", 7));
    let listed: Vec<_> = store
        .list_with_offset(Some(&race), &after)
        .map_ok(|o| o.location.to_string())
        .try_collect()
        .await
        .unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    let end = GetOptions::new().with_range(Some(GetRange::Suffix(32)));
    let end = store.get_opts(&after, end).await.unwrap().bytes().await;
    assert_eq!(end.unwrap().len(), 32);
    let missing = store.get(&ObjectPath::from("race/nothing")).await;
    assert!(matches!(missing, Err(object_store::Error::NotFound { .. })));
    erase(&*store, &race).await.unwrap();
    assert!(store.list(Some(&race)).try_next().await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_that_fight_for_a_database_lose_nothing_that_was_promised() {
    let folder = Folder::new("fight");
    let place = place(&folder);
    let store = open(&place);
    let mut dice = Dice::new(std::process::id().into());
    let mut names = Vec::new();
    let mut before: Option<(Arc<TestDb>, Replica)> = None;
    let mut longest = Duration::ZERO;
    for round in 0..10 {
        let path = folder.join(&format!("machine-{}/mail.db", round % 3));
        // The one before goes on writing while this one takes over.
        let wait = dice.below(60);
        let old = async {
            let Some((db, replica)) = before.take() else {
                return Vec::new();
            };
            let mut kept = Vec::new();
            for i in 0.. {
                // Each is some 20 KB, and nobody should have to wait for long.
                assert!(i < 300, "the other one does not get it");
                let name = format!("{round}.{i}");
                add(&db, &name);
                match replica.flush().await {
                    Ok(()) => kept.push(name),
                    Err(Error::Fenced) => break,
                    Err(e) => panic!("{e}"),
                }
            }
            replica.fenced().await;
            kept
        };
        let new = async {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            for _ in 0..20 {
                let start = Instant::now();
                restore(&*store, &prefix(), &path).await.unwrap();
                let db = TestDb::simple(&path);
                match Replica::attach(store.clone(), prefix(), db.clone(), Config::default()).await
                {
                    Ok(replica) => {
                        longest = longest.max(start.elapsed());
                        return (db, replica);
                    }
                    // The other one stored something in between.
                    Err(Error::Fenced) => {}
                    Err(e) => panic!("{e}"),
                }
            }
            panic!("it never got it");
        };
        let (kept, (db, replica)) = tokio::join!(old, new);
        names.extend(kept);
        table(&db);
        let found = rows(&db.conn.lock().unwrap());
        assert_eq!(found, names.join(" "), "round {round}");
        replica.flush().await.unwrap();
        before = Some((db, replica));
    }
    drop(before);
    eprintln!(
        "10 machines, {} changes, longest to take over {longest:?}",
        names.len()
    );
    assert!(names.len() > 5);
    erase(&*store, &prefix()).await.unwrap();
}

/// The test program itself, started again as a server that will be killed.
const CHILD: &str = "ENVELOPE_REPLICA_CHILD";

fn child(folder: &str) {
    let folder = Path::new(folder);
    let store = open(&Url::parse(&std::env::var(STORE).unwrap()).unwrap());
    // The test harness may have begun a line.
    println!();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let path = folder.join("mail.db");
        restore(&*store, &prefix(), &path).await.unwrap();
        let db = TestDb::simple(&path);
        table(&db);
        let count = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, u32>(0));
        let mut n = u64::from(count.unwrap());
        println!("found {n}");
        let config = Config {
            log_bytes: 200_000,
            snapshot_bytes: 500_000,
            ..Config::default()
        };
        let replica = Replica::attach(store, prefix(), db.clone(), config)
            .await
            .unwrap();
        loop {
            n += 1;
            add(
                &db,
                &format!("{n}-{}", "x".repeat((n * 7919 % 5000) as usize)),
            );
            println!("wrote {n}");
            replica.urgent();
            if n % 5 == 0 {
                replica.flush().await.unwrap();
                println!("stored {n}");
            }
        }
    });
}

#[test]
fn killed_at_any_moment_it_goes_on_where_it_was() {
    if let Ok(folder) = std::env::var(CHILD) {
        return child(&folder);
    }
    let folder = Folder::new("killed");
    let place = place(&folder);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = runtime.block_on(async { open(&place) });
    // Long enough for some requests.
    let longest = match place.scheme() {
        "file" => 400,
        _ => 3000,
    };
    let mut dice = Dice::new(std::process::id().into());
    let (mut wrote, mut stored) = (0, 0);
    let rounds = 12;
    for round in 0..rounds {
        let mut server = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("tests::real::killed_at_any_moment_it_goes_on_where_it_was")
            .env(CHILD, folder.join(""))
            .env(STORE, place.as_str())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
        let (works, working) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut last = (None, 0, 0);
            while let Some(Ok(line)) = lines.next() {
                let mut words = line.split(' ');
                let (what, n) = (words.next(), words.next().and_then(|n| n.parse().ok()));
                match (what, n) {
                    (Some("found"), n) => last.0 = n,
                    (Some("wrote"), Some(n)) => {
                        last.1 = n;
                        let _ = works.send(());
                    }
                    (Some("stored"), Some(n)) => last.2 = n,
                    _ => {}
                }
            }
            last
        });
        // Mostly while it works, sometimes while it starts.
        if !dice.one_in(4) {
            let _ = working.recv_timeout(Duration::from_secs(30));
        }
        std::thread::sleep(Duration::from_millis(dice.below(longest)));
        server.kill().unwrap();
        server.wait().unwrap();
        let last = reader.join().unwrap();
        let Some(found) = last.0 else {
            continue;
        };
        // One more may have been written than it had the time to say.
        assert!(
            found == wrote || found == wrote + 1,
            "{last:?} after {wrote}"
        );
        wrote = found.max(last.1);
        stored = stored.max(last.2);

        let there = folder.join(&format!("there{round}.db"));
        let found = runtime
            .block_on(restore(&*store, &prefix(), &there))
            .unwrap();
        if !found {
            assert_eq!(stored, 0);
            continue;
        }
        let state = rows(&connect(&there, &Setup::default()));
        let n = state.split(' ').count() as u64;
        assert!(
            n >= stored && n <= wrote + 1,
            "{n}, stored {stored}, wrote {wrote}"
        );
        for (i, x) in state.split(' ').enumerate() {
            assert!(x.starts_with(&format!("{}-", i + 1)));
        }
    }
    assert!(stored > 0, "it was never given the time to store anything");
    eprintln!("killed {rounds} times, wrote {wrote}, stored at least {stored}");
    runtime.block_on(erase(&*store, &prefix())).unwrap();
}
