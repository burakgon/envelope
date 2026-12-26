//! The files commands read and write. On a computer a path is what the
//! person picked. A hosted engine (docs/CLOUD.md) is sent `upload:<id>/<name>`
//! for a file to read, and `download:<name>` for one to write: that becomes a
//! file in [`Engine::files_dir`], which the interface fetches from the server.
//! The disk there is everybody's, so what one mailbox has on it is limited
//! ([`FILES`]).

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use envelope_core::Engine;
use envelope_core::files::OpenedFile;
use envelope_core::model::DraftInput;
use serde::Serialize;

use crate::zip::Zip;
use crate::{Answer, CallError, Reply, hosted};

/// What the files of one mailbox may take on a server together: those sent to
/// it, and those it made. The engine deletes them after a day.
pub const FILES: u64 = 500 * 1024 * 1024;
/// A small file counts for this much, and so does a folder: a disk holds only
/// so many of them, and [`files_taken`] goes through them all.
const SMALLEST: u64 = 64 * 1024;
/// So much more written, and whoever writes counts again: others write too.
const STEP: u64 = 8 * 1024 * 1024;
/// How often a file is looked at that the engine writes.
const LOOK: Duration = Duration::from_millis(50);

/// Key files larger than this are not keys.
const MAX_KEY_FILE: u64 = 10 * 1024 * 1024;

/// The longest name, in bytes, a file made here gets. File systems take 255,
/// and an export goes by a longer one until it is complete.
const MAX_NAME: usize = 200;

/// A file the interface may attach or import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    /// What the interface calls the file by.
    pub path: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
}

impl FileInfo {
    /// About the file `at`, which the interface calls `path`.
    pub fn new(path: String, at: &Path, size: u64) -> FileInfo {
        FileInfo {
            filename: at
                .file_name()
                .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned()),
            mime_type: mime_of(at).into(),
            size,
            path,
        }
    }
}

/// The type of a file by its name.
pub fn mime_of(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "json" => "application/json",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

/// A name that came from a client or a message, as the name of a file: no
/// path nor what looks like one, nothing that Windows or macOS refuse, that
/// cannot be seen or that turns the text around (`exe.pdf` for `fdp.exe`),
/// not hidden, and short enough, its ending kept. The engine opens files with
/// such names ([`Engine::local_file`]).
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| {
            !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            '⁄' | '∕' | '⧸' | '⟋' | '╱' | '／' | '∖' | '⧵' | '⧹' | '⟍' | '╲' | '﹨' | '＼' => '_',
            '․' | '‥' | '…' | '﹒' | '．' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean
        .trim()
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return "file".into();
    }
    if clean.len() <= MAX_NAME {
        return clean.into();
    }
    let ending = clean
        .rfind('.')
        .map(|dot| &clean[dot..])
        .filter(|ending| ending.len() <= 20)
        .unwrap_or_default();
    let mut end = MAX_NAME - ending.len();
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", clean[..end].trim_end())
}

/// `plan.pdf` as the second of its name: `plan (2).pdf`.
fn numbered(name: &str, n: usize) -> String {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    match path.extension() {
        Some(ext) => format!("{stem} ({n}).{}", ext.to_string_lossy()),
        None => format!("{stem} ({n})"),
    }
}

fn could_not_save(e: impl std::fmt::Display) -> CallError {
    CallError::from(format!("could not save: {e}"))
}

// ----- room on the disk --------------------------------------------------------------

/// What a hosted engine's files take of [`FILES`].
pub fn files_taken(engine: &Engine) -> io::Result<u64> {
    taken(&engine.files_dir())
}

/// What is in `dir`; links are not followed.
fn taken(dir: &Path) -> io::Result<u64> {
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

fn no_room() -> CallError {
    CallError::invalid(format!(
        "There is no room for this file. What you save and what waits to be sent can take {} MB \
         together, and is deleted after a day.",
        FILES >> 20
    ))
}

// ----- reading ---------------------------------------------------------------------

/// The file behind a path the interface sent to be read.
pub(crate) async fn readable(engine: &Engine, path: &str) -> Result<PathBuf, CallError> {
    let file = engine.local_file(path)?;
    // Sent files are kept for a day. Said here: the engine would tell where
    // on the server it looked.
    if engine.is_hosted() && !tokio::fs::metadata(&file).await.is_ok_and(|m| m.is_file()) {
        return Err(gone());
    }
    Ok(file)
}

pub(crate) async fn readable_all(
    engine: &Engine,
    paths: &[String],
) -> Result<Vec<PathBuf>, CallError> {
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        files.push(readable(engine, path).await?);
    }
    Ok(files)
}

fn gone() -> CallError {
    CallError::invalid("This file is not available. Add it again.")
}

/// What a draft attaches by path is the person's to send: a hosted engine
/// takes nothing but files sent to it. Whether one is still there shows when
/// the message is sent; until then its text matters more.
pub(crate) fn check_attached(engine: &Engine, draft: &DraftInput) -> Result<(), CallError> {
    let paths = || draft.attachments.iter().filter_map(|a| a.path.as_deref());
    if engine.is_hosted() && !paths().all(is_sent) {
        return Err(gone());
    }
    Ok(())
}

/// Whether a path is that of a file sent to the server: `upload:<id>/<name>`.
fn is_sent(path: &str) -> bool {
    path.strip_prefix("upload:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(id, name)| {
            uuid::Uuid::try_parse(id).is_ok()
                && !matches!(name, "" | "." | "..")
                && !name.contains(['/', '\\', '\0'])
        })
}

/// About files picked to attach. Folders among them are left out.
pub(crate) fn infos(engine: &Engine, paths: Vec<String>) -> Result<Vec<FileInfo>, CallError> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let file = engine.local_file(&path)?;
        let meta = std::fs::metadata(&file).map_err(|e| {
            if engine.is_hosted() {
                gone()
            } else {
                CallError::from(format!("{path}: {e}"))
            }
        })?;
        if meta.is_file() {
            out.push(FileInfo::new(path, &file, meta.len()));
        }
    }
    Ok(out)
}

/// Reads a message, calendar or contacts file.
pub(crate) async fn open(engine: &Engine, path: String) -> Result<OpenedFile, CallError> {
    let mut opened = engine.open_file(&readable(engine, &path).await?).await?;
    // The interface knows the file by the path it sent.
    match &mut opened {
        OpenedFile::Message(m) => m.path = path,
        OpenedFile::Calendar(c) => c.path = path,
        OpenedFile::Contacts(c) => c.path = path,
    }
    Ok(opened)
}

/// Reads a file with keys or certificates.
pub(crate) async fn read_key(
    engine: &Engine,
    path: &str,
    too_large: &str,
) -> Result<Vec<u8>, CallError> {
    let file = readable(engine, path).await?;
    let failed = |e| CallError::from(format!("{path}: {e}"));
    if tokio::fs::metadata(&file).await.map_err(failed)?.len() > MAX_KEY_FILE {
        return Err(CallError::from(too_large.to_string()));
    }
    tokio::fs::read(&file).await.map_err(failed)
}

// ----- writing ---------------------------------------------------------------------

/// The file a command writes. What a hosted engine made for a file that was
/// not written in the end goes with this.
pub(crate) struct Target {
    path: PathBuf,
    made: Option<Made>,
}

/// What a hosted engine made for a file.
struct Made {
    /// Where it is fetched from: `<id>/<name>`.
    name: String,
    /// The folder `<id>`.
    own: Folder,
    /// The folder of files, with those of others.
    all: PathBuf,
    /// The size at which to count again.
    next: u64,
}

/// A folder that is deleted again unless it is kept.
struct Folder {
    dir: PathBuf,
    keep: bool,
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !self.keep
            && let Err(e) = std::fs::remove_dir_all(&self.dir)
        {
            tracing::warn!("could not delete {}: {e}", self.dir.display());
        }
    }
}

impl Target {
    pub async fn new(engine: &Engine, path: &str) -> Result<Target, CallError> {
        if !engine.is_hosted() {
            return Ok(Target {
                path: PathBuf::from(path),
                made: None,
            });
        }
        let name = path
            .strip_prefix("download:")
            .ok_or_else(|| CallError::invalid("Files are written to download:<name> here."))?;
        let all = engine.files_dir();
        if taken(&all).map_err(could_not_save)? >= FILES {
            return Err(no_room());
        }
        let name = file_name(name);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = all.join(&id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(could_not_save)?;
        Ok(Target {
            path: dir.join(&name),
            made: Some(Made {
                name: format!("{id}/{name}"),
                own: Folder { dir, keep: false },
                all,
                next: 0,
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How large it is by now, also while it goes by another name.
    fn size(&self) -> Result<u64, CallError> {
        match &self.made {
            Some(made) => taken(&made.own.dir).map_err(could_not_save),
            None => Ok(0),
        }
    }

    /// How large it may get as things are now.
    fn room(&self) -> Result<u64, CallError> {
        let Some(made) = &self.made else {
            return Ok(u64::MAX);
        };
        let own = self.size()?;
        let all = taken(&made.all).map_err(could_not_save)?;
        Ok(FILES.saturating_sub(all.saturating_sub(own)))
    }

    /// Refuses a file of this size when there is no room for it.
    fn check(&self, size: u64) -> Result<(), CallError> {
        if size > self.room()? {
            return Err(no_room());
        }
        Ok(())
    }

    /// The same for a file on its way: how large it gets shows only then, and
    /// others take room meanwhile.
    fn check_so_far(&mut self) -> Result<(), CallError> {
        let size = self.size()?;
        match &mut self.made {
            Some(made) if size >= made.next => made.next = size + STEP,
            _ => return Ok(()),
        }
        self.check(size)
    }

    /// Waits for `writing`, which writes this file, as long as it fits.
    async fn while_it_fits<T>(&mut self, writing: impl Future<Output = T>) -> Result<T, CallError> {
        let mut writing = std::pin::pin!(writing);
        let mut look = tokio::time::interval(LOOK);
        loop {
            tokio::select! {
                done = &mut writing => return Ok(done),
                _ = look.tick(), if self.made.is_some() => self.check_so_far()?,
            }
        }
    }

    /// The file is there: answers with `value`, and with where to get it.
    pub fn written(mut self, value: impl Serialize) -> Result<Reply, CallError> {
        let mut reply = value.reply()?;
        self.check(self.size()?)?;
        if let Some(made) = &mut self.made {
            made.own.keep = true;
            reply.download = Some(std::mem::take(&mut made.name));
        }
        Ok(reply)
    }

    /// No file came of it, and that is no error.
    pub fn left_out(self, value: impl Serialize) -> Result<Reply, CallError> {
        value.reply()
    }
}

/// Copies a file of the engine's.
pub(crate) async fn copy(from: &Path, to: &Target) -> Result<(), CallError> {
    let meta = tokio::fs::metadata(from).await.map_err(could_not_save)?;
    to.check(meta.len())?;
    tokio::fs::copy(from, to.path())
        .await
        .map_err(could_not_save)?;
    Ok(())
}

/// Takes over what the engine took out of a message file. A hosted one has
/// made a file of its own for it, which would stay beside this one for a day.
pub(crate) async fn take(engine: &Engine, part: &Path, to: &Target) -> Result<(), CallError> {
    if !engine.is_hosted() {
        return copy(part, to).await;
    }
    tokio::fs::rename(part, to.path())
        .await
        .map_err(could_not_save)?;
    if let Some(dir) = part.parent()
        && let Err(e) = tokio::fs::remove_dir(dir).await
    {
        tracing::debug!("a folder stays: {e}");
    }
    Ok(())
}

/// Writes a file, `secret` ones for nobody else to read.
pub(crate) async fn write(to: &Target, data: &[u8], secret: bool) -> Result<(), CallError> {
    use tokio::io::AsyncWriteExt;
    to.check(data.len() as u64)?;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if secret {
        options.mode(0o600);
    }
    let mut file = options.open(to.path()).await.map_err(could_not_save)?;
    file.write_all(data).await.map_err(could_not_save)?;
    file.flush().await.map_err(could_not_save)
}

/// Exports the messages of a folder.
pub(crate) async fn export(engine: &Engine, id: i64, path: &str) -> Result<Reply, CallError> {
    let mut file = Target::new(engine, path).await?;
    let to = file.path().to_owned();
    let done = file
        .while_it_fits(engine.export_messages(id, &to))
        .await??;
    if done.cancelled {
        file.left_out(done)
    } else {
        file.written(done)
    }
}

/// Saves attachments into the folder `dir`, numbering names that are taken
/// (`plan (2).pdf`), and answers with the files written. Hosted, the folder is
/// one zip file, and the answer the names in it.
pub(crate) async fn save_all(
    engine: &Engine,
    ids: Vec<i64>,
    dir: String,
) -> Result<Reply, CallError> {
    if engine.is_hosted() {
        return zip_all(engine, ids, dir).await;
    }
    let dir = PathBuf::from(dir);
    let mut written = Vec::with_capacity(ids.len());
    for id in ids {
        let source = engine.attachment_file(id).await?;
        let name = source.file_name().map_or_else(
            || "attachment".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let target = free_path(&dir, &name);
        tokio::fs::copy(&source, &target)
            .await
            .map_err(|e| CallError::from(format!("could not save {name}: {e}")))?;
        written.push(target.to_string_lossy().into_owned());
    }
    written.reply()
}

/// `dir/name`, or `dir/name (2)` and so on when that is taken.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(numbered(name, n)))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

async fn zip_all(engine: &Engine, ids: Vec<i64>, dir: String) -> Result<Reply, CallError> {
    let ids = hosted::few(engine, ids, hosted::ATTACHMENTS)?;
    let mut name = dir;
    if name == "download:" {
        name.push_str("attachments");
    }
    if !name.to_lowercase().ends_with(".zip") {
        name.push_str(".zip");
    }
    let mut file = Target::new(engine, &name).await?;
    let room = file.room()?;
    let mut size = 0;
    let mut sources = Vec::with_capacity(ids.len());
    for id in ids {
        let source = engine.attachment_file(id).await?;
        let meta = tokio::fs::metadata(&source).await.map_err(could_not_save)?;
        size += meta.len();
        // Before the next one is fetched for nothing.
        if size > room {
            return Err(no_room());
        }
        sources.push(source);
    }
    let failed = |e: io::Error| could_not_save(e);
    let now = chrono::Utc::now().with_timezone(&engine.time_zone());
    let mut zip = Zip::create(file.path(), now.naive_local()).map_err(failed)?;
    let mut names: Vec<String> = Vec::with_capacity(sources.len());
    // Windows and macOS take `Plan.pdf` and `plan.pdf` for one file.
    let mut in_use = HashSet::new();
    for source in &sources {
        let name = file_name(&source.file_name().unwrap_or_default().to_string_lossy());
        let name = std::iter::once(name.clone())
            .chain((2..).map(|n| numbered(&name, n)))
            .find(|n| in_use.insert(n.to_lowercase()))
            .unwrap_or(name);
        let mut from = File::open(source).map_err(failed)?;
        zip.begin(&name).map_err(failed)?;
        while zip.take(&mut from).map_err(failed)? {
            file.check_so_far()?;
            // Somebody who hung up lets go of this here.
            tokio::task::yield_now().await;
        }
        zip.end().map_err(failed)?;
        names.push(name);
    }
    zip.finish().map_err(failed)?;
    file.written(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_elsewhere_are_only_names() {
        for (given, name) in [
            ("report.pdf", "report.pdf"),
            ("Q3 – Übersicht (final).pdf", "Q3 – Übersicht (final).pdf"),
            ("../../etc/passwd", "_.._etc_passwd"),
            ("/etc/passwd", "_etc_passwd"),
            ("..\\..\\win.ini", "_.._win.ini"),
            ("..", "file"),
            (".", "file"),
            ("", "file"),
            (" . . ", "file"),
            (".bashrc", "bashrc"),
            ("Re: plan?.eml", "Re_ plan_.eml"),
            ("a\0b\nc\r.txt", "a_b_c_.txt"),
            // Reads as "invoiceexe.pdf" where the text direction is obeyed.
            ("invoice\u{202e}fdp.exe", "invoicefdp.exe"),
            ("．．／etc／passwd", "___etc_passwd"),
            ("pass\u{200b}wd\u{2028}.txt", "passwd.txt"),
            ("trailing. . ", "trailing"),
        ] {
            assert_eq!(file_name(given), name, "{given:?}");
        }
    }

    #[test]
    fn long_names_keep_their_ending() {
        let name = file_name(&format!("{}.pdf", "ü".repeat(300)));
        assert!(name.len() <= MAX_NAME && name.ends_with("ü.pdf"), "{name}");
        let name = file_name(&"x".repeat(1000));
        assert_eq!(name.len(), MAX_NAME);
        // What follows the last dot is not always an ending.
        let name = file_name(&format!("a.{}", "ş".repeat(300)));
        assert!(name.len() <= MAX_NAME && name.starts_with("a.ş"), "{name}");
    }

    /// A folder that goes with the test.
    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir() -> Dir {
        let dir = std::env::temp_dir().join(format!("envelope-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    /// A file of this size that takes no room on the disk of whoever tests.
    fn sparse(path: &Path, size: u64) -> File {
        let file = File::create(path).unwrap();
        file.set_len(size).unwrap();
        file
    }

    #[test]
    fn counts_files_in_folders_but_not_what_links_lead_to() {
        let dir = dir();
        let files = dir.0.join("files");
        assert_eq!(taken(&files).unwrap(), 0, "not there yet");
        std::fs::create_dir_all(files.join("a")).unwrap();
        sparse(&files.join("a/x.png"), 3 << 20);
        sparse(&files.join("b.part"), 1 << 20);
        assert_eq!(taken(&files).unwrap(), 4 << 20);
        // Small ones and empty folders are not free.
        sparse(&files.join("c.part"), 1);
        std::fs::create_dir(files.join("d")).unwrap();
        assert_eq!(taken(&files).unwrap(), (4 << 20) + 2 * SMALLEST);
        #[cfg(unix)]
        {
            let large = dir.0.join("large");
            std::fs::create_dir(&large).unwrap();
            sparse(&large.join("y"), 1 << 30);
            std::os::unix::fs::symlink(&large, files.join("e")).unwrap();
            std::os::unix::fs::symlink(large.join("y"), files.join("f")).unwrap();
            assert_eq!(taken(&files).unwrap(), (4 << 20) + 4 * SMALLEST);
        }
    }

    /// A file on its way in a folder of files.
    fn target(files: &Path) -> Target {
        let own = files.join("own");
        std::fs::create_dir_all(&own).unwrap();
        Target {
            path: own.join("x.mbox"),
            made: Some(Made {
                name: "own/x.mbox".into(),
                own: Folder {
                    dir: own,
                    keep: false,
                },
                all: files.to_owned(),
                next: 0,
            }),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_that_grows_out_of_its_room_is_stopped() {
        let dir = dir();
        sparse(&dir.0.join("sent.part"), 100 << 20);
        let mut file = target(&dir.0);
        let own = file.path().with_file_name(".x.mbox.part");
        let writing = async {
            let part = sparse(&own, 0);
            let mut size = 0;
            loop {
                size += 1 << 20;
                part.set_len(size).unwrap();
                tokio::time::sleep(LOOK).await;
            }
        };
        let stopped = file.while_it_fits(writing).await.unwrap_err();
        assert_eq!(stopped, no_room());
        // At the first look after the 400 MB that were left.
        let size = std::fs::metadata(&own).unwrap().len();
        assert!((400 << 20..=(402 << 20) + STEP).contains(&size), "{size}");
        drop(file);
        assert!(!own.exists());

        // Others take the room instead.
        let mut file = target(&dir.0);
        let part = sparse(&own, 1 << 20);
        file.check_so_far().unwrap();
        sparse(&dir.0.join("more.part"), 399 << 20);
        file.check_so_far().expect("not looked at every time");
        part.set_len((1 << 20) + STEP).unwrap();
        assert_eq!(file.check_so_far().unwrap_err(), no_room());
        assert_eq!(file.written(()).unwrap_err(), no_room());
        assert!(!own.exists());
    }

    #[tokio::test]
    async fn what_fits_is_waited_for() {
        let dir = dir();
        let mut file = target(&dir.0);
        let to = file.path().to_owned();
        let written = file
            .while_it_fits(async {
                tokio::time::sleep(LOOK * 2).await;
                std::fs::write(&to, "x").unwrap();
                7
            })
            .await;
        assert_eq!(written, Ok(7));
        let reply = file.written(7).unwrap();
        assert_eq!(reply.download.as_deref(), Some("own/x.mbox"));
        assert_eq!(std::fs::read_to_string(to).unwrap(), "x");
    }

    #[test]
    fn numbers_go_before_the_ending() {
        assert_eq!(numbered("plan.pdf", 2), "plan (2).pdf");
        assert_eq!(numbered("archive.tar.gz", 3), "archive.tar (3).gz");
        assert_eq!(numbered("README", 2), "README (2)");
    }
}
