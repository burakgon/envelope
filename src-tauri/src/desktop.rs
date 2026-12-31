//! Hands links, files and folders to the desktop: a link to the browser, mail
//! or phone app for its scheme, a file to the default app for its type, a
//! folder to the file manager. A phone does the same with links and files.

use std::path::Path;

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
pub fn open_link(app: &AppHandle, link: &str) -> Result<(), String> {
    let url = checked_link(link)?;
    system::desktop::launch(app, url)
}

/// Opens a file, or a folder, with the default app for it.
pub fn open_path(app: &AppHandle, path: &Path) -> Result<(), String> {
    system::desktop::launch(app, address(path)?)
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
