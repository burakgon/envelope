//! Breaks that mail servers ask for.
//!
//! After too many sign-ins a server lets nobody in for a while, whatever the
//! password, and every further attempt makes that longer. So all that would
//! sign in to the account waits: the sync as well as a message that is opened,
//! also when Envelope starts again meanwhile.

use std::collections::HashMap;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::Engine;
use crate::db::{contacts, now_ms};

/// How long one break after the other is; all that follow are like the last.
/// Few and long ones, for Yahoo lets people in again once nobody has tried for
/// some twenty minutes.
const LENGTHS: [Duration; 4] = if cfg!(test) {
    [
        Duration::from_millis(200),
        Duration::from_millis(400),
        Duration::from_millis(800),
        Duration::from_secs(60 * 60),
    ]
} else {
    [
        Duration::from_secs(2 * 60),
        Duration::from_secs(10 * 60),
        Duration::from_secs(30 * 60),
        Duration::from_secs(60 * 60),
    ]
};

/// Where an account keeps its break in the database.
const KEPT: &str = "break";

/// The servers that are left alone for now, by account.
#[derive(Default)]
pub(crate) struct Breaks(Mutex<HashMap<i64, Break>>);

#[derive(Clone, Copy)]
struct Break {
    ends: Instant,
    /// Which of [`LENGTHS`] it is.
    nth: usize,
}

impl Breaks {
    /// How much of the break is left.
    pub(crate) fn left(&self, account_id: i64) -> Option<Duration> {
        let ends = self.0.lock().get(&account_id)?.ends;
        Some(ends.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }

    /// The first one is short, and mostly the only one.
    pub(crate) fn is_first(&self, account_id: i64) -> bool {
        self.0.lock().get(&account_id).is_some_and(|b| b.nth == 0)
    }

    fn begin(&self, account_id: i64) -> usize {
        let mut all = self.0.lock();
        let before = all.get(&account_id);
        let nth = before.map_or(0, |b| (b.nth + 1).min(LENGTHS.len() - 1));
        let ends = Instant::now() + LENGTHS[nth];
        all.insert(account_id, Break { ends, nth });
        nth
    }

    /// Goes on with what [`Engine::begin_break`] kept. One that is over counts,
    /// too: the server has not answered since.
    pub(crate) fn resume(&self, account_id: i64, state: &Value) {
        let kept = &state[KEPT];
        let (Some(until), Some(nth)) = (kept["until"].as_i64(), kept["nth"].as_u64()) else {
            return;
        };
        let nth = (nth as usize).min(LENGTHS.len() - 1);
        let left = Duration::from_millis(until.saturating_sub(now_ms()).max(0) as u64);
        let ends = Instant::now() + left.min(LENGTHS[nth]);
        self.0.lock().insert(account_id, Break { ends, nth });
    }
}

impl Engine {
    /// The server of an account asked for a break, in its own words.
    pub(crate) fn begin_break(&self, account_id: i64, why: &str) {
        let nth = self.breaks.begin(account_id);
        let takes = LENGTHS[nth];
        let seconds = takes.as_secs();
        tracing::warn!(account_id, seconds, "the server wants a break: {why}");
        let until = now_ms() + takes.as_millis() as i64;
        self.keep_break(account_id, json!({ "until": until, "nth": nth }));
    }

    /// The server answers again, or it is another one.
    pub(crate) fn end_break(&self, account_id: i64) {
        let ended = self.breaks.0.lock().remove(&account_id);
        if ended.is_some() {
            self.keep_break(account_id, Value::Null);
        }
    }

    fn keep_break(&self, account_id: i64, kept: Value) {
        let kept = self
            .db
            .write(|tx| contacts::set_account_state_value(tx, account_id, KEPT, &kept));
        if let Err(e) = kept {
            tracing::warn!(account_id, "the next start will not know of a break: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn breaks_get_longer_until_the_server_answers() {
        let breaks = Breaks::default();
        assert_eq!(breaks.left(1), None);
        for length in LENGTHS {
            breaks.begin(1);
            assert_eq!(breaks.left(1), Some(length));
            assert_eq!(breaks.left(2), None);
            tokio::time::advance(length).await;
            assert_eq!(breaks.left(1), None);
        }
        for _ in 0..40 {
            breaks.begin(1);
        }
        assert_eq!(breaks.left(1), LENGTHS.last().copied());
    }

    #[tokio::test(start_paused = true)]
    async fn a_break_goes_on_from_what_is_kept() {
        let breaks = Breaks::default();
        for nothing in [json!({}), json!({ "break": null }), json!(null)] {
            breaks.resume(1, &nothing);
        }
        assert_eq!(breaks.left(1), None);
        breaks.resume(
            1,
            &json!({ "break": { "until": now_ms() + 60_000, "nth": 3 } }),
        );
        let left = breaks.left(1).unwrap().as_secs();
        assert!((50..=60).contains(&left), "{left}");
        // The clock was wrong when it was kept, or is now.
        breaks.resume(1, &json!({ "break": { "until": i64::MAX, "nth": 900 } }));
        assert_eq!(breaks.left(1), LENGTHS.last().copied());
        // It is over, and the server refuses again.
        breaks.resume(1, &json!({ "break": { "until": 5, "nth": 1 } }));
        assert_eq!(breaks.left(1), None);
        breaks.begin(1);
        assert_eq!(breaks.left(1), Some(LENGTHS[2]));
    }
}
