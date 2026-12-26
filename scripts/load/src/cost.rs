//! What a person costs a month, from what was measured.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// Dollars in eu-central-1 on 25 December 2026, from the price list of AWS.

/// PUT, POST and LIST; GET and HEAD. Deleting is free.
const WRITE: f64 = 0.0054 / 1000.0;
const READ: f64 = 0.00043 / 1000.0;
/// S3 Standard, a gigabyte for a month.
const SPACE: f64 = 0.0245;
/// Aurora DSQL, a DPU; the first 100,000 each month are free.
const DPU: f64 = 9.5 / 1e6;
/// What a statement by itself takes: at least 2 KB read or 1 KB written, and
/// some milliseconds of processor.
const ASK: f64 = 0.00375 + 0.010;
const TELL: f64 = 0.05 + 0.00375 + 0.0155;
/// Out to the internet, a gigabyte; the first 100 each month are free.
const OUT: f64 = 0.09;
/// The machines with 2 processors: a month, and gigabytes for the server, which
/// lets nobody in any more from 85 % of its limit on
/// (crates/envelope-rooms/src/memory.rs), and that is 88 % of the machine.
/// `t9g.medium` may use 40 % of one processor on average, and pays $0.05 for
/// each hour of one beyond that.
const MACHINES: [(&str, f64, f64, f64); 2] = [
    ("t9g.medium", 34.76, 2.8, 0.4),
    ("m9g.large", 85.57, 5.7, 2.0),
];
const DAYS: f64 = 30.4;

/// What one person used in a day.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Day {
    pub store: BTreeMap<String, f64>,
    pub asked: f64,
    pub told: f64,
    /// Bytes sent to devices.
    pub out: f64,
    /// Seconds of a processor.
    pub cpu: f64,
}

impl Day {
    /// From the state before and after, and statements in between.
    pub fn of(
        before: &Value,
        after: &Value,
        statements: &BTreeMap<String, u64>,
        out: u64,
        people: f64,
        seconds: f64,
    ) -> Day {
        let day = 86_400.0 / seconds / people.max(1.0);
        let n = |v: &Value, path: &str| v.pointer(path).and_then(Value::as_f64).unwrap_or(0.0);
        let mut store = BTreeMap::new();
        for kind in after["store"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.keys())
        {
            let path = format!("/store/{kind}/0");
            store.insert(kind.clone(), (n(after, &path) - n(before, &path)) * day);
        }
        let (mut asked, mut told) = (0.0, 0.0);
        for (query, times) in statements {
            let word = query.trim_start().to_uppercase();
            if word.starts_with("SELECT") {
                asked += *times as f64 * day;
            } else if ["INSERT", "UPDATE", "DELETE"]
                .iter()
                .any(|w| word.starts_with(w))
            {
                told += *times as f64 * day;
            }
        }
        Day {
            store,
            asked,
            told,
            out: out as f64 * day,
            cpu: (n(after, "/sample/cpu") - n(before, "/sample/cpu")) * day,
        }
    }

    /// `share` of a day like this, and the rest like `other`.
    pub fn mixed(&self, share: f64, other: &Day) -> Day {
        let mix = |a: f64, b: f64| a * share + b * (1.0 - share);
        let mut store = other.store.clone();
        for kind in self.store.keys() {
            store.entry(kind.clone()).or_default();
        }
        for (kind, n) in &mut store {
            *n = mix(self.store.get(kind).copied().unwrap_or(0.0), *n);
        }
        Day {
            store,
            asked: mix(self.asked, other.asked),
            told: mix(self.told, other.told),
            out: mix(self.out, other.out),
            cpu: mix(self.cpu, other.cpu),
        }
    }

    /// Dollars a month by what they are for, without the machine.
    pub fn dollars(&self, held: f64) -> BTreeMap<&'static str, f64> {
        let writes: f64 = ["put", "list", "multipart"]
            .iter()
            .filter_map(|k| self.store.get(*k))
            .sum();
        let reads: f64 = ["get", "head"]
            .iter()
            .filter_map(|k| self.store.get(*k))
            .sum();
        BTreeMap::from([
            ("store: writing", writes * WRITE * DAYS),
            ("store: reading", reads * READ * DAYS),
            ("store: space", held / 1e9 * SPACE),
            (
                "accounts database",
                (self.asked * ASK + self.told * TELL) * DPU * DAYS,
            ),
            ("traffic out", self.out / 1e9 * OUT * DAYS),
        ])
    }

    /// How many people like this a machine carries, when each takes so much
    /// memory (MiB) beside what the server needs for itself, and what stops it
    /// there; and what each then pays for it.
    pub fn machines(&self, own: f64, each: f64) -> Vec<(&'static str, f64, &'static str, f64)> {
        MACHINES
            .iter()
            .map(|(name, price, memory, processors)| {
                let by_memory = (memory * 1024.0 - own) / each;
                let by_processor = processors * 86_400.0 / self.cpu;
                let (people, limit) = match by_memory < by_processor {
                    true => (by_memory, "memory"),
                    false => (by_processor, "processor"),
                };
                (*name, people, limit, price / people)
            })
            .collect()
    }
}
