//! A version that has just come is on trial. The one before it stays beside
//! it until the new one has shown that it runs on this computer: a version
//! that ends before that, twice, makes place for the one before again, and is
//! not taken a second time.
//!
//! An Envelope that changes versions by itself needs this. One that does not
//! start could not fetch the version that puts it right, either.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// So often a version may be started without having shown that it runs. The
/// first time can have to do with something else: the graphics card is not
/// used the second time (`drawing.rs`).
pub const STARTS: u32 = 2;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    /// The version on trial.
    #[serde(skip_serializing_if = "Option::is_none")]
    trial: Option<Trial>,
    /// The version that did not run here.
    #[serde(skip_serializing_if = "Option::is_none")]
    refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Trial {
    version: String,
    /// Where it is, and where the one before it is kept.
    file: PathBuf,
    before: PathBuf,
    starts: u32,
}

/// What is known of the versions on this computer (`update.json`).
pub struct Trials(PathBuf);

/// A file or folder beside `file`, of the same name but hidden.
pub fn beside(file: &Path, what: &str) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(format!(".{name}.{what}"))
}

/// Takes a file away, or a folder with all that is in it.
pub fn remove(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path)?.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    }
}

/// Puts `next` in the place of `file`, at once: until then the file stays as
/// it is, also when the computer stops in the middle. Of a folder there is no
/// second name to keep it by, so the one before goes to where it is kept only
/// now. It goes there as it is: it may still run.
pub fn replace(next: &Path, file: &Path) -> io::Result<()> {
    if !file.is_dir() {
        return std::fs::rename(next, file);
    }
    let before = beside(file, "before");
    if before.exists() {
        // The one that ran last is there. This one was never started.
        exchange(next, file)?;
        let _ = remove(next);
        return Ok(());
    }
    std::fs::rename(next, &before)?;
    exchange(&before, file).inspect_err(|_| {
        let _ = std::fs::rename(&before, next);
    })
}

/// Each of two folders gets the place of the other.
fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    match crate::system::place::exchange(one, other) {
        Err(e) if e.kind() == ErrorKind::Unsupported => {}
        done => return done,
    }
    // Not at once, where the disk cannot do that.
    let aside = beside(other, "aside");
    let _ = remove(&aside);
    std::fs::rename(other, &aside)?;
    if let Err(e) = std::fs::rename(one, other) {
        std::fs::rename(&aside, other)?;
        return Err(e);
    }
    std::fs::rename(&aside, one)
}

impl Trials {
    pub fn standard() -> Trials {
        Trials::of(&crate::here::Paths::standard().data)
    }

    pub fn of(data: &Path) -> Trials {
        Trials(data.join("update.json"))
    }

    fn read(&self) -> Kept {
        std::fs::read(&self.0)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    fn write(&self, kept: &Kept) -> io::Result<()> {
        if *kept == Kept::default() {
            return match std::fs::remove_file(&self.0) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        crate::here::write(&self.0, &serde_json::to_vec(kept)?)
    }

    /// `version` is about to take the place of `file` ([`replace`]), which is
    /// kept beside it. Without room for that, there is no way back.
    pub fn begin(&self, file: &Path, version: &str) {
        let before = beside(file, "before");
        // One that waits to be started was never tried: the one that runs is
        // still the one to go back to.
        let waits = matches!(self.read().trial, Some(t) if t.starts == 0 && t.before == before && before.exists());
        if !waits {
            let _ = remove(&before);
            let kept = match file.is_dir() {
                true => Ok(()),
                false => std::fs::hard_link(file, &before)
                    .or_else(|_| std::fs::copy(file, &before).map(|_| ())),
            };
            if let Err(e) = kept {
                tracing::warn!("the version before cannot be kept: {e}");
                let _ = remove(&before);
            }
        }
        let trial = Trial {
            version: version.to_owned(),
            file: file.to_owned(),
            before,
            starts: 0,
        };
        let kept = Kept {
            trial: Some(trial),
            refused: None,
        };
        if let Err(e) = self.write(&kept) {
            tracing::warn!("the new version starts without a trial: {e}");
        }
    }

    /// Version `current` starts. When it has failed to run too often, it has
    /// made place for the one before, whose file this gives.
    pub fn started(&self, current: &str) -> Option<PathBuf> {
        let mut kept = self.read();
        let trial = kept.trial.as_mut()?;
        if trial.version != current {
            // It never came to its place, or another one took it.
            self.over(kept);
            return None;
        }
        if trial.starts >= STARTS {
            return self.go_back();
        }
        trial.starts += 1;
        if let Err(e) = self.write(&kept) {
            tracing::warn!("nobody will know that this version was started: {e}");
        }
        None
    }

    /// Whether a version has yet to show that it runs.
    pub fn is_on(&self) -> bool {
        self.read().trial.is_some()
    }

    /// Version `current` runs.
    pub fn works(&self, current: &str) {
        let kept = self.read();
        if kept.trial.as_ref().is_some_and(|t| t.version == current) {
            self.over(kept);
        }
    }

    fn over(&self, mut kept: Kept) {
        if let Some(trial) = kept.trial.take() {
            let _ = remove(&trial.before);
        }
        if let Err(e) = self.write(&kept) {
            tracing::warn!("the trial of a version does not end: {e}");
        }
    }

    /// The version before takes its place again, and the one on trial is
    /// refused from now on. Gives the file, unless there is no way back.
    pub fn go_back(&self) -> Option<PathBuf> {
        let trial = self.read().trial?;
        let back = match trial.before.is_dir() && trial.file.is_dir() {
            true => exchange(&trial.before, &trial.file).map(|()| {
                let _ = remove(&trial.before);
            }),
            false => std::fs::rename(&trial.before, &trial.file),
        };
        if let Err(e) = back {
            tracing::warn!("there is no version to go back to: {e}");
            self.over(self.read());
            return None;
        }
        tracing::warn!("Envelope {} does not run here", trial.version);
        let kept = Kept {
            trial: None,
            refused: Some(trial.version),
        };
        if let Err(e) = self.write(&kept) {
            tracing::warn!("nobody will know what did not run: {e}");
        }
        Some(trial.file)
    }

    /// The version that did not run here.
    pub fn refused(&self) -> Option<String> {
        self.read().refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where Envelope is one file, or one folder.
    struct Place {
        dir: PathBuf,
        folder: bool,
    }

    /// Everything is so for both.
    fn both(name: &str, run: impl Fn(Place)) {
        for folder in [false, true] {
            let dir = format!("envelope-trial-{name}-{folder}-{}", std::process::id());
            let dir = std::env::temp_dir().join(dir);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let place = Place { dir, folder };
            place.write("Envelope", "one");
            run(place);
        }
    }

    impl Place {
        fn trials(&self) -> Trials {
            Trials::of(&self.dir)
        }
        fn file(&self) -> PathBuf {
            self.dir.join("Envelope")
        }
        fn write(&self, name: &str, content: &str) -> PathBuf {
            let at = self.dir.join(name);
            if self.folder {
                std::fs::create_dir(&at).unwrap();
                std::fs::write(at.join("what"), content).unwrap();
            } else {
                std::fs::write(&at, content).unwrap();
            }
            at
        }
        /// As an update does it.
        fn take(&self, version: &str, content: &str) {
            self.trials().begin(&self.file(), version);
            replace(&self.write("next", content), &self.file()).unwrap();
        }
        fn content(&self) -> String {
            let file = self.file();
            let what = if self.folder { file.join("what") } else { file };
            std::fs::read_to_string(what).unwrap()
        }
        fn files(&self) -> usize {
            std::fs::read_dir(&self.dir).unwrap().count()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_version_that_runs_stays() {
        both("runs", |place| {
            place.take("2.0.0", "two");
            assert!(place.trials().is_on());
            // It ends once, and runs the second time.
            assert_eq!(place.trials().started("2.0.0"), None);
            assert_eq!(place.trials().started("2.0.0"), None);
            place.trials().works("2.0.0");
            assert!(!place.trials().is_on());
            assert_eq!(place.trials().started("2.0.0"), None);
            assert_eq!((place.content().as_str(), place.files()), ("two", 1));
        });
    }

    #[test]
    fn a_version_that_does_not_run_makes_place_for_the_one_before() {
        both("does-not", |place| {
            place.take("2.0.0", "two");
            assert_eq!(place.trials().started("2.0.0"), None);
            assert_eq!(place.trials().started("2.0.0"), None);
            assert_eq!(place.trials().started("2.0.0"), Some(place.file()));
            assert_eq!(place.content(), "one");
            assert_eq!(place.trials().refused().as_deref(), Some("2.0.0"));
            // The one before is not on trial, and the next version gets its own.
            assert_eq!(place.trials().started("1.0.0"), None);
            assert_eq!(place.trials().refused().as_deref(), Some("2.0.0"));
            place.take("3.0.0", "three");
            assert_eq!(place.trials().refused(), None);
            place.trials().works("3.0.0");
            assert_eq!((place.content().as_str(), place.files()), ("three", 1));
        });
    }

    #[test]
    fn the_way_back_leads_to_a_version_that_ran() {
        both("two-at-once", |place| {
            place.take("2.0.0", "two");
            // Before anybody started it, there is another one.
            place.take("3.0.0", "three");
            assert_eq!(place.trials().go_back(), Some(place.file()));
            assert_eq!(place.content(), "one");
            // Asked for again, it gets another trial.
            place.take("3.0.0", "three");
            assert_eq!(place.trials().refused(), None);
            place.trials().works("3.0.0");
            assert_eq!((place.content().as_str(), place.files()), ("three", 1));
        });
    }

    #[test]
    fn a_version_that_never_came_is_forgotten() {
        both("never-came", |place| {
            place.trials().begin(&place.file(), "2.0.0");
            // The computer stopped before it was there.
            assert_eq!(place.trials().started("1.0.0"), None);
            assert_eq!((place.content().as_str(), place.files()), ("one", 1));
            // Another version was put there by hand, whatever the file says.
            std::fs::write(place.dir.join("update.json"), "{").unwrap();
            assert_eq!(place.trials().started("1.0.0"), None);
            assert!(!place.trials().is_on());
        });
    }
}
