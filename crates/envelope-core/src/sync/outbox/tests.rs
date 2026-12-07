//! The outbox when the server cannot be reached: the message waits with the reason, which is said
//! once, and goes as soon as its account reaches the server again; scheduled mail keeps its time.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::db::misc::{self, OutboxMeta, OutboxRow};
use crate::db::{mail, now_ms};
use crate::engine::{Engine, EventSink, Paths};
use crate::model::*;

/// The engine's events, kept for the test to look at.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<EngineEvent>>>);

impl EventSink for Events {
    fn emit(&self, event: EngineEvent) {
        self.0.lock().unwrap().push(event);
    }
}

struct Fixture {
    engine: Engine,
    dir: PathBuf,
    account: i64,
    events: Events,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    /// An account whose outgoing server nobody listens on: a port just let go of.
    fn new() -> Fixture {
        let dir = std::env::temp_dir().join(format!("envelope-outbox-{}", uuid::Uuid::new_v4()));
        let events = Events::default();
        let engine = Engine::start(
            Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            },
            events.clone(),
        )
        .unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let config = AccountConfig {
            smtp: Some(ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: String::new(),
            }),
            ..AccountConfig::default()
        };
        let account = engine
            .db
            .write(|tx| {
                mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "alex@example.com",
                    "Alex Morgan",
                    "#000",
                    &config,
                )
            })
            .unwrap();
        engine
            .secrets
            .preload(&crate::secrets::password_key(account), "secret");
        Fixture {
            engine,
            dir,
            account,
            events,
        }
    }

    /// A message in the outbox, due at `send_at` (in an hour: the scheduler leaves it to the test).
    fn queue(&self, send_at: i64) -> i64 {
        let meta = OutboxMeta {
            from: "alex@example.com".into(),
            recipients: vec!["sam@example.com".into()],
            subject: "Hello".into(),
            message_id: "<hello@example.com>".into(),
            ..OutboxMeta::default()
        };
        self.engine
            .db
            .write(|tx| {
                misc::outbox_add(
                    tx,
                    self.account,
                    None,
                    b"Subject: Hello\r\n\r\nHi Sam\r\n",
                    &meta,
                    send_at,
                )
            })
            .unwrap()
    }

    fn row(&self, id: i64) -> OutboxRow {
        self.engine
            .db
            .read(|c| misc::outbox_get(c, id))
            .unwrap()
            .unwrap()
    }

    /// `(outbox id, retrying)` of every SendFailed so far.
    fn failures(&self) -> Vec<(i64, bool)> {
        self.events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                EngineEvent::SendFailed {
                    outbox_id,
                    retrying,
                    ..
                } => Some((*outbox_id, *retrying)),
                _ => None,
            })
            .collect()
    }
}

fn in_an_hour() -> i64 {
    now_ms() + 3_600_000
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_cannot_reach_the_server_waits_and_says_so_once() {
    let f = Fixture::new();
    let id = f.queue(in_an_hour());

    super::send_one(&f.engine, f.row(id)).await;
    let row = f.row(id);
    assert_eq!((row.state.as_str(), row.attempts), ("queued", 1));
    let wait = row.send_at - now_ms();
    assert!(
        (20_000..=30_000).contains(&wait),
        "tried again in half a minute, not {wait} ms"
    );
    let item = f
        .engine
        .outbox()
        .unwrap()
        .into_iter()
        .find(|i| i.id == id)
        .unwrap();
    assert!(
        item.error
            .as_deref()
            .is_some_and(|e| e.starts_with("network error")),
        "the reason is kept for the outbox: {:?}",
        item.error
    );
    assert_eq!(f.failures(), vec![(id, true)]);

    // Still away at the next try: nothing new to say, and longer to wait.
    super::send_one(&f.engine, f.row(id)).await;
    let row = f.row(id);
    assert_eq!(row.attempts, 2);
    assert!(row.send_at - now_ms() > 50_000, "a minute this time");
    assert_eq!(f.failures(), vec![(id, true)], "said once");

    // The last try gives up, and says that.
    f.engine
        .db
        .write(|tx| {
            tx.execute("UPDATE outbox SET attempts = 8 WHERE id = ?", [id])?;
            Ok(())
        })
        .unwrap();
    super::send_one(&f.engine, f.row(id)).await;
    assert_eq!(f.row(id).state, "failed");
    assert_eq!(f.failures(), vec![(id, true), (id, false)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_messages_go_as_soon_as_their_account_is_back() {
    let f = Fixture::new();
    let id = f.queue(in_an_hour());
    super::send_one(&f.engine, f.row(id)).await;
    let waiting = f.row(id).send_at;
    let scheduled_at = in_an_hour();
    let scheduled = f.queue(scheduled_at);

    // An account that was never away changes nothing.
    f.engine.set_sync_state(f.account, SyncState::Idle);
    assert_eq!(f.row(id).send_at, waiting);

    // It loses its server and finds it again: the waiting message is tried at once (the outgoing
    // server is still away here, so that makes a second attempt).
    f.engine.set_sync_state(
        f.account,
        SyncState::failed("Connection refused".into(), true),
    );
    f.engine.set_sync_state(f.account, SyncState::Idle);
    for _ in 0..100 {
        if f.row(id).attempts >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        f.row(id).attempts,
        2,
        "not tried again when the account came back"
    );
    assert_eq!(f.failures(), vec![(id, true)], "said once");

    // Mail scheduled for later keeps its time.
    let row = f.row(scheduled);
    assert_eq!((row.send_at, row.attempts), (scheduled_at, 0));
}
