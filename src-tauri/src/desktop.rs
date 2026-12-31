//! Hands links, files and folders to the desktop: a link to the browser, mail
//! or phone app for its scheme, a file to the default app for its type, a
//! folder to the file manager. A phone does the same with links and files.

use std::path::Path;

#[cfg(desktop)]
use envelope_client::Failure;
use tauri::AppHandle;

use crate::system;

/// The schemes a link may have to leave Envelope. Links come from mail, which
/// anyone can send, so nothing else (`file:`, `javascript:`, an app's own
/// scheme) is passed on.
const LINK_SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];

/// A link that may be opened: well formed, with one of [`LINK_SCHEMES`].
pub fn checked_link(link: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(link.trim()).map_err(|_| format!("Not a link: {link}"))?;
    if LINK_SCHEMES.contains(&url.scheme()) {
        Ok(url)
    } else {
        Err(format!(
            "Links of the kind {}: are not opened",
            url.scheme()
        ))
    }
}

/// Opens a link with the desktop's app for its scheme.
#[cfg(desktop)]
pub fn open_link(app: &AppHandle, link: &str) -> Result<(), String> {
    let url = checked_link(link)?;
    system::desktop::launch(app, url)
}

/// Shows a page in the browser, where nobody knows when the person leaves it.
#[cfg(desktop)]
pub async fn show_page(app: &AppHandle, page: String) -> Result<(), Failure> {
    open_link(app, &page).map_err(|e| Failure::new("error", e))?;
    std::future::pending().await
}

#[cfg(mobile)]
pub use system::desktop::show_page;

/// Opens a file, or a folder, with the default app for it.
#[cfg(desktop)]
pub fn open_path(app: &AppHandle, path: &Path) -> Result<(), String> {
    system::desktop::launch(app, address(path)?)
}

/// The same on a phone, which says by and by whether there is an app for it.
#[cfg(mobile)]
pub async fn open_link(app: &AppHandle, link: &str) -> Result<(), String> {
    system::desktop::open(app, &checked_link(link)?).await
}

/// Shows a file as the phone shows files.
#[cfg(mobile)]
pub async fn open_path(app: &AppHandle, path: &Path) -> Result<(), String> {
    system::desktop::show(app, path).await
}

/// Shows a file selected in its folder. Where nothing can do that, the folder
/// opens instead.
#[cfg(desktop)]
pub async fn reveal(app: &AppHandle, path: &Path) -> Result<(), String> {
    match system::desktop::show_in_folder(address(path)?).await {
        Ok(()) => Ok(()),
        Err(e) => {
            tracing::debug!("no file manager to show {}: {e}", path.display());
            let folder = path.parent().unwrap_or(path);
            open_path(app, folder)
        }
    }
}

#[cfg(desktop)]
fn address(path: &Path) -> Result<url::Url, String> {
    url::Url::from_file_path(path).map_err(|()| format!("Not a full path: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_web_mail_and_phone_links() {
        for ok in [
            "https://example.org/a?b=c",
            "http://example.org",
            "mailto:a@example.org?subject=Hi",
            "tel:+90 212 555 0000",
            "  https://example.org  ",
        ] {
            assert!(checked_link(ok).is_ok(), "{ok}");
        }
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "steam://run/1",
            "data:text/html,<b>x</b>",
            "smb://server/share",
            "not a link",
            "",
        ] {
            assert!(checked_link(bad).is_err(), "{bad}");
        }
    }
}
