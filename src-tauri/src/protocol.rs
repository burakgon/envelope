//! `att://` — serves attachments and inline (`cid:`) images to the web UI.
//!
//! - `att://localhost/inline/<message id>/<content id>`
//! - `att://localhost/file/<attachment id>`
//! - `att://localhost/sent/<id>/<name>`: what somebody has just attached and
//!   the server calls `upload:<id>/<name>`. It is still here.

use tauri::http::{Request, Response, StatusCode};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::state::AppState;

/// What one of these files may do when something opens it as a page: draw. An
/// SVG can have scripts in it, which run then, and not where it is a picture.
const AS_A_PAGE: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

fn not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header("Access-Control-Allow-Origin", "*")
        .body(Vec::new())
        .unwrap_or_default()
}

pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    let path = request.uri().path().to_string();
    // Which file the number means, where numbers are used again (`?v=`).
    let version = request
        .uri()
        .query()
        .and_then(|query| query.split('&').find_map(|part| part.strip_prefix("v=")))
        .map(str::to_owned);
    tauri::async_runtime::spawn(async move {
        let Some(state) = app.try_state::<AppState>() else {
            responder.respond(not_found());
            return;
        };
        let cloud = state.cloud();
        let version = version.as_deref();
        let parts: Vec<String> = path
            .trim_start_matches('/')
            .split('/')
            .map(|p| {
                percent_encoding::percent_decode_str(p)
                    .decode_utf8_lossy()
                    .to_string()
            })
            .collect();
        let result = match parts.as_slice() {
            [kind, message, cid] if kind == "inline" => match message.parse::<i64>() {
                Ok(id) => cloud.inline_image(id, cid, version).await.ok(),
                Err(_) => None,
            },
            [kind, id] if kind == "file" => match id.parse::<i64>() {
                Ok(id) => cloud.attachment(id, version).await.ok(),
                Err(_) => None,
            },
            [kind, id, name] if kind == "sent" => cloud.sent(&format!("upload:{id}/{name}")),
            _ => None,
        };
        let response = match result {
            Some(file) => match tokio::fs::read(&file.path).await {
                Ok(data) => Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", file.mime)
                    .header("Content-Security-Policy", AS_A_PAGE)
                    .header("Cache-Control", "private, max-age=31536000, immutable")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(data)
                    .unwrap_or_else(|_| not_found()),
                Err(_) => not_found(),
            },
            None => not_found(),
        };
        responder.respond(response);
    });
}
