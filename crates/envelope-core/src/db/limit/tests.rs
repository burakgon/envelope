use std::path::PathBuf;

use super::*;
use crate::db::{Checkpoint, Db, DbKey, DbOptions, mail, misc};
use crate::model::*;

const MB: u64 = 1 << 20;

/// A mailbox on disk, as a server keeps it: nobody but the replicator moves
/// its log.
struct Mailbox {
    db: Db,
    file: PathBuf,
    account: i64,
    folder: i64,
    last: u32,
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.db.close();
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.file.display()));
        }
    }
}

/// Encrypted, when that is built in: SQLCipher answers some things itself.
fn open(file: &std::path::Path, max_size: Option<u64>) -> Db {
    let options = DbOptions {
        key: cfg!(feature = "cipher").then(|| DbKey::new([7; 32])),
        max_size,
        checkpoint: Checkpoint::Replicator,
        ..DbOptions::default()
    };
    Db::open_with(file, &options).unwrap()
}

impl Mailbox {
    fn new(max_size: u64) -> Mailbox {
        let file = std::env::temp_dir().join(format!("envelope-full-{}.db", uuid::Uuid::new_v4()));
        let db = open(&file, Some(max_size));
        let (account, folder) = db
            .write(|tx| {
                let account = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                let inbox = mail::FolderUpsert {
                    remote_id: "INBOX".into(),
                    name: "INBOX".into(),
                    path: "INBOX".into(),
                    parent_remote_id: None,
                    role: Some(FolderRole::Inbox),
                    kind: "folder".into(),
                    delimiter: None,
                    selectable: true,
                    sort_order: 0,
                    color: None,
                };
                let folder = mail::upsert_folder(tx, account, &inbox, None)?;
                Ok((account, folder))
            })
            .unwrap();
        Mailbox {
            db,
            file,
            account,
            folder,
            last: 0,
        }
    }

    /// Opens it once more, with another limit.
    fn reopen(&mut self, max_size: u64) {
        self.db.close();
        self.db = open(&self.file, Some(max_size));
    }

    /// Mail comes in, with a text of so many words that no other has.
    fn receive(&mut self, words: u32) -> Result<i64> {
        self.last += 1;
        let (account, folder, n) = (self.account, self.folder, self.last);
        self.db.write(|tx| {
            let meta = mail::MessageMeta {
                message_id: Some(format!("{n}@example.org")),
                subject: format!("Letter {n}"),
                from: Some(Address::new(None, format!("{n}@example.org"))),
                date: i64::from(n) * 1000,
                ..Default::default()
            };
            let stored = mail::upsert_message(tx, account, folder, Some(n), &meta)?;
            let text: String = (0..words)
                .map(|w| {
                    let word = u64::from(n * 100_000 + w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    format!("{word:016x} ")
                })
                .collect();
            mail::store_body(tx, stored.message_id, None, Some(&text), "", None)?;
            mail::refresh_threads(tx, &[stored.thread_id].into())?;
            Ok(stored.message_id)
        })
    }

    /// Until nothing fits any more: not another message, and then no single
    /// page.
    fn fill(&mut self) {
        for words in [5_000, 500, 50, 0] {
            let refused = loop {
                if let Err(e) = self.receive(words) {
                    break e;
                }
            };
            assert!(matches!(refused, Error::Full), "{refused:?}");
        }
        for size in [3_000, 100] {
            for n in 0.. {
                let key = format!("else.{size}.{n}");
                let value = "x".repeat(size);
                match self.db.write(|tx| misc::kv_set(tx, &key, &value)) {
                    Ok(()) => {}
                    Err(Error::Full) => break,
                    Err(e) => panic!("{e:?}"),
                }
            }
        }
    }

    /// Something is stored that asks for no reserve.
    fn note(&self, size: usize) -> Result<()> {
        self.db
            .write(|tx| misc::kv_set(tx, "ui.note", &"x".repeat(size)))
    }

    fn delete(&self, id: i64) -> Result<()> {
        self.db.write(|tx| {
            let thread = mail::forget_message(tx, id)?;
            mail::refresh_threads(tx, &thread.into_iter().collect())?;
            Ok(())
        })
    }

    fn messages(&self) -> Vec<i64> {
        self.db
            .read(|c| {
                let mut st = c.prepare("SELECT id FROM messages ORDER BY id DESC")?;
                let ids = st.query_map([], |r| r.get(0))?;
                Ok(ids.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    }

    fn size(&self) -> u64 {
        let size = |c: &Connection| Ok(pragma(c, "page_count")? * pragma(c, "page_size")?);
        self.db.read(size).unwrap()
    }

    /// On a connection of its own: one that has read before may still have the
    /// search index in mind as it was, which only a search looks at again.
    fn sound(&self) {
        let fresh = open(&self.file, None);
        let verdict: String = fresh
            .read(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?))
            .unwrap();
        fresh.close();
        assert_eq!(verdict, "ok");
    }
}

#[test]
fn a_full_mailbox_refuses_more_and_lets_go() {
    let mut me = Mailbox::new(6 * MB);
    me.fill();
    assert_eq!(me.size(), 6 * MB);
    assert_eq!(me.db.fullness().unwrap(), 1.0);
    me.sound();

    // Everything can be read, and what is small as well as what is large is refused.
    let ids = me.messages();
    let text = me
        .db
        .read(|c| mail::body_of(c, ids[ids.len() - 1]))
        .unwrap();
    assert!(text.unwrap().text.unwrap().len() > 80_000);
    assert!(matches!(me.note(20_000), Err(Error::Full)));
    assert!(matches!(me.note(3 << 20), Err(Error::Full)));

    // A message is read, another one sent, and the change goes to the server.
    let op = misc::PendingOp::Flags {
        message_ids: ids.clone(),
        add: vec!["\\Seen".into()],
        remove: Vec::new(),
    };
    let queued = me.db.write(|tx| misc::queue_op(tx, me.account, &op, 0));
    me.db.write(|tx| misc::complete_op(tx, queued?)).unwrap();

    // The smallest message goes first, which frees nothing: noting in the
    // search index that it is gone takes a page. Each is a write of its own.
    for (i, id) in ids.iter().enumerate() {
        me.delete(*id).unwrap_or_else(|e| panic!("{i}: {e:?}"));
    }
    assert!(me.messages().is_empty());
    let left = me.db.fullness().unwrap();
    assert!(left < 0.6, "{left}");
    me.sound();

    // There is room again.
    me.receive(5_000).unwrap();
    me.note(20_000).unwrap();
}

/// The reserve is no way around the limit.
#[test]
fn the_reserve_has_an_end() {
    let me = Mailbox::new(6 * MB);
    let op = misc::PendingOp::Flags {
        message_ids: (0..20_000).collect(),
        add: vec!["\\Seen".into()],
        remove: Vec::new(),
    };
    let refused = loop {
        if let Err(e) = me.db.write(|tx| misc::queue_op(tx, me.account, &op, 0)) {
            break e;
        }
    };
    assert!(matches!(refused, Error::Full), "{refused:?}");
    assert!(me.size() > 6 * MB && me.size() <= 6 * MB + RESERVE * 4096);
    // What asks for no reserve does not get what is left of it.
    assert!(matches!(me.note(20_000), Err(Error::Full)));
}

/// A mailbox that is larger than it may be, because the limit was higher:
/// it opens, and can be emptied.
#[test]
fn a_mailbox_beyond_its_limit_opens_and_lets_go() {
    let mut me = Mailbox::new(6 * MB);
    me.fill();
    let size = me.size();
    me.reopen(2 * MB);
    assert!(me.db.fullness().unwrap() > 2.5);
    assert!(matches!(me.receive(5_000), Err(Error::Full)));
    for id in me.messages() {
        me.delete(id).unwrap();
    }
    assert!(me.size() <= size + RESERVE * 4096);
    me.sound();
    // The file keeps its size, but it is mostly empty now.
    assert!(me.db.fullness().unwrap() < 1.0);
    me.receive(500).unwrap();
}

/// SQLite says the same when the disk is full. Nobody should delete mail for that.
#[test]
fn a_full_disk_is_not_a_full_mailbox() {
    let me = Mailbox::new(6 * MB);
    let limit = Limit {
        pages: 6 * MB / 4096,
        most: 7 * MB / 4096,
    };
    let full = || {
        let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL);
        Error::Db(rusqlite::Error::SqliteFailure(code, None))
    };
    let explained = me.db.with_writer(|c| limit.explain(c, full()));
    assert!(matches!(explained, Error::Db(_)), "{explained:?}");
}

#[test]
fn a_computer_has_no_limit() {
    let file = std::env::temp_dir().join(format!("envelope-any-{}.db", uuid::Uuid::new_v4()));
    let db = open(&file, None);
    let most = |c: &Connection| pragma(c, "max_page_count");
    let before = db.with_writer(most).unwrap();
    db.write(use_reserve).unwrap();
    assert_eq!(db.with_writer(most).unwrap(), before);
    assert_eq!(db.fullness().unwrap(), 0.0);
    db.close();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", file.display()));
    }
}
