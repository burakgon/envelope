//! Everything a server needs around it, on this computer: a database for the
//! accounts, a store, a mail server; and the server itself, held to what the
//! machine in production has.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::mail::Mail;
use crate::person::Site;
use crate::sample::Sample;
use crate::store::Store;

/// What the server may use.
#[derive(Clone)]
pub struct Limits {
    /// Processors it is held to, for `taskset`; empty: any.
    pub cpus: String,
    pub memory: String,
}

pub struct Place {
    pub dir: PathBuf,
    pub port: u16,
    pub bin: PathBuf,
    pub limits: Limits,
    pub mail: Arc<Mail>,
    pub store: Arc<Store>,
    postgres: Child,
    server: Option<Child>,
    /// Set for the server besides ours, `NAME=value`.
    pub env: Vec<(String, String)>,
}

/// After the server's own port: IMAP, SMTP, the store.
pub const IMAP: u16 = 1;
pub const SMTP: u16 = 2;
pub const STORE: u16 = 3;

type Failed = Box<dyn std::error::Error + Send + Sync>;

/// How many processors `2,3` or `4-7` are; two when it does not say.
fn count(cpus: &str) -> usize {
    let ranges = cpus.split(',').filter_map(|part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        Some(last.parse::<usize>().ok()? + 1 - first.parse::<usize>().ok()?)
    });
    match ranges.sum() {
        0 => 2,
        n => n,
    }
}

fn run(command: &mut Command) -> Result<String, Failed> {
    let out = command.output()?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).into_owned();
        return Err(format!("{command:?}: {why}").into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Place {
    /// Starts all but the server. What is in `dir` from before is used again.
    pub async fn new(
        dir: &Path,
        port: u16,
        bin: &Path,
        limits: Limits,
        rtt: Duration,
    ) -> Result<Place, Failed> {
        for name in ["data", "store", "web", "socket"] {
            std::fs::create_dir_all(dir.join(name))?;
        }
        let dir = dir.canonicalize()?;
        std::fs::write(
            dir.join("web/index.html"),
            "<!doctype html><title>Envelope</title>",
        )?;
        if !dir.join("key").exists() {
            let mut key = [0u8; 32];
            aws_lc_rs::rand::fill(&mut key)?;
            use base64::Engine;
            std::fs::write(
                dir.join("key"),
                base64::engine::general_purpose::STANDARD.encode(key),
            )?;
        }
        if !dir.join("pg").exists() {
            run(Command::new("initdb").arg("-D").arg(dir.join("pg")).args([
                "-U",
                "envelope",
                "--auth=trust",
                "-E",
                "UTF8",
                "--no-sync",
            ]))?;
        }
        let log = std::fs::File::create(dir.join("postgres.log"))?;
        let postgres = Command::new("postgres")
            .arg("-D")
            .arg(dir.join("pg"))
            .arg("-k")
            .arg(dir.join("socket"))
            .args([
                "-c",
                "listen_addresses=",
                // Every statement goes to the log: they are counted there.
                "-c",
                "logging_collector=off",
                "-c",
                "log_min_duration_statement=0",
                "-c",
                "log_line_prefix=%d %a|",
            ])
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;

        let mail = Mail::new(rtt);
        mail.serve(port + IMAP, port + SMTP).await?;
        let store = Store::new(dir.join("store"))?;
        store.serve(port + STORE).await?;
        let place = Place {
            dir,
            port,
            bin: bin.into(),
            limits,
            mail,
            store,
            postgres,
            server: None,
            env: Vec::new(),
        };
        for _ in 0..100 {
            if place.sql("SELECT 1").is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if place
            .sql("SELECT 1 FROM pg_database WHERE datname = 'envelope'")?
            .is_empty()
        {
            place.sql("CREATE DATABASE envelope")?;
        }
        Ok(place)
    }

    fn psql(&self, database: &str, sql: &str) -> Result<String, Failed> {
        let mut command = Command::new("psql");
        command
            .arg("-h")
            .arg(self.dir.join("socket"))
            .args(["-U", "envelope", "-d", database, "-qAtc", sql]);
        run(&mut command)
    }

    fn sql(&self, sql: &str) -> Result<String, Failed> {
        self.psql("postgres", sql)
    }

    /// Asks the accounts database.
    pub fn accounts(&self, sql: &str) -> Result<String, Failed> {
        self.psql("envelope", sql)
    }

    /// Statements the server ran on the accounts database, by their text.
    pub fn statements(&self) -> BTreeMap<String, u64> {
        let log = std::fs::read(self.dir.join("postgres.log")).unwrap_or_default();
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        // A statement of several lines goes on after a tab.
        let log = String::from_utf8_lossy(&log).replace("\n\t", " ");
        for line in log.lines() {
            let Some((who, said)) = line.split_once("|LOG:  duration: ") else {
                continue;
            };
            let what = said.split_once(" ms  ").map_or("", |(_, what)| what);
            let Some((kind, query)) = what.split_once(": ") else {
                continue;
            };
            // What these tools ask themselves comes from psql.
            let ran = kind == "statement" || kind.starts_with("execute ");
            if who.starts_with("envelope ") && who != "envelope psql" && ran {
                let words: Vec<&str> = query.split_whitespace().collect();
                *out.entry(words.join(" ")).or_default() += 1;
            }
        }
        out
    }

    pub fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    /// Starts the server; it is up when this returns. Says how long it took.
    pub async fn start(&mut self) -> Result<Duration, Failed> {
        let base = format!("http://localhost:{}", self.port);
        let quota = format!("CPUQuota={}%", 100 * count(&self.limits.cpus));
        let memory = format!("MemoryMax={}", self.limits.memory);
        // systemd-run and taskset become the server: its pid is the child's.
        let mut command = Command::new("systemd-run");
        command.args([
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "-p",
            &quota,
            "-p",
            &memory,
            "-p",
            "MemorySwapMax=0",
        ]);
        if !self.limits.cpus.is_empty() {
            command.args(["taskset", "-c", &self.limits.cpus]);
        }
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("server.log"))?;
        command
            .arg(&self.bin)
            .env("ENVELOPE_PUBLIC_URL", &base)
            .env("ENVELOPE_LISTEN", format!("127.0.0.1:{}", self.port))
            .env("ENVELOPE_DATA_DIR", self.data())
            .env("ENVELOPE_WEB_DIR", self.dir.join("web"))
            .env(
                "ENVELOPE_DATABASE",
                format!(
                    "postgres://envelope@localhost/envelope?host={}",
                    self.dir.join("socket").display()
                ),
            )
            .env("ENVELOPE_STORE", "s3://load/mailboxes")
            .env(
                "ENVELOPE_KEYS",
                format!("file:{}", self.dir.join("key").display()),
            )
            .env("ENVELOPE_INVITES", "load")
            // Everybody has an address of their own, as in production.
            .env("ENVELOPE_BEHIND_CLOUDFLARE", "1")
            .env("ENVELOPE_REACH_ANYWHERE", "1")
            .env(
                "ENVELOPE_LOG",
                std::env::var("ENVELOPE_LOG").unwrap_or("info".into()),
            )
            // As in infra/machine/units/envelope-server.service.
            .env("MIMALLOC_ALLOW_THP", "0")
            // The store is ours: made-up credentials.
            .env(
                "AWS_ENDPOINT",
                format!("http://127.0.0.1:{}", self.port + STORE),
            )
            .env("AWS_ALLOW_HTTP", "true")
            .env("AWS_REGION", "eu-central-1")
            .env("AWS_ACCESS_KEY_ID", "load")
            .env("AWS_SECRET_ACCESS_KEY", "load")
            .envs(self.env.iter().cloned())
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        let start = Instant::now();
        self.server = Some(command.spawn()?);
        let site = Site::new(self.port);
        while !site.up("/healthz").await {
            if let Some(status) = self
                .server
                .as_mut()
                .and_then(|s| s.try_wait().ok().flatten())
            {
                return Err(format!(
                    "the server ended ({status}); see {}",
                    self.dir.join("server.log").display()
                )
                .into());
            }
            if start.elapsed() > Duration::from_secs(60) {
                return Err("the server does not come up".into());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Ok(start.elapsed())
    }

    pub fn pid(&self) -> Option<u32> {
        self.server.as_ref().map(Child::id)
    }

    pub fn sample(&self) -> Option<Sample> {
        Sample::of(self.pid()?)
    }

    /// Whether the server ended by itself.
    pub fn died(&mut self) -> bool {
        self.server
            .as_mut()
            .is_some_and(|s| !matches!(s.try_wait(), Ok(None)))
    }

    /// As a power cut would: no goodbye.
    pub fn kill(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }

    /// As systemd stops it; says how long it took.
    pub async fn stop(&mut self) -> Duration {
        let start = Instant::now();
        if let Some(mut server) = self.server.take() {
            let _ = Command::new("kill").arg(server.id().to_string()).status();
            while matches!(server.try_wait(), Ok(None)) {
                if start.elapsed() > Duration::from_secs(90) {
                    let _ = server.kill();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        start.elapsed()
    }

    fn asleep(&self) -> PathBuf {
        self.dir.join("asleep")
    }

    /// Takes mailboxes (their ids, one a line) off the server's disk…
    pub fn aside(&self, ids: &str) -> Result<(), Failed> {
        std::fs::create_dir_all(self.asleep())?;
        for id in ids.lines() {
            let (there, here) = (self.data().join(id), self.asleep().join(id));
            if there.exists() {
                // From the last time: the server has fetched it from the store since.
                let _ = std::fs::remove_dir_all(&here);
                std::fs::rename(there, here)?;
            }
        }
        Ok(())
    }

    /// …and puts them back.
    pub fn back(&self) -> Result<(), Failed> {
        let Ok(asleep) = std::fs::read_dir(self.asleep()) else {
            return Ok(());
        };
        for file in asleep {
            let file = file?;
            let there = self.data().join(file.file_name());
            match there.exists() {
                true => std::fs::remove_dir_all(file.path())?,
                false => std::fs::rename(file.path(), there)?,
            }
        }
        Ok(())
    }

    /// The machine is gone, and a new one has an empty disk.
    pub fn new_disk(&self) -> std::io::Result<()> {
        if self.asleep().exists() {
            std::fs::remove_dir_all(self.asleep())?;
        }
        std::fs::remove_dir_all(self.data())?;
        std::fs::create_dir_all(self.data())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.kill();
        let _ = Command::new("kill")
            .args(["-INT", &self.postgres.id().to_string()])
            .status();
        let _ = self.postgres.wait();
    }
}
