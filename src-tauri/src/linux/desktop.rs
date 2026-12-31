//! Launching goes through GIO with GTK's launch context, as GTK's own
//! `gtk_show_uri_on_window` does. On Wayland the context carries an
//! activation token, so the app that opens may come to the front.

use tauri::AppHandle;

/// Shows a file selected in its folder. File managers do that through the
/// `org.freedesktop.FileManager1` interface.
pub async fn show_in_folder(file: url::Url) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    bus.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowItems",
        &(vec![file.as_str()], ""),
    )
    .await?;
    Ok(())
}

/// Starts the default handler of a URI. Where GIO knows no handler,
/// `xdg-open` may still: it asks the desktop's own tools.
pub fn launch(app: &AppHandle, uri: url::Url) -> Result<(), String> {
    let uri = String::from(uri);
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
    command.current_dir(super::appimage::started_in());
    for (name, value) in for_others() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    let_go(command);
}

/// An AppImage stays mounted, with its file on the disk, for as long as
/// anybody holds the pipe that its program began with. The next Envelope would
/// hold those of all that came before it, and a browser would hold this one's.
fn let_go(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: all that happens between the two processes is a call to the
    // system. One that does not know it (before Linux 5.11) changes nothing.
    unsafe {
        command.pre_exec(|| {
            libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                libc::c_uint::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            );
            Ok(())
        });
    }
}

/// Has the next Envelope start as a desktop starts it, so that its window may
/// take the focus.
pub fn as_launched(command: &mut std::process::Command, token: Option<&str>) {
    for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        match token {
            Some(token) => command.env(name, token),
            None => command.env_remove(name),
        };
    }
}

/// What to change in our environment for a program that Envelope starts.
fn for_others() -> Vec<(String, Option<String>)> {
    let mut changes = own_environment(std::env::vars());
    changes.extend(super::drawing::for_others());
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

    #[test]
    fn what_starts_does_not_hold_what_this_one_began_with() {
        // SAFETY: a second number for this program's output, which others get.
        let held = unsafe { libc::dup(1) };
        assert!(held > 2);
        let mut other = std::process::Command::new("sh");
        other
            .arg("-c")
            .arg(format!("test -e /proc/$$/fd/{held}"))
            .stdout(std::process::Stdio::null());
        assert!(other.status().unwrap().success());
        let_go(&mut other);
        assert!(!other.status().unwrap().success());
        // SAFETY: it is ours, and nobody has it any more.
        unsafe { libc::close(held) };
    }
}
