//! Attachments and pictures that were looked at, on disk, so that they show
//! at once the next time and offline. The folder is its own index: each file
//! has a folder with what came with it beside it, and the one used longest
//! ago goes first when there is too much.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::files::{About, segment};
use crate::{Client, Failure, Result};

/// What came with a file, beside it.
const ABOUT: &str = ".about";
/// "Used" is not written down more often than this.
const USED_EVERY: Duration = Duration::from_secs(60 * 60);
/// Not counted yet.
const UNKNOWN: u64 = u64::MAX;

/// A file of the cache. It can go at any time; copy what should stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cached {
    pub path: PathBuf,
    /// What it may be shown as, by the server's word.
    pub mime: String,
}

#[derive(Serialize, Deserialize)]
struct Beside {
    name: String,
    mime: String,
    #[serde(default)]
    tag: Option<String>,
}

pub(crate) struct Cache {
    dir: PathBuf,
    limit: u64,
    /// How many bytes there are, about.
    size: AtomicU64,
    /// Files on their way, so that each is fetched once.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Cache {
    pub fn new(dir: PathBuf, limit: u64) -> Cache {
        Cache {
            dir,
            limit,
            size: AtomicU64::new(UNKNOWN),
            turns: Mutex::default(),
        }
    }

    /// The folder of a file, by where it comes from.
    fn place(&self, path: &str) -> PathBuf {
        let hash = Sha256::digest(path.as_bytes());
        let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(name)
    }

    async fn find(&self, path: &str) -> Option<(Cached, Option<String>)> {
        let place = self.place(path);
        tokio::task::spawn_blocking(move || find(&place))
            .await
            .ok()?
    }

    /// Takes a file in that was fetched to `from`.
    async fn put(&self, path: &str, from: PathBuf, about: About) -> io::Result<Cached> {
        let place = self.place(path);
        let (cached, size) = tokio::task::spawn_blocking(move || put(&place, &from, about))
            .await
            .map_err(io::Error::other)??;
        let known = self.size.load(Ordering::Relaxed);
        if known == UNKNOWN || known.saturating_add(size) > self.limit {
            let (dir, limit) = (self.dir.clone(), self.limit);
            let kept = cached.path.parent().map(Path::to_owned);
            let left = tokio::task::spawn_blocking(move || sweep(&dir, limit, kept.as_deref()))
                .await
                .map_err(io::Error::other)??;
            self.size.store(left, Ordering::Relaxed);
        } else {
            self.size.fetch_add(size, Ordering::Relaxed);
        }
        Ok(cached)
    }

    /// Forgets everything.
    pub async fn clear(&self) {
        self.size.store(UNKNOWN, Ordering::Relaxed);
        match tokio::fs::remove_dir_all(&self.dir).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(
                    "files of the mailbox are still in {}: {e}",
                    self.dir.display()
                );
            }
            _ => {}
        }
    }
}

fn find(place: &Path) -> Option<(Cached, Option<String>)> {
    let about = place.join(ABOUT);
    let beside: Beside = serde_json::from_slice(&std::fs::read(&about).ok()?).ok()?;
    let path = place.join(&beside.name);
    if !path.is_file() {
        return None;
    }
    let long_ago = std::fs::metadata(&about)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|past| past > USED_EVERY));
    if long_ago {
        let used = std::fs::File::options()
            .append(true)
            .open(&about)
            .and_then(|f| f.set_modified(SystemTime::now()));
        if let Err(e) = used {
            tracing::debug!("a use of a cached file was not written down: {e}");
        }
    }
    let cached = Cached {
        path,
        mime: beside.mime,
    };
    Some((cached, beside.tag))
}

fn put(place: &Path, from: &Path, about: About) -> io::Result<(Cached, u64)> {
    let beside = Beside {
        name: about.name.unwrap_or_else(|| "file".into()),
        mime: about.mime,
        tag: about.tag,
    };
    if place.exists() {
        std::fs::remove_dir_all(place)?;
    }
    std::fs::create_dir_all(place)?;
    let path = place.join(&beside.name);
    std::fs::rename(from, &path)?;
    let size = std::fs::metadata(&path)?.len();
    // Last, as it is what says that the file is there.
    std::fs::write(place.join(ABOUT), serde_json::to_vec(&beside)?)?;
    let cached = Cached {
        path,
        mime: beside.mime,
    };
    Ok((cached, size))
}

/// Deletes what was used longest ago until a tenth is free, but not `kept`;
/// and what is not complete. How many bytes are left.
fn sweep(dir: &Path, limit: u64, kept: Option<&Path>) -> io::Result<u64> {
    let mut all = Vec::new();
    let mut size = 0;
    for entry in std::fs::read_dir(dir)? {
        let place = entry?.path();
        let Ok(files) = std::fs::read_dir(&place) else {
            continue;
        };
        let bytes: u64 = files
            .filter_map(|f| Some(f.ok()?.metadata().ok()?.len()))
            .sum();
        let used = std::fs::metadata(place.join(ABOUT)).and_then(|m| m.modified());
        size += bytes;
        all.push((used.unwrap_or(SystemTime::UNIX_EPOCH), bytes, place));
    }
    if size <= limit {
        return Ok(size);
    }
    all.sort();
    for (_, bytes, place) in all {
        if size <= limit / 10 * 9 {
            break;
        }
        if Some(place.as_path()) != kept && std::fs::remove_dir_all(&place).is_ok() {
            size -= bytes;
        }
    }
    Ok(size)
}

impl Client {
    /// An attachment. `version` says which one the number means (numbers are
    /// used again): such a file never changes, and is not asked for twice.
    pub async fn attachment(&self, id: i64, version: Option<&str>) -> Result<Cached> {
        self.cached(&format!("/api/attachments/{id}"), version)
            .await
    }

    /// A picture in the text of a message, by its content id.
    pub async fn inline(&self, message: i64, cid: &str, version: Option<&str>) -> Result<Cached> {
        let path = format!("/api/inline/{message}/{}", segment(cid));
        self.cached(&path, version).await
    }

    async fn cached(&self, path: &str, version: Option<&str>) -> Result<Cached> {
        let path = match version {
            Some(version) => format!("{path}?v={}", segment(version)),
            None => path.to_owned(),
        };
        let cache = &self.inner.cache;
        let turn = cache.turns.lock().entry(path.clone()).or_default().clone();
        let result = {
            let _turn = turn.lock().await;
            self.cached_in_turn(cache, &path, version.is_some()).await
        };
        // The last one closes the door.
        let mut turns = cache.turns.lock();
        if Arc::strong_count(&turn) <= 2 {
            turns.remove(&path);
        }
        drop(turns);
        result
    }

    async fn cached_in_turn(&self, cache: &Cache, path: &str, for_good: bool) -> Result<Cached> {
        let found = cache.find(path).await;
        if let Some((cached, _)) = &found
            && for_good
        {
            return Ok(cached.clone());
        }
        let not_kept = |e: io::Error| Failure::new("error", format!("could not save: {e}"));
        make_dir(&cache.dir).await.map_err(not_kept)?;
        let partial = crate::files::Partial::beside(&cache.dir.join("x"));
        let known = found.as_ref().and_then(|(_, tag)| tag.as_deref());
        match self.fetch(path, partial.path(), true, known).await {
            Ok(Some(about)) => {
                let from = partial.path().to_owned();
                cache.put(path, from, about).await.map_err(not_kept)
            }
            // What is here is still good.
            Ok(None) => found
                .map(|(cached, _)| cached)
                .ok_or_else(|| Failure::new("notFound", "This attachment is not available.")),
            // Better the one from before than none.
            Err(e) if e.is_network() => found.map(|(cached, _)| cached).ok_or(e),
            Err(e) => Err(e),
        }
    }
}

/// The folder, for nobody else to look into.
async fn make_dir(dir: &Path) -> io::Result<()> {
    let mut builder = tokio::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(dir).await
}
