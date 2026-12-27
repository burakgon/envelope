//! Brings a database back from the store.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures::{StreamExt, TryStreamExt};
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt};
use uuid::Uuid;

use crate::entry::{Digest, Entry, PART, Place};
use crate::hooks::Hooks;
use crate::local::{
    FileIs, Local, Stamp, State, StateFile, Tail, private, sync_directory, unfinished,
};
use crate::log::beside;
use crate::store::{DOWNLOADS, Numbered, PARTS, numbered, read, room, tail};
use crate::{Error, Result, blocking, unix_ms};

/// Entries fetched at once. Most are small, and it is the waiting for each
/// that takes the time.
const ENTRIES_AT_ONCE: usize = 32;
/// Parts of a large one fetched at once, which are megabytes each. More would
/// only wait for the disk.
const PARTS_AT_ONCE: usize = 4;

/// Brings the database at `to` to its newest state in the store. A file that
/// is there already is used as far as it is the same history, so that opening
/// a mailbox on the machine it was last open on copies nothing. False when the
/// store has no such database; what is at `to` then stays as it is.
///
/// Changes that never reached the store are kept if nobody else went on with
/// the database since, and lost if somebody did.
///
/// Nobody may have the database open. If it is replicated here, in this process
/// or another, this waits a moment and then fails.
pub async fn restore(store: &dyn ObjectStore, prefix: &ObjectPath, to: &Path) -> Result<bool> {
    restore_with(store, prefix, to, &Hooks::none()).await
}

pub(crate) async fn restore_with(
    store: &dyn ObjectStore,
    prefix: &ObjectPath,
    to: &Path,
    hooks: &Hooks,
) -> Result<bool> {
    let place = Place::new(prefix);
    let database = to.to_path_buf();
    let mut here = blocking(move || Here::open(database)).await?;
    let mut tries = 0;
    loop {
        match here.renew(store, &place, hooks).await {
            // While we looked, entries may have been added, and old ones
            // deleted. Then it is all there on a second look.
            Err(Error::Damaged(why)) if tries < 3 && !hooks.dead() => {
                tracing::warn!(%prefix, "restoring again: {why}");
                tries += 1;
                tokio::time::sleep(Duration::from_millis(100 << tries)).await;
            }
            result => return result,
        }
    }
}

/// Puts the database as it was at `time` into a new file at `to`. False when
/// the store has nothing that old. The file is a copy to look at or to take
/// things from: it is not taken for the newest state of the database.
pub async fn restore_at(
    store: &dyn ObjectStore,
    prefix: &ObjectPath,
    to: &Path,
    time: SystemTime,
) -> Result<bool> {
    let until = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_millis() as u64);
    let to = to.to_path_buf();
    if to.try_exists()? {
        return Err(Error::Io(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists already", to.display()),
        )));
    }
    let place = Place::new(prefix);
    let temporary = unfinished(&to);
    let found = fetch(store, &place, Some(until), &temporary, &Hooks::none()).await?;
    blocking(move || {
        if found.is_some() {
            std::fs::rename(&temporary, &to)?;
            sync_directory(&to)?;
        } else {
            remove(&temporary)?;
        }
        Ok(found.is_some())
    })
    .await
}

/// The place that is being restored to.
struct Here {
    database: PathBuf,
    // Taken along into the blocking calls that write it.
    file: Arc<std::sync::Mutex<StateFile>>,
    state: Option<State>,
}

impl Here {
    fn open(database: PathBuf) -> Result<Here> {
        if let Some(parent) = database.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (file, state) = StateFile::open(&database)?;
        Ok(Here {
            database,
            file: Arc::new(file.into()),
            state,
        })
    }

    async fn write(&mut self, state: State) -> Result<()> {
        let file = self.file.clone();
        let state = blocking(move || {
            let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
            file.write(&state)?;
            Ok(state)
        })
        .await?;
        self.state = Some(state);
        Ok(())
    }

    async fn renew(
        &mut self,
        store: &dyn ObjectStore,
        place: &Place,
        hooks: &Hooks,
    ) -> Result<bool> {
        let (database, state) = (self.database.clone(), self.state.clone());
        let local = blocking(move || Ok(Local::look(&database, state.as_ref())?)).await?;
        if let (Some(local), Some(state)) = (local, self.state.clone()) {
            let newest = tail(store, place, state.seen.as_ref()).await?;
            let Some(newest) = newest else {
                return self.nothing(&local, hooks).await;
            };
            let seen = newest.clone();
            let (local, ahead) = blocking(move || {
                let ahead = local.ahead_of(&seen)?;
                Ok((local, ahead))
            })
            .await?;
            let (name, seq) = (&place.prefix, newest.header.seq);
            tracing::debug!("{name}: the store is at entry {seq}, new here is {ahead:?}");
            if ahead.is_some() {
                self.write(State {
                    copy: local.copy,
                    unclear: state.unclear,
                    // How far a checkpoint got is known now.
                    moving: None,
                    used: state.used,
                    file: local.file,
                    torn: false,
                    seen: Some(newest),
                    seen_at: unix_ms() / 1000,
                })
                .await?;
                return Ok(true);
            }
            if newest.header.changed == 0 {
                return self.nothing(&local, hooks).await;
            }
            if let Some(file) = &local.file
                && self.forward(store, place, file, hooks).await?
            {
                return Ok(true);
            }
        }

        let temporary = unfinished(&self.database);
        let found = fetch(store, place, None, &temporary, hooks).await;
        let newest = match found {
            Ok(Some(newest)) => newest,
            nothing => {
                blocking(move || Ok(remove(&temporary)?)).await?;
                if matches!(nothing, Ok(None)) && self.state.as_ref().is_some_and(|s| s.torn) {
                    // It had not come to putting anything here.
                    self.write(State::new()).await?;
                }
                return nothing.map(|_| false);
            }
        };
        hooks.point("restore: fetched")?;
        self.clear(hooks).await?;
        let database = self.database.clone();
        blocking(move || {
            std::fs::rename(&temporary, &database)?;
            Ok(sync_directory(&database)?)
        })
        .await?;
        hooks.point("restore: renamed")?;
        self.done(newest).await?;
        Ok(true)
    }

    /// The store has nothing. What an interrupted restore left here is not a
    /// database either; anything else stays.
    async fn nothing(&mut self, local: &Local, hooks: &Hooks) -> Result<bool> {
        if local.torn {
            self.clear(hooks).await?;
            let database = self.database.clone();
            blocking(move || {
                remove(&database)?;
                Ok(sync_directory(&database)?)
            })
            .await?;
            self.write(State::new()).await?;
        } else {
            local.sound()?;
        }
        Ok(false)
    }

    /// Makes the files here worthless, before they are changed, and takes the
    /// log away: SQLite would put it into any database it finds beside it.
    async fn clear(&mut self, hooks: &Hooks) -> Result<()> {
        self.write(State {
            torn: true,
            ..State::new()
        })
        .await?;
        hooks.point("restore: torn")?;
        let database = self.database.clone();
        blocking(move || {
            for suffix in ["-wal", "-shm", "-journal"] {
                remove(&beside(&database, suffix))?;
            }
            Ok(sync_directory(&database)?)
        })
        .await?;
        hooks.point("restore: without its log")
    }

    /// The file is now the state after `newest`.
    async fn done(&mut self, newest: Tail) -> Result<()> {
        let database = self.database.clone();
        let stamp = blocking(move || Ok(Stamp::of(&database)?)).await?;
        let copy = self.state.as_ref().map_or_else(Uuid::now_v7, |s| s.copy);
        self.write(State {
            copy,
            file: stamp.map(|stamp| FileIs {
                seq: newest.header.seq,
                digest: newest.digest,
                changed: newest.header.changed,
                stamp,
            }),
            moving: None,
            used: None,
            unclear: 0,
            torn: false,
            seen: Some(newest),
            seen_at: unix_ms() / 1000,
        })
        .await
    }

    /// Writes what came after into the file that is here. False when that is
    /// not possible, or not worth it; the file is then as it was.
    async fn forward(
        &mut self,
        store: &dyn ObjectStore,
        place: &Place,
        from: &FileIs,
        hooks: &Hooks,
    ) -> Result<bool> {
        let entries = numbered(store, &place.log, Some(from.seq)).await?;
        if !follow(&entries, from.seq + 1) {
            return Ok(false);
        }
        let bytes: u64 = entries.iter().map(|e| e.size).sum();
        let length = std::fs::metadata(&self.database)?.len();
        if bytes > length.max(PART as u64) {
            return Ok(false);
        }
        // The first one tells whether it is the same history.
        let next = read(store, &place.entry(from.seq + 1)).await?;
        if next.is_none_or(|e| e.header.before != from.digest) {
            return Ok(false);
        }
        self.clear(hooks).await?;
        let database = self.database.clone();
        let file =
            blocking(move || Ok(OpenOptions::new().read(true).write(true).open(database)?)).await?;
        let target = Target::new(file);
        let found = replay(store, place, entries, Some(from.digest), None, &target).await?;
        hooks.point("restore: brought forward")?;
        target.finish().await?;
        let newest = found.ok_or_else(|| Error::Damaged("there is nothing to add".into()))?;
        self.done(newest).await?;
        Ok(true)
    }
}

/// Whether the entries go on from `next` without a gap.
fn follow(entries: &[Numbered], next: u64) -> bool {
    !entries.is_empty() && entries.iter().zip(next..).all(|(e, seq)| e.seq == seq)
}

/// Builds the newest state, or the last one up to `until`, in a new file at
/// `to`. None when there is none.
async fn fetch(
    store: &dyn ObjectStore,
    place: &Place,
    until: Option<u64>,
    to: &Path,
    hooks: &Hooks,
) -> Result<Option<Tail>> {
    let mut snapshots = numbered(store, &place.snapshots, None).await?;
    let mut damage = None;
    // The newest snapshot that is good, with all that came after it. An older
    // one leads to the same state, only later; and so does the very beginning,
    // while that is still there.
    loop {
        let base = match snapshots.pop() {
            None => None,
            Some(snapshot) => match read(store, &place.snapshot(snapshot.seq)).await {
                Ok(Some(e)) if until.is_some_and(|until| e.header.time > until) => continue,
                Ok(Some(e)) if e.header.whole => Some(e),
                Ok(_) => continue,
                Err(Error::Damaged(why)) => {
                    tracing::error!("a snapshot is damaged, trying an older one: {why}");
                    damage.get_or_insert(why);
                    continue;
                }
                Err(e) => return Err(e),
            },
        };
        let first = base.is_none();
        match build(store, place, base, until, to, hooks).await {
            Err(Error::Damaged(why)) if !first && !hooks.dead() => {
                tracing::error!("a snapshot leads nowhere, trying an older one: {why}");
                damage.get_or_insert(why);
            }
            Err(Error::Damaged(why)) => {
                return Err(Error::Damaged(damage.unwrap_or(why)));
            }
            Ok(None) => return damage.map_or(Ok(None), |why| Err(Error::Damaged(why))),
            result => return result,
        }
    }
}

async fn build(
    store: &dyn ObjectStore,
    place: &Place,
    base: Option<Entry>,
    until: Option<u64>,
    to: &Path,
    hooks: &Hooks,
) -> Result<Option<Tail>> {
    // With the entry the snapshot shows, which has to be the same history.
    let first = base.as_ref().map_or(1, |b| b.header.seq);
    let entries = numbered(store, &place.log, Some(first - 1)).await?;
    if entries.is_empty() && base.is_none() {
        return Ok(None);
    }
    if !follow(&entries, first) {
        if base.is_none() && until.is_some() {
            return Ok(None);
        }
        return Err(Error::Damaged(format!("entry {first} or later is gone")));
    }
    let path = to.to_path_buf();
    let file = blocking(move || {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(true);
        private(&mut options);
        Ok(options.open(path)?)
    })
    .await?;
    let target = Target::new(file);
    let mut before = Some(Digest::default());
    if let Some(base) = &base {
        target.apply(store, place, base).await?;
        before = None;
        hooks.point("restore: snapshot written")?;
    }
    let snapshot = base.map(|b| b.header);
    let mut entries = entries;
    let mut newest = None;
    if let Some(snapshot) = snapshot {
        let shown = entries.remove(0);
        let entry = read(store, &place.entry(shown.seq))
            .await?
            .filter(|e| e.digest == snapshot.before)
            .ok_or_else(|| Error::Damaged("a snapshot is of another history".into()))?;
        before = Some(entry.digest);
        newest = Some(Tail {
            header: entry.header,
            digest: entry.digest,
        });
    }
    let later = replay(store, place, entries, before, until, &target).await?;
    let newest = later.or(newest).filter(|t| t.header.changed > 0);
    if newest.is_some() {
        target.finish().await?;
    }
    Ok(newest)
}

/// Applies entries in order, up to a time; gives the last one of them.
async fn replay(
    store: &dyn ObjectStore,
    place: &Place,
    entries: Vec<Numbered>,
    before: Option<Digest>,
    until: Option<u64>,
    target: &Target,
) -> Result<Option<Tail>> {
    let mut newest: Option<Tail> = None;
    let mut before = before.unwrap_or_default();
    let mut coming = futures::stream::iter(entries)
        .map(|e| async move {
            let room = room(&DOWNLOADS, e.size as usize).await;
            (room, e.seq, read(store, &place.entry(e.seq)).await)
        })
        .buffered(ENTRIES_AT_ONCE);
    while let Some((_room, seq, entry)) = coming.next().await {
        let entry = entry?.ok_or_else(|| Error::Damaged(format!("entry {seq} is gone")))?;
        if until.is_some_and(|until| entry.header.time > until) {
            break;
        }
        if entry.header.before != before {
            return Err(Error::Damaged(format!("entry {seq} is of another history")));
        }
        target.apply(store, place, &entry).await?;
        before = entry.digest;
        newest = Some(Tail {
            header: entry.header,
            digest: entry.digest,
        });
    }
    Ok(newest)
}

/// The database file being written.
struct Target {
    file: Arc<File>,
}

impl Target {
    fn new(file: File) -> Target {
        Target {
            file: Arc::new(file),
        }
    }

    async fn apply(&self, store: &dyn ObjectStore, place: &Place, entry: &Entry) -> Result<()> {
        let header = &entry.header;
        if header.count == 0 {
            return Ok(());
        }
        let page_size = header.page_size as usize;
        let length = u64::from(header.size) * page_size as u64;
        if header.whole {
            let file = self.file.clone();
            blocking(move || Ok(file.set_len(0)?)).await?;
        }
        let pages: Arc<[u32]> = entry.pages.as_slice().into();
        if let Some(id) = header.outside {
            let path = place.data(header.seq, id);
            let (total, part) = (header.bytes(), u64::from(entry.part));
            let (path, pages) = (&path, &pages);
            futures::stream::iter(entry.parts.iter().enumerate().map(Ok))
                .try_for_each_concurrent(PARTS_AT_ONCE, |(i, digest)| async move {
                    let start = i as u64 * part;
                    let end = total.min(start + part);
                    let _room = room(&PARTS, (end - start) as usize).await;
                    let data = match store.get_range(path, start..end).await {
                        Err(object_store::Error::NotFound { .. }) => {
                            return Err(Error::Damaged(format!("{path} is gone")));
                        }
                        data => data?,
                    };
                    let (file, pages, digest) = (self.file.clone(), pages.clone(), *digest);
                    let name = path.clone();
                    blocking(move || {
                        if Digest::of(&data) != digest {
                            return Err(Error::Damaged(format!("{name} is damaged in part {i}")));
                        }
                        Ok(write(&file, page_size, &pages, start, &data)?)
                    })
                    .await
                })
                .await?;
        } else {
            let (file, data) = (self.file.clone(), entry.data.clone());
            blocking(move || Ok(write(&file, page_size, &pages, 0, &data)?)).await?;
        }
        // Cuts off what a shrinking database left; pages at the end that were
        // never written are zero.
        let file = self.file.clone();
        blocking(move || Ok(file.set_len(length)?)).await
    }

    async fn finish(&self) -> Result<()> {
        let file = self.file.clone();
        blocking(move || Ok(file.sync_all()?)).await
    }
}

/// Writes page data that starts at `start` in that of an entry, whose pages
/// are `pages`, or if there are none, all.
fn write(file: &File, page_size: usize, pages: &[u32], start: u64, data: &Bytes) -> io::Result<()> {
    if pages.is_empty() {
        return write_at(file, data, start);
    }
    let first = (start / page_size as u64) as usize;
    let mut pages = pages
        .get(first..first + data.len() / page_size)
        .ok_or_else(|| io::Error::other("page data without page numbers"))?;
    let mut data = &data[..];
    while let Some(&page) = pages.first() {
        // Those that follow each other go in one write.
        let run = pages
            .iter()
            .zip(page..)
            .take_while(|(a, b)| *a == b)
            .count();
        let (now, later) = data.split_at(run * page_size);
        write_at(file, now, u64::from(page - 1) * page_size as u64)?;
        pages = &pages[run..];
        data = later;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, data: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, offset)
}

#[cfg(windows)]
fn write_at(file: &File, mut data: &[u8], mut offset: u64) -> io::Result<()> {
    while !data.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, data, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
        offset += n as u64;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Deletes the copies of a database. Whoever still replicates it should have
/// stopped before; what they store meanwhile is deleted as well.
pub async fn erase(store: &dyn ObjectStore, prefix: &ObjectPath) -> Result<()> {
    for _ in 0..10 {
        let found: Vec<ObjectPath> = store
            .list(Some(prefix))
            .map_ok(|meta| meta.location)
            .try_collect()
            .await?;
        if found.is_empty() {
            return Ok(());
        }
        crate::store::delete(store, found).await?;
    }
    Err(Error::Damaged(
        "somebody goes on storing what is being erased".into(),
    ))
}
