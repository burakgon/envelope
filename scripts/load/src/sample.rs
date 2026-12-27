//! What the server uses, as Linux tells it: memory, processor time, threads,
//! files.

use std::path::Path;
use std::time::Instant;

use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    #[serde(skip)]
    pub at: Instant,
    /// Seconds of processor time so far.
    pub cpu: f64,
    /// MiB: all it has in memory, what is its own (the heap), and files.
    pub rss: f64,
    pub anon: f64,
    pub file: f64,
    pub threads: u64,
    pub open: usize,
    /// Of its cgroup, in MiB: everything that counts against its limit, and
    /// the page cache in that.
    pub group: f64,
    pub cached: f64,
    /// Seconds in which some of its threads waited for a processor.
    pub waited: f64,
    /// Times the limit made the kernel take memory back, and kills.
    pub squeezed: u64,
    pub killed: u64,
}

const MIB: f64 = 1024.0 * 1024.0;

/// The number after `name` in a file of lines like `name 12` or `name: 12 kB`.
fn number(text: &str, name: &str) -> f64 {
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix(name))
        .unwrap_or_default();
    let digits = line.trim_start_matches([':', ' ', '\t', '=']);
    digits
        .split([' ', '\t'])
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0.0)
}

impl Sample {
    pub fn of(pid: u32) -> Option<Sample> {
        let read = |name: &str| std::fs::read_to_string(format!("/proc/{pid}/{name}"));
        let stat = read("stat").ok()?;
        // After the name in brackets, which may hold anything.
        let after: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let ticks: f64 =
            after.get(11)?.parse::<f64>().ok()? + after.get(12)?.parse::<f64>().ok()?;
        let status = read("status").ok()?;
        let group = read("cgroup").ok()?;
        let group = format!("/sys/fs/cgroup{}", group.trim().strip_prefix("0::")?);
        let of_group =
            |name: &str| std::fs::read_to_string(format!("{group}/{name}")).unwrap_or_default();
        let memory = of_group("memory.stat");
        let events = of_group("memory.events");
        let pressure = of_group("cpu.pressure");
        let used = number(&of_group("cpu.stat"), "usage_usec");
        let waited = pressure
            .split("total=")
            .nth(1)
            .and_then(|t| t.lines().next())
            .and_then(|t| t.parse::<f64>().ok());
        Some(Sample {
            at: Instant::now(),
            cpu: if used > 0.0 {
                used / 1e6
            } else {
                ticks / 100.0
            },
            rss: number(&status, "VmRSS") / 1024.0,
            anon: number(&status, "RssAnon") / 1024.0,
            file: number(&status, "RssFile") / 1024.0,
            threads: number(&status, "Threads") as u64,
            open: std::fs::read_dir(format!("/proc/{pid}/fd")).map_or(0, Iterator::count),
            group: of_group("memory.current").trim().parse().unwrap_or(0.0) / MIB,
            cached: (number(&memory, "active_file") + number(&memory, "inactive_file")) / MIB,
            waited: waited.unwrap_or(0.0) / 1e6,
            squeezed: number(&events, "max") as u64,
            killed: number(&events, "oom_kill") as u64,
        })
    }

    /// Processor time since `before`, as a share of one processor.
    pub fn busy(&self, before: &Sample) -> f64 {
        (self.cpu - before.cpu) / (self.at - before.at).as_secs_f64()
    }
}

/// The busy share of the whole machine over a moment: other people's builds
/// make measurements worth less.
pub fn load_average() -> f64 {
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    text.split(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0.0)
}

/// Bytes of the databases below a directory: the files, their logs, the rest.
pub fn disk(dir: &Path) -> (u64, u64, u64) {
    let mut sum = (0, 0, 0);
    let mut open = vec![dir.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if meta.is_dir() {
                open.push(entry.path());
            } else if name.ends_with(".db") {
                sum.0 += meta.len();
            } else if name.ends_with("-wal") {
                sum.1 += meta.len();
            } else {
                sum.2 += meta.len();
            }
        }
    }
    sum
}
