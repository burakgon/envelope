//! Rooms with real engines on real databases; the directory, the store and
//! the mail servers are ours.

mod store;

mod calls;
mod events;
mod files;
mod limits;
mod opening;
mod people;
mod push;
mod repeats;
mod sign_in;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::response::Response;
use envelope_api::{CallError, Reply};
use envelope_cloud::{Directory, Error, Grant, PushTarget, Result, Scopes, Via, Who};
use envelope_core::Engine;
use envelope_core::ai::{AiEvent, AiTask};
use envelope_core::model::Account;
use envelope_core::oauth::{ClientConfig, Provider, SignIn};
use envelope_core::shared::SharedMailbox;
use http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use object_store::ObjectStore;
use object_store::memory::InMemory;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use uuid::Uuid;

use crate::apple::Apple;
use crate::commands::{Api, Commands};
use crate::copies::InStore;
use crate::push::Pusher;
use crate::room::Use;
use crate::rooms::{Inner, Timing};
use crate::{Config, Rooms};
use store::Troubled;

pub(crate) const PUBLIC_URL: &str = "https://envelope.example.com";

/// People and their sessions, by token. The first token is the id of the
/// session itself.
#[derive(Default)]
pub(crate) struct People {
    sessions: Mutex<HashMap<Uuid, Who>>,
    keys: Mutex<HashMap<Uuid, [u8; 32]>>,
    pub kept: Mutex<HashSet<Uuid>>,
    /// Agents of theirs lost their access, and what these sent is not stopped.
    pub to_stop: Mutex<HashSet<Uuid>>,
    pub targets: Mutex<HashMap<Uuid, Vec<PushTarget>>>,
    /// Those whose mailboxes should run.
    pub running: Mutex<Vec<Uuid>>,
    /// The database of accounts does not answer.
    pub down: AtomicBool,
    /// It takes the question who somebody is, and never answers.
    pub hangs: AtomicBool,
    pub keys_asked: AtomicUsize,
}

impl People {
    fn answer<T>(&self, value: T) -> Result<T> {
        if self.down.load(Ordering::SeqCst) {
            return Err(Error::Unavailable("the database is down".into()));
        }
        Ok(value)
    }

    /// Somebody new, signed in in a browser.
    pub fn join(&self) -> Who {
        let user = Uuid::new_v4();
        let mut key = [0; 32];
        key[..16].copy_from_slice(user.as_bytes());
        self.keys.lock().insert(user, key);
        self.sign_in(user, Via::Browser)
    }

    /// Their account is deleted: nobody knows them.
    pub fn delete(&self, user: Uuid) {
        self.keys.lock().remove(&user);
        self.sessions.lock().retain(|_, who| who.user != user);
    }

    pub fn sign_in(&self, user: Uuid, via: fn(Uuid) -> Via) -> Who {
        let session = Uuid::new_v4();
        let who = Who {
            user,
            via: via(session),
        };
        self.sessions.lock().insert(session, who.clone());
        who
    }

    pub fn agent(&self, user: Uuid) -> Who {
        let id = Uuid::new_v4();
        let who = Who {
            user,
            via: Via::Agent(Arc::new(Grant {
                id,
                name: "Agent".into(),
                scopes: Scopes::agent(),
                accounts: None,
                by_hand: false,
            })),
        };
        self.sessions.lock().insert(id, who.clone());
        who
    }

    /// A new token for the same session, or grant; the old ones end.
    pub fn renew(&self, who: &Who) -> Uuid {
        self.sign_out(who);
        let token = Uuid::new_v4();
        self.sessions.lock().insert(token, who.clone());
        token
    }

    pub fn sign_out(&self, who: &Who) {
        self.sessions.lock().retain(|_, w| w.id() != who.id());
    }
}

#[async_trait]
impl Directory for People {
    async fn who(&self, headers: &HeaderMap) -> Result<Option<Who>> {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
        let session = text("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .or_else(|| text("cookie").and_then(|v| v.strip_prefix("__Host-envelope=")))
            .and_then(|token| token.parse::<Uuid>().ok());
        let who = session.and_then(|s| self.sessions.lock().get(&s).cloned());
        if self.hangs.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        self.answer(who)
    }

    async fn mailbox_key(&self, user: Uuid) -> Result<[u8; 32]> {
        self.keys_asked.fetch_add(1, Ordering::SeqCst);
        let key = self.keys.lock().get(&user).copied();
        self.answer(())?;
        key.ok_or(Error::NotFound("nobody".into()))
    }

    async fn mailboxes(&self) -> Result<Vec<Uuid>> {
        self.answer(self.running.lock().clone())
    }

    async fn push_targets(&self, user: Uuid) -> Result<Vec<PushTarget>> {
        self.answer(self.targets.lock().get(&user).cloned().unwrap_or_default())
    }

    async fn add_push_target(&self, who: &Who, mut target: PushTarget) -> Result<()> {
        target.app = matches!(who.via, Via::App(_)).then(|| who.id());
        let mut targets = self.targets.lock();
        let own = targets.entry(who.user).or_default();
        own.retain(|t| t.endpoint != target.endpoint);
        own.push(target);
        Ok(())
    }

    async fn remove_push_target(&self, user: Uuid, endpoint: &str) -> Result<()> {
        if let Some(own) = self.targets.lock().get_mut(&user) {
            own.retain(|t| t.endpoint != endpoint);
        }
        Ok(())
    }

    async fn had_mailbox(&self, user: Uuid) -> Result<bool> {
        self.answer(self.kept.lock().contains(&user))
    }

    async fn mailbox_kept(&self, user: Uuid) -> Result<()> {
        self.kept.lock().insert(user);
        self.answer(())
    }

    async fn agents_to_stop(&self, user: Uuid) -> Result<bool> {
        self.answer(self.to_stop.lock().contains(&user))
    }
}

/// The real commands, and some that no engine has: `test_slow` {ms} reads and
/// `test_slow_change` {ms} changes, `test_late` {ms} looks into the database
/// after a while and `test_late_change` {ms} writes into it, `test_thread` {ms}
/// reads on a thread until then or `let_go`, `test_file` {name}, `test_large`
/// {mb}, `test_panic`. The source of a message is as large as asked for {mb}.
/// No password is ever right.
#[derive(Default)]
pub(crate) struct Slow {
    /// Slow commands that ran to their end.
    pub ended: Arc<AtomicUsize>,
    pub begun: Arc<AtomicUsize>,
    /// Threads that are busy, and the most there were at once.
    pub threads: Arc<AtomicUsize>,
    pub most_threads: Arc<AtomicUsize>,
    /// Ends those of `test_slow` and `test_thread` that are under way.
    pub let_go: CancellationToken,
    /// All that were asked for, by name.
    pub ran: Mutex<Vec<String>>,
}

#[async_trait]
impl Commands for Slow {
    async fn call(&self, engine: &Engine, command: &str, args: &str) -> Result<Reply, CallError> {
        self.ran.lock().push(command.to_owned());
        let json = |json: &str| Reply {
            json: json.into(),
            download: None,
        };
        let args_value: Value = serde_json::from_str(args).unwrap_or_default();
        match command {
            "test_slow" | "test_slow_change" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                let ms = Duration::from_millis(args_value["ms"].as_u64().unwrap_or(0));
                let _ = tokio::time::timeout(ms, self.let_go.cancelled()).await;
                self.ended.fetch_add(1, Ordering::SeqCst);
                Ok(json("\"done\""))
            }
            "test_late" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                let ms = args_value["ms"].as_u64().unwrap_or(0);
                tokio::time::sleep(Duration::from_millis(ms)).await;
                engine.db.read_async(|_| Ok(())).await?;
                Ok(json("\"done\""))
            }
            "test_thread" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                let (threads, most) = (self.threads.clone(), self.most_threads.clone());
                let let_go = self.let_go.clone();
                let ms = args_value["ms"].as_u64().unwrap_or(0);
                let work = tokio::task::spawn_blocking(move || {
                    most.fetch_max(threads.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    let start = std::time::Instant::now();
                    while start.elapsed().as_millis() < ms.into() && !let_go.is_cancelled() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    threads.fetch_sub(1, Ordering::SeqCst);
                });
                work.await.unwrap();
                self.ended.fetch_add(1, Ordering::SeqCst);
                Ok(json("\"done\""))
            }
            "test_late_change" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                let ms = args_value["ms"].as_u64().unwrap_or(0);
                tokio::time::sleep(Duration::from_millis(ms)).await;
                let set = json!({ "key": "mark", "value": "late" });
                Api.call(engine, "settings_set", &set.to_string()).await
            }
            "test_large" | "message_source" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                let size = args_value["mb"].as_u64().unwrap_or(0) as usize * 1024 * 1024;
                Ok(json(&format!("\"{}\"", "x".repeat(size))))
            }
            "account_add_password" => {
                self.begun.fetch_add(1, Ordering::SeqCst);
                Err(CallError::new("auth", "The server rejected the password."))
            }
            "test_panic" => panic!("a command panics"),
            "test_file" => {
                let id = Uuid::new_v4().simple().to_string();
                let name = args_value["name"].as_str().unwrap_or("file").to_owned();
                let dir = engine.files_dir().join(&id);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join(&name), "made").unwrap();
                Ok(Reply {
                    json: "null".into(),
                    download: Some(format!("{id}/{name}")),
                })
            }
            _ => Api.call(engine, command, args).await,
        }
    }

    fn only_reads(&self, command: &str) -> bool {
        let reads = ["test_slow", "test_late", "test_thread", "test_large"];
        reads.contains(&command) || Api.only_reads(command)
    }

    fn has_a_thread(&self, command: &str) -> bool {
        command == "test_thread" || Api.has_a_thread(command)
    }

    async fn ai_run(
        &self,
        _: &Engine,
        _: AiTask,
        on_event: Box<dyn Fn(AiEvent) + Send + Sync>,
    ) -> Result<String, CallError> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        for word in ["Hel", "lo"] {
            on_event(AiEvent::Delta { text: word.into() });
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.ended.fetch_add(1, Ordering::SeqCst);
        Ok("Hello".into())
    }

    /// Google's real page; nobody goes there.
    fn begin_sign_in(
        &self,
        _: &Engine,
        provider: Provider,
        redirect: &str,
        hint: Option<&str>,
        mailbox: Option<SharedMailbox>,
    ) -> envelope_core::Result<SignIn> {
        let client = ClientConfig {
            client_id: "made-up".into(),
            ..ClientConfig::default()
        };
        envelope_core::oauth::begin(provider, client, redirect, hint, mailbox.is_some())
    }

    /// The code `good` is for an account, any other for none.
    async fn finish_sign_in(
        &self,
        engine: &Engine,
        _: SignIn,
        code: &str,
    ) -> Result<Account, CallError> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        // The provider and its server are asked.
        tokio::time::sleep(Duration::from_millis(50)).await;
        if code != "good" {
            return Err(CallError::new(
                "auth",
                "</script><b>The code is not good.</b>",
            ));
        }
        let id = files::seed_account(engine);
        Ok(engine.account(id)?)
    }
}

/// A server on a machine of its own. The people and the store may be shared
/// with others.
pub(crate) struct Server {
    pub rooms: Rooms,
    pub people: Arc<People>,
    pub store: Arc<Troubled>,
    pub commands: Arc<Slow>,
    router: Router,
    disk: TempDir,
}

/// How a test server differs from others.
pub(crate) struct Setup {
    pub people: Arc<People>,
    pub store: Arc<Troubled>,
    pub timing: Timing,
    pub pusher: Option<Pusher>,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            people: Arc::default(),
            store: Arc::new(Troubled::new(InMemory::new())),
            timing: Timing::default(),
            pusher: None,
        }
    }
}

pub(crate) fn log() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ENVELOPE_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_test_writer()
        .try_init();
}

impl Server {
    pub fn new() -> Server {
        Server::with(Setup::default())
    }

    pub fn with(setup: Setup) -> Server {
        Server::on(tempfile::tempdir().unwrap(), setup)
    }

    fn on(disk: TempDir, setup: Setup) -> Server {
        envelope_net::set_reach(envelope_net::Reach::Anywhere);
        log();
        let store: Arc<dyn ObjectStore> = setup.store.clone();
        let commands = Arc::new(Slow::default());
        let copies = Arc::new(InStore {
            store: store.clone(),
        });
        let inner = Inner::new(
            Config {
                data_dir: disk.path().join("mailboxes"),
                store,
                public_url: PUBLIC_URL.parse().unwrap(),
                vapid_private_key: None,
                apple_push_key: None,
                version: "1.2.3".into(),
            },
            setup.people.clone(),
            copies,
            commands.clone(),
            setup.pusher,
            setup.timing,
        )
        .unwrap();
        let rooms = Rooms { inner };
        Server {
            router: rooms.router(),
            people: setup.people,
            store: setup.store,
            commands,
            rooms,
            disk,
        }
    }

    /// Another machine with the same people and store.
    pub fn another(&self) -> Server {
        self.another_with(self.rooms.inner.timing.clone())
    }

    pub fn another_with(&self, timing: Timing) -> Server {
        Server::with(Setup {
            people: self.people.clone(),
            store: self.store.clone(),
            timing,
            ..Setup::default()
        })
    }

    /// The same machine, once this server is gone from it.
    pub async fn again(self) -> Server {
        let timing = self.rooms.inner.timing.clone();
        let old = Arc::downgrade(&self.rooms.inner);
        drop((self.rooms, self.router));
        until("the old one is gone", || old.strong_count() == 0).await;
        let setup = Setup {
            people: self.people,
            store: self.store,
            timing,
            ..Setup::default()
        };
        Server::on(self.disk, setup)
    }

    pub fn place(&self, who: &Who) -> PathBuf {
        self.disk
            .path()
            .join("mailboxes")
            .join(who.user.to_string())
    }

    pub async fn room(&self, who: &Who) -> Use {
        self.rooms.inner.enter(who.user).await.unwrap()
    }

    pub async fn send(&self, request: Request<Body>) -> Response {
        self.router.clone().oneshot(request).await.unwrap()
    }

    pub async fn get(&self, who: &Who, path: &str) -> Response {
        self.send(ask(who, "GET", path, "")).await
    }

    pub async fn post(&self, who: &Who, path: &str, body: impl Into<Body>) -> Response {
        self.send(ask(who, "POST", path, body)).await
    }

    /// Runs a command and gives what came of it, `ok` or `err`.
    pub async fn call(&self, who: &Who, command: &str, args: Value) -> Result<Value, Value> {
        let path = format!("/api/call/{command}");
        let response = self.post(who, &path, args.to_string()).await;
        let status = response.status();
        let mut answer = json_of(response).await;
        assert_eq!(status, StatusCode::OK, "{command}: {answer}");
        if answer["err"].is_null() {
            Ok(answer["ok"].take())
        } else {
            Err(answer["err"].take())
        }
    }

    pub async fn ok(&self, who: &Who, command: &str, args: Value) -> Value {
        self.call(who, command, args)
            .await
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    }

    /// Something to find again later.
    pub async fn leave_a_mark(&self, who: &Who, mark: &str) {
        self.ok(who, "settings_set", json!({ "key": "mark", "value": mark }))
            .await;
    }

    pub async fn mark(&self, who: &Who) -> Value {
        self.ok(who, "settings_get", json!({})).await["mark"].take()
    }
}

/// A request as a browser with this session sends it from our own page.
pub(crate) fn ask(who: &Who, method: &str, path: &str, body: impl Into<Body>) -> Request<Body> {
    ask_with(who.id(), who, method, path, body)
}

/// The same with a token of the session's.
pub(crate) fn ask_with(
    token: Uuid,
    who: &Who,
    method: &str,
    path: &str,
    body: impl Into<Body>,
) -> Request<Body> {
    let builder = Request::builder().method(method).uri(path);
    let builder = match who.via {
        Via::Browser(_) => builder
            .header("cookie", format!("__Host-envelope={token}"))
            .header("sec-fetch-site", "same-origin"),
        _ => builder.header("authorization", format!("Bearer {token}")),
    };
    builder.body(body.into()).unwrap()
}

pub(crate) async fn bytes_of(response: Response) -> Vec<u8> {
    let body = response.into_body().collect().await.unwrap();
    body.to_bytes().to_vec()
}

pub(crate) async fn text_of(response: Response) -> String {
    String::from_utf8(bytes_of(response).await).unwrap()
}

pub(crate) async fn json_of(response: Response) -> Value {
    let text = text_of(response).await;
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text:?}"))
}

/// Waits until something is so.
pub(crate) async fn until(what: &str, mut so: impl FnMut() -> bool) {
    for _ in 0..500 {
        if so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in time: {what}");
}
