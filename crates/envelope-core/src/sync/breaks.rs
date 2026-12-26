//! Breaks that mail servers ask for.
//!
//! After too many sign-ins a server lets nobody in for a while, whatever the
//! password, and every further attempt makes that longer. So all that would
//! sign in to the account waits: the sync as well as a message that is opened.

use std::collections::HashMap;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::time::Instant;

/// How long the first break is. Each one that follows takes twice as long.
const FIRST: Duration = if cfg!(test) {
    Duration::from_millis(200)
} else {
    Duration::from_secs(2 * 60)
};
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// The servers that are left alone for now, by account.
#[derive(Default)]
pub(crate) struct Breaks(Mutex<HashMap<i64, Break>>);

#[derive(Clone, Copy)]
struct Break {
    ends: Instant,
    takes: Duration,
}

impl Breaks {
    /// How much of the break is left.
    pub(crate) fn left(&self, account_id: i64) -> Option<Duration> {
        let ends = self.0.lock().get(&account_id)?.ends;
        Some(ends.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }

    /// The server asked for a break, in its own words.
    pub(crate) fn begin(&self, account_id: i64, why: &str) {
        let takes = {
            let mut all = self.0.lock();
            let before = all.get(&account_id).map(|b| b.takes);
            let takes = before.map_or(FIRST, |takes| (takes * 2).min(LONGEST));
            let ends = Instant::now() + takes;
            all.insert(account_id, Break { ends, takes });
            takes
        };
        let seconds = takes.as_secs();
        tracing::warn!(account_id, seconds, "the server wants a break: {why}");
    }

    /// The server answers again, or it is another one.
    pub(crate) fn over(&self, account_id: i64) {
        self.0.lock().remove(&account_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn breaks_get_longer_until_the_server_answers() {
        let breaks = Breaks::default();
        assert_eq!(breaks.left(1), None);
        for n in 0..3 {
            breaks.begin(1, "[LIMIT] Rate limit hit.");
            assert_eq!(breaks.left(1), Some(FIRST * (1 << n)));
            assert_eq!(breaks.left(2), None);
            tokio::time::advance(FIRST * (1 << n)).await;
            assert_eq!(breaks.left(1), None);
        }
        breaks.over(1);
        breaks.begin(1, "[LIMIT] Rate limit hit.");
        assert_eq!(breaks.left(1), Some(FIRST));
        for _ in 0..40 {
            breaks.begin(1, "[LIMIT] Rate limit hit.");
        }
        assert_eq!(breaks.left(1), Some(LONGEST));
    }
}
