//! Links and files: what the phone does with them, and which it hands over.

use envelope_client::Failure;
use envelope_phone::{Stopped, phone};
use tauri::AppHandle;

use crate::main_window;

/// Hands a link to the app for it, or shows a file.
pub fn launch(app: &AppHandle, url: url::Url) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let phone = phone(&app);
        let done = match url.to_file_path() {
            Ok(file) => phone.show(&file, None).await,
            Err(()) => phone.open(url.as_str()).await,
        };
        if let Err(e) = done {
            tracing::warn!("nothing opened this: {e}");
            main_window::deliver(&app, "not-opened", e.to_string());
        }
    });
    Ok(())
}

/// Shows a page in a browser, until that comes back to Envelope. Answers with
/// the address it came back to.
pub async fn visit(app: &AppHandle, page: &str) -> Result<String, Failure> {
    let visited = phone(app).visit(page, super::BACK).await;
    visited.map_err(|e| match e {
        Stopped::Cancelled => Failure::new("cancelled", "Cancelled"),
        Stopped::Failed(why) => Failure::new("error", why),
    })
}

/// The phone hands over a link, or a file.
pub fn opened(app: &AppHandle, url: url::Url) {
    match url.scheme() {
        "mailto" | "webcal" | "webcals" => {
            main_window::deliver(app, "open-link", url.as_str());
        }
        // What a page came back with, which its sign-in hears by itself.
        scheme => tracing::debug!(scheme, "a link that nobody waits for"),
    }
}
