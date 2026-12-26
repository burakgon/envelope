use std::fs;
use std::sync::Arc;

use super::*;
use crate::db::{DbKey, DbOptions, mail};
use crate::engine::{EventSink, Options, Paths};
use crate::model::*;
use crate::secrets::SecretsAt;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _: EngineEvent) {}
}

struct Fixture {
    engine: Engine,
    dir: PathBuf,
    account: i64,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn options(dir: &Path) -> Options {
    envelope_net::set_reach(envelope_net::Reach::Anywhere);
    let mut db = DbOptions::hosted(DbKey::new([7; 32]));
    if !cfg!(feature = "cipher") {
        db.key = None;
    }
    Options {
        paths: Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        },
        db,
        secrets: SecretsAt::Sealed([7; 32]),
        hosted: true,
        time_zone: None,
    }
}

fn hosted() -> Fixture {
    let dir = std::env::temp_dir().join(format!("envelope-uploads-{}", Uuid::new_v4()));
    let engine = Engine::start_with(options(&dir), Quiet).unwrap();
    let account = engine
        .db
        .write(|tx| {
            let config = AccountConfig::default();
            let id = mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "me@example.com",
                "Me",
                "#000",
                &config,
            )?;
            tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [id])?;
            Ok(id)
        })
        .unwrap();
    Fixture {
        engine,
        dir,
        account,
    }
}

impl Fixture {
    fn upload(&self, name: &str, data: &[u8]) -> String {
        let (file, path) = self.engine.new_file(name).unwrap();
        fs::write(path, data).unwrap();
        format!("upload:{file}")
    }

    fn draft(&self, paths: &[&str]) -> DraftInput {
        DraftInput {
            account_id: self.account,
            to: vec![Address::new(None, "sam@example.com".to_string())],
            subject: "Plans".into(),
            html: "<p>Here</p>".into(),
            attachments: paths
                .iter()
                .map(|path| DraftAttachment {
                    filename: "ölçü/plan.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size: 4,
                    path: Some(path.to_string()),
                    attachment_id: None,
                    message_id: None,
                    content_id: None,
                    inline: false,
                })
                .collect(),
            ..DraftInput::default()
        }
    }

    fn kept(&self) -> Vec<String> {
        self.engine
            .db
            .read(|c| {
                let mut st = c.prepare("SELECT 'upload:' || id || '/' || name FROM uploads")?;
                let rows = st.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    }
}

fn aged(path: &Path, age: Duration) {
    let time = SystemTime::now() - age;
    fs::File::open(path).unwrap().set_modified(time).unwrap();
}

#[test]
fn names_from_mail_stay_inside_their_folder() {
    for (name, safe) in [
        ("plan.pdf", "plan.pdf"),
        ("../../etc/passwd", ".._.._etc_passwd"),
        ("..\\..\\boot.ini", ".._.._boot.ini"),
        ("..", "attachment"),
        (" . ", "attachment"),
        ("", "attachment"),
        ("a\0b\nc\u{85}d\u{7f}.txt", "a_b_c_d_.txt"),
        ("Ölçüm ／ 見積書.pdf", "Ölçüm ／ 見積書.pdf"),
    ] {
        assert_eq!(safe_file_name(name), safe, "{name:?}");
    }
    let long = safe_file_name(&format!("{}.tar.gz", "ö".repeat(400)));
    assert!(long.len() <= MAX_NAME && long.ends_with("ö.gz"), "{long}");
    // Nothing that says what kind of file it is.
    let long = safe_file_name(&format!("a.{}", "ö".repeat(400)));
    assert!(long.len() <= MAX_NAME && long.starts_with("a.ö"), "{long}");
    // On a server, also without what only looks like a separator.
    assert_eq!(disk_name("Ölçüm ／ 見積書.pdf"), "Ölçüm _ 見積書.pdf");
    // What people name files stays as it is.
    for name in [
        "Bericht….pdf",
        "👩\u{200d}💻.png",
        "نامه\u{200c}ها.docx",
        "第１．２章.txt",
    ] {
        assert_eq!(disk_name(name), name);
    }
    for name in [
        "a\u{202e}b",
        "..\u{2215}x",
        "\u{feff}..",
        "…/…",
        "a\u{2028}b",
    ] {
        let safe = disk_name(name);
        assert_eq!(disk_name(&safe), safe, "a name given out is taken back");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn files_of_drafts_move_with_the_database() {
    let f = hosted();
    let path = f.upload("ölçü/plan.pdf", b"plan");
    let other = f.upload("notes.txt", b"notes");
    let id = f
        .engine
        .save_draft(None, &f.draft(&[&path, &other]), false)
        .unwrap();
    assert_eq!(f.kept().len(), 2);
    // Another machine: only the database is there.
    f.engine.close().await;
    fs::remove_dir_all(f.dir.join("cache")).unwrap();
    let engine = Engine::start_with(options(&f.dir), Quiet).unwrap();
    let draft = engine.draft(id).unwrap().data;
    let back = engine.local_file(draft.attachments[0].path.as_deref().unwrap());
    assert_eq!(fs::read(back.unwrap()).unwrap(), b"plan");
    // It can be sent from there, and "undo send" has its files still.
    let queued = engine.send(Some(id), &draft, 3_600_000, None, None).await;
    let mime: Vec<u8> = engine
        .db
        .read(|c| Ok(c.query_row("SELECT mime FROM outbox", [], |r| r.get(0))?))
        .unwrap();
    assert!(String::from_utf8_lossy(&mime).contains("bm90ZXM"), "notes");
    assert_eq!(engine.cancel_send(queued.unwrap()).unwrap(), Some(id));
    assert!(engine.local_file(&other).is_ok());
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_go_with_the_last_draft_that_has_them() {
    let f = hosted();
    let path = f.upload("plan.pdf", b"plan");
    let draft = f.draft(&[&path]);
    let first = f.engine.save_draft(None, &draft, false).unwrap();
    let second = f.engine.save_draft(None, &draft, false).unwrap();
    f.engine.delete_draft(first).unwrap();
    let only = std::slice::from_ref(&path);
    assert_eq!(f.kept(), only, "the other draft has it");
    f.engine.delete_draft(second).unwrap();
    assert!(f.kept().is_empty());
    // Discarding can be undone by saving it again: the file waits its day.
    f.engine.save_draft(None, &draft, false).unwrap();
    assert_eq!(f.kept(), only);
    // Taken off the draft: housekeeping drops it.
    let id = f.engine.save_draft(None, &f.draft(&[]), false).unwrap();
    assert!(id > 0);
    f.engine
        .db
        .write(|tx| {
            tx.execute("UPDATE drafts SET data = '{}' WHERE id != ?", [id])?;
            // One that cannot be read is no reason to keep nothing tidy.
            tx.execute(
                "INSERT INTO drafts (account_id, data, updated_at) VALUES (?, 'x', 1)",
                [f.account],
            )?;
            Ok(())
        })
        .unwrap();
    f.engine.tidy(SystemTime::now()).unwrap();
    assert!(f.kept().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn old_files_are_deleted_unless_a_draft_has_them() {
    let f = hosted();
    let day = Duration::from_secs(25 * 3600);
    let used = f.upload("used.pdf", b"used");
    let old = f.upload("old.pdf", b"old");
    let new = f.upload("new.pdf", b"new");
    f.engine
        .save_draft(None, &f.draft(&[&used]), false)
        .unwrap();
    let outside = f.dir.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("safe"), b"safe").unwrap();
    let linked = f.engine.files_dir().join("linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &linked).unwrap();
    for path in [&used, &old] {
        let file = f.engine.local_file(path).unwrap();
        aged(&file, day);
        aged(file.parent().unwrap(), day);
    }
    let secret = f
        .engine
        .paths
        .cache
        .join("decrypted/message-1/0/letter.txt");
    fs::create_dir_all(secret.parent().unwrap()).unwrap();
    fs::write(&secret, b"decrypted").unwrap();
    f.engine.tidy(SystemTime::now()).unwrap();
    assert!(f.engine.local_file(&used).is_ok());
    assert!(f.engine.local_file(&new).is_ok());
    assert!(f.engine.local_file(&old).is_err());
    assert!(secret.exists());
    // Two hours on, what was decrypted is gone; two days on, all but what
    // the draft has. Links are deleted, not followed.
    f.engine
        .tidy(SystemTime::now() + Duration::from_secs(2 * 3600))
        .unwrap();
    assert!(!secret.exists());
    assert!(f.engine.local_file(&new).is_ok());
    f.engine.tidy(SystemTime::now() + 2 * day).unwrap();
    assert!(f.engine.local_file(&new).is_err());
    assert!(f.engine.local_file(&used).is_ok());
    assert!(linked.symlink_metadata().is_err());
    assert!(outside.join("safe").exists());
}

#[test]
fn the_cache_keeps_what_was_used_last() {
    let dir = std::env::temp_dir().join(format!("envelope-cache-{}", Uuid::new_v4()));
    let file = |n: u64| dir.join(format!("account-1/att-{n}/file"));
    for n in 0..10 {
        fs::create_dir_all(file(n).parent().unwrap()).unwrap();
        fs::write(file(n), [0; 1000]).unwrap();
        aged(&file(n), Duration::from_secs(1000 - n));
    }
    fs::create_dir_all(dir.join("files")).unwrap();
    fs::write(dir.join("files/other"), [0; 9000]).unwrap();
    trim(&dir, 10_000);
    assert!((0..10).all(|n| file(n).exists()), "it fits");
    // The first one is opened again.
    aged(&file(0), Duration::ZERO);
    trim(&dir, 5_000);
    let left: Vec<u64> = (0..10).filter(|n| file(*n).exists()).collect();
    assert_eq!(left, [0, 7, 8, 9]);
    assert!(!file(1).parent().unwrap().exists());
    assert!(dir.join("files/other").exists());
    fs::remove_dir_all(&dir).unwrap();
}

/// Two requests bring the same file back at once: both get all of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_comes_back_whole() {
    let f = hosted();
    let data = vec![7; 3 << 20];
    let path = f.upload("film.mp4", &data);
    f.engine
        .save_draft(None, &f.draft(&[&path]), false)
        .unwrap();
    fs::remove_dir_all(f.engine.files_dir()).unwrap();
    let path = Arc::new(path);
    let all = (0..8).map(|_| {
        let (engine, path) = (f.engine.clone(), path.clone());
        tokio::spawn(async move { fs::read(engine.local_file(&path).unwrap()).unwrap() })
    });
    for read in futures::future::join_all(all).await {
        assert!(read.unwrap() == data);
    }
}
