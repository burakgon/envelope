//! How many people one server of Envelope Cloud carries, what they cost, and
//! what survives a crash. See README.md.

mod cost;
mod crash;
mod drive;
mod keys;
mod letters;
mod mail;
mod person;
mod place;
mod sample;
mod store;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::{Mutex, watch};

use crate::place::{Limits, Place};

type Failed = Box<dyn std::error::Error + Send + Sync>;

const HELP: &str = "\
load up        starts the server with all it needs, and keeps it running
load people    makes people with a mail account each       --count 50 --mix 500:3,2000:4,5000:2,20000:1
load rest      people are connected and do nothing         --people 50 --seconds 60 --mail 0 (a day each)
               --devices 0: their mailboxes are open, and nobody is connected
               --alone 1: started anew, with nobody else's mailbox open (for `use` too)
               --settle 10: seconds to wait before the measuring starts (for `use` too)
load use       some of them use it                         --active 50 --people 200 --seconds 60 --pause 5
load neighbour the same, beside one who syncs 50,000 messages, searches and imports
load churn     people come and go for a while              --people 200 --seconds 180
load wake      opens sleeping mailboxes                    --people 50 [--disk new]
load cost      dollars a month for each person, from the last `rest` and `use`  --minutes 45 (of use a day)
load crash     kills the server again and again, and looks for what is lost  --rounds 30 --people 8

--port 19200 (the server; the next ones are for mail and the store)  --dir target/load  --bin target/release/envelope-server
--cpus 20,21  --memory 3350M  --rtt 0 (milliseconds to the mail server)";

/// `--name value` from the command line.
pub struct Args(HashMap<String, String>);

impl Args {
    pub fn text(&self, name: &str, or: &str) -> String {
        self.0.get(name).cloned().unwrap_or_else(|| or.into())
    }

    pub fn number(&self, name: &str, or: f64) -> f64 {
        self.0.get(name).and_then(|n| n.parse().ok()).unwrap_or(or)
    }

    pub fn dir(&self) -> PathBuf {
        self.text("dir", "target/load").into()
    }

    pub fn port(&self) -> u16 {
        self.number("port", 19200.0) as u16
    }

    pub fn limits(&self) -> Limits {
        Limits {
            cpus: self.text("cpus", ""),
            memory: self.text("memory", "3350M"),
        }
    }

    pub async fn place(&self) -> Result<Place, Failed> {
        let bin = self.text("bin", "target/release/envelope-server");
        let rtt = Duration::from_millis(self.number("rtt", 0.0) as u64);
        Place::new(&self.dir(), self.port(), bin.as_ref(), self.limits(), rtt).await
    }
}

/// Unix time in microseconds, and in seconds.
pub fn micros() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64)
}

pub fn now() -> i64 {
    micros() / 1_000_000
}

#[tokio::main]
async fn main() -> Result<(), Failed> {
    let mut words = std::env::args().skip(1);
    let command = words.next().unwrap_or_default();
    let mut args = HashMap::new();
    while let Some(name) = words.next() {
        let Some(name) = name.strip_prefix("--") else {
            return Err(format!("what is {name}?\n\n{HELP}").into());
        };
        args.insert(name.to_owned(), words.next().unwrap_or_default());
    }
    let args = Args(args);
    match command.as_str() {
        "up" => up(&args).await,
        "crash" => crash::run(&args).await,
        "people" | "rest" | "use" | "neighbour" | "churn" | "wake" | "cost" => {
            drive::run(&command, &args).await
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

// ----- `load up`: a place that stays, and who may ask for what in it --------------

struct Up {
    place: Mutex<Place>,
    /// How often the server ended by itself and was started again.
    restarts: AtomicU64,
    per_minute: watch::Sender<f64>,
}

type Asked = Query<HashMap<String, String>>;

/// The port `load up` listens on for the other commands, after the server's.
pub const CONTROL: u16 = 4;

async fn up(args: &Args) -> Result<(), Failed> {
    let mut place = args.place().await?;
    let took = place.start().await?;
    println!(
        "up after {} ms, pid {}, http://localhost:{}",
        took.as_millis(),
        place.pid().unwrap_or(0),
        place.port
    );
    let (per_minute, rate) = watch::channel(0.0);
    place.mail.keep_delivering(rate);
    let port = place.port + CONTROL;
    let up = Arc::new(Up {
        place: Mutex::new(place),
        restarts: AtomicU64::new(0),
        per_minute,
    });
    // As systemd does it in production (envelope-server.service).
    tokio::spawn({
        let up = up.clone();
        async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let mut place = up.place.lock().await;
                if place.died() {
                    up.restarts.fetch_add(1, Relaxed);
                    println!("the server ended by itself: {:?}", place.start().await);
                }
            }
        }
    });
    let app = Router::new()
        .route("/state", get(state))
        .route(
            "/listening",
            get(async |State(up): State<Arc<Up>>| Json(up.place.lock().await.mail.listening())),
        )
        .route(
            "/statements",
            get(async |State(up): State<Arc<Up>>| Json(up.place.lock().await.statements())),
        )
        .route("/do/{what}", post(act))
        .with_state(up.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    tokio::signal::ctrl_c().await?;
    up.place.lock().await.stop().await;
    Ok(())
}

/// Everything there is to count.
async fn state(State(up): State<Arc<Up>>) -> Json<Value> {
    let place = up.place.lock().await;
    let (db, wal, other) = sample::disk(&place.data());
    let mail = &place.mail.counts;
    Json(json!({
        "restarts": up.restarts.load(Relaxed),
        "pid": place.pid(),
        "sample": place.sample(),
        "store": place.store.counts(),
        "holds": place.store.holds(),
        "statements": place.statements().values().sum::<u64>(),
        "disk": { "databases": db, "logs": wal, "other": other },
        "mail": {
            "connections": mail.connections.load(Relaxed), "commands": mail.commands.load(Relaxed),
            "bytes": mail.bytes.load(Relaxed), "delivered": mail.delivered.load(Relaxed),
        },
    }))
}

async fn act(
    State(up): State<Arc<Up>>,
    axum::extract::Path(what): axum::extract::Path<String>,
    Query(ask): Asked,
) -> Json<Value> {
    let number = |name: &str| {
        ask.get(name)
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let mut place = up.place.lock().await;
    let mut took = Duration::ZERO;
    match what.as_str() {
        "start" => match place.start().await {
            Ok(t) => took = t,
            Err(e) => return Json(json!({ "error": e.to_string() })),
        },
        "stop" => took = place.stop().await,
        "kill" => place.kill(),
        "new-disk" => {
            if let Err(e) = place.new_disk() {
                return Json(json!({ "error": e.to_string() }));
            }
        }
        // As if everybody after the first `from` people had not been here for
        // two months: the server does not open their mailboxes by itself. And
        // back, as if they had been here just now.
        "sleep" | "awake" => {
            let (value, those) = match what.as_str() {
                "sleep" => (
                    "0".into(),
                    format!("substring(name from '[0-9]+$')::int > {}", number("from")),
                ),
                _ => (format!("{}", micros() / 1000), "true".into()),
            };
            let done = place.accounts(&format!(
                "UPDATE people SET seen_at = {value} WHERE {those}; \
                 UPDATE sessions SET seen_at = {value} WHERE person IN (SELECT id FROM people WHERE {those})"
            ));
            // What is left on the disk is opened at a start as well.
            let moved = done.and_then(|_| match what.as_str() {
                "sleep" => {
                    place.aside(&place.accounts(&format!("SELECT id FROM people WHERE {those}"))?)
                }
                _ => place.back(),
            });
            if let Err(e) = moved {
                return Json(json!({ "error": e.to_string() }));
            }
        }
        // The files of those asleep are on the disk again, as the server
        // leaves them when it closes a mailbox.
        "back" => {
            if let Err(e) = place.back() {
                return Json(json!({ "error": e.to_string() }));
            }
        }
        "limits" => {
            for (name, value) in ask {
                match name.as_str() {
                    "cpus" => place.limits.cpus = value,
                    "memory" => place.limits.memory = value,
                    _ => place.env.push((name, value)),
                }
            }
        }
        "mail" => {
            let _ = up.per_minute.send(number("perMinute"));
        }
        "deliver" => {
            let to = ask.get("to").cloned().unwrap_or_default();
            for _ in 0..number("count").max(1.0) as usize {
                place.mail.deliver(&to, None);
            }
        }
        "store" => {
            place.store.fast.store(number("fast") > 0.0, Relaxed);
            place.store.broken.store(number("broken") > 0.0, Relaxed);
        }
        _ => return Json(json!({ "error": "do what?" })),
    }
    Json(json!({ "ms": took.as_secs_f64() * 1000.0 }))
}
