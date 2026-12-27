//! Changes that are asked for twice. A browser sends a request again by itself
//! when its connection ends before the answer, and an app that heard nothing
//! asks again as well. What comes with the same key is done once, and whoever
//! asks for it gets the same answer.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use envelope_api::CallError;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio::time::Instant;
use uuid::Uuid;

/// The changes remembered of one person: so many, and so many bytes of answers.
const KEYS: usize = 500;
const BYTES: usize = 4 * 1024 * 1024;
/// Of an answer larger than this it is only remembered that there was one.
const ANSWER: usize = 64 * 1024;
/// So much of the arguments tells whether they are the same.
const COMPARED: usize = 64 * 1024;
pub(crate) const LONGEST_KEY: usize = 64;

/// What came of a command.
pub(crate) type Outcome = Result<Made, CallError>;

/// Its answer in JSON, and the file it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    pub json: Bytes,
    pub download: Option<String>,
}

fn size(outcome: &Outcome) -> usize {
    match outcome {
        Ok(made) => made.json.len() + made.download.as_ref().map_or(0, String::len),
        Err(e) => e.message.len() + e.kind.len(),
    }
}

/// The changes of one person that came with a key.
pub(crate) struct Repeats {
    lasts: Duration,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    changes: HashMap<Key, Change>,
    /// Those that ended, with their size, the oldest first.
    ended: VecDeque<(Instant, Key, usize)>,
    bytes: usize,
}

/// The session or grant it came with, and the key.
type Key = (Uuid, Arc<str>);

struct Change {
    /// The command, and something of its arguments.
    what: (String, usize, u64),
    state: State,
}

enum State {
    AtWork(watch::Receiver<Option<Outcome>>),
    Ended(Outcome),
}

/// What a key says.
pub(crate) enum Asked {
    /// Nobody asked for this yet: do it, and say what came of it.
    First(First),
    /// It was done, or is being done.
    Again(Again),
    /// Something else came with this key.
    Other,
}

impl Repeats {
    pub fn new(lasts: Duration) -> Arc<Repeats> {
        Arc::new(Repeats {
            lasts,
            known: Mutex::default(),
        })
    }

    /// Looks at the key and takes it, in one step: of two that come at once,
    /// one is the first.
    pub fn ask(self: &Arc<Repeats>, from: Uuid, key: &str, command: &str, args: &str) -> Asked {
        let mut hash = DefaultHasher::new();
        args.as_bytes()[..args.len().min(COMPARED)].hash(&mut hash);
        let what = (command.to_owned(), args.len(), hash.finish());
        let key: Key = (from, key.into());
        let mut known = self.known.lock();
        known.forget(self.lasts);
        if let Some(change) = known.changes.get(&key) {
            if change.what != what {
                return Asked::Other;
            }
            return Asked::Again(match &change.state {
                State::AtWork(ends) => Again::AtWork(ends.clone()),
                State::Ended(outcome) => Again::Ended(outcome.clone()),
            });
        }
        let (tell, ends) = watch::channel(None);
        let state = State::AtWork(ends);
        known.changes.insert(key.clone(), Change { what, state });
        Asked::First(First {
            repeats: self.clone(),
            key,
            tell,
            said: false,
        })
    }

    fn ended(&self, key: &Key, outcome: Option<&Outcome>) {
        let mut known = self.known.lock();
        let Some(outcome) = outcome else {
            known.changes.remove(key);
            return;
        };
        let Some(change) = known.changes.get_mut(key) else {
            return;
        };
        let kept = if size(outcome) > ANSWER {
            Err(CallError::new("repeated", "This was done already."))
        } else {
            outcome.clone()
        };
        let size = size(&kept) + key.1.len() + change.what.0.len();
        change.state = State::Ended(kept);
        known.bytes += size;
        known.ended.push_back((Instant::now(), key.clone(), size));
        known.forget(self.lasts);
    }
}

impl Known {
    fn forget(&mut self, lasts: Duration) {
        while let Some((at, _, _)) = self.ended.front()
            && (at.elapsed() >= lasts || self.ended.len() > KEYS || self.bytes > BYTES)
            && let Some((_, key, size)) = self.ended.pop_front()
        {
            self.bytes -= size;
            self.changes.remove(&key);
        }
    }
}

/// The one that does it. Dropped without a word, it broke off in the middle,
/// and part of it may have been done.
pub(crate) struct First {
    repeats: Arc<Repeats>,
    key: Key,
    tell: watch::Sender<Option<Outcome>>,
    said: bool,
}

impl First {
    pub fn ended(mut self, outcome: &Outcome) {
        self.said = true;
        self.repeats.ended(&self.key, Some(outcome));
        self.tell.send_replace(Some(outcome.clone()));
    }

    /// Nothing was done that lasts: whoever asks again has it done. Those that
    /// wait for this one hear the same as it did.
    pub fn undone(mut self, outcome: &Outcome) {
        self.said = true;
        self.repeats.ended(&self.key, None);
        self.tell.send_replace(Some(outcome.clone()));
    }
}

impl Drop for First {
    fn drop(&mut self) {
        if !self.said {
            self.repeats.ended(&self.key, Some(&Err(went_wrong())));
        }
    }
}

/// The log has more about it.
pub(crate) fn went_wrong() -> CallError {
    CallError::new("error", "Something went wrong.")
}

pub(crate) enum Again {
    AtWork(watch::Receiver<Option<Outcome>>),
    Ended(Outcome),
}

impl Again {
    /// What came of the first one, once it has ended.
    pub async fn outcome(self) -> Outcome {
        match self {
            Again::Ended(outcome) => outcome,
            Again::AtWork(mut ends) => match ends.wait_for(Option::is_some).await {
                Ok(outcome) => outcome.clone().unwrap_or_else(|| Err(went_wrong())),
                Err(_) => Err(went_wrong()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(json: impl Into<String>) -> Outcome {
        Ok(Made {
            json: json.into().into(),
            download: None,
        })
    }

    async fn again(repeats: &Arc<Repeats>, from: Uuid, key: &str) -> Option<Outcome> {
        match repeats.ask(from, key, "send", "{}") {
            Asked::First(first) => {
                first.undone(&made("0"));
                None
            }
            Asked::Again(again) => Some(again.outcome().await),
            Asked::Other => panic!("it is the same"),
        }
    }

    fn first(repeats: &Arc<Repeats>, from: Uuid, key: &str) -> First {
        match repeats.ask(from, key, "send", "{}") {
            Asked::First(first) => first,
            _ => panic!("{key} is known"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_is_remembered_for_its_time_and_no_longer() {
        let repeats = Repeats::new(Duration::from_secs(600));
        let phone = Uuid::new_v4();
        first(&repeats, phone, "a").ended(&made("1"));
        assert_eq!(again(&repeats, phone, "a").await, Some(made("1")));
        assert_eq!(again(&repeats, Uuid::new_v4(), "a").await, None);
        let other = repeats.ask(phone, "a", "send", r#"{"a":1}"#);
        assert!(matches!(other, Asked::Other));
        tokio::time::advance(Duration::from_secs(599)).await;
        assert_eq!(again(&repeats, phone, "a").await, Some(made("1")));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(again(&repeats, phone, "a").await, None);
    }

    #[tokio::test]
    async fn one_that_broke_off_is_not_done_again_and_one_undone_is() {
        let repeats = Repeats::new(Duration::from_secs(600));
        let phone = Uuid::new_v4();
        let at_work = first(&repeats, phone, "a");
        let Asked::Again(waits) = repeats.ask(phone, "a", "send", "{}") else {
            panic!("it is at work");
        };
        drop(at_work);
        assert_eq!(waits.outcome().await, Err(went_wrong()));
        assert_eq!(again(&repeats, phone, "a").await, Some(Err(went_wrong())));

        first(&repeats, phone, "b").undone(&made("2"));
        assert_eq!(again(&repeats, phone, "b").await, None);
    }

    #[tokio::test]
    async fn the_oldest_go_first_and_large_answers_at_once() {
        let repeats = Repeats::new(Duration::from_secs(600));
        let phone = Uuid::new_v4();
        let at_work = first(&repeats, phone, "at work");
        for n in 0..=KEYS {
            first(&repeats, phone, &n.to_string()).ended(&made("1"));
        }
        assert_eq!(again(&repeats, phone, "0").await, None);
        assert_eq!(again(&repeats, phone, "1").await, Some(made("1")));
        // However many come after it, it is not begun a second time.
        assert!(matches!(
            repeats.ask(phone, "at work", "send", "{}"),
            Asked::Again(_)
        ));
        drop(at_work);

        first(&repeats, phone, "large").ended(&made("1".repeat(ANSWER + 1)));
        let known = again(&repeats, phone, "large").await.unwrap();
        assert_eq!(known.unwrap_err().kind, "repeated");
        for n in 0..200 {
            let answer = made("1".repeat(ANSWER / 2));
            first(&repeats, phone, &format!("half {n}")).ended(&answer);
        }
        let known = repeats.known.lock();
        assert!(known.bytes <= BYTES, "{}", known.bytes);
        assert_eq!(known.changes.len(), known.ended.len());
    }
}
