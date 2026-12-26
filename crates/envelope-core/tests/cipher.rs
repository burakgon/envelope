//! Encrypted databases (feature `cipher`), as an engine on a server has them.
#![cfg(feature = "cipher")]

use std::path::PathBuf;

use envelope_core::db::Db;
use envelope_core::{Checkpoint, DbKey, DbOptions, Engine, EventSink, Options, Paths, SecretsAt};

struct Quiet;
impl EventSink for Quiet {
    fn emit(&self, _: envelope_core::model::EngineEvent) {}
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("envelope-cipher-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn contains(file: &std::path::Path, text: &str) -> bool {
    std::fs::read(file)
        .map(|b| b.windows(text.len()).any(|w| w == text.as_bytes()))
        .unwrap_or(false)
}

#[test]
fn a_database_opens_with_its_key_alone_and_hides_what_is_in_it() {
    let dir = dir("key");
    let file = dir.join("envelope.db");
    let options = DbOptions::hosted(DbKey::new([7; 32]));
    {
        let db = Db::open_with(&file, &options).unwrap();
        db.write(|tx| {
            tx.execute(
                "INSERT INTO kv (key, value) VALUES ('note', 'the quick brown fox')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        // Through a connection of its own.
        let note: String = db
            .read(|c| Ok(c.query_row("SELECT value FROM kv WHERE key = 'note'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(note, "the quick brown fox");
        let wal = dir.join("envelope.db-wal");
        assert!(std::fs::metadata(&wal).unwrap().len() > 0);
        assert!(!contains(&wal, "quick brown") && !contains(&wal, "CREATE TABLE"));
    }
    // Closing does not move the log into the file: that is the replicator's.
    assert_eq!(options.checkpoint, Checkpoint::Replicator);
    assert!(
        std::fs::metadata(dir.join("envelope.db-wal"))
            .unwrap()
            .len()
            > 0
    );

    {
        let db = Db::open_with(&file, &options).unwrap();
        db.with_writer(|c| {
            c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .unwrap();
        });
    }
    assert!(!contains(&file, "SQLite format 3") && !contains(&file, "quick brown"));

    for wrong in [DbOptions::hosted(DbKey::new([8; 32])), DbOptions::default()] {
        assert!(Db::open_with(&file, &wrong).is_err());
    }
    let db = Db::open_with(&file, &options).unwrap();
    let ok: String = db
        .read(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(ok, "ok");
    let note: String = db
        .read(|c| Ok(c.query_row("SELECT value FROM kv WHERE key = 'note'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(note, "the quick brown fox");
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_key_is_never_shown() {
    let options = DbOptions::hosted(DbKey::new([0xab; 32]));
    let shown = format!("{options:?} {:?}", SecretsAt::Sealed([0xab; 32]));
    assert!(
        !shown.contains("171") && !shown.to_lowercase().contains("abab"),
        "{shown}"
    );
}

#[tokio::test]
async fn a_hosted_engine_keeps_its_secrets_and_zone_in_the_database() {
    envelope_core::set_reach(envelope_core::Reach::Anywhere);
    let dir = dir("engine");
    let options = || Options {
        paths: Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        },
        db: DbOptions::hosted(DbKey::new([1; 32])),
        secrets: SecretsAt::Sealed([2; 32]),
        hosted: true,
        time_zone: Some(chrono_tz::Europe::Istanbul),
    };
    {
        let engine = Engine::start_with(options(), Quiet).unwrap();
        assert!(engine.is_hosted());
        assert_eq!(engine.time_zone(), chrono_tz::Europe::Istanbul);
        engine
            .secrets
            .set("account:1:password", "hunter2")
            .await
            .unwrap();
        engine.set_time_zone(chrono_tz::America::New_York).unwrap();
        assert!(!engine.secrets.is_insecure().await);
        engine.close().await;
    }
    assert!(!dir.join("data/secrets.json").exists());
    let engine = Engine::start_with(options(), Quiet).unwrap();
    assert_eq!(engine.time_zone(), chrono_tz::America::New_York);
    assert_eq!(
        engine
            .secrets
            .get("account:1:password")
            .await
            .unwrap()
            .as_deref(),
        Some("hunter2")
    );
    for path in ["/etc/passwd", "upload:../../etc/passwd", "upload:x/y", ""] {
        assert!(engine.local_file(path).is_err(), "{path}");
    }
    engine.close().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
