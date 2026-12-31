//! Commands as the interface on this computer sends them. Their paths are
//! files here, which the server does not see: what a command reads is sent
//! there first, and what it writes is fetched to where the person wants it.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::value::{RawValue, to_raw_value};

use crate::files::could_not_save;
use crate::{Client, Failure, Result, Uploaded};

/// A file that is on the server already.
const UPLOADED: &str = "upload:";

/// Commands that read a file, by the argument that names it.
const READS: &[(&str, &str)] = &[
    ("file_open", "path"),
    ("file_import_events", "path"),
    ("file_import_contacts", "path"),
    ("file_part_save", "path"),
    ("crypto_import_file", "path"),
    ("smime_import_file", "path"),
];

/// Commands that write one.
const WRITES: &[(&str, &str)] = &[
    ("message_save", "path"),
    ("folder_export", "path"),
    ("contacts_export", "path"),
    ("file_part_save", "target"),
    ("crypto_export_file", "path"),
    ("smime_export_file", "path"),
];

type Object = BTreeMap<String, Box<RawValue>>;

/// How far a file is on its way to the server: its path, how much, of how
/// much.
pub type Progress<'a> = &'a (dyn Fn(&str, u64, u64) + Send + Sync);

impl Client {
    /// Runs a command of the interface, and answers with JSON as the engine
    /// on this computer would. `key`: for a change that the interface keeps
    /// until it is made (see [`Client::call_as`]).
    pub async fn run(
        &self,
        command: &str,
        args: &str,
        key: Option<&str>,
        progress: Progress<'_>,
    ) -> Result<String> {
        match command {
            "file_info" => {
                let paths: Vec<String> = argument(&object(args)?, "paths")?;
                let mut files = Vec::with_capacity(paths.len());
                for path in &paths {
                    files.extend(self.info(path, progress).await?);
                }
                return json(&files);
            }
            "attachment_save" => {
                let args = object(args)?;
                let id = argument(&args, "id")?;
                let target: PathBuf = argument(&args, "target")?;
                let from = self.attachment(id, None).await?.path;
                copy(&from, &target).await?;
                return Ok("null".into());
            }
            "attachments_save_all" => {
                let args = object(args)?;
                let ids: Vec<i64> = argument(&args, "ids")?;
                let dir: PathBuf = argument(&args, "dir")?;
                return json(&self.save_all(&ids, &dir).await?);
            }
            _ => {}
        }

        let reads = READS.iter().find(|(name, _)| *name == command);
        let writes = WRITES.iter().find(|(name, _)| *name == command);
        let lists = matches!(command, "folder_import" | "save_draft" | "send");
        if reads.is_none() && writes.is_none() && !lists {
            return Ok(self.call_as(command, args, key).await?.json);
        }

        let mut args = object(args)?;
        let mut sent = false;
        if let Some((_, name)) = reads {
            let mut path: String = argument(&args, name)?;
            sent |= self.send_named(&mut path, progress).await?;
            args.insert((*name).into(), raw(&path)?);
        }
        if command == "folder_import" {
            let mut paths: Vec<String> = argument(&args, "paths")?;
            for path in &mut paths {
                sent |= self.send_named(path, progress).await?;
            }
            args.insert("paths".into(), raw(&paths)?);
        }
        if matches!(command, "save_draft" | "send") {
            sent |= self.send_attached(&mut args, progress).await?;
        }
        // Asked for again, the files would go up again and have other names
        // there: the same key would stand for something else.
        let key = key.filter(|_| !sent);
        let mut target = None;
        if let Some((_, name)) = writes {
            let path: PathBuf = argument(&args, name)?;
            // The name says what is written, too (`.cer` or `.pem`).
            let file = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or_else(|| Failure::invalid("This is not the name of a file."))?;
            args.insert((*name).into(), raw(&format!("download:{file}"))?);
            target = Some(path);
        }
        let reply = self.call_as(command, &json(&args)?, key).await?;
        // None when there is nothing to fetch: an export that was stopped.
        if let (Some(file), Some(target)) = (&reply.download, &target) {
            let secret = command == "crypto_export_file" && argument(&args, "secret")?;
            self.download(file, target, secret).await?;
        }
        Ok(reply.json)
    }

    /// About a file picked to attach, which is sent by then. `None` for a
    /// folder.
    async fn info(&self, path: &str, progress: Progress<'_>) -> Result<Option<Uploaded>> {
        if path.starts_with(UPLOADED) {
            let args = json(&serde_json::json!({ "paths": [path] }))?;
            let infos = self.call("file_info", &args).await?.json;
            let infos: Vec<Uploaded> =
                serde_json::from_str(&infos).map_err(|_| Failure::unreachable(false))?;
            return Ok(infos.into_iter().next());
        }
        if tokio::fs::metadata(path).await.is_ok_and(|m| m.is_dir()) {
            return Ok(None);
        }
        let sent = self.send_here(path, progress).await?;
        let here = PathBuf::from(path);
        self.inner.sent.lock().insert(sent.path.clone(), here);
        Ok(Some(sent))
    }

    /// Where a file is on this computer that the interface chose and the
    /// server now calls `path`.
    pub fn sent(&self, path: &str) -> Option<PathBuf> {
        self.inner.sent.lock().get(path).cloned()
    }

    /// Sends a file if it is still here, and gives it the path the server has
    /// for it; whether it did.
    async fn send_named(&self, path: &mut String, progress: Progress<'_>) -> Result<bool> {
        if path.starts_with(UPLOADED) {
            return Ok(false);
        }
        *path = self.send_here(path, progress).await?.path;
        Ok(true)
    }

    async fn send_here(&self, path: &str, progress: Progress<'_>) -> Result<Uploaded> {
        // The upload outlives no borrow of ours, so it reports by a channel.
        let (say, mut said) = tokio::sync::watch::channel((0, 0));
        let upload = self.upload(Path::new(path), move |done, of| {
            say.send_replace((done, of));
        });
        tokio::pin!(upload);
        loop {
            tokio::select! {
                done = &mut upload => return done,
                Ok(()) = said.changed() => {
                    let (done, of) = *said.borrow_and_update();
                    progress(path, done, of);
                }
            }
        }
    }

    /// Sends files a draft attaches by their path here; whether there were
    /// any.
    async fn send_attached(&self, args: &mut Object, progress: Progress<'_>) -> Result<bool> {
        let mut data: Object = argument(args, "data")?;
        let Some(attached) = data.get("attachments") else {
            return Ok(false);
        };
        let mut attached: Vec<Object> = parse(attached.get(), "attachments")?;
        let mut changed = false;
        for attachment in &mut attached {
            let path: Option<String> = match attachment.get("path") {
                Some(path) => parse(path.get(), "path")?,
                None => None,
            };
            if let Some(mut path) = path
                && self.send_named(&mut path, progress).await?
            {
                attachment.insert("path".into(), raw(&path)?);
                changed = true;
            }
        }
        if changed {
            data.insert("attachments".into(), raw(&attached)?);
            args.insert("data".into(), raw(&data)?);
        }
        Ok(changed)
    }

    /// Saves attachments into a folder, numbering names that are taken, and
    /// answers with the files written.
    async fn save_all(&self, ids: &[i64], dir: &Path) -> Result<Vec<String>> {
        let mut written = Vec::with_capacity(ids.len());
        let mut taken = HashSet::new();
        for id in ids {
            let from = self.attachment(*id, None).await?.path;
            let name = from.file_name().unwrap_or_default().to_string_lossy();
            let mut number = 1;
            let target = loop {
                let target = dir.join(numbered(&name, number));
                if !taken.contains(&target)
                    && !tokio::fs::try_exists(&target).await.unwrap_or(false)
                {
                    break target;
                }
                number += 1;
            };
            copy(&from, &target).await?;
            written.push(target.to_string_lossy().into_owned());
            taken.insert(target);
        }
        Ok(written)
    }
}

/// `plan.pdf`, and as the second of its name `plan (2).pdf`.
fn numbered(name: &str, number: usize) -> String {
    let path = Path::new(name);
    match (number, path.file_stem(), path.extension()) {
        (1, _, _) | (_, None, _) => name.to_owned(),
        (n, Some(stem), Some(end)) => {
            format!("{} ({n}).{}", stem.to_string_lossy(), end.to_string_lossy())
        }
        (n, Some(stem), None) => format!("{} ({n})", stem.to_string_lossy()),
    }
}

/// Copies a file of the cache to where the person wants it: the bytes, not
/// that nobody else may read them.
async fn copy(from: &Path, to: &Path) -> Result<()> {
    let copied = async {
        let mut from = tokio::fs::File::open(from).await?;
        let mut file = tokio::fs::File::create(to).await?;
        crate::origin::mark(to);
        tokio::io::copy(&mut from, &mut file).await?;
        tokio::io::AsyncWriteExt::flush(&mut file).await
    };
    copied.await.map_err(could_not_save)
}

fn object(args: &str) -> Result<Object> {
    match args.trim() {
        "" | "null" => Ok(Object::new()),
        args => parse(args, "arguments"),
    }
}

fn parse<T: DeserializeOwned>(json: &str, what: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| Failure::invalid(format!("These {what} are wrong: {e}")))
}

fn argument<T: DeserializeOwned>(args: &Object, name: &str) -> Result<T> {
    match args.get(name) {
        Some(value) => parse(value.get(), name),
        None => Err(Failure::invalid(format!("{name} is missing."))),
    }
}

fn json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Failure::new("error", e.to_string()))
}

fn raw(value: &impl Serialize) -> Result<Box<RawValue>> {
    to_raw_value(value).map_err(|e| Failure::new("error", e.to_string()))
}
