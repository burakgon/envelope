//! Files on a phone. What somebody chooses comes from the page in pieces, and
//! lies here until it is sent. What somebody keeps is written here first, by
//! the same commands as on a computer; then the phone asks where to.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use envelope_client::Failure;
use envelope_phone::phone;
use tauri::{AppHandle, State};
use tokio::fs;
use tokio::io::AsyncWriteExt;

use crate::here::Paths;
use crate::state::AppState;

type R<T> = Result<T, Failure>;

/// So long a chosen file is kept. By then it has long been sent to the server.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

fn failed(e: impl ToString) -> Failure {
    Failure::new("error", e.to_string())
}

fn chosen(paths: &Paths) -> PathBuf {
    paths.data.join("chosen")
}

fn leaving(paths: &Paths) -> PathBuf {
    paths.cache.join("leaving")
}

/// A folder of its own for every file, which then has the name it came with.
fn fresh(under: &Path) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    under.join(format!("{}-{number}", now.as_millis()))
}

/// The last part of a name, which is all that a file may be called.
fn plain(name: &str) -> &str {
    let name = Path::new(name.trim()).file_name();
    name.and_then(|n| n.to_str()).unwrap_or("file")
}

/// A folder for a file that comes from elsewhere on the phone.
pub fn room(paths: &Paths) -> PathBuf {
    fresh(&chosen(paths))
}

/// Takes the copy that iOS made for Envelope out of the folder for those.
#[cfg(target_os = "ios")]
pub fn take(paths: &Paths, copy: &url::Url) -> Option<PathBuf> {
    let copy = copy.to_file_path().ok()?;
    let room = room(paths);
    let file = room.join(copy.file_name()?);
    std::fs::create_dir_all(&room)
        .and_then(|()| std::fs::rename(&copy, &file))
        .inspect_err(|e| tracing::warn!("could not take what was handed over: {e}"))
        .ok()?;
    Some(file)
}

/// Begins a chosen file, and answers with where it is going to be.
#[tauri::command]
pub async fn file_begin(state: State<'_, AppState>, name: String) -> R<PathBuf> {
    let room = room(&state.paths);
    fs::create_dir_all(&room).await.map_err(failed)?;
    let file = room.join(plain(&name));
    fs::File::create(&file).await.map_err(failed)?;
    Ok(file)
}

/// Its next piece, in Base64: bytes do not get through to an app on Android.
#[tauri::command]
pub async fn file_piece(state: State<'_, AppState>, path: PathBuf, piece: String) -> R<()> {
    ours(&path, &chosen(&state.paths))?;
    let piece = STANDARD.decode(piece).map_err(failed)?;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .await
        .map_err(failed)?;
    file.write_all(&piece).await.map_err(failed)?;
    file.flush().await.map_err(failed)
}

/// Somewhere to write a file called `name`, or several without one.
#[tauri::command]
pub async fn file_place(state: State<'_, AppState>, name: Option<String>) -> R<PathBuf> {
    let place = fresh(&leaving(&state.paths));
    fs::create_dir_all(&place).await.map_err(failed)?;
    Ok(match name {
        Some(name) => place.join(plain(&name)),
        None => place,
    })
}

/// Asks where to put what was written there, and puts it there. Fails with
/// `cancelled` when the person thought better of it.
#[tauri::command]
pub async fn file_keep(app: AppHandle, state: State<'_, AppState>, path: PathBuf) -> R<()> {
    ours(&path, &leaving(&state.paths))?;
    let files = files(&path).await.map_err(failed)?;
    // Nothing was written: what should have been has been given up.
    if files.is_empty() {
        return Ok(());
    }
    let kept = phone(&app).keep(&files).await;
    let room = if path.is_dir() {
        Some(path.as_path())
    } else {
        path.parent()
    };
    if let Some(room) = room {
        let _ = fs::remove_dir_all(room).await;
    }
    match kept {
        Ok(true) => Ok(()),
        Ok(false) => Err(Failure::new("cancelled", "Cancelled")),
        Err(e) => Err(failed(e)),
    }
}

async fn files(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    if !fs::try_exists(path).await? {
        return Ok(Vec::new());
    }
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let mut files = Vec::new();
    let mut all = fs::read_dir(path).await?;
    while let Some(one) = all.next_entry().await? {
        files.push(one.path());
    }
    files.sort();
    Ok(files)
}

/// Only what lies in `folder` is anybody's business here.
fn ours(path: &Path, folder: &Path) -> R<()> {
    let plain = path
        .components()
        .all(|part| !matches!(part, std::path::Component::ParentDir));
    if plain && path.starts_with(folder) {
        Ok(())
    } else {
        Err(Failure::new("invalid", "This is not a file of Envelope's."))
    }
}

/// Clears away what nobody needs any more.
pub fn tidy(paths: &Paths) {
    let _ = std::fs::remove_dir_all(leaving(paths));
    let Ok(all) = std::fs::read_dir(chosen(paths)) else {
        return;
    };
    for one in all.flatten() {
        let age = one.metadata().and_then(|m| m.modified());
        let old = age.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT));
        if old {
            let _ = std::fs::remove_dir_all(one.path());
        }
    }
}
