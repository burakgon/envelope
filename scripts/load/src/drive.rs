//! What people do, and how long it takes them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::cost::Day;
use crate::letters::{Dice, a_word};
use crate::person::{Device, Heard, Person, Site, inbox, load, save};
use crate::place::{IMAP, SMTP};
use crate::{Args, CONTROL, Failed, micros, sample};

/// `load up`, asked from another process.
#[derive(Clone)]
pub struct Control(reqwest::Client, String);

impl Control {
    fn new(port: u16) -> Control {
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("an HTTP client");
        Control(http, format!("http://127.0.0.1:{}", port + CONTROL))
    }

    async fn get(&self, what: &str) -> Result<Value, Failed> {
        Ok(self
            .0
            .get(format!("{}/{what}", self.1))
            .send()
            .await?
            .json()
            .await?)
    }

    pub async fn act(&self, what: &str) -> Result<f64, Failed> {
        let done: Value = self
            .0
            .post(format!("{}/do/{what}", self.1))
            .send()
            .await?
            .json()
            .await?;
        match done["error"].as_str() {
            Some(e) => Err(e.into()),
            None => Ok(done["ms"].as_f64().unwrap_or(0.0)),
        }
    }
}

struct Run {
    site: Arc<Site>,
    control: Control,
    port: u16,
    file: PathBuf,
    people: Vec<Person>,
}

pub async fn run(command: &str, args: &Args) -> Result<(), Failed> {
    let port = args.port();
    let file = args.dir().join("people.jsonl");
    let mut run = Run {
        site: Site::new(port),
        control: Control::new(port),
        port,
        people: load(&file),
        file,
    };
    match command {
        "people" => run.make_people(args).await,
        "rest" => run.rest(args).await,
        "use" => run.used(args).await,
        "neighbour" => run.neighbour(args).await,
        "churn" => run.churn(args).await,
        "wake" => run.wake(args).await,
        _ => run.cost(args),
    }
}

/// `500:3,2000:4`: sizes of mailboxes, and how many of each.
fn mix(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let (size, times) = part.split_once(':').unwrap_or((part, "1"));
        let size = size.parse().unwrap_or(2000);
        out.extend(std::iter::repeat_n(size, times.parse().unwrap_or(1)));
    }
    out
}

/// What the interface asks when it opens (App.svelte, mail.svelte.ts).
pub async fn open_app(device: &Device) -> Result<Vec<Value>, String> {
    let follow_ups =
        json!({ "query": { "mailbox": { "kind": "followUp" }, "offset": 0, "limit": 1 } });
    device
        .calls(
            "open the app",
            &[
                ("threads", inbox(0, 50)),
                ("folders", json!({})),
                ("settings_get", json!({})),
                ("accounts", json!({})),
                ("identities", json!({})),
                ("outbox", json!({})),
                ("drafts", json!({})),
                ("threads", follow_ups),
                ("vips", json!({})),
                ("ai_config", json!({})),
            ],
        )
        .await
}

/// Somebody at a device: what they see, and what they do next.
pub struct Hand {
    device: Device,
    dice: Dice,
    shown: Vec<Value>,
    folders: Vec<i64>,
    draft: Option<(i64, String)>,
}

impl Hand {
    pub fn new(device: Device, seed: u64) -> Hand {
        Hand {
            dice: Dice::new(&[device.person.n as u64, seed]),
            device,
            shown: Vec::new(),
            folders: Vec::new(),
            draft: None,
        }
    }

    async fn list(&mut self) -> Result<(), String> {
        let page = self.device.call_as("list", "threads", inbox(0, 50)).await?;
        self.shown = page["items"].as_array().cloned().unwrap_or_default();
        Ok(())
    }

    fn pick(&mut self) -> Option<Value> {
        let n = self.shown.len();
        (n > 0).then(|| self.shown[self.dice.below(n)].clone())
    }

    /// One thing a person does, about as often as people do it.
    pub async fn act(&mut self) -> Result<(), String> {
        if self.shown.is_empty() {
            let answers = open_app(&self.device).await?;
            self.shown = answers[0]["items"].as_array().cloned().unwrap_or_default();
            self.folders = answers[1]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["id"].as_i64())
                .collect();
        }
        let device = self.device.clone();
        match self.dice.below(100) {
            0..4 => {
                self.shown.clear();
            }
            4..16 => self.list().await?,
            16..24 if !self.folders.is_empty() => {
                let id = self.folders[self.dice.below(self.folders.len())];
                let offset = 50 * self.dice.below(4);
                let query = json!({ "query": { "mailbox": { "kind": "folder", "id": id }, "offset": offset, "limit": 50 } });
                device.call_as("list a folder", "threads", query).await?;
            }
            24..62 => {
                let Some(thread) = self.pick() else {
                    return Ok(());
                };
                let id = &thread["id"];
                let detail = device
                    .call_as("read", "thread", json!({ "id": id }))
                    .await?;
                // What was not fetched ahead is fetched now.
                let messages = detail["messages"].as_array().cloned().unwrap_or_default();
                let missing: Vec<&Value> = messages
                    .iter()
                    .filter(|m| m["bodyState"] == "missing" || m["bodyLoaded"] == false)
                    .map(|m| &m["id"])
                    .collect();
                if !missing.is_empty() {
                    device
                        .call("load_bodies", json!({ "ids": missing }))
                        .await?;
                }
                if thread["unreadCount"].as_i64().unwrap_or(0) > 0 {
                    device.call_as("mark as read", "set_flags", json!({ "threadIds": [id], "messageIds": [], "change": { "seen": true } })).await?;
                }
            }
            62..74 => {
                let Some(thread) = self.pick() else {
                    return Ok(());
                };
                device.call_as("archive", "move_threads", json!({ "threadIds": [thread["id"]], "source": null, "target": { "kind": "archive" } })).await?;
                self.shown.retain(|t| t["id"] != thread["id"]);
            }
            74..79 => {
                let Some(thread) = self.pick() else {
                    return Ok(());
                };
                let flagged = thread["flagged"] != true;
                device.call_as("star", "set_flags", json!({ "threadIds": [thread["id"]], "messageIds": [], "change": { "flagged": flagged } })).await?;
            }
            79..88 => {
                // Asked again while the word is typed.
                let word = a_word(&mut self.dice);
                for end in [3, word.len()] {
                    let part = &word[..end.min(word.len())];
                    let query = json!({ "query": { "mailbox": { "kind": "everything" }, "search": part, "offset": 0, "limit": 50 } });
                    device.call_as("search", "threads", query).await?;
                }
            }
            88..95 => self.write().await?,
            _ => {
                let week = 7 * 86_400_000;
                let now = micros() / 1000;
                device
                    .call(
                        "occurrences",
                        json!({ "from": now - week, "to": now + week }),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// Writes, saves on the way, and sends in the end.
    async fn write(&mut self) -> Result<(), String> {
        let device = self.device.clone();
        let subject = match &self.draft {
            Some((_, subject)) => subject.clone(),
            None => format!("Written {}", micros()),
        };
        let words: Vec<String> = (0..60).map(|_| a_word(&mut self.dice)).collect();
        let data = json!({
            "accountId": device.person.account,
            "to": [{ "name": null, "email": device.person.mail }], "cc": [], "bcc": [],
            "subject": subject, "html": format!("<p>{}</p>", words.join(" ")), "attachments": [],
        });
        match self.draft.take() {
            Some((id, _)) => {
                device
                    .call(
                        "send",
                        json!({ "draftId": id, "data": data, "delayMs": 0, "sendAt": null }),
                    )
                    .await?;
            }
            None => {
                let id = device
                    .call(
                        "save_draft",
                        json!({ "id": null, "data": data, "upload": false }),
                    )
                    .await?;
                self.draft = id.as_i64().map(|id| (id, subject));
            }
        }
        Ok(())
    }
}

/// What a while cost the server.
struct Measured {
    seconds: f64,
    before: Value,
    after: Value,
    statements: BTreeMap<String, u64>,
    received: u64,
    /// Largest while it ran, in MiB.
    anon: f64,
    group: f64,
    load: f64,
}

fn f(v: &Value, path: &str) -> f64 {
    v.pointer(path).and_then(Value::as_f64).unwrap_or(0.0)
}

impl Measured {
    fn store(&self, kind: &str) -> (f64, f64) {
        let of = |v: &Value, i: usize| f(v, &format!("/store/{kind}/{i}"));
        (
            of(&self.after, 0) - of(&self.before, 0),
            of(&self.after, 1) - of(&self.before, 1),
        )
    }

    fn cpu(&self) -> f64 {
        f(&self.after, "/sample/cpu") - f(&self.before, "/sample/cpu")
    }

    fn day(&self, people: usize) -> Day {
        Day::of(
            &self.before,
            &self.after,
            &self.statements,
            self.received,
            people as f64,
            self.seconds,
        )
    }

    fn print(&self, people: usize) {
        let s = &self.after["sample"];
        let n = |name: &str| s[name].as_f64().unwrap_or(0.0);
        let day = 86_400.0 / self.seconds / people.max(1) as f64;
        println!(
            "  memory: {:.0} MiB of its own (most {:.0}), {:.0} resident, group {:.0} (most {:.0}, page cache {:.0}); {} threads, {} files open",
            n("anon"),
            self.anon,
            n("rss"),
            n("group"),
            self.group,
            n("cached"),
            n("threads"),
            n("open"),
        );
        println!(
            "  processor: {:.3} of one ({:.1} s a day for each person); waited for one {:.1}% of the time; load of this machine {:.0}",
            self.cpu() / self.seconds,
            self.cpu() * day,
            (n("waited") - f(&self.before, "/sample/waited")) / self.seconds * 100.0,
            self.load,
        );
        print!("  store, for each person and day:");
        for kind in [
            "put",
            "get",
            "head",
            "list",
            "delete",
            "multipart",
            "refused",
        ] {
            let (requests, bytes) = self.store(kind);
            if requests > 0.0 {
                print!(
                    " {kind} {:.0} ({:.2} MB)",
                    requests * day,
                    bytes * day / 1e6
                );
            }
        }
        let statements: u64 = self.statements.values().sum();
        println!(
            "\n  sent to devices, for each person and day: {:.2} MB",
            self.received as f64 * day / 1e6
        );
        println!(
            "  accounts database, for each person and day: {:.1} statements",
            statements as f64 * day
        );
        for (query, n) in &self.statements {
            println!(
                "    {:>8.2} × {}",
                *n as f64 * day,
                &query[..query.len().min(110)]
            );
        }
        let mail = |name: &str| {
            f(&self.after, &format!("/mail/{name}")) - f(&self.before, &format!("/mail/{name}"))
        };
        println!(
            "  mail server: {} connections, {} commands, {} new mails; disk: {:.0} MB of databases, {:.0} MB of logs",
            mail("connections"),
            mail("commands"),
            mail("delivered"),
            f(&self.after, "/disk/databases") / 1e6,
            f(&self.after, "/disk/logs") / 1e6,
        );
        let restarts = f(&self.after, "/restarts") - f(&self.before, "/restarts");
        if restarts > 0.0 {
            println!("  THE SERVER DIED and was started again, {restarts} times");
        }
    }
}

impl Run {
    async fn measure(&self, seconds: f64) -> Result<Measured, Failed> {
        let statements = self.control.get("statements").await?;
        let before = self.control.get("state").await?;
        let (start, received) = (Instant::now(), self.site.received.load(Relaxed));
        let (mut anon, mut group, mut load, mut rounds) = (0f64, 0f64, 0.0, 0.0);
        let mut after = before.clone();
        while start.elapsed().as_secs_f64() < seconds {
            let left = seconds - start.elapsed().as_secs_f64();
            tokio::time::sleep(Duration::from_secs_f64(left.clamp(0.05, 2.0))).await;
            after = self.control.get("state").await?;
            anon = anon.max(f(&after, "/sample/anon"));
            group = group.max(f(&after, "/sample/group"));
            load += sample::load_average();
            rounds += 1.0;
        }
        let mut now: BTreeMap<String, u64> =
            serde_json::from_value(self.control.get("statements").await?)?;
        for (query, n) in &mut now {
            *n -= statements[query].as_u64().unwrap_or(0).min(*n);
        }
        now.retain(|_, n| *n > 0);
        Ok(Measured {
            seconds: start.elapsed().as_secs_f64(),
            before,
            after,
            statements: now,
            received: self.site.received.load(Relaxed) - received,
            anon,
            group,
            load: load / rounds,
        })
    }

    /// Streams of so many people, open.
    async fn connect(&self, people: &[Person], looks: bool) -> (JoinSet<()>, Arc<Heard>) {
        let mut set = JoinSet::new();
        let heard = Arc::new(Heard::default());
        let connected: Vec<Arc<Heard>> = people.iter().map(|_| Arc::default()).collect();
        for (person, one) in people.iter().zip(&connected) {
            let (device, one) = (person.device(&self.site), one.clone());
            set.spawn(async move { device.listen(looks, one).await });
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let start = Instant::now();
        while connected.iter().any(|h| !h.connected.load(Relaxed))
            && start.elapsed() < Duration::from_secs(60)
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let there = connected
            .iter()
            .filter(|h| h.connected.load(Relaxed))
            .count();
        if there < people.len() {
            println!("  only {there} of {} connected", people.len());
        }
        (set, heard)
    }

    /// Those whose mail is all here, after waiting for it.
    async fn settled(&self, people: &[Person], patience: f64) -> Result<usize, Failed> {
        let start = Instant::now();
        loop {
            let there: Vec<String> = serde_json::from_value(self.control.get("listening").await?)?;
            let there: std::collections::HashSet<&String> = there.iter().collect();
            let n = people.iter().filter(|p| there.contains(&p.mail)).count();
            if n == people.len() || start.elapsed().as_secs_f64() > patience {
                return Ok(n);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    async fn make_people(&mut self, args: &Args) -> Result<(), Failed> {
        let sizes = mix(&args.text("mix", "500:3,2000:4,5000:2,20000:1"));
        let count = args.number("count", 10.0) as usize;
        let first = self.people.iter().map(|p| p.n + 1).max().unwrap_or(1);
        let start = Instant::now();
        let made: Vec<Result<Person, String>> = futures::stream::iter(first..first + count)
            .map(|n| {
                let (site, port, size) = (self.site.clone(), self.port, sizes[n % sizes.len()]);
                async move {
                    let began = Instant::now();
                    let mail = format!("p{n}.{size}@load.test");
                    let mut device = Person::sign_up(&site, n, &mail)
                        .await
                        .inspect_err(|e| site.times.trouble("sign up", e))?;
                    site.times
                        .add("sign up", began.elapsed().as_secs_f64() * 1000.0);
                    let began = Instant::now();
                    device.call("accounts", json!({})).await?;
                    site.times
                        .add("first call", began.elapsed().as_secs_f64() * 1000.0);
                    device.add_account(port + IMAP, port + SMTP).await?;
                    Ok(device.person)
                }
            })
            .buffer_unordered(args.number("parallel", 8.0) as usize)
            .collect()
            .await;
        let made: Vec<Person> = made.into_iter().filter_map(Result::ok).collect();
        self.people.extend(made.iter().cloned());
        save(&self.file, &self.people)?;
        println!(
            "{} people in {:.1} s",
            made.len(),
            start.elapsed().as_secs_f64()
        );
        let done = self.settled(&made, args.number("patience", 900.0)).await?;
        println!(
            "all mail of {done} of them after {:.1} s",
            start.elapsed().as_secs_f64()
        );
        self.site.times.print();
        Ok(())
    }

    fn first(&self, args: &Args, name: &str) -> Result<Vec<Person>, Failed> {
        let n = args.number(name, self.people.len() as f64) as usize;
        if n > self.people.len() {
            return Err(format!(
                "there are only {} people (load people --count {})",
                self.people.len(),
                n - self.people.len()
            )
            .into());
        }
        Ok(self.people[..n].to_vec())
    }

    /// Starts the server again with only so many mailboxes to open.
    async fn alone(&self, args: &Args, people: &[Person]) -> Result<(), Failed> {
        if args.number("alone", 0.0) == 0.0 {
            return Ok(());
        }
        let last = people.last().map_or(0, |p| p.n);
        self.control.act("stop").await?;
        self.control.act("awake").await?;
        self.control.act(&format!("sleep?from={last}")).await?;
        let began = Instant::now();
        self.control.act("start").await?;
        let empty = self.control.get("state").await?;
        println!(
            "  the server alone: {:.0} MiB of its own",
            f(&empty, "/sample/anon")
        );
        let n = self.settled(people, 120.0).await?;
        let state = self.control.get("state").await?;
        println!(
            "  {n} of {} mailboxes opened by themselves in {:.1} s and {:.1} s of processor; {:.0} MiB, nobody connected",
            people.len(),
            began.elapsed().as_secs_f64(),
            f(&state, "/sample/cpu"),
            f(&state, "/sample/anon"),
        );
        Ok(())
    }

    async fn rest(&mut self, args: &Args) -> Result<(), Failed> {
        let people = self.first(args, "people")?;
        // `--devices 0`: their mailboxes are open, and nobody looks.
        let connected = args.number("devices", 1.0) > 0.0;
        println!(
            "{} people{}, doing nothing",
            people.len(),
            if connected { " connected" } else { "" }
        );
        self.alone(args, &people).await?;
        let _streams = match connected {
            true => Some(self.connect(&people, false).await),
            false => None,
        };
        self.settled(&people, 60.0).await?;
        self.control
            .act(&format!(
                "mail?perMinute={}",
                args.number("mail", 0.0) * people.len() as f64 / 1440.0
            ))
            .await?;
        tokio::time::sleep(Duration::from_secs_f64(args.number("settle", 10.0))).await;
        let measured = self.measure(args.number("seconds", 60.0)).await?;
        self.control.act("mail?perMinute=0").await?;
        self.report("rest", &measured, people.len())
    }

    /// `active` people who go on for a while.
    fn busy(&self, active: &[Person], pause: f64, seed: u64) -> JoinSet<()> {
        let mut set = JoinSet::new();
        for person in active {
            let mut hand = Hand::new(person.device(&self.site), seed);
            set.spawn(async move {
                loop {
                    // What went wrong is counted where it did.
                    let _ = hand.act().await;
                    let wait = -(1.0 - hand.dice.unit()).ln() * pause;
                    tokio::time::sleep(Duration::from_secs_f64(wait.min(60.0))).await;
                }
            });
        }
        set
    }

    async fn used(&mut self, args: &Args) -> Result<(), Failed> {
        let active = args.number("active", 10.0) as usize;
        let people = self.first(args, "people")?;
        let active = &people[..active.min(people.len())];
        println!(
            "{} people use it, {} more are connected",
            active.len(),
            people.len() - active.len()
        );
        self.alone(args, &people).await?;
        tokio::time::sleep(Duration::from_secs_f64(args.number("settle", 0.0))).await;
        // Those who use it do so on two devices, which both keep up.
        let (_streams, _) = self.connect(&people, false).await;
        let (_looking, _) = self.connect(active, true).await;
        self.settled(&people, 60.0).await?;
        self.control
            .act(&format!(
                "mail?perMinute={}",
                args.number("mail", 40.0) * people.len() as f64 / 1440.0
            ))
            .await?;
        let mut busy = self.busy(active, args.number("pause", 5.0), micros() as u64);
        let measured = self.measure(args.number("seconds", 60.0)).await?;
        self.control.act("mail?perMinute=0").await?;
        busy.abort_all();
        while busy.join_next().await.is_some() {}
        println!(
            "  {:.0} calls a second",
            self.site.times.count() as f64 / measured.seconds
        );
        self.report("use", &measured, active.len())
    }

    /// The same people work twice: alone, and beside one who keeps the server
    /// as busy as one can.
    async fn neighbour(&mut self, args: &Args) -> Result<(), Failed> {
        let active = self.first(args, "active")?;
        let seconds = args.number("seconds", 45.0);
        let (_streams, _) = self.connect(&active, true).await;
        self.settled(&active, 60.0).await?;
        for heavy in [false, true] {
            self.site = Site::new(self.port);
            println!(
                "{} people work{}",
                active.len(),
                if heavy { ", beside a heavy one" } else { "" }
            );
            let mut busy = self.busy(&active, args.number("pause", 2.0), 5);
            let mut work = JoinSet::new();
            if heavy {
                let (port, n) = (self.port, 100_000 + micros() as usize / 1_000_000 % 100_000);
                let site = Site::new(port);
                work.spawn(async move {
                    let result = heavy_one(&site, port, n).await;
                    if let Err(e) = result {
                        println!("  the heavy one: {e}");
                    }
                    println!("  what the heavy one waited for:");
                    site.times.print();
                });
            }
            let measured = self.measure(seconds).await?;
            busy.abort_all();
            while busy.join_next().await.is_some() {}
            work.abort_all();
            while work.join_next().await.is_some() {}
            self.report(
                if heavy { "neighbour" } else { "alone" },
                &measured,
                active.len(),
            )?;
        }
        Ok(())
    }

    /// People come, look around and go, again and again; what does the server
    /// still hold when all have left?
    async fn churn(&mut self, args: &Args) -> Result<(), Failed> {
        let people = self.first(args, "people")?;
        let seconds = args.number("seconds", 180.0);
        let before = self.control.get("state").await?;
        println!(
            "{} people come and go; {:.0} MiB before",
            people.len(),
            f(&before, "/sample/anon")
        );
        let start = Instant::now();
        let mut set = JoinSet::new();
        for person in people.iter().cloned() {
            let site = self.site.clone();
            set.spawn(async move {
                let mut dice = Dice::new(&[person.n as u64, micros() as u64]);
                while start.elapsed().as_secs_f64() < seconds {
                    tokio::time::sleep(Duration::from_secs_f64(dice.unit() * 10.0)).await;
                    // A new device each time, which signs out in the end.
                    let Ok(device) = person.sign_in(&site).await else {
                        continue;
                    };
                    let heard = Arc::new(Heard::default());
                    let stay = Duration::from_secs_f64(5.0 + dice.unit() * 10.0);
                    let mut hand = Hand::new(device.clone(), micros() as u64);
                    let _ = tokio::time::timeout(stay, async {
                        tokio::join!(device.listen(true, heard), async {
                            loop {
                                let _ = hand.act().await;
                                tokio::time::sleep(Duration::from_millis(700)).await;
                            }
                        })
                    })
                    .await;
                }
            });
        }
        while start.elapsed().as_secs_f64() < seconds + 150.0 {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let state = self.control.get("state").await?;
            println!(
                "  after {:>4.0} s: {:.0} MiB of its own, group {:.0}, {} files, {} threads{}",
                start.elapsed().as_secs_f64(),
                f(&state, "/sample/anon"),
                f(&state, "/sample/group"),
                f(&state, "/sample/open"),
                f(&state, "/sample/threads"),
                if set.is_empty() { " (all gone)" } else { "" },
            );
            while set.try_join_next().is_some() {}
        }
        self.site.times.print();
        Ok(())
    }

    /// The first request of somebody whose mailbox is not open.
    async fn wake(&mut self, args: &Args) -> Result<(), Failed> {
        let people = self.first(args, "people")?;
        let new = args.text("disk", "same") == "new";
        println!("stopping took {:.0} ms", self.control.act("stop").await?);
        // Nobody is woken by the server itself, so that each is measured alone.
        self.control.act("sleep?from=0").await?;
        if new {
            self.control.act("new-disk").await?;
        }
        println!("starting took {:.0} ms", self.control.act("start").await?);
        // It has looked at its disk; now their files are there, and closed.
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.control.act("back").await?;
        let mut by_size: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        let site = &self.site;
        for chunk in people.chunks(args.number("parallel", 1.0) as usize) {
            let opened = chunk.iter().map(|person| async move {
                let start = Instant::now();
                let done = person
                    .device(site)
                    .call_as("open the mailbox", "threads", inbox(0, 50))
                    .await;
                (person, start.elapsed().as_secs_f64() * 1000.0, done)
            });
            for (person, ms, done) in futures::future::join_all(opened).await {
                let size = person
                    .mail
                    .split(['.', '@'])
                    .nth(1)
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                match done {
                    Ok(_) => by_size.entry(size).or_default().push(ms),
                    Err(e) => println!("  {}: {e}", person.mail),
                }
            }
        }
        println!(
            "opening a mailbox {}:",
            if new {
                "from the store"
            } else {
                "from this disk"
            }
        );
        for (size, mut times) in by_size {
            times.sort_unstable_by(f64::total_cmp);
            println!(
                "  {size:>6} messages: {:>3} times, median {:>7.1} ms, longest {:>7.1} ms",
                times.len(),
                times[times.len() / 2],
                times[times.len() - 1]
            );
        }
        self.control.act("awake").await?;
        Ok(())
    }

    /// What a month costs for somebody who uses it for some minutes a day,
    /// from the last runs of `rest` and `use`.
    fn cost(&self, args: &Args) -> Result<(), Failed> {
        let text = std::fs::read_to_string(self.results())?;
        let last = |command: &str| -> Result<Value, Failed> {
            let mut runs = text
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok());
            runs.rfind(|r| r["command"] == command)
                .ok_or(format!("no `load {command}` yet").into())
        };
        let (rest, used) = (last("rest")?, last("use")?);
        let day = |run: &Value| -> Result<Day, Failed> {
            Ok(serde_json::from_value(run["day"].clone())?)
        };
        let minutes = args.number("minutes", 45.0);
        let day = day(&used)?.mixed(minutes / 1440.0, &day(&rest)?);
        println!(
            "somebody who uses it {minutes} minutes a day, and is connected or gets mail all day:"
        );
        println!("  a day: {day:.1?}");
        // What each person has in the store, and in memory beyond what the
        // server takes with nobody there.
        let n = |run: &Value, path: &str| f(run, path);
        let people = n(&rest, "/people");
        let held = args.number("held", n(&rest, "/after/holds/bytes") / people);
        let own = args.number("own", 40.0);
        let each = (n(&rest, "/most") - own) / people;
        println!(
            "  in the store: {:.0} MB; in memory: {each:.1} MiB",
            held / 1e6
        );
        let mut sum = 0.0;
        for (what, dollars) in day.dollars(held) {
            println!("  {what:<20} ${dollars:.4} a month");
            sum += dollars;
        }
        println!("  {:<20} ${sum:.4} a month", "without the machine");
        for (machine, people, limit, price) in day.machines(own, each) {
            println!(
                "  {machine}: {people:.0} people, held back by {limit}; ${:.3} a month each with all of it",
                price + sum
            );
        }
        Ok(())
    }

    fn results(&self) -> PathBuf {
        self.file.with_file_name("results.jsonl")
    }

    /// Prints what was measured, and keeps it for `load cost`.
    fn report(&self, command: &str, measured: &Measured, people: usize) -> Result<(), Failed> {
        use std::io::Write;
        measured.print(people);
        self.site.times.print();
        let line = json!({
            "command": command, "at": crate::now(), "people": people, "seconds": measured.seconds,
            "most": measured.anon, "load": measured.load, "before": measured.before, "after": measured.after,
            "day": measured.day(people), "times": self.site.times.table(),
        });
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.results())?;
        writeln!(file, "{line}")?;
        Ok(())
    }
}

/// Adds 50,000 messages, imports two thousand, and searches without a pause.
async fn heavy_one(site: &Arc<Site>, port: u16, n: usize) -> Result<(), String> {
    let mut device = Person::sign_up(site, n, &format!("p{n}.50000@load.test")).await?;
    device.add_account(port + IMAP, port + SMTP).await?;
    let mut dice = Dice::new(&[n as u64]);
    let folders = device.call("folders", json!({})).await?;
    let archive = folders
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| f["role"] == "archive")
        .map(|f| f["id"].clone());
    let mut mbox = String::new();
    for uid in 1..=2000 {
        let name = crate::letters::Name {
            person: n as u64,
            folder: 9,
            uid,
        };
        let letter = name.letter(
            &device.person.mail,
            crate::now() - 86_400 * i64::from(uid),
            None,
        );
        if letter.size() < 200_000 {
            mbox.push_str("From load@load.test Fri Dec 25 19:51:19 2026\r\n");
            mbox.push_str(&letter.whole().replace("\r\nFrom ", "\r\n>From "));
            mbox.push_str("\r\n");
        }
    }
    let import = async {
        let start = Instant::now();
        let file = device.send_file("mail.mbox", mbox.into_bytes()).await?;
        site.times
            .add("send a file", start.elapsed().as_secs_f64() * 1000.0);
        device
            .call(
                "folder_import",
                json!({ "id": archive, "paths": [file["path"]] }),
            )
            .await
    };
    let search = async {
        loop {
            let word = a_word(&mut dice);
            let query = json!({ "query": { "mailbox": { "kind": "everything" }, "search": word, "offset": 0, "limit": 50 } });
            let _ = device.call_as("search", "threads", query).await;
        }
    };
    let (_, ()) = tokio::join!(import, search);
    Ok(())
}
