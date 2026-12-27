//! What each grant is held to while the server runs: how often it may call
//! and send, how to undo what it did, and which confirmations were used.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use envelope_core::Engine;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::fail::{Result, told};

/// Calls in a row, and per minute over time.
const BURST: f64 = 60.0;
const PER_MINUTE: f64 = 120.0;
/// Messages and invitations that go to other people.
const SENDS: Quota = Quota { hour: 20, day: 100 };
/// New drafts, events, tasks and contacts: they fill the person's account,
/// and one that is full gets no mail.
const NEW: Quota = Quota {
    hour: 200,
    day: 1000,
};
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Calls of one grant at a time: the rest wait their turn.
const AT_ONCE: usize = 4;
/// Files of one grant on their way at a time, and what they may come to in a
/// day: an attachment has to be fetched from its server first.
const FILES_AT_ONCE: usize = 2;
const BYTES: u64 = 2 << 30;
/// Changes that can be undone, and for how long.
const UNDOS: usize = 30;
const UNDO_FOR: i64 = HOUR;
/// Grants kept in memory before idle ones are let go.
const KEPT: usize = 512;

/// Ends what the log says about a call that sent something to other people:
/// after a restart they are counted by it.
pub const SENT: char = '✉';

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How to take back a change made to conversations.
#[derive(Debug, Clone)]
pub enum Undo {
    Moves(Vec<envelope_core::UndoToken>),
    /// Messages to mark read, unread, starred and not starred.
    Flags {
        read: Vec<i64>,
        unread: Vec<i64>,
        star: Vec<i64>,
        unstar: Vec<i64>,
    },
    Label {
        messages: Vec<i64>,
        folder: i64,
        add: bool,
    },
    Snooze(Vec<(i64, Option<i64>)>),
    Mute {
        threads: Vec<i64>,
        muted: bool,
        moves: Vec<envelope_core::UndoToken>,
    },
}

/// A change that can be undone.
struct Kept {
    name: String,
    at: i64,
    /// Whose mail it is about.
    accounts: Vec<i64>,
    undo: Undo,
}

struct Quota {
    hour: usize,
    day: usize,
}

/// When something counted was done. Read from the log the first time, which
/// remembers over a restart.
#[derive(Default)]
struct Times(Mutex<Option<VecDeque<i64>>>);

impl Times {
    /// Counts one more, or says how much is allowed and when there is room.
    fn take(
        &self,
        quota: &Quota,
        now: i64,
        logged: impl FnOnce() -> Result<VecDeque<i64>>,
    ) -> Result<std::result::Result<(), String>> {
        let mut times = lock(&self.0);
        let times = match &mut *times {
            Some(times) => times,
            none => none.insert(logged()?),
        };
        while times.front().is_some_and(|t| *t <= now - DAY) {
            times.pop_front();
        }
        let hour = times.iter().filter(|t| **t > now - HOUR).count();
        let (limit, span, frees) = if hour >= quota.hour {
            (
                quota.hour,
                "an hour",
                times[times.len() - quota.hour] + HOUR,
            )
        } else if times.len() >= quota.day {
            (quota.day, "a day", times[times.len() - quota.day] + DAY)
        } else {
            times.push_back(now);
            return Ok(Ok(()));
        };
        let minutes = (frees - now).max(0) / 60_000 + 1;
        Ok(Err(format!(
            "The limit is {limit} {span}; it goes on in {minutes} minutes."
        )))
    }

    fn give_back(&self, at: i64) {
        if let Some(times) = &mut *lock(&self.0)
            && let Some(i) = times.iter().rposition(|t| *t == at)
        {
            times.remove(i);
        }
    }
}

struct Bucket {
    left: f64,
    at: i64,
}

/// One grant's limits.
pub struct Held {
    calls: Mutex<Bucket>,
    sent: Times,
    made: Times,
    undos: Mutex<VecDeque<Kept>>,
    /// Confirmations used, until they would have run out.
    used: Mutex<HashMap<String, i64>>,
    pub at_once: Arc<Semaphore>,
    pub transfers: Arc<Semaphore>,
    /// Bytes of files, and since when they are counted.
    carried: Mutex<(i64, u64)>,
    /// Held while a draft goes to the outbox: two calls at a time must not
    /// both find that it is not there yet.
    pub sending: tokio::sync::Mutex<()>,
    /// Messages taken out of the outbox while it was not known whether that
    /// is stored: the agent may ask for them again.
    stopping: Mutex<HashSet<i64>>,
}

impl Held {
    fn new(now: i64) -> Held {
        Held {
            calls: Mutex::new(Bucket {
                left: BURST,
                at: now,
            }),
            sent: Times::default(),
            made: Times::default(),
            undos: Mutex::default(),
            used: Mutex::default(),
            at_once: Arc::new(Semaphore::new(AT_ONCE)),
            transfers: Arc::new(Semaphore::new(FILES_AT_ONCE)),
            carried: Mutex::new((now, 0)),
            sending: tokio::sync::Mutex::default(),
            stopping: Mutex::default(),
        }
    }

    pub fn is_stopping(&self, sending: i64) -> bool {
        lock(&self.stopping).contains(&sending)
    }

    pub fn stopping(&self, sending: i64, unsure: bool) {
        let mut stopping = lock(&self.stopping);
        if unsure {
            stopping.insert(sending);
        } else {
            stopping.remove(&sending);
        }
    }

    /// Takes one call; the seconds to wait when there is none left.
    pub fn call(&self, now: i64) -> std::result::Result<(), u64> {
        let mut b = lock(&self.calls);
        let gained = (now - b.at).max(0) as f64 * PER_MINUTE / 60_000.0;
        b.left = (b.left + gained).min(BURST);
        b.at = now;
        if b.left >= 1.0 {
            b.left -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - b.left) * 60.0 / PER_MINUTE).ceil().max(1.0) as u64)
        }
    }

    /// Counts a file that comes or goes; the minutes to wait when it is one too
    /// many.
    pub fn carry(&self, bytes: u64, now: i64) -> std::result::Result<(), u64> {
        let mut carried = lock(&self.carried);
        if !(0..DAY).contains(&(now - carried.0)) {
            *carried = (now, 0);
        }
        let all = carried.1.saturating_add(bytes);
        if all > BYTES {
            return Err(((carried.0 + DAY - now) / 60_000 + 1) as u64);
        }
        carried.1 = all;
        Ok(())
    }

    /// Takes one of the messages the grant may send. It is given back with
    /// [`Held::unsend`] when nothing went out.
    pub fn send(&self, engine: &Engine, grant: Uuid, now: i64) -> Result<()> {
        let logged = || logged(engine, grant, now, &format!("summary LIKE '%{SENT}'"));
        match self.sent.take(&SENDS, now, logged)? {
            Ok(()) => Ok(()),
            Err(limit) => told(format!(
                "This connection sends no more mail and invitations for now. {limit} The person can send it from Envelope."
            )),
        }
    }

    pub fn unsend(&self, at: i64) {
        self.sent.give_back(at);
    }

    /// Takes one of the new things the grant may make.
    pub fn make(&self, engine: &Engine, grant: Uuid, now: i64) -> Result<()> {
        // A contact that was changed counts here as well; it does no harm.
        let new =
            "ok = 1 AND tool IN ('create_draft', 'create_event', 'create_task', 'save_contact')";
        match self
            .made
            .take(&NEW, now, || logged(engine, grant, now, new))?
        {
            Ok(()) => Ok(()),
            Err(limit) => told(format!(
                "This connection makes no more new drafts, events, tasks and contacts for now. {limit}"
            )),
        }
    }

    /// Keeps how to undo a change, and gives it a name.
    pub fn keep(&self, accounts: Vec<i64>, undo: Undo, now: i64) -> String {
        let name = format!("undo_{}", Uuid::new_v4().simple());
        let mut undos = lock(&self.undos);
        undos.push_back(Kept {
            name: name.clone(),
            at: now,
            accounts,
            undo,
        });
        while undos.len() > UNDOS || undos.front().is_some_and(|u| u.at <= now - UNDO_FOR) {
            undos.pop_front();
        }
        name
    }

    /// Takes a change to undo it: once.
    pub fn take(&self, name: &str, now: i64) -> Option<(Vec<i64>, Undo)> {
        let mut undos = lock(&self.undos);
        let i = undos
            .iter()
            .position(|u| u.name == name.trim() && u.at > now - UNDO_FOR)?;
        undos.remove(i).map(|u| (u.accounts, u.undo))
    }

    /// Whether a confirmation is used for the first time.
    pub fn first_use(&self, nonce: &str, until: i64, now: i64) -> bool {
        let mut used = lock(&self.used);
        used.retain(|_, until| *until > now);
        used.insert(nonce.to_string(), until).is_none()
    }

    fn idle(&self, now: i64) -> bool {
        lock(&self.calls).at <= now - UNDO_FOR
    }
}

/// When the grant did what `which` says, in the last day.
fn logged(engine: &Engine, grant: Uuid, now: i64, which: &str) -> Result<VecDeque<i64>> {
    Ok(engine.db.read(|c| {
        let mut st = c.prepare(&format!(
            "SELECT at FROM agent_log WHERE grant_id = ? AND at > ? AND {which} ORDER BY at"
        ))?;
        let rows = st.query_map((grant.to_string(), now - DAY), |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })?)
}

/// The limits of every grant in use.
#[derive(Default)]
pub struct Limits(Mutex<HashMap<(Uuid, Uuid), Arc<Held>>>);

impl Limits {
    pub fn of(&self, user: Uuid, grant: Uuid, now: i64) -> Arc<Held> {
        let mut all = lock(&self.0);
        if all.len() >= KEPT && !all.contains_key(&(user, grant)) {
            all.retain(|_, h| !h.idle(now));
        }
        all.entry((user, grant))
            .or_insert_with(|| Arc::new(Held::new(now)))
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_run_out_and_come_back() {
        let held = Held::new(0);
        assert!((0..60).all(|_| held.call(0).is_ok()));
        assert_eq!(held.call(0), Err(1));
        assert!(held.call(600).is_ok());
        assert_eq!(held.call(700), Err(1));
        // A clock set back gives nothing.
        assert_eq!(held.call(-50_000), Err(1));
        assert!((0..60).all(|_| held.call(60_000).is_ok()));
        assert!(held.call(60_000).is_err());
    }

    #[test]
    fn so_much_is_carried_in_a_day() {
        let held = Held::new(0);
        assert_eq!(held.carry(BYTES, 0), Ok(()));
        assert_eq!(held.carry(1, 60_000), Err(24 * 60));
        assert_eq!(held.carry(0, 60_000), Ok(()));
        assert_eq!(held.carry(BYTES, DAY), Ok(()));
    }

    #[test]
    fn an_undo_works_once_and_not_for_ever() {
        let held = Held::new(0);
        let name = held.keep(vec![1], Undo::Snooze(vec![(1, None)]), 0);
        assert!(held.take("undo_other", 1).is_none());
        assert!(held.take(&name, 1).is_some());
        assert!(held.take(&name, 1).is_none());
        let name = held.keep(vec![1], Undo::Snooze(vec![]), 0);
        assert!(held.take(&name, UNDO_FOR + 1).is_none());
        for _ in 0..100 {
            held.keep(vec![1], Undo::Snooze(vec![]), 0);
        }
        assert_eq!(lock(&held.undos).len(), UNDOS);
    }

    #[test]
    fn grants_are_apart_and_idle_ones_are_let_go() {
        let limits = Limits::default();
        let (user, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let first = limits.of(user, a, 0);
        while first.call(0).is_ok() {}
        assert!(limits.of(user, a, 0).call(0).is_err());
        assert!(limits.of(user, b, 0).call(0).is_ok());
        for _ in 0..KEPT * 2 {
            limits.of(Uuid::new_v4(), Uuid::new_v4(), 0);
        }
        limits.of(user, b, 2 * UNDO_FOR);
        limits.of(Uuid::new_v4(), a, 2 * UNDO_FOR);
        assert!(lock(&limits.0).len() <= 2);
    }

    #[test]
    fn a_confirmation_counts_once() {
        let held = Held::new(0);
        assert!(held.first_use("a", 100, 0));
        assert!(!held.first_use("a", 100, 50));
    }
}
