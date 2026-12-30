//! For scripts/mac-e2e.mjs, and in debug builds only: on a Mac there is no
//! WebDriver for the views of an app. Whoever connects to the socket that
//! `ENVELOPE_DRIVER` names, and says which window and what JavaScript in a line
//! of JSON, gets a line of JSON with what it comes to; without a window, the
//! names of those that there are.

use serde::Deserialize;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

#[derive(Deserialize)]
struct Asked {
    window: String,
    js: String,
}

pub fn listen(app: &AppHandle) {
    let Some(socket) = std::env::var_os("ENVELOPE_DRIVER") else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // The one of an Envelope that this one follows on.
        let _ = std::fs::remove_file(&socket);
        let listener = match UnixListener::bind(&socket) {
            Ok(listener) => listener,
            Err(e) => return tracing::error!("nobody can drive this: {e}"),
        };
        while let Ok((stream, _)) = listener.accept().await {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = answer(&app, stream).await {
                    tracing::debug!("whoever drives this has gone: {e}");
                }
            });
        }
    });
}

async fn answer(app: &AppHandle, stream: UnixStream) -> std::io::Result<()> {
    let (from, mut to) = stream.into_split();
    let mut lines = BufReader::new(from).lines();
    while let Some(line) = lines.next_line().await? {
        let asked: Asked = serde_json::from_str(&line)?;
        let said = match app.get_webview_window(&asked.window) {
            None if asked.window.is_empty() => {
                let names: Vec<_> = app.webview_windows().into_keys().collect();
                serde_json::to_string(&names)?
            }
            Some(window) => {
                let (say, mut said) = mpsc::unbounded_channel();
                let run = window.eval_with_callback(asked.js, move |answer| {
                    let _ = say.send(answer);
                });
                match run {
                    Ok(()) => said.recv().await.unwrap_or_default(),
                    Err(e) => return Err(std::io::Error::other(e)),
                }
            }
            None => String::new(),
        };
        // Nothing: there is no such window, or it has gone meanwhile.
        let said = if said.is_empty() { "null" } else { &said };
        to.write_all(format!("{said}\n").as_bytes()).await?;
    }
    Ok(())
}
