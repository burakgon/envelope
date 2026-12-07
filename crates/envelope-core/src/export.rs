//! Mail written to files: the messages of a folder to an mbox file, which
//! Thunderbird, Apple Mail, mutt and Envelope's own Import messages read, and
//! one message to a saved message (`.eml`) that any mail app opens.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::Serialize;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::db::mail::{self, AccountRow, FolderRow};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::model::{AccountKind, EngineEvent};

/// What an export did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagesExported {
    /// Messages written to the file.
    pub written: usize,
    /// Messages the server could not give: deleted meanwhile, not uploaded
    /// yet, or unreadable.
    pub skipped: usize,
    /// Stopped before the end: no file was written.
    pub cancelled: bool,
}

/// An IMAP server is asked for this many messages at a time, or for as many
/// as make this many bytes (a larger message comes alone).
const BATCH_MESSAGES: usize = 25;
const BATCH_BYTES: u64 = 8 * 1024 * 1024;

/// Microsoft 365 and Exchange give one message per request: this many are
/// asked for at once.
const PARALLEL_DOWNLOADS: usize = 4;

/// The line that starts a message in an mbox file: `From `, the sender, and
/// when the message arrived, in UTC as `asctime` writes it.
fn separator(sender: Option<&str>, arrived: DateTime<Utc>) -> String {
    let sender = sender
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
        .unwrap_or("MAILER-DAEMON");
    format!("From {sender} {}\n", arrived.format("%a %b %e %H:%M:%S %Y"))
}

/// A message as an mbox file holds it, in the mboxrd form Thunderbird and
/// mutt read: its `From ` line; its lines with Unix line ends, a `>` put
/// before each that starts with `From ` after any number of `>` (reading
/// takes one off again); and an empty line. `arrived` is when the server got
/// the message, if it says; otherwise its Date header tells.
pub(crate) fn mbox_entry(raw: &[u8], arrived: Option<DateTime<Utc>>) -> Vec<u8> {
    let headers = mail_parser::MessageParser::new().parse_headers(raw);
    let sender = headers.as_ref().and_then(|h| h.from()).and_then(|list| {
        list.mailboxes()
            .find_map(|m| m.address().map(str::to_string))
    });
    let arrived = arrived
        .or_else(|| {
            headers
                .as_ref()
                .and_then(|h| h.date())
                .and_then(|d| DateTime::from_timestamp(d.to_timestamp(), 0))
        })
        .unwrap_or_else(Utc::now);
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 50 + 64);
    out.extend_from_slice(separator(sender.as_deref(), arrived).as_bytes());
    let mut lines = raw.split(|b| *b == b'\n').peekable();
    while let Some(line) = lines.next() {
        // The piece after the last line end.
        if line.is_empty() && lines.peek().is_none() {
            break;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line
            .iter()
            .skip_while(|b| **b == b'>')
            .take(5)
            .eq(b"From ".iter())
        {
            out.push(b'>');
        }
        out.extend_from_slice(line);
        out.push(b'\n');
    }
    out.push(b'\n');
    out
}

/// Where an export is written until it is complete: next to the file it
/// becomes, hidden.
fn partial_path(path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| Error::Invalid("Choose a file to export to.".into()))?;
    let mut partial = std::ffi::OsString::from(".");
    partial.push(name);
    partial.push(".part");
    Ok(path.with_file_name(partial))
}

/// Takes a folder off the exports under way when its export ends, however
/// it ends.
struct Running<'a> {
    engine: &'a Engine,
    folder_id: i64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.engine.exports.lock().remove(&self.folder_id);
    }
}

/// Where the messages of a Microsoft 365 or Exchange folder come from, one
/// request each (or the copy kept of one opened before).
pub(crate) enum ById {
    Graph(crate::sync::graph::GraphMail),
    Ews(crate::sync::ews::EwsMail),
}

impl ById {
    async fn source(&self, engine: &Engine, account_id: i64, message_id: i64) -> Result<Vec<u8>> {
        match self {
            ById::Graph(graph) => {
                crate::sync::graph::source(engine, graph, account_id, message_id, false).await
            }
            ById::Ews(ews) => {
                crate::sync::ews::source(engine, ews, account_id, message_id, false).await
            }
        }
    }
}

impl Engine {
    /// Writes the messages of a folder to an mbox file, oldest first, as the
    /// server has them: from an IMAP server all of them, mail older than
    /// what was downloaded here too. The file comes into place when the
    /// export is complete; an export that fails or is cancelled
    /// ([`Engine::cancel_export`]) leaves no file behind.
    pub async fn export_messages(&self, folder_id: i64, path: &Path) -> Result<MessagesExported> {
        let folder = self.db.read(|c| mail::get_folder(c, folder_id))?;
        if !folder.selectable {
            return Err(Error::Invalid(format!(
                "{} holds only other folders.",
                folder.name
            )));
        }
        let account = self.account_row(folder.account_id)?;
        let partial = partial_path(path)?;
        let stop = CancellationToken::new();
        {
            let mut exports = self.exports.lock();
            if exports.contains_key(&folder_id) {
                return Err(Error::Invalid(format!(
                    "{} is being exported already.",
                    folder.name
                )));
            }
            exports.insert(folder_id, stop.clone());
        }
        let _running = Running {
            engine: self,
            folder_id,
        };
        let result: Result<MessagesExported> = async {
            let mut out = tokio::io::BufWriter::new(tokio::fs::File::create(&partial).await?);
            let done = match account.kind {
                AccountKind::Imap | AccountKind::Gmail => {
                    self.export_imap(&account, &folder, &mut out, &stop).await?
                }
                AccountKind::Microsoft => {
                    let graph = crate::sync::graph::GraphMail::for_account(self, account.id)?;
                    self.export_by_id(&ById::Graph(graph), &folder, &mut out, &stop)
                        .await?
                }
                AccountKind::Exchange => {
                    let ews = crate::sync::ews::EwsMail::for_account(self, &account).await?;
                    self.export_by_id(&ById::Ews(ews), &folder, &mut out, &stop)
                        .await?
                }
            };
            out.flush().await?;
            out.get_ref().sync_all().await?;
            if !done.cancelled {
                tokio::fs::rename(&partial, path).await?;
            }
            Ok(done)
        }
        .await;
        if !matches!(
            result,
            Ok(MessagesExported {
                cancelled: false,
                ..
            })
        ) {
            let _ = tokio::fs::remove_file(&partial).await;
        }
        result
    }

    /// Stops the export of a folder that is under way; no file is written.
    pub fn cancel_export(&self, folder_id: i64) {
        if let Some(stop) = self.exports.lock().get(&folder_id) {
            stop.cancel();
        }
    }

    /// Writes a message as it came to a file of its own (`.eml`), which mail
    /// apps open and Import messages takes.
    pub async fn save_message(&self, message_id: i64, path: &Path) -> Result<()> {
        let raw = self.message_source_bytes(message_id).await?;
        tokio::fs::write(path, raw).await?;
        Ok(())
    }

    fn export_progress(&self, folder_id: i64, done: &MessagesExported, total: usize) {
        self.emit(EngineEvent::ExportProgress {
            folder_id,
            done: done.written + done.skipped,
            total,
        });
    }

    /// IMAP: what the server has in the folder, by UID (the order mail came
    /// in), in batches on the account's interactive connection, which is let
    /// go between them so mail can be read meanwhile.
    async fn export_imap(
        &self,
        account: &AccountRow,
        folder: &FolderRow,
        out: &mut (impl AsyncWrite + Unpin),
        stop: &CancellationToken,
    ) -> Result<MessagesExported> {
        let mailbox = folder.remote_id.as_str();
        let mut sizes: Vec<(u32, u64)> = self
            .with_imap(account.id, async |_, c| {
                c.select(mailbox, None).await?;
                let uids = c.uid_search("ALL").await?;
                if uids.is_empty() {
                    return Ok(Vec::new());
                }
                let items = c
                    .uid_fetch(&envelope_imap::uid_set_string(&uids), "UID RFC822.SIZE")
                    .await?;
                Ok(items
                    .into_iter()
                    .filter_map(|i| Some((i.uid?, u64::from(i.size.unwrap_or(0)))))
                    .collect())
            })
            .await?;
        sizes.sort_unstable();
        sizes.dedup_by_key(|(uid, _)| *uid);
        let total = sizes.len();
        let mut done = MessagesExported::default();
        self.export_progress(folder.id, &done, total);
        let mut rest = sizes.as_slice();
        while !rest.is_empty() {
            if stop.is_cancelled() {
                done.cancelled = true;
                return Ok(done);
            }
            let mut take = 0;
            let mut bytes = 0;
            while take < rest.len()
                && take < BATCH_MESSAGES
                && (take == 0 || bytes + rest[take].1 <= BATCH_BYTES)
            {
                bytes += rest[take].1;
                take += 1;
            }
            let (batch, after) = rest.split_at(take);
            rest = after;
            let uids: Vec<u32> = batch.iter().map(|(uid, _)| *uid).collect();
            let items = match self.fetch_whole(account.id, mailbox, &uids).await {
                // A message the server will not give: the others one at a time.
                Err(e) if refused(&e) && uids.len() > 1 => {
                    let mut items = Vec::new();
                    for uid in &uids {
                        match self.fetch_whole(account.id, mailbox, &[*uid]).await {
                            Ok(found) => items.extend(found),
                            Err(e) if refused(&e) => {}
                            Err(e) => return Err(e),
                        }
                    }
                    items
                }
                other => other?,
            };
            for uid in uids {
                let found = items
                    .iter()
                    .find(|i| i.uid == Some(uid))
                    .and_then(|i| Some((i.body.as_deref()?, i.internal_date)));
                match found {
                    Some((raw, arrived)) => {
                        out.write_all(&mbox_entry(raw, arrived.map(|d| d.to_utc())))
                            .await?;
                        done.written += 1;
                    }
                    // Deleted since the list was read, or refused.
                    None => done.skipped += 1,
                }
            }
            self.export_progress(folder.id, &done, total);
        }
        Ok(done)
    }

    /// Whole messages from an IMAP folder; a connection that went stale is
    /// made again once.
    async fn fetch_whole(
        &self,
        account_id: i64,
        mailbox: &str,
        uids: &[u32],
    ) -> Result<Vec<envelope_imap::FetchItem>> {
        let set = envelope_imap::uid_set_string(uids);
        let mut tries = 0;
        loop {
            tries += 1;
            let result = self
                .with_imap(account_id, async |_, c| {
                    if c.selected() != Some(mailbox) {
                        c.select(mailbox, None).await?;
                    }
                    Ok(c.uid_fetch(&set, "UID INTERNALDATE BODY.PEEK[]").await?)
                })
                .await;
            match result {
                Err(e) if e.is_transient() && tries < 2 => continue,
                other => return other,
            }
        }
    }

    /// Microsoft 365 and Exchange: the messages of the folder here, oldest
    /// first, a few downloaded at a time.
    pub(crate) async fn export_by_id(
        &self,
        source: &ById,
        folder: &FolderRow,
        out: &mut (impl AsyncWrite + Unpin),
        stop: &CancellationToken,
    ) -> Result<MessagesExported> {
        let account_id = folder.account_id;
        let messages: Vec<(i64, i64)> = self.db.read(|c| {
            let mut st = c.prepare(
                "SELECT m.id, m.date FROM message_folders mf JOIN messages m ON m.id = mf.message_id
                 WHERE mf.folder_id = ? ORDER BY m.date, m.id",
            )?;
            let rows = st
                .query_map([folder.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        let total = messages.len();
        let mut done = MessagesExported::default();
        self.export_progress(folder.id, &done, total);
        let mut sources = futures::stream::iter(messages)
            .map(|(id, date)| async move {
                let raw = match source.source(self, account_id, id).await {
                    Err(e) if e.is_transient() => source.source(self, account_id, id).await,
                    other => other,
                };
                (raw, DateTime::from_timestamp_millis(date))
            })
            .buffered(PARALLEL_DOWNLOADS);
        while let Some((raw, arrived)) = sources.next().await {
            if stop.is_cancelled() {
                done.cancelled = true;
                return Ok(done);
            }
            match raw {
                Ok(raw) => {
                    out.write_all(&mbox_entry(&raw, arrived)).await?;
                    done.written += 1;
                }
                // The next ones would fail the same way.
                Err(e) if e.is_auth() || e.is_transient() => return Err(e),
                // Deleted on the server meanwhile, not uploaded yet, or refused.
                Err(_) => done.skipped += 1,
            }
            if (done.written + done.skipped).is_multiple_of(25) {
                self.export_progress(folder.id, &done, total);
            }
        }
        self.export_progress(folder.id, &done, total);
        Ok(done)
    }
}

/// The server answered NO or BAD: it will not give these messages.
fn refused(e: &Error) -> bool {
    matches!(
        e,
        Error::Imap(envelope_imap::Error::No { .. } | envelope_imap::Error::Bad { .. })
    )
}

#[cfg(test)]
mod tests;
