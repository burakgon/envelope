//! Files on their way: ones of this computer to the server, for commands that
//! read them, and ones of the server to this computer.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::BytesMut;
use futures::future::BoxFuture;
use futures::{FutureExt, stream};
use parking_lot::Mutex;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
    HeaderMap, HeaderName, IF_NONE_MATCH, IF_RANGE, RANGE,
};
use reqwest::{Body, Response, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::call::{Again, piece};
use crate::{Client, Failure, Result};

const PIECE: usize = 64 * 1024;

/// The server takes no larger file (crates/envelope-rooms/ROUTES.md). Such a
/// one is not even sent: the server would say so while it is on its way, and
/// that answer is easily lost when nothing but HTTP/1 is spoken.
pub const LARGEST_FILE: u64 = 50 * 1024 * 1024;

/// What an address takes as it is.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) fn segment(text: &str) -> String {
    utf8_percent_encode(text, SEGMENT).to_string()
}

/// A file the server has now, as commands take it (`upload:<id>/<name>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Uploaded {
    pub path: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
}

/// What came with a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct About {
    pub name: Option<String>,
    pub mime: String,
    pub tag: Option<String>,
}

impl Client {
    /// Sends a file of this computer. `progress` hears how much of how much
    /// is on its way.
    pub async fn upload(
        &self,
        file: &Path,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> Result<Uploaded> {
        let name = file
            .file_name()
            .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
        let not_read = |e: io::Error| Failure {
            unsent: true,
            ..Failure::new("error", format!("{}: {e}", file.display()))
        };
        let meta = tokio::fs::metadata(file).await.map_err(not_read)?;
        if !meta.is_file() {
            return Err(Failure::invalid(format!(
                "{} is not a file.",
                file.display()
            )));
        }
        let progress = Arc::new(progress);
        // What went wrong with the file itself, which the connection only
        // knows as an error of its own.
        let broken: Arc<Mutex<Option<io::Error>>> = Arc::default();
        let sent = self
            .send_file(&name, meta.len(), || {
                let (progress, broken) = (progress.clone(), broken.clone());
                async move {
                    if let Some(e) = broken.lock().take() {
                        return Err(not_read(e));
                    }
                    let file = File::open(file).await.map_err(not_read)?;
                    let size = file.metadata().await.map_err(not_read)?.len();
                    Ok((body(file, size, progress, broken), size))
                }
                .boxed()
            })
            .await;
        match broken.lock().take() {
            Some(e) => Err(not_read(e)),
            None => sent,
        }
    }

    /// Sends bytes as a file, such as a picture that was pasted.
    pub async fn upload_bytes(&self, name: &str, data: Vec<u8>) -> Result<Uploaded> {
        let data = bytes::Bytes::from(data);
        let size = data.len() as u64;
        self.send_file(name, size, || {
            let body = Body::from(data.clone());
            async move { Ok((body, size)) }.boxed()
        })
        .await
    }

    async fn send_file<'a>(
        &'a self,
        name: &str,
        size: u64,
        open: impl Fn() -> BoxFuture<'a, Result<(Body, u64)>> + Send + Sync,
    ) -> Result<Uploaded> {
        if size > LARGEST_FILE {
            return Err(Failure {
                unsent: true,
                file: Some(name.to_owned()),
                ..Failure::new(
                    "tooLarge",
                    format!("{name} is too large. Files can be up to 50 MB."),
                )
            });
        }
        let path = format!("/api/files?name={}", segment(name));
        let url = self.server().url(&path);
        let pause = self.pace().pause;
        let text = self
            // One that broke off is nowhere, or a file nobody asks for.
            .ask(
                Again::Always,
                size,
                |http| {
                    let request = http.post(&url);
                    let open = open();
                    async move {
                        let (body, size) = open.await?;
                        Ok(request
                            .header(CONTENT_TYPE, "application/octet-stream")
                            .header(CONTENT_LENGTH, size)
                            .body(body))
                    }
                    .boxed()
                },
                |mut response, _| {
                    async move {
                        let mut all = Vec::new();
                        while let Some(piece) = piece(&mut response, pause).await? {
                            all.extend_from_slice(&piece);
                        }
                        Ok(all)
                    }
                    .boxed()
                },
            )
            .await?;
        serde_json::from_slice(&text).map_err(|_| Failure::unreachable(false))
    }

    /// Fetches a file a command made (`Reply::download`) to `to`, which is
    /// there once it is complete. `secret`: for nobody else to read.
    pub async fn download(&self, file: &str, to: &Path, secret: bool) -> Result<()> {
        // It is encoded already, and names nothing but a file.
        let good = |part: &str| {
            !part.is_empty() && !matches!(part, "." | "..") && !part.contains(['/', '\\', '?', '#'])
        };
        match file.split_once('/') {
            Some((id, name)) if good(id) && good(name) => {
                self.save(&format!("/api/files/{file}"), to, secret).await
            }
            _ => Err(Failure::new("notFound", "This file is not available.")),
        }
    }

    /// Fetches `path` to the file `to`, replacing one that is there.
    pub(crate) async fn save(&self, path: &str, to: &Path, secret: bool) -> Result<()> {
        let partial = Partial::beside(to);
        self.fetch(path, partial.path(), secret, None).await?;
        partial.done(to).await.map_err(could_not_save)
    }

    /// Fetches `path` into the new file `into`. A connection that breaks off
    /// goes on where it was. `known`: the tag of what is there already;
    /// `None` when that is still good.
    pub(crate) async fn fetch(
        &self,
        path: &str,
        into: &Path,
        secret: bool,
        known: Option<&str>,
    ) -> Result<Option<About>> {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if secret {
            options.mode(0o600);
        }
        let file = options.open(into).await.map_err(could_not_save)?;
        crate::origin::mark(into);
        let arrived = tokio::sync::Mutex::new(Arrived {
            file,
            size: 0,
            total: None,
            about: None,
        });
        let url = self.server().url(path);
        let mut before = 0;
        loop {
            let done = self.fetch_more(&url, known, &arrived).await;
            let (size, total) = {
                let arrived = arrived.lock().await;
                (arrived.size, arrived.total)
            };
            match done {
                Ok(()) => break,
                // It broke off after the last byte.
                Err(_) if total == Some(size) => break,
                // Every connection brings some more of a large file.
                Err(e) if e.is_network() && size > before => before = size,
                Err(e) => return Err(e),
            }
        }
        let mut arrived = arrived.into_inner();
        arrived.file.flush().await.map_err(could_not_save)?;
        Ok(arrived.about)
    }

    async fn fetch_more(
        &self,
        url: &str,
        known: Option<&str>,
        arriving: &tokio::sync::Mutex<Arrived>,
    ) -> Result<()> {
        let pause = self.pace().pause;
        let build = |http: reqwest::Client| {
            async move {
                // Compressed, its parts could not be told apart.
                let mut request = http.get(url).header(ACCEPT_ENCODING, "identity");
                let arrived = arriving.lock().await;
                match arrived.about.as_ref().map(|a| &a.tag) {
                    Some(Some(tag)) if arrived.size > 0 => {
                        request = request
                            .header(RANGE, format!("bytes={}-", arrived.size))
                            .header(IF_RANGE, tag);
                    }
                    // Another one than the one we have is on its way.
                    Some(_) => {}
                    None => {
                        if let Some(known) = known {
                            request = request.header(IF_NONE_MATCH, known);
                        }
                    }
                }
                Ok(request)
            }
            .boxed()
        };
        let read = |mut response: Response, _| {
            async move {
                let mut arrived = arriving.lock().await;
                match response.status() {
                    StatusCode::PARTIAL_CONTENT
                        if starts_at(response.headers()) == Some(arrived.size) =>
                    {
                        let size = arrived.size;
                        arrived.back_to(size).await.map_err(could_not_save)?;
                    }
                    StatusCode::OK => {
                        arrived.back_to(0).await.map_err(could_not_save)?;
                        arrived.total = response.content_length();
                        arrived.about = Some(about(response.headers()));
                    }
                    StatusCode::NOT_MODIFIED if known.is_some() => return Ok(()),
                    _ => return Err(Failure::unreachable(false)),
                }
                while let Some(piece) = piece(&mut response, pause).await? {
                    let written = arrived.file.write_all(&piece).await;
                    written.map_err(could_not_save)?;
                    arrived.size += piece.len() as u64;
                }
                Ok(())
            }
            .boxed()
        };
        self.ask(Again::Always, 0, build, read).await
    }
}

/// What has arrived of a file.
struct Arrived {
    file: File,
    size: u64,
    /// How large it is, by the server's word.
    total: Option<u64>,
    about: Option<About>,
}

impl Arrived {
    /// Goes on after `size` bytes. A write that was given up halfway may have
    /// written more than was counted.
    async fn back_to(&mut self, size: u64) -> io::Result<()> {
        self.file.flush().await?;
        self.file.set_len(size).await?;
        self.file.seek(io::SeekFrom::Start(size)).await?;
        self.size = size;
        Ok(())
    }
}

pub(crate) fn could_not_save(e: io::Error) -> Failure {
    Failure::new("error", format!("could not save: {e}"))
}

/// A file that is not complete yet, beside where it will be. It goes when it
/// does not get there.
pub(crate) struct Partial(Option<PathBuf>);

impl Partial {
    pub fn beside(to: &Path) -> Partial {
        use rand::RngExt;
        let name = format!(".envelope-{:016x}.part", rand::rng().random::<u64>());
        Partial(Some(to.with_file_name(name)))
    }

    pub fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    pub async fn done(mut self, to: &Path) -> io::Result<()> {
        tokio::fs::rename(self.path(), to).await?;
        self.0 = None;
        Ok(())
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The file as the body of a request, of exactly the size that was said.
fn body(
    file: File,
    size: u64,
    progress: Arc<impl Fn(u64, u64) + Send + Sync + 'static>,
    broken: Arc<Mutex<Option<io::Error>>>,
) -> Body {
    progress(0, size);
    Body::wrap_stream(stream::try_unfold((file, 0), move |(mut file, at)| {
        let (progress, broken) = (progress.clone(), broken.clone());
        async move {
            let left = (size - at).min(PIECE as u64) as usize;
            if left == 0 {
                return Ok(None);
            }
            let mut piece = BytesMut::with_capacity(left);
            let read = (&mut file).take(left as u64).read_buf(&mut piece).await;
            let read = read.and_then(|n| match n {
                0 => Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the file became shorter while it was read",
                )),
                n => Ok(n as u64),
            });
            match read {
                Ok(n) => {
                    progress(at + n, size);
                    Ok(Some((piece.freeze(), (file, at + n))))
                }
                Err(e) => {
                    let said = io::Error::new(e.kind(), e.to_string());
                    *broken.lock() = Some(e);
                    Err(said)
                }
            }
        }
    }))
}

fn text(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

/// Where a part of a file begins: `bytes 100-199/200`.
fn starts_at(headers: &HeaderMap) -> Option<u64> {
    let range = text(headers, CONTENT_RANGE)?.strip_prefix("bytes ")?;
    range.split_once('-')?.0.trim().parse().ok()
}

fn about(headers: &HeaderMap) -> About {
    About {
        name: text(headers, CONTENT_DISPOSITION).and_then(name),
        mime: text(headers, CONTENT_TYPE)
            .unwrap_or("application/octet-stream")
            .to_owned(),
        // One that may stand for several files says nothing about parts.
        tag: text(headers, ETAG)
            .filter(|tag| !tag.starts_with("W/"))
            .map(ToOwned::to_owned),
    }
}

/// The name in a `Content-Disposition` (RFC 6266), cleaned as a file's name.
fn name(disposition: &str) -> Option<String> {
    let parameter = |name: &str| {
        disposition.split(';').skip(1).find_map(|p| {
            let (key, value) = p.split_once('=')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().trim_matches('"').to_owned())
        })
    };
    let extended = parameter("filename*").and_then(|value| {
        let encoded = value.strip_prefix("UTF-8''")?;
        let name = percent_decode_str(encoded).decode_utf8().ok()?;
        Some(name.into_owned())
    });
    let name = extended.or_else(|| parameter("filename"))?;
    Some(envelope_model::file_name(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_come_with_files() {
        for (header, expected) in [
            ("attachment; filename=\"plan.pdf\"", Some("plan.pdf")),
            (
                "attachment; filename=\"_bersicht.pdf\"; filename*=UTF-8''%C3%9Cbersicht%2050%25.pdf",
                Some("Übersicht 50%.pdf"),
            ),
            ("inline", None),
            // Nothing leads out of the folder it goes to.
            (
                "attachment; filename*=UTF-8''..%2F..%2F.bashrc",
                Some("_.._.bashrc"),
            ),
            (
                "attachment; filename=\"../../.bashrc\"",
                Some("_.._.bashrc"),
            ),
            ("attachment; filename=\"\"", Some("file")),
        ] {
            assert_eq!(name(header).as_deref(), expected, "{header}");
        }
    }
}
