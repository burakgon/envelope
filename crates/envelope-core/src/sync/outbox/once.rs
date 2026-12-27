//! A message goes out once, or not at all: when Envelope dies while it is sending, when the next
//! machine opens the mailbox as the store has it, when the answer of the server gets lost, when the
//! person stops it, and when Envelope closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time::Instant;

use super::{Checks, NOT_STORED, UnderWay};
use crate::db::{DbKey, DbOptions, mail, misc, now_ms};
use crate::engine::{Durable, Engine, EventSink, Options, Paths};
use crate::error::{Error, Result};
use crate::model::*;
use crate::secrets::SecretsKey;

/// What happens the moment a message has arrived.
type OnArrival = Arc<dyn Fn() + Send + Sync>;

/// A mail server, and what it was given.
#[derive(Clone)]
struct Post {
    port: u16,
    /// Subjects.
    taken: Arc<Mutex<Vec<String>>>,
    on_arrival: Arc<Mutex<Option<OnArrival>>>,
    /// How long it takes to answer; None: it hangs up instead.
    answers_after: Arc<Mutex<Option<Duration>>>,
}

impl Post {
    async fn open() -> Post {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let post = Post {
            port: listener.local_addr().unwrap().port(),
            taken: Default::default(),
            on_arrival: Default::default(),
            answers_after: Arc::new(Mutex::new(Some(Duration::ZERO))),
        };
        let server = post.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(server.clone().serve(stream));
            }
        });
        post
    }

    async fn serve(self, stream: tokio::net::TcpStream) -> std::io::Result<()> {
        let (r, mut w) = stream.into_split();
        let mut lines = BufReader::new(r).lines();
        w.write_all(b"220 ready\r\n").await?;
        let mut text: Option<Vec<String>> = None;
        while let Some(line) = lines.next_line().await? {
            if let Some(so_far) = &mut text {
                if line != "." {
                    so_far.push(line);
                    continue;
                }
                let subject = text
                    .take()
                    .into_iter()
                    .flatten()
                    .find_map(|l| l.strip_prefix("Subject: ").map(str::to_owned));
                self.taken.lock().push(subject.unwrap_or_default());
                let hook = self.on_arrival.lock().clone();
                if let Some(hook) = hook {
                    hook();
                }
                let answers_after = *self.answers_after.lock();
                let Some(time) = answers_after else {
                    return Ok(());
                };
                tokio::time::sleep(time).await;
                w.write_all(b"250 taken\r\n").await?;
                continue;
            }
            let answer = match line.split([' ', ':']).next().unwrap_or("") {
                "EHLO" => "250-post\r\n250 AUTH PLAIN\r\n",
                "AUTH" => "235 fine\r\n",
                "DATA" => {
                    text = Some(Vec::new());
                    "354 go on\r\n"
                }
                _ => "250 fine\r\n",
            };
            w.write_all(answer.as_bytes()).await?;
        }
        Ok(())
    }

    fn taken(&self) -> Vec<String> {
        self.taken.lock().clone()
    }

    fn on_arrival(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_arrival.lock() = Some(Arc::new(hook));
    }
}

/// Where a mailbox is copied to, as a replica does: the database and its log. What was written
/// there last is all that the next machine gets.
#[derive(Clone)]
struct Store {
    dir: PathBuf,
    /// Held while something is copied: nothing is written there once it is away.
    away: Arc<Mutex<bool>>,
}

impl Store {
    fn set_away(&self, away: bool) {
        *self.away.lock() = away;
    }

    fn durable(&self, mailbox: &Path) -> Durable {
        let (store, from) = (self.clone(), mailbox.join("data"));
        Durable::new(move || {
            let (store, from) = (store.clone(), from.clone());
            async move {
                let away = store.away.lock();
                if *away {
                    return Err(Error::Network("the store is away".into()));
                }
                let to = store.dir.join("data");
                std::fs::create_dir_all(&to)?;
                for file in ["envelope.db", "envelope.db-wal"] {
                    std::fs::copy(from.join(file), to.join(file))?;
                }
                Ok(())
            }
        })
    }
}

#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<EngineEvent>>>);

impl EventSink for Events {
    fn emit(&self, event: EngineEvent) {
        self.0.lock().push(event);
    }
}

struct Mailbox {
    engine: Engine,
    events: Events,
    dir: PathBuf,
    store: Store,
    account: i64,
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
        // The one restored from it is gone by now.
        self.store.set_away(true);
        let _ = std::fs::remove_dir_all(&self.store.dir);
    }
}

fn somewhere() -> PathBuf {
    std::env::temp_dir().join(format!("envelope-once-{}", uuid::Uuid::new_v4()))
}

impl Mailbox {
    /// Opens what is in `dir`, on a server.
    fn open(dir: PathBuf, account: i64) -> Mailbox {
        envelope_net::set_reach(envelope_net::Reach::Anywhere);
        let db = DbOptions::hosted(DbKey::new([1; 32]));
        let options = Options {
            paths: Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            db,
            secrets: SecretsKey::new([2; 32]),
            hosted: true,
            time_zone: Some(chrono_tz::UTC),
        };
        let store = Store {
            dir: somewhere(),
            away: Arc::default(),
        };
        let events = Events::default();
        let engine = Engine::start_durable(options, store.durable(&dir), events.clone()).unwrap();
        Mailbox {
            engine,
            events,
            dir,
            store,
            account,
        }
    }

    /// Somebody whose only account sends through `post`.
    async fn new(post: &Post) -> Mailbox {
        let mut mailbox = Mailbox::open(somewhere(), 0);
        mailbox.account = mailbox.add_account(post, "alex@example.com").await;
        mailbox
    }

    /// An account that sends through `post`. It is switched off, so that nothing looks for its
    /// other server.
    async fn add_account(&self, post: &Post, email: &str) -> i64 {
        let config = AccountConfig {
            smtp: Some(ServerConfig {
                host: "127.0.0.1".into(),
                port: post.port,
                security: Security::None,
                username: String::new(),
            }),
            save_sent_copy: Some(true),
            ..AccountConfig::default()
        };
        let id = self
            .engine
            .db
            .write(|tx| {
                let id = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    email,
                    "Alex Morgan",
                    "#000",
                    &config,
                )?;
                tx.execute("UPDATE accounts SET enabled = 0 WHERE id = ?", [id])?;
                tx.execute(
                    "INSERT INTO folders (account_id, remote_id, name, path, role)
                     VALUES (?, 'Sent', 'Sent', 'Sent', 'sent')",
                    [id],
                )?;
                Ok(id)
            })
            .unwrap();
        self.engine
            .secrets
            .set(&crate::secrets::password_key(id), "secret")
            .await
            .unwrap();
        id
    }

    /// The machine is gone: the next one opens the mailbox as the store has it.
    fn restored(&self) -> Mailbox {
        // A copy still under way arrives first, and no other is written over what is opened.
        self.store.set_away(true);
        self.engine.shutdown();
        Mailbox::open(self.store.dir.clone(), self.account)
    }

    async fn send(&self, subject: &str, delay: i64) -> i64 {
        self.engine
            .send(None, &self.message(subject), delay, None, None)
            .await
            .unwrap()
    }

    fn message(&self, subject: &str) -> DraftInput {
        DraftInput {
            account_id: self.account,
            to: vec![Address::new(None, "sam@example.com")],
            subject: subject.into(),
            html: "<p>Hi Sam</p>".into(),
            ..DraftInput::default()
        }
    }

    /// `(subject, state)` of what is in the outbox.
    fn outbox(&self) -> Vec<(String, String)> {
        let items = self.engine.outbox().unwrap();
        items.into_iter().map(|i| (i.subject, i.state)).collect()
    }

    fn row(&self, id: i64) -> misc::OutboxRow {
        let row = self.engine.db.read(|c| misc::outbox_get(c, id));
        row.unwrap().expect("still in the outbox")
    }

    fn drafts(&self) -> i64 {
        let count = |c: &rusqlite::Connection| {
            Ok(c.query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))?)
        };
        self.engine.db.read(count).unwrap()
    }

    /// A message that says it is `id` has arrived in Sent, as the account's sync found it.
    fn arrives_in_sent(&self, id: &str) {
        let id = id.trim_matches(['<', '>']);
        self.engine
            .db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO messages (account_id, thread_id, message_id, date) VALUES (?, 0, ?, ?)",
                    rusqlite::params![self.account, id, now_ms()],
                )?;
                tx.execute(
                    "INSERT INTO message_folders (folder_id, message_id, uid)
                     SELECT id, last_insert_rowid(), 1 FROM folders WHERE role = 'sent'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        self.engine.emit(EngineEvent::MailChanged {
            account_id: self.account,
            folder_ids: Vec::new(),
            thread_ids: Vec::new(),
        });
    }

    fn heard(&self, wanted: impl Fn(&EngineEvent) -> bool) -> usize {
        self.events.0.lock().iter().filter(|e| wanted(e)).count()
    }
}

/// Waits until something is so; it must not take long.
async fn until(what: &str, so: impl Fn() -> bool) {
    for _ in 0..200 {
        if so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not {what}");
}

fn states(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(subject, state)| (subject.to_string(), state.to_string()))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_machine_does_not_send_again_what_may_have_gone_out() {
    let post = Post::open().await;
    let first = Mailbox::new(&post).await;
    // The machine is gone as the message arrives: nothing it writes after that is stored.
    let store = first.store.clone();
    post.on_arrival(move || store.set_away(true));
    let id = first.send("Once", 0).await;
    until("sent", || post.taken().len() == 1).await;

    let next = first.restored();
    until("looked for", || {
        next.outbox() == states(&[("Once", "checking")])
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(post.taken(), ["Once"], "Sam got it twice");
    // Not while that is being found out.
    let stopped = next.engine.stop_send(id).await;
    assert!(matches!(stopped, Err(Error::Invalid(_))), "{stopped:?}");
    assert!(next.engine.retry_send(id).is_err());

    // It turns up in Sent. That was it: the draft goes too, and no second copy is filed.
    next.arrives_in_sent(&next.row(id).meta.message_id);
    until("settled", || next.outbox().is_empty()).await;
    assert_eq!(next.drafts(), 0);
    let copies: i64 = next
        .engine
        .db
        .read(|c| Ok(c.query_row("SELECT count(*) FROM pending_ops", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(copies, 0);
    assert_eq!(post.taken(), ["Once"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_decides_about_one_that_is_nowhere_to_be_found() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    // The server takes it, but its answer gets lost.
    *post.answers_after.lock() = None;
    let id = me.send("Lost", 0).await;
    until("looked for", || {
        me.outbox() == states(&[("Lost", "checking")])
    })
    .await;
    assert_eq!(me.row(id).attempts, 0);
    let unclear = |e: &EngineEvent| matches!(e, EngineEvent::SendUnclear { outbox_id, subject } if *outbox_id == id && subject == "Lost");

    // For a while it may still turn up.
    let ago = |seconds| Instant::now() - Duration::from_secs(seconds);
    let mut checks = Checks(HashMap::from([(id, (ago(80), ago(10)))]));
    assert!(checks.look(&me.engine, &UnderWay::default()).is_some());
    assert_eq!(
        (me.row(id).state.as_str(), me.heard(unclear)),
        ("checking", 0)
    );
    let mut checks = Checks(HashMap::from([(id, (ago(100), ago(10)))]));
    assert!(checks.look(&me.engine, &UnderWay::default()).is_none());
    assert_eq!(
        (me.row(id).state.as_str(), me.heard(unclear)),
        ("unsure", 1)
    );
    assert!(me.row(id).error.is_some(), "it says what happened");
    assert!(checks.look(&me.engine, &UnderWay::default()).is_none());
    assert_eq!(me.heard(unclear), 1, "said once");
    assert_eq!(post.taken(), ["Lost"], "sent again without asking");

    // Asked, they send it again.
    *post.answers_after.lock() = Some(Duration::ZERO);
    me.engine.retry_send(id).unwrap();
    until("sent again", || post.taken().len() == 2).await;
    until("done", || me.outbox() == states(&[("Lost", "sent")])).await;

    // Or they do not, and have it back as a draft.
    *post.answers_after.lock() = None;
    let id = me.send("Lost too", 0).await;
    until("looked for", || me.row(id).state == "checking").await;
    Checks(HashMap::from([(id, (ago(100), ago(10)))])).look(&me.engine, &UnderWay::default());
    let draft = me.engine.stop_send(id).await.unwrap();
    assert!(draft.is_some());
    assert_eq!(me.drafts(), 1);
    assert_eq!(post.taken().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_machine_does_not_send_what_was_stopped() {
    let post = Post::open().await;
    let first = Mailbox::new(&post).await;
    let id = first.send("Never", 700).await;
    let draft = first.engine.stop_send(id).await.unwrap();
    assert!(draft.is_some());
    first.store.set_away(true);
    let again = first.engine.stop_send(id).await;
    assert!(matches!(again, Err(Error::NotFound(_))), "{again:?}");

    let next = first.restored();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(next.outbox().is_empty());
    assert_eq!(next.drafts(), 1);
    assert!(post.taken().is_empty(), "sent though it was stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_only_counts_once_it_is_stored() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    let id = me.send("Never", 60_000).await;
    me.store.set_away(true);
    for _ in 0..2 {
        let stopped = me.engine.stop_send(id).await;
        assert!(matches!(stopped, Err(Error::NotStored(_))), "{stopped:?}");
    }
    me.store.set_away(false);
    let draft = me.engine.stop_send(id).await.unwrap();
    assert!(draft.is_some(), "the draft is still known");
    assert!(me.restored().outbox().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_leaves_while_the_store_is_away() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    me.store.set_away(true);
    let id = me.send("Later", 0).await;
    until("waiting", || {
        me.row(id).error.as_deref() == Some(NOT_STORED)
    })
    .await;
    let row = me.row(id);
    assert_eq!((row.state.as_str(), row.attempts), ("queued", 0));
    let wait = row.send_at - now_ms();
    assert!(
        (10_000..=15_000).contains(&wait),
        "tried again in {wait} ms"
    );
    let said = |e: &EngineEvent| matches!(e, EngineEvent::SendFailed { retrying: true, .. });
    assert_eq!(me.heard(said), 1);
    // Still away at the next try: nothing new to say.
    super::send_one(&me.engine, row).await;
    assert_eq!(me.heard(said), 1);
    assert_eq!(me.outbox(), states(&[("Later", "queued")]));
    assert!(post.taken().is_empty(), "sent, and nobody else would know");

    me.store.set_away(false);
    super::send_one(&me.engine, me.row(id)).await;
    assert_eq!(post.taken(), ["Later"]);
    assert_eq!(me.outbox(), states(&[("Later", "sent")]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_stopped_before_its_turn_stays_here() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    *post.answers_after.lock() = Some(Duration::from_millis(800));
    me.send("First", 300).await;
    let second = me.send("Second", 300).await;
    until("the first on its way", || post.taken() == ["First"]).await;
    // Both were due at the same time; this one waits for the first.
    me.engine.stop_send(second).await.unwrap();
    until("the first sent", || {
        me.outbox() == states(&[("First", "sent")])
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(post.taken(), ["First"]);

    // One that was moved to another time, or stopped, since it was read does not leave either.
    let third = me.send("Third", 60_000).await;
    let row = me.row(third);
    me.engine
        .db
        .write(|tx| misc::outbox_hold(tx, third, row.send_at + 1, None))
        .unwrap();
    super::send_one(&me.engine, row).await;
    assert_eq!(me.row(third).state, "queued");
    assert_eq!(post.taken(), ["First"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_lets_a_message_under_way_arrive_and_no_other_leave() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    // Longer than other work gets.
    *post.answers_after.lock() = Some(Duration::from_millis(5_000));
    me.send("Under way", 100).await;
    me.send("Next", 100).await;
    until("on its way", || post.taken() == ["Under way"]).await;
    me.engine.close().await;
    assert_eq!(post.taken(), ["Under way"]);

    // Both are as they should be when the mailbox is opened again.
    let dir = somewhere();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    for file in ["envelope.db", "envelope.db-wal"] {
        std::fs::copy(me.dir.join("data").join(file), dir.join("data").join(file)).unwrap();
    }
    *post.answers_after.lock() = Some(Duration::ZERO);
    let again = Mailbox::open(dir, me.account);
    until("the other sent", || post.taken() == ["Under way", "Next"]).await;
    until("settled", || {
        again.outbox() == states(&[("Under way", "sent"), ("Next", "sent")])
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_does_not_answer_holds_up_its_own_account_only() {
    let (silent, good) = (Post::open().await, Post::open().await);
    *silent.answers_after.lock() = Some(Duration::from_secs(3600));
    let me = Mailbox::new(&silent).await;
    let other = me.add_account(&good, "alex@example.net").await;
    let from_other = |subject: &str| DraftInput {
        account_id: other,
        ..me.message(subject)
    };
    me.send("Stuck", 0).await;
    until("handed over", || silent.taken() == ["Stuck"]).await;
    me.send("Behind it", 0).await;
    for subject in ["Past it", "Past it too"] {
        let message = from_other(subject);
        me.engine.send(None, &message, 0, None, None).await.unwrap();
    }
    until("sent by the other account", || good.taken().len() == 2).await;
    assert_eq!(good.taken(), ["Past it", "Past it too"]);

    // The next one of its account waits for its turn, and nobody doubts the one under way.
    me.engine.outbox_wake.notify_one();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(silent.taken(), ["Stuck"]);
    let mut own = me.outbox();
    own.retain(|(subject, _)| !subject.starts_with("Past"));
    assert_eq!(
        own,
        states(&[("Stuck", "sending"), ("Behind it", "queued")])
    );
}

#[test]
fn large_messages_of_several_accounts_wait_for_each_other() {
    let under_way = |sizes: &[usize]| UnderWay {
        accounts: (1..).zip(sizes.iter().map(|size| (0, *size))).collect(),
        ..UnderWay::default()
    };
    let mb = 1 << 20;
    // One goes however large it is, and a small one past any other.
    assert!(under_way(&[]).has_room(90 * mb));
    assert!(under_way(&[mb / 2]).has_room(90 * mb));
    assert!(under_way(&[90 * mb]).has_room(mb / 2));
    assert!(under_way(&[30 * mb]).has_room(30 * mb));
    assert!(!under_way(&[30 * mb, 30 * mb]).has_room(30 * mb));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_sent_twice_leaves_once() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    let draft = me
        .engine
        .save_draft(None, &me.message("Hello"), false)
        .unwrap();
    let send = async |subject: &str| -> Result<i64> {
        me.engine
            .send(Some(draft), &me.message(subject), 60_000, None, None)
            .await
    };
    // The interface did not hear that it is in the outbox, and the person presses Send again.
    let first = send("Hello").await.unwrap();
    let second = send("Hello again").await.unwrap();
    assert_ne!(first, second);
    assert_eq!(me.outbox(), states(&[("Hello again", "queued")]));

    // By now it may be on its way.
    me.engine
        .db
        .write(|tx| misc::outbox_set_state(tx, second, "unsure", None))
        .unwrap();
    let third = send("Hello once more").await;
    assert!(matches!(third, Err(Error::Invalid(_))), "{third:?}");
    assert_eq!(me.outbox(), states(&[("Hello again", "unsure")]));

    // Or gone, with its draft.
    me.engine.retry_send(second).unwrap();
    until("sent", || me.outbox() == states(&[("Hello again", "sent")])).await;
    assert_eq!(me.drafts(), 0);
    let last = send("Hello?").await;
    assert!(matches!(last, Err(Error::Invalid(_))), "{last:?}");
    assert_eq!(post.taken(), ["Hello again"]);
    assert_eq!(me.drafts(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asked_twice_with_a_key_it_leaves_once() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    let ask = async |mailbox: &Mailbox, subject: &str, key: &str, delay: i64| -> Result<i64> {
        mailbox
            .engine
            .send(None, &mailbox.message(subject), delay, None, Some(key))
            .await
    };
    // The browser asks again by itself while the first call is still at work.
    let (one, two) = tokio::join!(ask(&me, "Hello", "a", 0), ask(&me, "Hello", "a", 0));
    let id = one.unwrap();
    assert_eq!(two.unwrap(), id);
    until("sent", || me.outbox() == states(&[("Hello", "sent")])).await;
    // Sent, and even on the next machine: still the same message.
    assert_eq!(ask(&me, "Hello", "a", 0).await.unwrap(), id);
    let next = me.restored();
    assert_eq!(ask(&next, "Hello", "a", 0).await.unwrap(), id);
    // Another one being written has a key of its own.
    let other = ask(&next, "Other", "b", 60_000).await.unwrap();
    assert_ne!(other, id);
    assert_eq!(post.taken(), ["Hello"]);

    // Stopped, or not taken by the server: a draft again, and once it is put right it goes out
    // under the same key.
    next.engine.stop_send(other).await.unwrap();
    let third = ask(&next, "Other, put right", "b", 60_000).await.unwrap();
    let fail = |tx: &rusqlite::Transaction<'_>| misc::outbox_set_state(tx, third, "failed", None);
    next.engine.db.write(fail).unwrap();
    assert_eq!(ask(&next, "Other, put right", "b", 0).await.unwrap(), third);
    next.engine.cancel_send(third).unwrap();
    let fourth = ask(&next, "Other, at last", "b", 0).await.unwrap();
    assert!(![id, other, third].contains(&fourth));
    until("sent", || post.taken() == ["Hello", "Other, at last"]).await;

    for wrong in ["", &"x".repeat(201)] {
        let refused = ask(&next, "Hello", wrong, 0).await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_calendar_mails_can_wait_and_be_stopped() {
    let post = Post::open().await;
    let me = Mailbox::new(&post).await;
    let person = |email: &str| envelope_ical::Attendee {
        email: email.into(),
        ..Default::default()
    };
    let at = |text: &str| envelope_ical::EventTime::Utc {
        at: text.parse().unwrap(),
    };
    let mut meeting = envelope_ical::Event::new(
        "planning@example.com",
        at("2027-03-01T09:00:00Z"),
        at("2027-03-01T10:00:00Z"),
    );
    meeting.summary = "Planning".into();
    meeting.organizer = Some(envelope_ical::Organizer {
        email: "sam@example.com".into(),
        ..Default::default()
    });
    meeting.attendees = vec![person("sam@example.com"), person("alex@example.com")];
    let make = |tx: &rusqlite::Transaction<'_>| {
        crate::db::calendar::create_local_calendar(tx, "Mine", "#000")
    };
    let calendar = me.engine.db.write(make).unwrap();
    let store = |m: &envelope_ical::Event| {
        let engine = &me.engine;
        engine.store_event(calendar, m, None, None, None, None, false)
    };
    let event = store(&meeting).unwrap();

    let later = me.engine.mail_later(Duration::from_secs(60));
    let yes = envelope_ical::PartStat::Accepted;
    later.respond_event(event, yes, None).await.unwrap();
    let queued = later.mail_queued();
    assert_eq!(queued.len(), 1);
    let wait = me.row(queued[0]).send_at - now_ms();
    assert!((55_000..=60_000).contains(&wait), "goes out in {wait} ms");
    assert_eq!(later.stop_send(queued[0]).await.unwrap(), None);
    assert!(me.outbox().is_empty());

    // Done in the interface it goes out at once, and is nobody else's to name.
    let no = envelope_ical::PartStat::Declined;
    me.engine.respond_event(event, no, None).await.unwrap();
    until("sent", || post.taken() == ["Declined: Planning"]).await;
    assert!(me.engine.mail_queued().is_empty());
    assert_eq!(later.mail_queued(), queued);
}
