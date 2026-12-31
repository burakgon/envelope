//! What devices were told of and may still show. Once nobody needs that any
//! more, as the letter was read on another device or the task is done, they
//! are told so: quietly, with a message that shows nothing.
//!
//! Only Envelope's own apps take such a message. A browser has to show
//! something for each, and hears of it with the next one that does.

use std::collections::VecDeque;
use std::time::Duration;

use envelope_core::Engine;
use envelope_core::db::{mail, misc, now_ms, tasks};
use envelope_core::model::EngineEvent;
use parking_lot::Mutex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// So many are kept in mind, the newest of them.
const MOST: usize = 30;
/// Conversations of one that is about several.
const MOST_THREADS: usize = 200;
/// For this long it is said that one is gone: a phone may have been off.
const SAID_FOR: i64 = 12 * 60 * 60 * 1000;
/// Where the mailbox keeps it: the server may start again in between.
const KEY: &str = "push.told";
const HOUR: Duration = Duration::from_secs(60 * 60);

/// The services that hand a quiet message to phones. They count them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    Apple,
    Others,
}

impl By {
    /// How long after the last one the next may come, by how many there were
    /// within the hour.
    fn pause(self, so_many: usize) -> Duration {
        let minutes = match (self, so_many) {
            // iOS wakes an app for two or three an hour.
            (By::Apple, 0) => 0,
            (By::Apple, 1) => 2,
            (By::Apple, 2) => 10,
            (By::Apple, _) => 30,
            // Google hands on twenty at once, and then one every three minutes.
            (By::Others, 0..10) => 0,
            (By::Others, 10..20) => 1,
            (By::Others, _) => 3,
        };
        Duration::from_secs(minutes * 60)
    }
}

#[derive(Default)]
pub(crate) struct Told(Mutex<State>);

#[derive(Default)]
struct State {
    /// `None` until it was read.
    all: Option<All>,
    /// When somebody looks at it next.
    look: Option<Instant>,
    apple: Ears,
    others: Ears,
}

/// Those that hear by way of one service.
#[derive(Default)]
struct Ears {
    /// They know what was gone by then.
    know: i64,
    /// When they heard quietly, within the last hour.
    heard: VecDeque<Instant>,
}

#[derive(Default, Serialize, Deserialize)]
struct All {
    there: Vec<Note>,
    gone: Vec<Gone>,
}

/// One that devices may show.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Note {
    /// What they know it by.
    pub about: String,
    pub of: Of,
    /// When they were told.
    pub at: i64,
}

/// What it is needed for.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Of {
    /// Conversations that wait to be read.
    Mail(Vec<i64>),
    Task(i64),
    FollowUp(i64),
}

/// One that nobody needs any more.
#[derive(Serialize, Deserialize)]
struct Gone {
    about: String,
    at: i64,
}

/// What a look found.
pub(crate) struct Found {
    /// All that is gone, by what the devices know it by.
    pub gone: Vec<String>,
    /// When the last of it went.
    pub last: i64,
    /// How it was at this moment: what devices are told of later stays.
    pub at: i64,
}

impl Told {
    /// Something changed in the mailbox. Says when to look at what is gone;
    /// `None` when that changes nothing, or somebody looks before.
    pub fn changed(&self, event: &EngineEvent, soon: Duration) -> Option<Instant> {
        let touches = |note: &Note| match (event, &note.of) {
            (EngineEvent::MailChanged { thread_ids, .. }, Of::Mail(of)) => {
                // Without any, nobody can say which.
                thread_ids.is_empty() || of.iter().any(|t| thread_ids.contains(t))
            }
            (EngineEvent::TasksChanged { .. }, Of::Task(_)) => true,
            (EngineEvent::FollowUpDue { thread_id, .. }, Of::FollowUp(of)) => of == thread_id,
            _ => false,
        };
        if !matches!(
            event,
            EngineEvent::MailChanged { .. }
                | EngineEvent::TasksChanged { .. }
                | EngineEvent::FollowUpDue { .. }
        ) {
            return None;
        }
        // What was not read yet may be about anything.
        let nothing = |all: &All| !all.there.iter().any(touches);
        if self.0.lock().all.as_ref().is_some_and(nothing) {
            return None;
        }
        self.looks_in(soon)
    }

    /// When to look, if nobody does before.
    pub fn looks_in(&self, wait: Duration) -> Option<Instant> {
        let at = Instant::now() + wait;
        let look = &mut self.0.lock().look;
        if look.is_some_and(|before| before <= at) {
            return None;
        }
        *look = Some(at);
        *look
    }

    /// The wait for that look is over: what changes from now on is for another
    /// one. False when there was one before.
    pub fn is_time(&self, at: Instant) -> bool {
        self.0.lock().look.take_if(|look| *look == at).is_some()
    }

    /// Whether phones are to hear quietly what was gone by then: `None` when
    /// they know, or else how long they have to wait. When they have not, they
    /// know from now on.
    pub fn hear(&self, by: By, last: i64) -> Option<Duration> {
        let state = &mut *self.0.lock();
        let ears = match by {
            By::Apple => &mut state.apple,
            By::Others => &mut state.others,
        };
        if last <= ears.know {
            return None;
        }
        let now = Instant::now();
        ears.heard.retain(|at| now - *at < HOUR);
        let since = ears.heard.back().map_or(HOUR, |at| now - *at);
        let wait = by.pause(ears.heard.len()).saturating_sub(since);
        if wait.is_zero() {
            ears.know = last;
            ears.heard.push_back(now);
        }
        Some(wait)
    }

    /// All of them know: it goes with one that shows.
    pub fn all_know(&self, last: i64) {
        let state = &mut *self.0.lock();
        for ears in [&mut state.apple, &mut state.others] {
            ears.know = ears.know.max(last);
        }
    }

    /// Finds what nobody needs any more, and keeps in mind what is told now.
    /// Blocks.
    pub fn look(&self, engine: &Engine, now_told: Option<Note>) -> Found {
        self.read(engine);
        let at = now_ms();
        let there = self.with(|all| all.there.clone());
        let about = now_told.as_ref().map(|note| note.about.clone());
        // Nothing is asked of the mailbox while others wait for this.
        let asked = engine.db.read(|c| {
            let needed: Vec<bool> = there
                .iter()
                .map(|note| note.of.is_needed(c, at))
                .collect::<Result<_, _>>()?;
            // What would be gone at once is not one to take back: a letter that
            // was put off comes again as it was, read.
            let new = match now_told {
                Some(mut note) => note.of.keep_needed(c, at)?.then_some(note),
                None => None,
            };
            Ok((needed, new))
        });
        let (needed, new) = asked.unwrap_or_else(|e| {
            tracing::warn!("cannot tell what notifications are still needed for: {e}");
            (vec![true; there.len()], None)
        });
        let changes = new.is_some() || needed.contains(&false);
        let (found, kept) = self.with(|all| {
            for (note, _) in there.iter().zip(needed).filter(|(_, needed)| !needed) {
                // Unless it was told again meanwhile.
                if let Some(i) = all.there.iter().position(|n| n == note) {
                    let about = all.there.remove(i).about;
                    all.gone.push(Gone { about, at });
                }
            }
            all.gone.retain(|gone| at - gone.at < SAID_FOR);
            let too_many = all.gone.len().saturating_sub(MOST);
            all.gone.drain(..too_many);
            let gone = all.gone.iter().map(|gone| gone.about.clone()).collect();
            let last = all.last();
            // It is there again.
            all.gone.retain(|gone| Some(&gone.about) != about.as_ref());
            if let Some(new) = new {
                all.add(new);
            }
            let kept = changes.then(|| serde_json::to_value(&*all).ok()).flatten();
            (Found { gone, last, at }, kept)
        });
        // It is only for the next start.
        if let Some(kept) = kept
            && let Err(e) = engine.db.write(|tx| misc::kv_set(tx, KEY, &kept))
        {
            tracing::warn!("what devices were told of is not kept: {e}");
        }
        found
    }

    fn read(&self, engine: &Engine) {
        if self.0.lock().all.is_some() {
            return;
        }
        let kept = engine.db.read(|c| misc::kv_get(c, KEY));
        let kept: All = kept.ok().flatten().unwrap_or_default();
        // They heard it before this start, or hear it with the next one.
        self.all_know(kept.last());
        self.0.lock().all.get_or_insert(kept);
    }

    fn with<T>(&self, f: impl FnOnce(&mut All) -> T) -> T {
        f(self.0.lock().all.get_or_insert_default())
    }
}

impl All {
    /// When the last of what is gone went.
    fn last(&self) -> i64 {
        self.gone.iter().map(|gone| gone.at).max().unwrap_or(0)
    }

    fn add(&mut self, mut new: Note) {
        if let Some(i) = self.there.iter().position(|n| n.about == new.about) {
            // Devices count those in that nobody has looked at yet.
            if let (Of::Mail(new), Of::Mail(before)) = (&mut new.of, self.there.remove(i).of) {
                new.extend(before);
                let mut seen = std::collections::HashSet::new();
                new.retain(|t| seen.insert(*t));
                new.truncate(MOST_THREADS);
            }
        }
        self.there.push(new);
        let too_many = self.there.len().saturating_sub(MOST);
        self.there.drain(..too_many);
    }
}

impl Of {
    fn is_needed(&self, c: &Connection, now: i64) -> envelope_core::Result<bool> {
        match self {
            Of::Mail(threads) => {
                for thread in threads {
                    if mail::is_unread_in_inbox(c, *thread)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Of::Task(id) => tasks::is_due(c, *id, now),
            Of::FollowUp(thread) => misc::followup_is_due(c, *thread),
        }
    }

    /// Leaves out the conversations that nobody has to read. False when
    /// nothing of it is needed.
    fn keep_needed(&mut self, c: &Connection, now: i64) -> envelope_core::Result<bool> {
        if let Of::Mail(threads) = self {
            let mut unread = Vec::new();
            for thread in threads.iter() {
                if mail::is_unread_in_inbox(c, *thread)? {
                    unread.push(*thread);
                }
            }
            *threads = unread;
        }
        self.is_needed(c, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told_of(note: &str, of: Of) -> Told {
        let told = Told::default();
        let about = note.to_owned();
        told.with(|all| all.add(Note { about, of, at: 1 }));
        told
    }

    fn changed(threads: &[i64]) -> EngineEvent {
        EngineEvent::MailChanged {
            account_id: 1,
            folder_ids: vec![1],
            thread_ids: threads.to_vec(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_comes_a_moment_after_what_may_matter() {
        let soon = Duration::from_secs(3);
        let told = told_of("one", Of::Mail(vec![7]));
        assert!(told.changed(&changed(&[8, 9]), soon).is_none(), "others");
        let tasks = EngineEvent::TasksChanged { list_ids: vec![1] };
        assert!(told.changed(&tasks, soon).is_none());
        assert!(told.changed(&EngineEvent::OutboxChanged, soon).is_none());

        // Some have to wait for long, and then there is one before.
        let later = told.looks_in(HOUR).unwrap();
        let first = told.changed(&changed(&[]), soon).expect("it may be any");
        assert_eq!(first, Instant::now() + soon);
        assert!(
            told.changed(&changed(&[7]), soon).is_none(),
            "one is enough"
        );
        assert!(told.is_time(first) && !told.is_time(first));
        assert!(!told.is_time(later));
        assert!(told.changed(&changed(&[7]), soon).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn phones_hear_as_often_as_their_service_likes() {
        let told = Told::default();
        let mut last = 0;
        let mut more = |by: By| {
            last += 1;
            told.hear(by, last).unwrap().as_secs()
        };
        for (waited, expected) in [(0, 0), (30, 90), (90, 0), (60, 540), (540, 0), (60, 1740)] {
            tokio::time::advance(Duration::from_secs(waited)).await;
            assert_eq!(more(By::Apple), expected, "after {waited} s");
        }
        // Nobody read anything for a while.
        tokio::time::advance(HOUR).await;
        assert_eq!(more(By::Apple), 0);

        let quick = (0..12).map(|_| more(By::Others)).collect::<Vec<_>>();
        assert_eq!(quick, [&[0; 10][..], &[60; 2]].concat());

        // Once is enough, and what went with one that shows is known.
        assert_eq!(told.hear(By::Apple, 1), None);
        told.all_know(99);
        assert_eq!(told.hear(By::Apple, 99), None);
        assert_eq!(told.hear(By::Others, 99), None);
    }

    #[test]
    fn several_together_are_counted_in_and_the_oldest_forgotten() {
        let told = told_of("several", Of::Mail(vec![1, 2]));
        told.with(|all| {
            all.add(Note {
                about: "several".into(),
                of: Of::Mail(vec![3, 2]),
                at: 2,
            });
            assert!(all.there[0].of == Of::Mail(vec![3, 2, 1]));
            assert_eq!(all.there.len(), 1);
            for id in 0..MOST as i64 {
                let of = Of::Task(id);
                let about = id.to_string();
                all.add(Note { about, of, at: 3 });
            }
            assert_eq!(all.there.len(), MOST);
            assert_eq!(all.there[0].about, "0");
        });
    }
}
