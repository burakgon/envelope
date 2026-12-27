//! Hands links, files and folders to the desktop: a link to the browser, mail
//! or phone app for its scheme, a file to the default app for its type, a
//! folder to the file manager.
//!
//! Launching goes through GIO with GTK's launch context, as GTK's own
//! `gtk_show_uri_on_window` does. On Wayland the context carries an
//! activation token, so the app that opens may come to the front.

use std::path::Path;

use tauri::AppHandle;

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
    launch(app, url.into())
}

/// Opens a file, or a folder, with the default app for it.
pub fn open_path(app: &AppHandle, path: &Path) -> Result<(), String> {
    let uri = url::Url::from_file_path(path)
        .map_err(|()| format!("Not a full path: {}", path.display()))?;
    launch(app, uri.into())
}

/// Shows a file selected in its folder. File managers do that through the
/// `org.freedesktop.FileManager1` interface; where none answers, the folder
/// opens instead.
pub async fn reveal(app: &AppHandle, path: &Path) -> Result<(), String> {
    let uri = url::Url::from_file_path(path)
        .map_err(|()| format!("Not a full path: {}", path.display()))?;
    match show_items(uri.as_str()).await {
        Ok(()) => Ok(()),
        Err(e) => {
            tracing::debug!("no file manager to show {}: {e}", path.display());
            let folder = path.parent().unwrap_or(path);
            open_path(app, folder)
        }
    }
}

async fn show_items(uri: &str) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    bus.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowItems",
        &(vec![uri], ""),
    )
    .await?;
    Ok(())
}

/// Starts the default handler of a URI. Where GIO knows no handler,
/// `xdg-open` may still: it asks the desktop's own tools.
fn launch(app: &AppHandle, uri: String) -> Result<(), String> {
    match launch_on_gtk_thread(app, uri.clone()) {
        Some(Ok(())) => Ok(()),
        Some(Err(gio_error)) => xdg_open(&uri).map_err(|e| {
            tracing::debug!("xdg-open could not start: {e}");
            gio_error
        }),
        // Not tried again: the launch may still happen.
        None => Err("The desktop did not answer".into()),
    }
}

/// GIO's launch with GTK's launch context, which is made on the GTK thread:
/// run there directly, or sent there and waited for. `None` when the GTK
/// thread did not answer.
fn launch_on_gtk_thread(app: &AppHandle, uri: String) -> Option<Result<(), String>> {
    fn launch_here(uri: &str) -> Result<(), String> {
        use gtk::gio::prelude::*;
        let context = gtk::gdk::Display::default().and_then(|d| d.app_launch_context());
        if let Some(context) = &context {
            for (name, value) in for_others() {
                match value {
                    Some(value) => context.setenv(name, value),
                    None => context.unsetenv(name),
                }
            }
        }
        gtk::gio::AppInfo::launch_default_for_uri(uri, context.as_ref()).map_err(|e| e.to_string())
    }
    if gtk::glib::MainContext::default().is_owner() {
        return Some(launch_here(&uri));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(launch_here(&uri));
    })
    .ok()?;
    rx.recv_timeout(std::time::Duration::from_secs(10)).ok()
}

fn xdg_open(uri: &str) -> std::io::Result<()> {
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(uri)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    outside(&mut command);
    let mut child = command.spawn()?;
    // xdg-open returns once the handler has started; wait for it elsewhere
    // so that it does not linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Has a program start as if Envelope had not started it.
pub fn outside(command: &mut std::process::Command) {
    command.current_dir(crate::appimage::started_in());
    for (name, value) in for_others() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// What to change in our environment for a program that Envelope starts.
fn for_others() -> Vec<(String, Option<String>)> {
    #[allow(unused_mut)]
    let mut changes = own_environment(std::env::vars());
    #[cfg(target_os = "linux")]
    changes.extend(crate::drawing::for_others());
    changes
}

/// What the apps Envelope starts should not inherit from it. An AppImage
/// points variables into its own folder (libraries, GTK modules, schemas,
/// data folders): an app started with them would load Envelope's copies, from
/// a folder that disappears when Envelope quits. Lists lose those entries, the
/// rest are unset, and so is the look it gives GTK, which is for its own copy.
/// Outside an AppImage nothing changes.
fn own_environment(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, Option<String>)> {
    let vars: Vec<(String, String)> = vars.collect();
    let Some(appdir) = vars
        .iter()
        .find(|(name, _)| name == "APPDIR")
        .map(|(_, value)| value.trim_end_matches('/').to_string())
        .filter(|dir| !dir.is_empty() && vars.iter().any(|(name, _)| name == "APPIMAGE"))
    else {
        return Vec::new();
    };
    let prefix = format!("{appdir}/");
    let inside = |entry: &str| entry == appdir || entry.starts_with(&prefix);
    let mut out = Vec::new();
    for (name, value) in vars {
        if matches!(
            name.as_str(),
            "APPDIR" | "APPIMAGE" | "ARGV0" | "OWD" | "GTK_THEME"
        ) {
            out.push((name, None));
        } else if value.split(':').any(&inside) {
            let kept: Vec<&str> = value
                .split(':')
                .filter(|entry| !entry.is_empty() && !inside(entry))
                .collect();
            out.push((name, (!kept.is_empty()).then(|| kept.join(":"))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> impl Iterator<Item = (String, String)> {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect::<Vec<_>>()
            .into_iter()
    }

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

    #[test]
    fn keeps_the_environment_outside_an_appimage() {
        let env = vars(&[("PATH", "/usr/bin"), ("APPDIR", "/tmp/.mount_x")]);
        assert!(own_environment(env).is_empty());
    }

    #[test]
    fn drops_what_points_into_the_appimage() {
        let env = vars(&[
            ("APPDIR", "/tmp/.mount_abc/"),
            ("APPIMAGE", "/home/u/Envelope.AppImage"),
            ("OWD", "/home/u"),
            ("GTK_THEME", "Adwaita:light"),
            ("PATH", "/usr/bin:/bin"),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_abc/usr/share:/usr/share:/usr/local/share",
            ),
            ("GTK_PATH", "/tmp/.mount_abc/usr/lib/gtk-3.0"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_abc/usr/lib"),
            (
                "GDK_PIXBUF_MODULE_FILE",
                "/tmp/.mount_abc/usr/lib/loaders.cache",
            ),
            ("NOT_INSIDE", "/tmp/.mount_abcdef/x"),
        ]);
        let mut got = own_environment(env);
        got.sort();
        let expect = |n: &str, v: Option<&str>| (n.to_string(), v.map(str::to_string));
        assert_eq!(
            got,
            vec![
                expect("APPDIR", None),
                expect("APPIMAGE", None),
                expect("GDK_PIXBUF_MODULE_FILE", None),
                expect("GTK_PATH", None),
                expect("GTK_THEME", None),
                expect("LD_LIBRARY_PATH", None),
                expect("OWD", None),
                expect("XDG_DATA_DIRS", Some("/usr/share:/usr/local/share")),
            ]
        );
    }
}
