//! What Envelope is started for: a link, a file, a new message. A later
//! launch hands that to the Envelope that runs.

use std::path::{Path, PathBuf};

use tauri::AppHandle;
use tokio::sync::mpsc;

use crate::main_window;

/// What a later launch hands over.
pub struct Launch {
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// The launcher's activation token (Wayland) or startup id (X11), with
    /// which the window may take the focus.
    pub token: Option<String>,
}

/// What a launch finds.
pub enum Instance {
    /// This is the first Envelope, and later launches arrive here.
    First(mpsc::UnboundedReceiver<Launch>),
    /// A running Envelope took the arguments.
    HandedOver,
    /// There is no way to know: run without the check.
    Unchecked,
}

/// Handles `mailto:` and `webcal:` links, `--compose` and message or calendar
/// files passed on the command line.
pub fn take(app: &AppHandle, args: &[String], cwd: &Path) {
    for arg in args.iter().skip(1) {
        if arg == "--compose" {
            main_window::deliver(app, "mailto", "mailto:");
        } else if !link(app, arg)
            && let Some(path) = file_arg(arg, cwd)
        {
            main_window::deliver(app, "open-file", path.to_string_lossy());
        }
    }
}

/// Opens a link of the kinds that are Envelope's own.
pub fn link(app: &AppHandle, link: &str) -> bool {
    if link.starts_with("mailto:") {
        main_window::deliver(app, "mailto", link);
    } else if link.starts_with("webcal:") || link.starts_with("webcals:") {
        main_window::deliver(app, "webcal", link);
    } else {
        return false;
    }
    true
}

/// A file named on the command line, as a path or a `file:` URL.
pub fn file_arg(arg: &str, cwd: &Path) -> Option<PathBuf> {
    if arg.starts_with('-') {
        return None;
    }
    let path = if arg.starts_with("file:") {
        url::Url::parse(arg).ok()?.to_file_path().ok()?
    } else {
        PathBuf::from(arg)
    };
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_named_on_the_command_line() {
        let dir = std::env::temp_dir().join(format!("envelope-args-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub dir")).unwrap();
        let file = dir.join("sub dir").join("invite.ics");
        std::fs::write(&file, "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").unwrap();

        assert_eq!(file_arg("sub dir/invite.ics", &dir), Some(file.clone()));
        assert_eq!(
            file_arg(file.to_str().unwrap(), Path::new("/")),
            Some(file.clone())
        );
        let url = url::Url::from_file_path(&file).unwrap().to_string();
        assert!(url.contains("sub%20dir"), "{url}");
        assert_eq!(file_arg(&url, Path::new("/")), Some(file.clone()));
        assert_eq!(file_arg("--minimized", &dir), None);
        assert_eq!(file_arg("missing.eml", &dir), None);
        assert_eq!(file_arg("sub dir", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
