//! What engines of a server cost while nobody uses them: starts some hosted
//! engines without accounts and prints the memory, threads, open files and
//! wake-ups of the process.
//!
//! `cargo run --release -p envelope-core --features cipher --example idle_engines -- 200 60`

use std::time::{Duration, Instant};

use envelope_core::model::EngineEvent;
use envelope_core::{DbKey, DbOptions, Engine, EventSink, Options, Paths, SecretsAt};

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _: EngineEvent) {}
}

/// A number of `/proc/self/status` (memory in KiB).
fn status(name: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap_or_default()
}

/// Times a thread of the runtime woke up, and processor time used (in ms).
fn activity() -> (u64, u64) {
    let runtime = tokio::runtime::Handle::current().metrics();
    let wakes = (0..runtime.num_workers())
        .map(|n| runtime.worker_park_count(n))
        .sum();
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat.rsplit(") ").next().unwrap_or("").split(' ').collect();
    let ticks = |i: usize| fields.get(i).and_then(|v| v.parse::<u64>().ok());
    let used = ticks(11).unwrap_or_default() + ticks(12).unwrap_or_default();
    // A tick is 10 ms.
    (wakes, used * 10)
}

#[tokio::main]
async fn main() {
    envelope_core::set_reach(envelope_core::Reach::Anywhere);
    let mut args = std::env::args()
        .skip(1)
        .map_while(|a| a.parse::<u64>().ok());
    let count = args.next().unwrap_or(200);
    let seconds = args.next().unwrap_or(60);
    let dir = std::env::temp_dir().join(format!("envelope-idle-{}", uuid::Uuid::new_v4()));
    let before = status("VmRSS");
    let from = Instant::now();
    let mut engines = Vec::new();
    for n in 0..count {
        let key = [(n % 251) as u8; 32];
        let mut db = DbOptions::hosted(DbKey::new(key));
        if !cfg!(feature = "cipher") {
            db.key = None;
        }
        let options = Options {
            paths: Paths {
                data: dir.join(format!("{n}/data")),
                cache: dir.join(format!("{n}/cache")),
            },
            db,
            secrets: SecretsAt::Sealed(key),
            hosted: true,
            time_zone: Some(chrono_tz::Tz::UTC),
        };
        engines.push(Engine::start_with(options, Quiet).expect("engine"));
    }
    println!("{count} engines started in {:?}", from.elapsed());
    // The threads that opened them go after ten seconds.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let each = |now: u64| now.saturating_sub(before) / count.max(1);
    println!("memory: {} KiB each", each(status("VmRSS")));
    let (wakes, used) = activity();
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    let (wakes_after, used_after) = activity();
    println!(
        "in {seconds} s: {} wake-ups, {} ms of processor time",
        wakes_after - wakes,
        used_after - used
    );
    for engine in &engines {
        engine.db.rest();
    }
    println!("memory at rest: {} KiB each", each(status("VmRSS")));
    println!(
        "threads: {}, open files: {}",
        status("Threads"),
        std::fs::read_dir("/proc/self/fd").map_or(0, Iterator::count)
    );
    let from = Instant::now();
    for engine in engines {
        engine.close().await;
    }
    println!("closed in {:?}", from.elapsed());
    let _ = std::fs::remove_dir_all(&dir);
}
