//! What one person may keep on a server of the things that are answered all
//! at once, and how much one answer holds: a thousand drafts of ten megabytes
//! would end everybody's.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use super::*;
use crate::contacts::ContactInput;
use crate::db::{DbKey, DbOptions};
use crate::tasks::{TaskInput, TaskView};
use crate::{EventSink, Options, Paths, SecretsAt};

/// The titles of tasks that were announced.
#[derive(Clone, Default)]
struct Announced(Arc<Mutex<Vec<String>>>);

impl EventSink for Announced {
    fn emit(&self, event: EngineEvent) {
        if let EngineEvent::TaskDue { title, .. } = event {
            self.0.lock().push(title);
        }
    }
}

struct Person {
    engine: Engine,
    announced: Announced,
    dir: PathBuf,
    account: i64,
}

impl Drop for Person {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn person(hosted: bool, max_size: Option<u64>) -> Person {
    envelope_net::set_reach(envelope_net::Reach::Anywhere);
    let dir = std::env::temp_dir().join(format!("envelope-much-{}", uuid::Uuid::new_v4()));
    let mut db = DbOptions::hosted(DbKey::new([7; 32]));
    if !cfg!(feature = "cipher") {
        db.key = None;
    }
    db.max_size = max_size.or(db.max_size).filter(|_| hosted);
    let options = Options {
        paths: Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        },
        db,
        secrets: SecretsAt::Sealed([7; 32]),
        hosted,
        time_zone: None,
    };
    let announced = Announced::default();
    let engine = Engine::start_with(options, announced.clone()).unwrap();
    let account = engine
        .db
        .write(|tx| {
            let id = mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "me@example.com",
                "Me",
                "#000",
                &AccountConfig::default(),
            )?;
            tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [id])?;
            Ok(id)
        })
        .unwrap();
    Person {
        engine,
        announced,
        dir,
        account,
    }
}

impl Person {
    fn letter(&self, megabytes: usize) -> DraftInput {
        DraftInput {
            account_id: self.account,
            to: vec![Address::new(None, "sam@example.com".to_string())],
            subject: "Plans".into(),
            html: "x".repeat(megabytes << 20),
            ..DraftInput::default()
        }
    }

    fn save(&self, id: Option<i64>, megabytes: usize) -> Result<i64> {
        self.engine.save_draft(id, &self.letter(megabytes), false)
    }
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T>, why: &str) {
    match result {
        Err(Error::Invalid(m)) if m.contains(why) => {}
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn drafts_on_a_server_have_an_end() {
    let me = person(true, None);
    let first = me.save(None, 9).unwrap();
    refused(me.save(Some(first), 11), "too long");
    // What was there is still there.
    let kept = me.engine.draft(first).unwrap();
    assert_eq!(kept.data.html.len(), 9 << 20);

    let mut others: Vec<i64> = (0..6).map(|_| me.save(None, 9).unwrap()).collect();
    refused(me.save(None, 2), "no room for more drafts");
    // One that waits in the outbox comes back when it is stopped: it counts.
    let small = me.save(None, 0).unwrap();
    me.engine
        .send(
            Some(small),
            &me.letter(0),
            0,
            Some(now_ms() + 86_400_000),
            None,
        )
        .await
        .unwrap();
    let left = others.pop().unwrap();
    me.save(Some(left), 0).unwrap();
    me.save(None, 9).unwrap();
    refused(me.save(None, 2), "no room for more drafts");
    // Shorter always works, and so does deleting.
    me.save(Some(first), 1).unwrap();
    me.engine.delete_draft(first).unwrap();
    me.save(None, 2).unwrap();

    // A computer is the person's own.
    let me = person(false, None);
    me.save(None, 11).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn signatures_and_the_outbox_on_a_server_have_an_end() {
    let me = person(true, None);
    let signature = |id: i64, megabytes: usize| Identity {
        id,
        account_id: me.account,
        name: "Me".into(),
        email: "me@example.com".into(),
        reply_to: None,
        signature: Some("x".repeat(megabytes << 20)),
        is_default: false,
    };
    let first = me.engine.save_identity(&signature(0, 9)).unwrap();
    refused(me.engine.save_identity(&signature(0, 9)), "too large");
    me.engine.save_identity(&signature(first, 8)).unwrap();
    me.engine.save_identity(&signature(0, 7)).unwrap();

    // The outbox lists subjects and recipients.
    let later = Some(now_ms() + 86_400_000);
    let mut letter = me.letter(0);
    letter.subject = "x".repeat(6 << 20);
    for _ in 0..2 {
        me.engine.send(None, &letter, 0, later, None).await.unwrap();
    }
    refused(
        me.engine.send(None, &letter, 0, later, None).await,
        "in the outbox",
    );
    assert_eq!(me.engine.outbox().unwrap().len(), 2);
}

/// What does not fit is refused with a sentence for people, and the rest goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_mailbox_says_so() {
    let me = person(true, Some(8 << 20));
    let id = me.save(None, 6).unwrap();
    let full = me.save(None, 3).unwrap_err();
    assert!(matches!(full, Error::Full), "{full:?}");
    assert!(
        full.to_string()
            .starts_with("Your mailbox on the server is full.")
    );
    assert_eq!(me.engine.draft(id).unwrap().data.html.len(), 6 << 20);
    me.save(Some(id), 1).unwrap();
    me.save(None, 3).unwrap();
}

/// Three hundred tasks with 900 KB of notes each came back in one answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_list_of_long_texts_ends_somewhere() {
    let me = person(true, None);
    let list = me.engine.ensure_local_task_list().unwrap();
    let task = |megabytes: usize| TaskInput {
        list_id: list,
        title: "Read".into(),
        notes: Some("x".repeat(megabytes << 20)),
        ..TaskInput::default()
    };
    for _ in 0..20 {
        let done = me.engine.create_task(task(1)).await.unwrap();
        me.engine.complete_task(done.id, true).await.unwrap();
        me.engine.create_task(task(1)).await.unwrap();
    }
    let open = me.engine.tasks_query(TaskView::All, false).await.unwrap();
    assert_eq!(open.len(), 15);
    // Each of them is there, and what takes them all along takes them all.
    me.engine.clear_completed_tasks(list).await.unwrap();
    let count = |c: &rusqlite::Connection| {
        Ok(c.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0))?)
    };
    assert_eq!(me.engine.db.read(count).unwrap(), 20);
    for task in open {
        me.engine.delete_task(task.id).await.unwrap();
    }
    let open = me.engine.tasks_query(TaskView::All, false).await.unwrap();
    assert_eq!(open.len(), 5);

    // One that is too large alone still comes.
    let long = me.engine.create_task(task(17)).await.unwrap();
    for task in open {
        me.engine.delete_task(task.id).await.unwrap();
    }
    let open = me.engine.tasks_query(TaskView::All, false).await.unwrap();
    assert_eq!(open.iter().map(|t| t.id).collect::<Vec<_>>(), [long.id]);
}

/// Deleting a task or a contact only marks it at first, which writes it anew
/// with all its notes. That goes too when it is the first thing somebody lets
/// go of, and so does bringing the task back.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_mailbox_lets_go_of_a_task_or_a_contact_first() {
    let me = person(true, Some(8 << 20));
    let list = me.engine.ensure_local_task_list().unwrap();
    me.engine.ensure_local_book().unwrap();
    let book = me.engine.contact_books().unwrap()[0].id;
    let notes = |n: usize| {
        let words = (0..n / 8).map(|i| format!("{:07} ", i * 7919 % 9_999_991));
        words.collect::<String>()
    };
    let contact = ContactInput {
        book_id: book,
        name: "Zoë".into(),
        notes: Some(notes(400_000)),
        ..ContactInput::default()
    };
    let contact = me.engine.save_contact(contact).await.unwrap();
    let mut tasks = Vec::new();
    let mut size = 900_000;
    while size > 500 {
        let task = TaskInput {
            list_id: list,
            title: "Read".into(),
            notes: Some(notes(size)),
            ..TaskInput::default()
        };
        match me.engine.create_task(task).await {
            Ok(task) => tasks.push(task.id),
            Err(Error::Full) => size /= 2,
            Err(e) => panic!("{e:?}"),
        }
    }
    let first = tasks[0];
    me.engine.delete_task(first).await.unwrap();
    me.engine.restore_task(first).await.unwrap();
    me.engine
        .db
        .write(|tx| crate::db::contacts::mark_deleted(tx, contact))
        .unwrap();
    for task in tasks {
        me.engine.delete_task(task).await.unwrap();
    }
}

/// The mailbox reads what is due by itself: were it too much, it would be too
/// much again after each restart.
#[tokio::test(flavor = "multi_thread")]
async fn very_many_tasks_due_at_once_are_announced_in_part() {
    let me = person(true, None);
    let list = me.engine.ensure_local_task_list().unwrap();
    let due = now_ms() + 3_600_000;
    let first = TaskInput {
        list_id: list,
        title: "ö".repeat(200_000),
        due_at: Some(Some(due)),
        ..TaskInput::default()
    };
    me.engine.create_task(first).await.unwrap();
    me.engine
        .db
        .write(|tx| {
            Ok(tx.execute(
                "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
                 INSERT INTO tasks (list_id, uid, title, due_date, due_at, created_at, updated_at)
                 SELECT list_id, 'copy ' || i, 'Call', due_date, due_at, created_at, updated_at
                 FROM tasks, n",
                [],
            )?)
        })
        .unwrap();
    assert!(me.announced.0.lock().is_empty());
    me.engine.notify_due_tasks(due + 1_000).unwrap();
    {
        let announced = me.announced.0.lock();
        assert_eq!(announced.len(), 100);
        assert_eq!(announced[0].chars().count(), 500);
    }
    me.engine.notify_due_tasks(due + 2_000).unwrap();
    assert_eq!(me.announced.0.lock().len(), 100);
}

/// A list shows the beginning of a long name; nothing is lost of it.
#[tokio::test(flavor = "multi_thread")]
async fn long_names_are_short_in_the_list_of_contacts() {
    let me = person(true, None);
    me.engine.ensure_local_book().unwrap();
    let book = me.engine.contact_books().unwrap()[0].id;
    let contact = ContactInput {
        book_id: book,
        name: "Zoë ".repeat(500_000).trim().into(),
        ..ContactInput::default()
    };
    let id = me.engine.save_contact(contact).await.unwrap();
    let page = me.engine.contacts_list("", None, 0, 100).await.unwrap();
    assert_eq!((page.total, page.items.len()), (1, 1));
    assert!(page.items[0].name.starts_with("Zoë Zoë"));
    assert!(page.items[0].name.len() <= 1_000);
    let whole = me.engine.contact(id).await.unwrap();
    assert!(whole.name.len() > 2_000_000);
}

/// Everybody can be in every group: a thousand groups of a thousand people
/// with pictures were gigabytes.
#[tokio::test(flavor = "multi_thread")]
async fn groups_answer_with_so_many_members_and_no_more() {
    let me = person(true, None);
    me.engine.ensure_local_book().unwrap();
    let book = me.engine.contact_books().unwrap()[0].id;
    let mut people = Vec::new();
    for n in 0..60 {
        let contact = ContactInput {
            book_id: book,
            name: format!("Person {n:02}"),
            emails: vec![crate::contacts::LabeledValue {
                label: None,
                value: format!("{n}@example.com"),
            }],
            ..ContactInput::default()
        };
        people.push(me.engine.save_contact(contact).await.unwrap());
    }
    me.engine
        .db
        .write(|tx| {
            let picture = "x".repeat(100_000);
            Ok(tx.execute("UPDATE contacts SET thumb = ?", [picture])?)
        })
        .unwrap();
    for n in 0..5 {
        let name = format!("Group {n}");
        let id = me.engine.create_group(book, &name, people.clone());
        let id = id.await.unwrap();
        // Whoever is in it already does not join again, however they are named.
        let known = vec!["7@EXAMPLE.com".to_string(), "new@example.com".into()];
        let joined = me.engine.add_to_group(id, people.clone(), known).await;
        assert_eq!(joined.unwrap(), 1);
    }
    let groups = me.engine.contact_groups().await.unwrap();
    assert_eq!(groups.len(), 5);
    // The people are all there, the pictures as far as there is room.
    assert!(groups.iter().all(|g| g.members.len() == 61));
    let pictures = groups.iter().flat_map(|g| &g.members);
    let pictures = pictures.filter(|m| m.photo.is_some()).count();
    assert!((150..=167).contains(&pictures), "{pictures}");
}

/// Everybody is compared with everybody for this, with all their details.
#[tokio::test(flavor = "multi_thread")]
async fn who_is_there_twice_is_found_among_long_contacts() {
    let me = person(true, None);
    me.engine.ensure_local_book().unwrap();
    let book = me.engine.contact_books().unwrap()[0].id;
    let mut ids = Vec::new();
    for (name, note) in [("Ada Lovelace", 1), ("Sam", 1), ("ada  LOVELACE", 3)] {
        let contact = ContactInput {
            book_id: book,
            name: name.into(),
            organization: (note > 1).then(|| "Engines".into()),
            notes: Some("x".repeat(note << 20)),
            ..ContactInput::default()
        };
        ids.push(me.engine.save_contact(contact).await.unwrap());
    }
    let groups = me.engine.contact_duplicates().await.unwrap();
    let groups: Vec<Vec<i64>> = groups
        .iter()
        .map(|group| group.iter().map(|c| c.id).collect())
        .collect();
    assert_eq!(groups, [[ids[2], ids[0]]]);
}

/// Five hundred rows of the message list come at once, whoever wrote them.
#[tokio::test(flavor = "multi_thread")]
async fn long_subjects_are_short_in_the_message_list() {
    let me = person(true, None);
    let long = |what: &str| format!("{what} {}", "ş".repeat(400_000));
    let (thread, message) = me
        .engine
        .db
        .write(|tx| {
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
            let folder = mail::upsert_folder(tx, me.account, &inbox, None)?;
            let meta = mail::MessageMeta {
                message_id: Some("1@example.org".into()),
                subject: long("Plans"),
                from: Some(Address::new(Some(long("Sam")), "sam@example.org")),
                date: 1_000,
                ..Default::default()
            };
            let stored = mail::upsert_message(tx, me.account, folder, Some(1), &meta)?;
            mail::refresh_threads(tx, &[stored.thread_id].into())?;
            Ok((stored.thread_id, stored.message_id))
        })
        .unwrap();
    for messages in [false, true] {
        let query = ThreadQuery {
            mailbox: Mailbox::Everything,
            search: None,
            filter: ListFilter::default(),
            sort: SortOrder::default(),
            messages,
            offset: 0,
            limit: 10,
        };
        let page = me.engine.threads(&query).unwrap();
        let row = &page.items[0];
        assert!(row.subject.starts_with("Plans ş") && row.subject.len() <= 1_000);
        for sender in row.participants.iter().chain(&row.last_sender) {
            let name = sender.name.as_deref().unwrap();
            assert!(name.starts_with("Sam ş") && name.len() <= 1_000);
        }
    }
    // The message itself has all of it.
    let whole = me.engine.thread(thread).unwrap();
    assert_eq!(whole.messages[0].id, message);
    assert_eq!(whole.messages[0].subject, long("Plans"));
}

/// Somebody opens a large attachment and goes on to the next message before
/// it is here. The connection is used again, and what comes next on it must
/// not be taken for the answer to the next question.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_given_up_is_not_the_answer_to_the_next() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                stream.write_all(b"* OK [CAPABILITY IMAP4rev1] hello\r\n")?;
                for line in lines {
                    let line = line?;
                    let tag = line.split(' ').next().unwrap_or_default();
                    if line.contains("UID FETCH 5 ") {
                        stream.write_all(b"* 5 FETCH (UID 5 BODY[2] {4}\r\n")?;
                        std::thread::sleep(Duration::from_millis(400));
                        stream.write_all(b"five)\r\n")?;
                    } else if line.contains("UID FETCH 6 ") {
                        stream.write_all(b"* 6 FETCH (UID 6 BODY[2] {3}\r\nsix)\r\n")?;
                    }
                    stream.write_all(format!("{tag} OK done\r\n").as_bytes())?;
                }
                std::io::Result::Ok(())
            });
        }
    });
    let me = person(true, None);
    let config = AccountConfig {
        imap: Some(ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security: Security::None,
            username: "me".into(),
        }),
        ..AccountConfig::default()
    };
    me.engine
        .secrets
        .set(&crate::secrets::password_key(me.account), "made up")
        .await
        .unwrap();
    me.engine
        .db
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE accounts SET config = ?",
                [serde_json::to_string(&config)?],
            )?)
        })
        .unwrap();
    let part = async |uid: &'static str| {
        let fetched = me.engine.with_imap(me.account, async |_, client| {
            Ok(client.uid_fetch(uid, "UID BODY.PEEK[2]").await?)
        });
        let items = fetched.await.unwrap();
        items
            .into_iter()
            .find_map(|i| i.section("2").map(<[u8]>::to_vec))
    };
    assert_eq!(part("6").await.as_deref(), Some(&b"six"[..]));
    let given_up = tokio::time::timeout(Duration::from_millis(150), part("5")).await;
    assert!(given_up.is_err());
    assert_eq!(part("6").await.as_deref(), Some(&b"six"[..]));
}
