//! `/api/files`, `/api/attachments` and `/api/inline`: bytes in and out.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::body::Body;
use axum::extract::{Path as Segments, State};
use axum::response::{IntoResponse, Response};
use envelope_api::{FILES, FileInfo};
use envelope_cloud::{Error, Result as Cloud};
use envelope_core::db::mail;
use futures::StreamExt;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::time::timeout;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use super::answer::{self, With};
use super::{Asked, Caller, Refused, Viewer};
use crate::content::{self, NOTHING_AT_ALL, Part, Shown, UNKNOWN};
use crate::limits::{FILE, Permit};
use crate::rooms::Inner;

const TOO_LARGE: &str = "This file is too large. Up to 50 MB can be sent.";
const TOO_MANY: &str = "Too many files are waiting to be sent. Try again later.";

#[derive(Deserialize)]
pub(super) struct Upload {
    #[serde(default)]
    name: String,
}

/// A file on its way in, deleted again unless it arrives.
struct Arriving(Option<PathBuf>);

impl Arriving {
    fn arrived(mut self) {
        self.0 = None;
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `POST /api/files?name=`
pub(super) async fn upload(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    Asked(ask): Asked<Upload>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Refused> {
    let limits = &caller.person.limits;
    let _upload = limits.upload()?;
    let said = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if said.is_some_and(|size| size > FILE) {
        return Err(Refused::TooLarge(TOO_LARGE));
    }
    if !inner.has_room() {
        return Err(Refused::NoRoom);
    }
    let room = inner.enter(caller.who.user).await?;
    let files = room.engine.files_dir();
    let look = {
        let (engine, files) = (room.engine.clone(), files.clone());
        move || {
            std::fs::create_dir_all(&files).map_err(Error::internal)?;
            envelope_api::files_taken(&engine).map_err(Error::internal)
        }
    };
    let waiting = limits.on_a_thread(look).await?;
    if waiting >= FILES {
        return Err(Refused::TooLarge(TOO_MANY));
    }

    let partial = files.join(format!("{}.part", Uuid::new_v4().simple()));
    let arriving = Arriving(Some(partial.clone()));
    let mut file = tokio::fs::File::create(&partial)
        .await
        .map_err(Error::internal)?;
    let mut size = 0;
    let mut pieces = body.into_data_stream();
    let broke_off = || Error::Invalid("The file did not arrive.".into());
    while let Some(piece) = timeout(inner.timing.stalls, pieces.next())
        .await
        .map_err(|_| broke_off())?
    {
        let piece = piece.map_err(|_| broke_off())?;
        size += piece.len() as u64;
        if size > FILE {
            return Err(Refused::TooLarge(TOO_LARGE));
        }
        if waiting + size > FILES {
            return Err(Refused::TooLarge(TOO_MANY));
        }
        file.write_all(&piece).await.map_err(Error::internal)?;
    }
    file.flush().await.map_err(Error::internal)?;
    drop(file);

    let engine = room.engine.clone();
    let keep = move || {
        let name = envelope_api::file_name(&ask.name);
        let (file, there) = engine.new_file(&name).map_err(Error::internal)?;
        std::fs::rename(&partial, &there).map_err(Error::internal)?;
        arriving.arrived();
        Ok(FileInfo::new(format!("upload:{file}"), &there, size))
    };
    let info = limits.on_a_thread(keep).await?;
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    answer::json(&info, with)
}

#[derive(Deserialize)]
pub(super) struct Look {
    /// `1`: as a download, whatever it is.
    download: Option<String>,
    /// Names the person and the message: the answer never changes.
    v: Option<String>,
    /// `0`: the computer is not the person's own.
    keep: Option<String>,
}

/// What a browser may do with a file besides showing it.
#[derive(Clone, Copy)]
enum Keep {
    /// Nothing is written to its disk.
    Not,
    /// It asks each time whether it is still the same.
    AskAgain,
    ForGood,
}

impl Keep {
    fn header(self) -> &'static str {
        match self {
            Keep::Not => "no-store",
            Keep::AskAgain => "private, no-cache",
            Keep::ForGood => "private, max-age=31536000, immutable",
        }
    }
}

impl Look {
    fn download(&self) -> bool {
        self.download.as_deref().is_some_and(|d| d != "0")
    }

    fn keep(&self) -> Keep {
        if self.keep.as_deref() == Some("0") {
            Keep::Not
        } else if self.v.as_deref().is_some_and(|v| !v.is_empty()) {
            Keep::ForGood
        } else {
            Keep::AskAgain
        }
    }
}

/// `GET /api/files/{id}/{name}`: what a command made, or what was sent.
pub(super) async fn made(
    State(inner): State<Arc<Inner>>,
    Viewer { who, turn }: Viewer,
    Segments((id, name)): Segments<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    let gone = || Error::NotFound("This file is not available any more.".into());
    let room = inner.enter(who.user).await?;
    // The one place that turns a name from outside into a file.
    let path = room
        .engine
        .local_file(&format!("upload:{id}/{name}"))
        .map_err(|_| gone())?;
    let stalls = inner.timing.stalls;
    give(
        &headers,
        &path,
        None,
        Keep::Not,
        With { held: turn, stalls },
    )
    .await
}

/// `GET /api/attachments/{id}`
pub(super) async fn attachment(
    State(inner): State<Arc<Inner>>,
    Viewer { who, turn }: Viewer,
    Segments(id): Segments<String>,
    Asked(look): Asked<Look>,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    let id: i64 = id.parse().map_err(|_| not_there())?;
    let room = inner.enter(who.user).await?;
    // Those in encrypted messages have negative numbers and no row.
    let (message, declared) = if id < 0 {
        (id, None)
    } else {
        let row = room
            .engine
            .db
            .read_async(move |c| mail::get_attachment(c, id))
            .await
            .map_err(|_| not_there())?;
        (row.message_id, Some(row.mime_type))
    };
    let _one_at_a_time = room.fetching(message).await;
    let file = room.engine.own(room.engine.attachment_file(id));
    let path = file.await.map_err(not_fetched)?;
    let shown = content::shown(&name_of(&path), declared.as_deref());
    let shown = shown.filter(|_| !look.download());
    let stalls = inner.timing.stalls;
    give(
        &headers,
        &path,
        shown,
        look.keep(),
        With { held: turn, stalls },
    )
    .await
}

/// `GET /api/inline/{message}/{cid}`
pub(super) async fn inline(
    State(inner): State<Arc<Inner>>,
    Viewer { who, turn }: Viewer,
    Segments((message, cid)): Segments<(String, String)>,
    Asked(look): Asked<Look>,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    let message: i64 = message.parse().map_err(|_| not_there())?;
    let room = inner.enter(who.user).await?;
    let _one_at_a_time = room.fetching(message).await;
    let (declared, path) = room
        .engine
        .inline_image(message, &cid)
        .await
        .map_err(not_fetched)?;
    let shown = content::shown(&name_of(&path), Some(&declared));
    let shown = shown.filter(|_| !look.download());
    let stalls = inner.timing.stalls;
    give(
        &headers,
        &path,
        shown,
        look.keep(),
        With { held: turn, stalls },
    )
    .await
}

fn not_there() -> Error {
    Error::NotFound("This attachment is not available.".into())
}

/// Why an attachment could not be had from the mail server.
fn not_fetched(e: envelope_core::Error) -> Error {
    match e {
        envelope_core::Error::NotFound(_) | envelope_core::Error::Invalid(_) => not_there(),
        e if e.is_transient() || e.is_auth() => {
            Error::Unavailable(format!("an attachment could not be fetched: {e}"))
        }
        e => Error::Internal(format!("an attachment could not be fetched: {e}")),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Sends a file: in place as `shown` says, else as a download of no type.
async fn give(
    ask: &HeaderMap,
    path: &Path,
    shown: Option<Shown>,
    keep: Keep,
    with: With<(Permit, Permit)>,
) -> Result<Response, Refused> {
    let gone = || Error::NotFound("This file is not available any more.".into());
    let mut file = tokio::fs::File::open(path).await.map_err(|_| gone())?;
    let meta = file.metadata().await.map_err(Error::internal)?;
    if !meta.is_file() {
        return Err(gone().into());
    }
    let size = meta.len();
    // Core writes files whole and never again, but sets their time whenever
    // they are used, to know which to delete first.
    let made = meta
        .created()
        .or_else(|_| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    let tag = format!("\"{size:x}-{:x}\"", made.as_nanos());

    let mut headers = HeaderMap::new();
    let mut set = |name: header::HeaderName, value: &str| -> Cloud<()> {
        headers.insert(name, HeaderValue::from_str(value).map_err(Error::internal)?);
        Ok(())
    };
    set(header::ETAG, &tag)?;
    set(header::CACHE_CONTROL, keep.header())?;
    set(header::ACCEPT_RANGES, "bytes")?;
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    set(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    )?;
    set(
        header::CONTENT_SECURITY_POLICY,
        shown.map_or(NOTHING_AT_ALL, |s| s.policy),
    )?;
    set(header::CONTENT_TYPE, shown.map_or(UNKNOWN, |s| s.mime))?;
    set(
        header::CONTENT_DISPOSITION,
        &content::disposition(shown.is_none(), &name_of(path)),
    )?;

    let asked = |name| ask.get(name).and_then(|v: &HeaderValue| v.to_str().ok());
    let has_it = asked(header::IF_NONE_MATCH).is_some_and(|known| {
        known
            .split(',')
            .any(|t| matches!(t.trim(), "*") || t.trim().trim_start_matches("W/") == tag)
    });
    if has_it {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }
    // A part of what the client has a part of already, or all of what is new.
    let range = asked(header::RANGE)
        .filter(|_| asked(header::IF_RANGE).is_none_or(|known| known.trim() == tag));
    let (status, first, length) = match content::part(range, size) {
        Part::All => (StatusCode::OK, 0, size),
        Part::Bytes(first, last) => {
            headers.insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes {first}-{last}/{size}"))
                    .map_err(Error::internal)?,
            );
            (StatusCode::PARTIAL_CONTENT, first, last - first + 1)
        }
        Part::None => {
            let all = HeaderValue::from_str(&format!("bytes */{size}")).map_err(Error::internal)?;
            headers.insert(header::CONTENT_RANGE, all);
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, headers).into_response());
        }
    };
    if first > 0 {
        file.seek(std::io::SeekFrom::Start(first))
            .await
            .map_err(Error::internal)?;
    }
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    // The turn ends with the last piece, or when nobody takes the next one.
    let With {
        held: (turn, asked),
        stalls,
    } = with;
    let pieces = ReaderStream::with_capacity(file.take(length), 64 * 1024).map(move |piece| {
        let _turn = &turn;
        piece
    });
    let body = answer::body(
        pieces,
        With {
            held: asked,
            stalls,
        },
    );
    Ok((status, headers, body).into_response())
}
