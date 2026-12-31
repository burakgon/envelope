//! Rooms by themselves, to try the routes and to measure them. People are made
//! up and nobody has to sign in: only for a machine of one's own.
//!
//! ```text
//! rooms serve <dir> <port>            for a browser: everybody is one person
//! rooms mail <dir> <imaps> <smtp>     a real account on scripts/devserver/run.sh
//! rooms measure <dir> <rooms> [mails] times, load and memory
//! rooms count <dir> <machine> <n>     counts on in a setting, to be killed
//! ```

use std::collections::{BTreeSet, HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use envelope_cloud::{Directory, Mailboxes, PushTarget, Result, Via, Who};
use envelope_core::Engine;
use envelope_core::db::mail::{self, FolderUpsert};
use envelope_core::model::{AccountConfig, AccountKind, FolderRole};
use envelope_rooms::{Config, Rooms};
use futures::StreamExt;
use http::HeaderMap;
use object_store::local::LocalFileSystem;
use object_store::memory::InMemory;
use object_store::throttle::{ThrottleConfig, ThrottledStore};
use object_store::{ObjectStore, ObjectStoreExt};
use serde_json::{Value, json};
use uuid::Uuid;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

type Done<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// Everybody who says a number is that person, and who says none is the first.
#[derive(Default)]
struct Anybody {
    kept: parking_lot::Mutex<HashSet<Uuid>>,
    targets: parking_lot::Mutex<HashMap<Uuid, Vec<PushTarget>>>,
}

fn person(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

#[async_trait]
impl Directory for Anybody {
    async fn who(&self, headers: &HeaderMap) -> Result<Option<Who>> {
        let said = headers.get("authorization").and_then(|v| v.to_str().ok());
        let number = said.and_then(|v| v.strip_prefix("Bearer ")?.parse().ok());
        Ok(Some(match number {
            Some(n) => Who {
                user: person(n),
                via: Via::App(person(n)),
            },
            None => Who {
                user: person(1),
                via: Via::Browser(person(1)),
            },
        }))
    }

    async fn mailbox_key(&self, user: Uuid) -> Result<[u8; 32]> {
        let mut key = [7; 32];
        key[..16].copy_from_slice(user.as_bytes());
        Ok(key)
    }

    async fn mailboxes(&self) -> Result<Vec<Uuid>> {
        Ok(self.kept.lock().iter().copied().collect())
    }

    async fn push_targets(&self, user: Uuid) -> Result<Vec<PushTarget>> {
        Ok(self.targets.lock().get(&user).cloned().unwrap_or_default())
    }

    async fn add_push_target(&self, who: &Who, target: PushTarget) -> Result<()> {
        self.targets
            .lock()
            .entry(who.user)
            .or_default()
            .push(target);
        Ok(())
    }

    async fn remove_push_target(&self, user: Uuid, endpoint: &str) -> Result<()> {
        if let Some(own) = self.targets.lock().get_mut(&user) {
            own.retain(|t| t.endpoint != endpoint);
        }
        Ok(())
    }

    async fn had_mailbox(&self, user: Uuid) -> Result<bool> {
        Ok(self.kept.lock().contains(&user))
    }

    async fn mailbox_kept(&self, user: Uuid) -> Result<()> {
        self.kept.lock().insert(user);
        Ok(())
    }
}

/// The store of all servers here, in files.
fn store_in(dir: &Path) -> Done<LocalFileSystem> {
    let store = dir.join("store");
    std::fs::create_dir_all(&store)?;
    Ok(LocalFileSystem::new_with_prefix(store)?)
}

/// A server on a machine of its own. All of them have one store.
struct Server {
    rooms: Rooms,
    address: String,
    serving: tokio::task::JoinHandle<()>,
}

impl Server {
    async fn start(dir: &Path, machine: &str, port: u16) -> Done<Server> {
        Server::start_on(Arc::new(store_in(dir)?), dir, machine, port).await
    }

    async fn start_on(
        store: Arc<dyn ObjectStore>,
        dir: &Path,
        machine: &str,
        port: u16,
    ) -> Done<Server> {
        // The mail server of the tests is on this machine too, where a server
        // never lets people.
        envelope_net::set_reach(envelope_net::Reach::Anywhere);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let address = format!("http://{}", listener.local_addr()?);
        let config = Config {
            data_dir: dir.join(machine),
            store,
            public_url: address.parse()?,
            vapid_private_key: None,
            apple_push_key: None,
            version: "example".into(),
        };
        let started = Instant::now();
        let rooms = loop {
            match Rooms::new(config.clone(), Arc::new(Anybody::default())) {
                Ok(rooms) => break rooms,
                Err(e) if started.elapsed() > Duration::from_secs(5) => return Err(e.into()),
                // The one before, stopped or killed, still lets go of the disk.
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let router = rooms.router();
        let serving = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!("serving ended: {e}");
            }
        });
        Ok(Server {
            rooms,
            address,
            serving,
        })
    }

    async fn stop(self) {
        self.rooms.close().await;
        self.serving.abort();
        let _ = self.serving.await;
    }
}

/// An account that no server has, with mail in it.
fn seed(engine: &Engine, mails: u32) -> envelope_core::Result<i64> {
    let account = engine.db.write(|tx| {
        let account = mail::insert_account(
            tx,
            AccountKind::Imap,
            "generic",
            "alex@example.com",
            "Alex Morgan",
            "#3e9a4a",
            &AccountConfig::default(),
        )?;
        let inbox = FolderUpsert {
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
        mail::sync_folders(tx, account, &[inbox])?;
        Ok(account)
    })?;
    for some in (1..=mails).collect::<Vec<_>>().chunks(500) {
        engine.db.write(|tx| {
            let mut threads = BTreeSet::new();
            for uid in some {
                let raw = format!(
                    "From: Friend {} <friend{}@example.net>\r\nTo: alex@example.com\r\n\
                     Subject: Letter {uid}\r\nMessage-ID: <{uid}@example.net>\r\n\
                     Date: Fri, 25 Dec 2026 {:02}:{:02}:{:02} +0000\r\n\
                     Content-Type: text/plain\r\n\r\n{}",
                    uid % 50,
                    uid % 50,
                    uid / 3600 % 24,
                    uid / 60 % 60,
                    uid % 60,
                    format!("Dear Alex, this is line {uid} of a letter.\r\n").repeat(40),
                );
                threads.insert(store(tx, account, *uid, raw.as_bytes())?.1);
            }
            mail::refresh_threads(tx, &threads)?;
            Ok(())
        })?;
    }
    Ok(account)
}

/// Stores a message as sync does; its number and that of its conversation.
fn store(
    tx: &rusqlite::Transaction<'_>,
    account: i64,
    uid: u32,
    raw: &[u8],
) -> envelope_core::Result<(i64, i64)> {
    let folder = tx.query_row(
        "SELECT id FROM folders WHERE account_id = ? AND remote_id = 'INBOX'",
        [account],
        |r| r.get(0),
    )?;
    let (meta, body) = envelope_core::mime::parse_full(raw)
        .ok_or_else(|| envelope_core::Error::Invalid("not a message".into()))?;
    let stored = mail::upsert_message(tx, account, folder, Some(uid), &meta)?;
    mail::store_body(
        tx,
        stored.message_id,
        body.html.as_deref(),
        body.text.as_deref(),
        &body.snippet,
        Some(&body.attachments),
    )?;
    Ok((stored.message_id, stored.thread_id))
}

/// Somebody who uses the routes.
#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    address: String,
    person: u128,
}

impl Client {
    fn new(address: &str, person: u128) -> Done<Client> {
        Ok(Client {
            http: envelope_net::http().no_proxy().build()?,
            address: address.to_owned(),
            person,
        })
    }

    async fn call(&self, command: &str, args: Value) -> Done<Value> {
        let answer = self
            .http
            .post(format!("{}/api/call/{command}", self.address))
            .bearer_auth(self.person)
            .body(args.to_string())
            .send()
            .await?;
        let status = answer.status();
        let mut answer: Value = serde_json::from_slice(&answer.bytes().await?)?;
        if answer["ok"].is_null() && !answer["err"].is_null() || !status.is_success() {
            return Err(format!("{command}: {status} {answer}").into());
        }
        Ok(answer["ok"].take())
    }

    /// Reads events until one of them is what is waited for.
    async fn until(&self, what: impl Fn(&str) -> bool) -> Done<String> {
        let answer = self
            .http
            .get(format!("{}/api/events", self.address))
            .bearer_auth(self.person)
            .send()
            .await?;
        let mut body = answer.bytes_stream();
        let mut text = String::new();
        while let Some(piece) = body.next().await {
            text.push_str(&String::from_utf8_lossy(&piece?));
            while let Some((event, rest)) = text.split_once("\n\n") {
                if what(event) {
                    return Ok(event.to_owned());
                }
                text = rest.to_owned();
            }
        }
        Err("the stream ended".into())
    }

    /// Listens from now on: the first event with `text` in it, within a minute.
    fn hears(&self, text: String) -> impl Future<Output = Done<String>> + use<> {
        let me = self.clone();
        let heard = tokio::spawn(async move {
            let heard = me.until(|event| event.contains(&text));
            heard.await.map_err(|e| e.to_string())
        });
        async move {
            let heard = tokio::time::timeout(Duration::from_secs(60), heard);
            Ok(heard.await.map_err(|_| "nothing for a minute")???)
        }
    }
}

fn inbox() -> Value {
    json!({ "query": {
        "mailbox": { "kind": "unified", "role": "inbox" }, "offset": 0, "limit": 50,
    }})
}

/// Memory of this process in megabytes: all of it, and what is its own.
fn memory() -> (f64, f64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let of = |name: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(name));
        let kb = line.and_then(|l| l.trim().trim_end_matches(" kB").parse::<f64>().ok());
        kb.unwrap_or(0.0) / 1024.0
    };
    (of("VmRSS:") + of("VmSwap:"), of("RssAnon:") + of("VmSwap:"))
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    sorted[((sorted.len() - 1) as f64 * p) as usize]
}

async fn measure(dir: &Path, count: u128, mails: u32) -> Done {
    let server = Server::start(dir, "one", 0).await?;
    println!("before: {:.0} MB", memory().0);
    // Opening: a new mailbox, one that is on this disk, one that is not.
    let first = person(1_000_000);
    let started = Instant::now();
    let mailbox = server.rooms.open(first).await?;
    println!("a new mailbox opens in {:?}", started.elapsed());
    let engine = (*mailbox).clone();
    let started = Instant::now();
    tokio::task::spawn_blocking(move || seed(&engine, mails)).await??;
    println!("{mails} messages written in {:?}", started.elapsed());
    server.rooms.touched(first);
    drop(mailbox);
    let started = Instant::now();
    server.stop().await;
    println!("closed and stored in {:?}", started.elapsed());
    let size = std::fs::metadata(dir.join(format!("one/{first}/data/envelope.db")))?.len();
    println!("its database: {:.1} MB", size as f64 / 1e6);
    for (machine, how) in [("one", "warm"), ("two", "cold"), ("two", "warm")] {
        let server = Server::start(dir, machine, 0).await?;
        let started = Instant::now();
        drop(server.rooms.open(first).await?);
        println!("opens {how} in {:?}", started.elapsed());
        server.stop().await;
    }
    // The same from a store that takes about as long as S3 does from a machine
    // in its region.
    let (near, far) = (store_in(dir)?, InMemory::new());
    let mut all = near.list(None);
    while let Some(object) = all.next().await {
        let place = object?.location;
        let data = near.get(&place).await?.bytes().await?;
        far.put(&place, data.into()).await?;
    }
    drop(all);
    let times = ThrottleConfig {
        wait_get_per_call: Duration::from_millis(30),
        wait_put_per_call: Duration::from_millis(50),
        wait_list_per_call: Duration::from_millis(50),
        wait_get_per_byte: Duration::from_nanos(10),
        ..ThrottleConfig::default()
    };
    let far = Arc::new(ThrottledStore::new(far, times));
    let server = Server::start_on(far, dir, "three", 0).await?;
    let started = Instant::now();
    drop(server.rooms.open(first).await?);
    println!(
        "opens cold from a store as far as S3 in {:?}",
        started.elapsed()
    );
    server.stop().await;

    // Many: opened a few at a time, as the server does when it starts.
    let server = Server::start(dir, "many", 0).await?;
    let rooms = server.rooms.clone();
    let before = memory();
    let started = Instant::now();
    let failed = futures::stream::iter(1..=count)
        .map(|n| {
            let rooms = rooms.clone();
            async move {
                let mailbox = rooms.open(person(n)).await?;
                let engine = (*mailbox).clone();
                tokio::task::spawn_blocking(move || seed(&engine, 50)).await??;
                rooms.touched(person(n));
                Done::Ok(())
            }
        })
        .buffer_unordered(8)
        .filter(|r| std::future::ready(r.is_err()))
        .count()
        .await;
    println!(
        "{count} new mailboxes with 50 messages each in {:?}, {failed} failed",
        started.elapsed()
    );

    // Load: 64 connections of 32 people, each asking for the inbox at once
    // after the answer.
    let people = count.min(32);
    for connections in [8_u128, 64] {
        let tasks: Vec<_> = (0..connections)
            .map(|n| {
                let client = Client::new(&server.address, 1 + n % people);
                let client = client.map_err(|e| e.to_string());
                tokio::spawn(async move {
                    let client = client?;
                    let mut times = Vec::new();
                    for _ in 0..400 {
                        let started = Instant::now();
                        client
                            .call("threads", inbox())
                            .await
                            .map_err(|e| e.to_string())?;
                        times.push(started.elapsed());
                    }
                    Ok::<_, String>(times)
                })
            })
            .collect();
        let started = Instant::now();
        let mut times = Vec::new();
        for task in tasks {
            times.extend(task.await??);
        }
        let took = started.elapsed();
        times.sort();
        println!(
            "threads, {connections} connections of {people} people: p50 {:?}, p99 {:?}, max {:?}, {:.0}/s",
            percentile(&times, 0.5),
            percentile(&times, 0.99),
            percentile(&times, 1.0),
            times.len() as f64 / took.as_secs_f64(),
        );
    }

    let busy = memory();
    let waking = tokio::spawn({
        let rooms = rooms.clone();
        async move { rooms.wake().await }
    });
    // Rooms rest after a minute with nobody in them, looked at every minute.
    tokio::time::sleep(Duration::from_secs(130)).await;
    waking.abort();
    let rest = memory();
    let each = |now: (f64, f64)| (now.0 - before.0) / count as f64;
    println!(
        "memory with {count} rooms: {:.0} MB after the load ({:.2} MB each), {:.0} MB at rest ({:.2} MB each; {:.0} MB of it anonymous)",
        busy.0,
        each(busy),
        rest.0,
        each(rest),
        rest.1,
    );
    println!("status: {:?}", rooms.status());
    drop(rooms);
    let started = Instant::now();
    server.stop().await;
    println!("all closed and stored in {:?}", started.elapsed());
    Ok(())
}

/// Two people with real accounts write to each other: mail is sent, comes, and
/// is read with its attachment; then the machine is gone, and another one goes
/// on.
async fn mail(dir: &Path, imaps: u16, smtp: u16) -> Done {
    let one = Server::start(dir, "one", 0).await?;
    let alex = Client::new(&one.address, 1)?;
    let sam = Client::new(&one.address, 2)?;
    let server = |port: u16, security: &str| json!({ "host": "127.0.0.1", "port": port, "security": security, "username": "" });
    let add = async |who: &Client, email: &str, name: &str| -> Done<Value> {
        let account = json!({ "input": {
            "email": email, "name": name, "provider": "generic", "password": "password",
            "config": {
                "imap": server(imaps, "tls"), "smtp": server(smtp, "none"),
                "acceptInvalidCerts": true,
            },
        }});
        let account = who.call("account_add_password", account).await?;
        println!("added {} ({})", account["email"], account["id"]);
        Ok(account["id"].clone())
    };
    let first = alex.hears("\"mailChanged\"".into());
    let from_alex = add(&alex, "alex@envelope.test", "Alex Morgan").await?;
    println!("first mail: {:.100}…", first.await?);
    let from_sam = add(&sam, "sam@envelope.test", "Sam Rivera").await?;

    let send = async |who: &Client, account: &Value, to: &str, subject: &str, files: Value| {
        let draft = json!({
            "accountId": account, "to": [{ "name": null, "email": to }], "cc": [], "bcc": [],
            "subject": subject, "html": "<p>Hello</p>", "attachments": files,
        });
        let send = json!({ "draftId": null, "data": draft, "delayMs": 0, "sendAt": null });
        who.call("send", send).await
    };
    let found = async |who: &Client, subject: &str| -> Done<Value> {
        for _ in 0..300 {
            let threads = who.call("threads", inbox()).await?;
            let items = threads["items"].as_array().ok_or("no list")?;
            if let Some(thread) = items.iter().find(|t| t["subject"] == subject) {
                return Ok(thread.clone());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(format!("{subject:?} is not in the inbox").into())
    };
    // Only what comes after the first look at a mailbox is new.
    send(
        &alex,
        &from_alex,
        "sam@envelope.test",
        "Hello Sam",
        json!([]),
    )
    .await?;
    found(&sam, "Hello Sam").await?;

    let picture: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain(0..200).collect();
    let sent = alex
        .http
        .post(format!("{}/api/files?name=dot.png", alex.address))
        .bearer_auth(alex.person)
        .body(picture.clone())
        .send()
        .await?;
    let file: Value = serde_json::from_slice(&sent.bytes().await?)?;
    let subject = format!("Through the cloud {}", Uuid::new_v4().simple());
    let new = sam.hears(subject.clone());
    let start = Instant::now();
    send(
        &alex,
        &from_alex,
        "sam@envelope.test",
        &subject,
        json!([file]),
    )
    .await?;
    println!("new mail after {:?}: {:.100}…", start.elapsed(), new.await?);
    let thread = found(&sam, &subject).await?;
    let detail = sam.call("thread", json!({ "id": thread["id"] })).await?;
    let attachment = &detail["messages"][0]["attachments"][0];
    let got = sam
        .http
        .get(format!(
            "{}/api/attachments/{}",
            sam.address, attachment["id"]
        ))
        .bearer_auth(sam.person)
        .send()
        .await?;
    println!(
        "its attachment: {} {:?}",
        got.status(),
        got.headers().get("content-type")
    );
    if got.bytes().await? != picture {
        return Err("the attachment is not what was sent".into());
    }
    let dark = json!({ "key": "theme", "value": "dark" });
    alex.call("settings_set", dark).await?;

    one.stop().await;
    std::fs::remove_dir_all(dir.join("one"))?;
    let two = Server::start(dir, "two", 0).await?;
    let (alex, sam) = (Client::new(&two.address, 1)?, Client::new(&two.address, 2)?);
    let kept = alex.call("settings_get", json!({})).await?;
    let accounts = alex.call("accounts", json!({})).await?;
    found(&sam, &subject).await?;
    println!(
        "on another machine: theme {}, accounts {}",
        kept["theme"], accounts[0]["email"]
    );
    // The passwords moved along: both sign in, and mail goes on.
    let subject = format!("After the move {}", Uuid::new_v4().simple());
    let new = alex.hears(subject.clone());
    let start = Instant::now();
    send(&sam, &from_sam, "alex@envelope.test", &subject, json!([])).await?;
    println!(
        "new mail there after {:?}: {:.100}…",
        start.elapsed(),
        new.await?
    );
    two.stop().await;
    Ok(())
}

/// Goes on counting from where it was, and says each number, and when that was,
/// once the mailbox has it. Whatever kills it: here it goes on from the last
/// number it said, and on another machine from one that is seconds older at most.
async fn count(dir: &Path, machine: &str, n: u64) -> Done {
    let server = Server::start(dir, machine, 0).await?;
    let me = Client::new(&server.address, 1)?;
    let kept = me.call("settings_get", json!({})).await?;
    let found = kept["count"].as_u64().unwrap_or(0);
    println!("found {found}");
    for now in found + 1..=found + n {
        me.call("settings_set", json!({ "key": "count", "value": now }))
            .await?;
        println!("{now} {}", envelope_core::db::now_ms());
    }
    server.stop().await;
    Ok(())
}

/// One person whose mail has files of all kinds, for a browser to open.
async fn serve(dir: &Path, port: u16) -> Done {
    let server = Server::start(dir, "one", port).await?;
    let mailbox = server.rooms.open(person(1)).await?;
    let engine = (*mailbox).clone();
    let given: Vec<PathBuf> = match std::fs::read_dir(dir.join("attach")) {
        Ok(files) => files.flatten().map(|f| f.path()).collect(),
        Err(_) => Vec::new(),
    };
    let ids = tokio::task::spawn_blocking(move || -> envelope_core::Result<Value> {
        let account = seed(&engine, 5)?;
        let mut ids = serde_json::Map::new();
        for (uid, path) in (100..).zip(&given) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let raw = format!(
                "From: a@example.net\r\nSubject: {name}\r\nMessage-ID: <{uid}@example.net>\r\n\
                 MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n\
                 --b\r\nContent-Type: text/plain\r\n\r\nSee this\r\n--b\r\n\
                 Content-Type: application/octet-stream\r\n\
                 Content-Disposition: attachment; filename=\"{name}\"\r\n\r\nx\r\n--b--\r\n"
            );
            let id: i64 = engine.db.write(|tx| {
                let (message, thread) = store(tx, account, uid, raw.as_bytes())?;
                mail::refresh_threads(tx, &BTreeSet::from([thread]))?;
                Ok(tx.query_row(
                    "SELECT id FROM attachments WHERE message_id = ?",
                    [message],
                    |r| r.get(0),
                )?)
            })?;
            let there = format!("account-{account}/att-{id}");
            let there = engine.paths.cache.join(there);
            std::fs::create_dir_all(&there)?;
            std::fs::copy(path, there.join(&*name))?;
            ids.insert(name.into_owned(), id.into());
        }
        Ok(Value::from(ids))
    })
    .await??;
    println!(
        "{}",
        json!({ "address": server.address, "attachments": ids })
    );
    tokio::signal::ctrl_c().await?;
    drop(mailbox);
    server.stop().await;
    Ok(())
}

#[tokio::main]
async fn main() -> Done {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ENVELOPE_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["serve", dir, port] => serve(Path::new(dir), port.parse()?).await,
        ["mail", dir, imaps, smtp] => mail(Path::new(dir), imaps.parse()?, smtp.parse()?).await,
        ["count", dir, machine, n] => count(Path::new(dir), machine, n.parse()?).await,
        ["measure", dir, rooms] => measure(Path::new(dir), rooms.parse()?, 10_000).await,
        ["measure", dir, rooms, mails] => {
            measure(Path::new(dir), rooms.parse()?, mails.parse()?).await
        }
        _ => Err("rooms serve <dir> <port> | mail <dir> <imaps> <smtp> | measure <dir> <rooms> [mails] | count <dir> <machine> <n>".into()),
    }
}
