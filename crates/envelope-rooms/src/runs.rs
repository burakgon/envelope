//! What one run of the server leaves on the disk for the next: whether it
//! ended well, and if not, which mailboxes it had just opened by itself. One
//! that makes the whole process break off (by a feed without an end, or a mail
//! server that means harm) would do that after every start, and nobody could
//! get at theirs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

/// After so many runs that broke off within this time (in milliseconds), the
/// next one opens nothing by itself for a while.
const LOOP: usize = 3;
const LATELY: i64 = 10 * 60 * 1000;
/// When more mailboxes than this had just been opened, it says nothing about
/// any one of them that the server broke off.
const FEW: usize = 60;
/// One that had just been opened at so many of these ends waits for its person.
const TWICE: u32 = 2;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// When the runs began that did not end well. This one is among them until
    /// it does.
    began: Vec<i64>,
    /// Opened by the server itself within the last minute.
    trying: HashSet<Uuid>,
    /// At how many bad ends these had just been opened.
    suspects: HashMap<Uuid, u32>,
}

pub(crate) struct Runs {
    file: PathBuf,
    kept: Kept,
    /// Since when those in `trying` are.
    tried: HashMap<Uuid, Instant>,
    broke_off: usize,
    careful: bool,
    ended: bool,
}

impl Runs {
    /// A run begins; `now` in milliseconds since 1970.
    pub fn begin(dir: &Path, now: i64) -> Runs {
        let file = dir.join("runs.json");
        let mut kept = read(&file);
        kept.began.retain(|at| (now - LATELY..=now).contains(at));
        let broke_off = kept.began.len();
        kept.began.push(now);
        let trying = std::mem::take(&mut kept.trying);
        let careful = !trying.is_empty();
        if trying.len() <= FEW {
            for user in trying {
                let times = kept.suspects.entry(user).or_default();
                *times += 1;
                if *times == TWICE {
                    tracing::error!(%user, "the server broke off twice just after it had opened this mailbox: it stays closed until its person comes");
                }
            }
        }
        let runs = Runs {
            file,
            kept,
            tried: HashMap::new(),
            broke_off,
            careful,
            ended: false,
        };
        runs.save();
        runs
    }

    /// How many runs broke off lately, when that is too many.
    pub fn in_a_loop(&self) -> Option<usize> {
        (self.broke_off >= LOOP).then_some(self.broke_off)
    }

    /// Whether the last run broke off just after it had opened mailboxes: then
    /// they are better opened one after the other.
    pub fn careful(&self) -> bool {
        self.careful
    }

    /// The server opens these by itself now.
    pub fn tries(&mut self, users: impl IntoIterator<Item = Uuid>) {
        let now = Instant::now();
        self.tried.extend(users.into_iter().map(|user| (user, now)));
        self.save();
    }

    /// Those that were opened as long ago as this have gone well.
    pub fn went_well(&mut self, after: Duration) {
        let before = self.tried.len();
        self.tried.retain(|_, at| at.elapsed() < after);
        if self.tried.len() < before {
            self.save();
        }
    }

    pub fn tries_any(&self) -> bool {
        !self.tried.is_empty()
    }

    /// Nothing is wrong with this one, or it is gone.
    pub fn trusts(&mut self, user: Uuid) {
        let known = self.kept.suspects.remove(&user).is_some();
        if self.tried.remove(&user).is_some() || known {
            self.save();
        }
    }

    /// Those that are not opened with the others, and whether they are opened
    /// by themselves at all.
    pub fn suspects(&self) -> HashMap<Uuid, bool> {
        let all = self.kept.suspects.iter();
        all.map(|(user, times)| (*user, *times < TWICE)).collect()
    }

    /// This run ends well: somebody stops it.
    pub fn end(&mut self) {
        self.kept.began.clear();
        self.tried.clear();
        self.save();
        self.ended = true;
    }

    /// It is the process that may break off, not the machine: nothing has to
    /// have got to the disk for that.
    fn save(&self) {
        if self.ended {
            return;
        }
        let kept = Kept {
            began: self.kept.began.clone(),
            trying: self.tried.keys().copied().collect(),
            suspects: self.kept.suspects.clone(),
        };
        let new = self.file.with_extension("new");
        let written = serde_json::to_vec(&kept)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&new, text))
            .and_then(|()| std::fs::rename(&new, &self.file));
        if let Err(e) = written {
            tracing::warn!("cannot note how this run goes: {e}");
        }
    }
}

fn read(file: &Path) -> Kept {
    let read = std::fs::read(file).map(|text| serde_json::from_slice(&text));
    match read {
        Ok(Ok(kept)) => kept,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kept::default(),
        Ok(Err(e)) => unknown(&e),
        Err(e) => unknown(&e),
    }
}

fn unknown(e: &dyn std::fmt::Display) -> Kept {
    tracing::warn!("cannot tell how the last run of the server ended: {e}");
    Kept::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60 * 1000;

    #[test]
    fn a_loop_is_three_bad_ends_in_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let begin = |minute| Runs::begin(dir.path(), minute * MINUTE);
        for (minute, broke_off) in [
            (0, None),
            (1, None),
            (2, None),
            (3, Some(3)),
            (10, Some(4)),
            (12, Some(3)),
            (14, None),
        ] {
            assert_eq!(begin(minute).in_a_loop(), broke_off, "{minute}");
        }
        begin(15).end();
        for minute in [15, 16, 17] {
            assert_eq!(begin(minute).in_a_loop(), None);
        }
    }

    #[test]
    fn whoever_was_there_twice_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let begin = || Runs::begin(dir.path(), 0);
        let suspects = |runs: &Runs| {
            let mut all: Vec<_> = runs.suspects().into_iter().collect();
            all.sort();
            all
        };
        let [a, b, c] = [1, 2, 3].map(Uuid::from_u128);
        let mut first = begin();
        assert!(!first.careful());
        first.tries([a, b, c]);
        first.trusts(c);

        let mut second = begin();
        assert!(second.careful());
        assert_eq!(suspects(&second), [(a, true), (b, true)]);
        second.tries([a]);
        second.trusts(a);
        second.tries([b]);

        let mut third = begin();
        assert_eq!(suspects(&third), [(b, false)]);
        // Of so many nobody can tell.
        third.tries((10..=10 + FEW as u128).map(Uuid::from_u128));
        let mut fourth = begin();
        assert!(fourth.careful());
        assert_eq!(suspects(&fourth), [(b, false)]);
        // What ran for a while has nothing to do with it.
        fourth.tries([a]);
        fourth.went_well(Duration::ZERO);
        let mut fifth = begin();
        assert!(!fifth.careful());
        fifth.trusts(b);
        // And what comes after a good end does not count.
        fifth.tries([a]);
        fifth.end();
        fifth.tries([c]);
        let sixth = begin();
        assert!(!sixth.careful());
        assert!(suspects(&sixth).is_empty());
    }

    #[test]
    fn a_file_that_makes_no_sense_stops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["", "{", "[]", r#"{"began": "x"}"#] {
            std::fs::write(dir.path().join("runs.json"), text).unwrap();
            assert!(!Runs::begin(dir.path(), 0).careful(), "{text}");
        }
        // Nor does a disk that takes nothing.
        let mut runs = Runs::begin(&dir.path().join("not there"), 0);
        runs.tries([Uuid::from_u128(1)]);
        assert!(runs.tries_any());
    }
}
