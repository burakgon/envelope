//! How the service is, once a minute, as a line that CloudWatch turns into
//! metrics (its "embedded metric format"): `infra/aws/watch.tf` makes alarms
//! of them. Elsewhere it is a line of JSON for whoever wants to read it.

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use envelope_rooms::{Rooms, Status};
use serde_json::{Map, Value, json};

const EVERY: Duration = Duration::from_secs(60);

/// Requests answered with an error of our own since the last line.
static ERRORS: AtomicU64 = AtomicU64::new(0);

pub fn server_error() {
    ERRORS.fetch_add(1, Ordering::Relaxed);
}

/// What happened since the last line.
struct Since {
    /// Requests answered with an error of our own.
    errors: u64,
    /// How often somebody could not get into their mailbox, because no more
    /// fit in this machine's memory.
    refused: u64,
}

pub async fn report(cell: String, rooms: Rooms) {
    let mut minutes = tokio::time::interval(EVERY);
    minutes.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    minutes.tick().await;
    loop {
        minutes.tick().await;
        let since = Since {
            errors: ERRORS.swap(0, Ordering::Relaxed),
            refused: rooms.refused(),
        };
        let line = line(&cell, SystemTime::now(), &rooms.status(), &since);
        // Not println, which panics when the disk of the log is full: that
        // would be the last line until the next start.
        let _ = writeln!(io::stdout(), "{line}");
    }
}

fn line(cell: &str, now: SystemTime, status: &Status, since: &Since) -> Value {
    let metrics = [
        ("ReplicationLag", "Seconds", status.behind.as_secs()),
        ("ServerErrors", "Count", since.errors),
        ("Refused", "Count", since.refused),
        ("Mailboxes", "Count", status.mailboxes as u64),
        ("Devices", "Count", status.streams as u64),
    ];
    let named: Vec<Value> = metrics
        .iter()
        .map(|(name, unit, _)| json!({"Name": name, "Unit": unit}))
        .collect();
    let mut line = Map::new();
    line.insert(
        "_aws".into(),
        json!({
            "Timestamp": now.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
            "CloudWatchMetrics": [{
                "Namespace": "Envelope",
                "Dimensions": [["Cell"]],
                "Metrics": named,
            }],
        }),
    );
    line.insert("Cell".into(), cell.into());
    for (name, _, value) in metrics {
        line.insert(name.into(), value.into());
    }
    line.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_metric_that_is_named_has_its_number_beside_it() {
        let status = Status {
            mailboxes: 12,
            streams: 30,
            behind: Duration::from_millis(61_500),
        };
        let now = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        let since = Since {
            errors: 3,
            refused: 7,
        };
        let line = line("a", now, &status, &since);
        assert_eq!(line["_aws"]["Timestamp"], 1_700_000_000_123_u64);
        let group = &line["_aws"]["CloudWatchMetrics"][0];
        assert_eq!(group["Namespace"], "Envelope");
        assert_eq!(group["Dimensions"], json!([["Cell"]]));
        assert_eq!(line["Cell"], "a");
        let named = group["Metrics"].as_array().unwrap();
        assert_eq!(named.len(), 5);
        for metric in named {
            let name = metric["Name"].as_str().unwrap();
            assert!(line[name].is_u64(), "{name}");
        }
        assert_eq!(line["ReplicationLag"], 61);
        assert_eq!(line["ServerErrors"], 3);
        assert_eq!(line["Refused"], 7);
        // CloudWatch reads it only when it is one line.
        assert!(!line.to_string().contains('\n'));
    }
}
