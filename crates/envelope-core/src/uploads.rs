//! Files of a hosted engine (docs/CLOUD.md). What people send waits in
//! [`Engine::files_dir`] as `<id>/<name>`, which the interface calls
//! `upload:<id>/<name>`, and files the engine makes for them are put there
//! too. Only the database moves with a mailbox: what drafts refer to is kept
//! in it (table `uploads`) and comes back from there. The rest goes after a
//! day.

use std::collections::HashSet;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::DraftInput;

/// What the files of one mailbox may take on a server together: those sent to
/// it, and those it made.
pub const FILES: u64 = 500 << 20;
/// A small file counts for this much, and so does a folder: a disk holds only
/// so many of them, and [`taken`] goes through them all.
pub const SMALLEST: u64 = 64 << 10;
/// Files nothing refers to are kept this long.
const KEEP: Duration = Duration::from_secs(24 * 3600);
/// Attachments of encrypted mail, decrypted to be fetched, are kept this long.
const KEEP_DECRYPTED: Duration = Duration::from_secs(3600);
/// How much of a person's downloaded attachments and messages is kept.
const MAX_CACHE: u64 = 512 << 20;
/// So much newly downloaded, and the size is looked at before its time.
const CACHE_STEP: u64 = 64 << 20;
/// How often a hosted engine looks for files to delete.
const TIDY: Duration = Duration::from_secs(3600);
/// Longest name of a file on disk, in bytes (file systems take 255).
const MAX_NAME: usize = 200;

/// A file name (from mail, mostly) that stays inside its folder: without
/// separators and control characters, and no longer than file systems take.
pub fn safe_file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if matches!(safe.trim(), "" | "." | "..") {
        return "attachment".to_string();
    }
    if safe.len() <= MAX_NAME {
        return safe;
    }
    // The end says what kind of file it is.
    let ending = safe
        .rfind('.')
        .map(|i| &safe[i..])
        .filter(|e| e.len() <= 16)
        .unwrap_or_default();
    let stem = &safe[..safe.len() - ending.len()];
    let cut = stem.floor_char_boundary(MAX_NAME - ending.len());
    format!("{}{ending}", &stem[..cut])
}

/// How much of [`FILES`] is in `dir`; links are not followed.
pub fn taken(dir: &Path) -> io::Result<u64> {
    let mut sum = 0;
    let Some(entries) = unless_gone(std::fs::read_dir(dir))? else {
        return Ok(sum);
    };
    for entry in entries {
        let Some(entry) = unless_gone(entry)? else {
            break;
        };
        let Some(meta) = unless_gone(entry.metadata())? else {
            continue;
        };
        let size = if meta.is_dir() {
            taken(&entry.path())?
        } else {
            meta.len()
        };
        sum += size.max(SMALLEST);
    }
    Ok(sum)
}

/// None for what is not there, or was deleted a moment ago.
fn unless_gone<T>(found: io::Result<T>) -> io::Result<Option<T>> {
    match found {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        found => found.map(Some),
    }
}

/// The name a file of a hosted engine gets on disk. Characters that look
/// like separators, separate lines or turn the text around mean nothing to
/// the file system, but no path here needs them.
fn disk_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| match c {
            // ⁄ ∕ ⧸ ⟋ ╱ ／ and ∖ ⧵ ⧹ ⟍ ╲ ﹨ ＼
            '\u{2044}' | '\u{2215}' | '\u{29f8}' | '\u{27cb}' | '\u{2571}' | '\u{ff0f}'
            | '\u{2216}' | '\u{29f5}' | '\u{29f9}' | '\u{27cd}' | '\u{2572}' | '\u{fe68}'
            | '\u{ff3c}'
            // Line and paragraph separators, and what changes the direction.
            | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}'
            | '\u{feff}' => '_',
            c => c,
        })
        .collect();
    safe_file_name(&plain)
}

/// `upload:<id>/<name>` taken apart, when it is one an engine has given out.
fn parse(path: &str) -> Option<(Uuid, &str)> {
    let (id, name) = path.strip_prefix("upload:")?.split_once('/')?;
    let id = Uuid::try_parse(id).ok()?;
    (disk_name(name) == name).then_some((id, name))
}

fn refused() -> Error {
    Error::Invalid("This file is not available. Add it again.".into())
}

/// Whether `<id>/<name>` is a file, neither of them a link to somewhere else.
fn is_plain(file: &Path) -> bool {
    let kind = |path: &Path| std::fs::symlink_metadata(path).map(|m| m.file_type());
    file.parent()
        .is_some_and(|dir| kind(dir).is_ok_and(|k| k.is_dir()))
        && kind(file).is_ok_and(|k| k.is_file())
}

/// Writes a file in one go: nobody sees half of it.
fn write_whole(file: &Path, data: &[u8]) -> Result<()> {
    let dir = file.parent().ok_or_else(refused)?;
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!(".{}.part", Uuid::new_v4().simple()));
    let written = std::fs::File::create(&part)
        .and_then(|mut f| f.write_all(data))
        .and_then(|()| std::fs::rename(&part, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    Ok(written?)
}

/// Runs `f`, which may take a while, without holding up the other tasks of
/// a server's thread. Elsewhere (tests, threads made to wait) it just runs.
pub(crate) fn blocking<T>(f: impl FnOnce() -> T) -> T {
    let flavor = tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor());
    match flavor {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// A file a draft refers to, on its way into the database.
pub(crate) struct Upload {
    id: String,
    name: String,
    data: Vec<u8>,
}

/// Keeps the files a draft refers to, in the transaction that stores it.
pub(crate) fn keep(tx: &Transaction<'_>, uploads: &[Upload]) -> Result<()> {
    for u in uploads {
        tx.execute(
            "INSERT OR IGNORE INTO uploads (id, name, data, created_at) VALUES (?, ?, ?, ?)",
            params![u.id, u.name, u.data, now_ms()],
        )?;
    }
    Ok(())
}

/// Ids of the files drafts refer to. A message in the outbox is rendered
/// already, and its draft stays until it is sent.
fn in_use(c: &Connection) -> Result<HashSet<String>> {
    let mut st = c.prepare_cached(
        "SELECT DISTINCT json_extract(a.value, '$.path')
         FROM drafts d, json_each(CASE WHEN json_valid(d.data) THEN d.data ELSE '{}' END, '$.attachments') a
         WHERE json_extract(a.value, '$.path') LIKE 'upload:%'",
    )?;
    let paths = st.query_map([], |r| r.get::<_, String>(0))?;
    let mut ids = HashSet::new();
    for path in paths {
        if let Some((id, _)) = parse(&path?) {
            ids.insert(id.simple().to_string());
        }
    }
    Ok(ids)
}

/// Kept files no draft refers to any more.
fn unused(c: &Connection) -> Result<Vec<String>> {
    let mut st = c.prepare_cached("SELECT id FROM uploads")?;
    let kept: Vec<String> = st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if kept.is_empty() {
        return Ok(kept);
    }
    let used = in_use(c)?;
    Ok(kept.into_iter().filter(|id| !used.contains(id)).collect())
}

fn drop_unused(tx: &Transaction<'_>) -> Result<()> {
    crate::db::use_reserve(tx)?;
    for id in unused(tx)? {
        tx.execute("DELETE FROM uploads WHERE id = ?", [id])?;
    }
    Ok(())
}

impl Engine {
    /// Where files sent to a hosted engine wait, and files made by it are
    /// fetched from: `<id>/<name>`.
    pub fn files_dir(&self) -> PathBuf {
        self.paths.cache.join("files")
    }

    /// A place for a new file in [`Engine::files_dir`]: `<id>/<name>`, with a
    /// name that is safe there, and where that is on disk. The interface
    /// can send it back as `upload:<id>/<name>`.
    pub fn new_file(&self, name: &str) -> Result<(String, PathBuf)> {
        let id = Uuid::new_v4().simple().to_string();
        let name = disk_name(name);
        let dir = self.files_dir().join(&id);
        std::fs::create_dir_all(&dir)?;
        Ok((format!("{id}/{name}"), dir.join(name)))
    }

    /// The file behind a path the interface sent. On a computer that is the
    /// path itself; a hosted engine takes only `upload:<id>/<name>`, a file in
    /// [`Engine::files_dir`] that is really there (or comes back from the
    /// database), so that nobody reads the server's own files.
    pub fn local_file(&self, path: &str) -> Result<PathBuf> {
        if !self.hosted {
            return Ok(PathBuf::from(path));
        }
        let (id, name) = parse(path).ok_or_else(refused)?;
        let file = self.upload_path(id, name);
        if is_plain(&file) || blocking(|| self.bring_back(id, name, &file))? {
            Ok(file)
        } else {
            Err(refused())
        }
    }

    /// The file to read behind a path a caller has from the interface, by the
    /// same rule. envelope-api looks files up before it calls: where one is in
    /// [`Engine::files_dir`] will do as well.
    pub(crate) fn given_file(&self, path: &Path) -> Result<PathBuf> {
        if !self.hosted {
            return Ok(path.to_path_buf());
        }
        let text = |p: &Path| p.to_str().map(str::to_owned).ok_or_else(refused);
        match path.strip_prefix(self.files_dir()) {
            Ok(file) => self.local_file(&format!("upload:{}", text(file)?)),
            Err(_) => self.local_file(&text(path)?),
        }
    }

    /// What an error may call such a file: nobody needs to know where a
    /// server keeps it.
    pub(crate) fn shown_file<'a>(&self, path: &'a Path) -> &'a Path {
        match path.file_name() {
            Some(name) if self.hosted => Path::new(name),
            _ => path,
        }
    }

    fn upload_path(&self, id: Uuid, name: &str) -> PathBuf {
        self.files_dir().join(id.simple().to_string()).join(name)
    }

    /// Writes a file the database keeps to its place again. Whether it did.
    fn bring_back(&self, id: Uuid, name: &str, file: &Path) -> Result<bool> {
        // Something else is in its place, or the file by now: another request
        // for it was quicker.
        if file.symlink_metadata().is_ok()
            || file
                .parent()
                .is_some_and(|dir| dir.symlink_metadata().is_ok_and(|m| !m.is_dir()))
        {
            return Ok(is_plain(file));
        }
        let data: Option<Vec<u8>> = self.db.read(|c| {
            Ok(c.query_row(
                "SELECT data FROM uploads WHERE id = ? AND name = ?",
                params![id.simple().to_string(), name],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        match data {
            Some(data) => write_whole(file, &data).map(|()| true),
            None => Ok(false),
        }
    }

    /// The files `draft` refers to that the database does not have yet
    /// (nothing on a computer: they are the person's own).
    pub(crate) fn uploads_to_keep(&self, draft: &DraftInput) -> Result<Vec<Upload>> {
        let mut new = Vec::new();
        if !self.hosted {
            return Ok(new);
        }
        for a in &draft.attachments {
            let Some((id, name)) = a.path.as_deref().and_then(parse) else {
                continue;
            };
            let file = self.upload_path(id, name);
            let id = id.simple().to_string();
            let kept: bool = self.db.read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS (SELECT 1 FROM uploads WHERE id = ?)",
                    [&id],
                    |r| r.get(0),
                )?)
            })?;
            // One that is gone is missed when the draft is sent, not now:
            // the text matters more.
            if !kept && is_plain(&file) {
                new.push(Upload {
                    id,
                    name: name.to_string(),
                    data: blocking(|| std::fs::read(&file))?,
                });
            }
        }
        Ok(new)
    }

    /// Lets go of kept files after a draft is done with. On disk they stay
    /// for their day.
    pub(crate) fn drop_unused_uploads(&self) {
        let dropped = self.db.read(unused).and_then(|ids| {
            if ids.is_empty() {
                Ok(())
            } else {
                self.db.write(drop_unused)
            }
        });
        if let Err(e) = dropped {
            tracing::debug!("files of drafts: {e}");
        }
    }

    /// A cached file is used again: the least recently used go first.
    pub(crate) fn cache_used(&self, file: &Path) {
        if self.hosted
            && let Ok(f) = std::fs::File::options().append(true).open(file)
        {
            let _ = f.set_modified(SystemTime::now());
        }
    }

    /// So many bytes were added to the cache.
    pub(crate) fn cache_grew(&self, bytes: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        let added = self.cache_added.fetch_add(bytes as u64, Relaxed) + bytes as u64;
        if self.hosted && added >= CACHE_STEP {
            self.cache_added.store(0, Relaxed);
            self.tidy_wake.notify_one();
        }
    }

    /// Deletes files nobody needs any more.
    fn tidy(&self, now: SystemTime) -> Result<()> {
        self.drop_unused_uploads();
        let used = self.db.read(in_use)?;
        let ago = |age: Duration| now.checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH);
        remove_old(&self.files_dir(), ago(KEEP), &used);
        let decrypted = self.paths.cache.join("decrypted");
        remove_old(&decrypted, ago(KEEP_DECRYPTED), &HashSet::new());
        trim(&self.paths.cache, MAX_CACHE);
        Ok(())
    }
}

/// Files under `dir` (itself included), links not followed: path, size and
/// when each was changed.
fn files_under(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(meta) = dir.symlink_metadata() else {
        return;
    };
    if meta.is_dir() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            files_under(&entry.path(), out);
        }
    } else {
        let changed = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        out.push((dir.to_path_buf(), meta.len(), changed));
    }
}

/// Deletes what is in `dir` and was not changed since `before`, except the
/// entries named in `used`.
fn remove_old(dir: &Path, before: SystemTime, used: &HashSet<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(|n| used.contains(n)) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        let mut files = Vec::new();
        files_under(&path, &mut files);
        let newest = files
            .iter()
            .map(|(_, _, changed)| *changed)
            .chain(meta.modified().ok())
            .max();
        if newest.is_some_and(|t| t >= before) {
            continue;
        }
        let gone = if meta.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(e) = gone {
            tracing::debug!("old file not deleted: {e}");
        }
    }
}

/// Deletes the attachments and messages of the accounts' cache that were
/// not used for longest, until the rest fits into `max` bytes.
fn trim(cache: &Path, max: u64) {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("account-") {
            files_under(&entry.path(), &mut files);
        }
    }
    let mut size: u64 = files.iter().map(|(_, len, _)| len).sum();
    if size <= max {
        return;
    }
    files.sort_by_key(|(_, _, used)| *used);
    for (path, len, _) in files {
        // Some room, so that the next download does not start this over.
        if size <= max / 10 * 9 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            size -= len;
            // Its folder too, when that was all it had.
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}

/// Keeps the files of a hosted engine from piling up, and hangs up
/// connections it no longer needs.
pub(crate) fn spawn(engine: &Engine) {
    let this = engine.clone();
    engine.spawn(async move {
        // Not for every mailbox at once after a server starts.
        let mut wait = Duration::from_secs(60 + (Uuid::new_v4().as_u128() % 600) as u64);
        loop {
            tokio::select! {
                _ = this.shutdown.cancelled() => return,
                _ = this.tidy_wake.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
            let engine = this.clone();
            let tidied = tokio::task::spawn_blocking(move || engine.tidy(SystemTime::now())).await;
            match tidied {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!("old files not deleted: {e}"),
                Err(e) => tracing::warn!("old files not deleted: {e}"),
            }
            this.hang_up();
            wait = TIDY;
        }
    });
}

#[cfg(test)]
mod tests;
