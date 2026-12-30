//! Starting Envelope when the user logs in (an XDG autostart entry).

use std::path::PathBuf;

use super::appimage;

const ENTRY: &str = "io.github.burakgon.Envelope.desktop";

fn entry_path() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("autostart").join(ENTRY))
}

/// How to launch this copy of Envelope: the AppImage file or the running
/// executable.
fn launch_command() -> String {
    let exe = appimage::file().or_else(|| std::env::current_exe().ok());
    exe.map_or_else(
        || "envelope".into(),
        |exe| appimage::word(&exe.to_string_lossy()),
    )
}

/// An AppImage may have been moved since the last start.
pub fn refresh() {
    let (Some(_), Some(path)) = (appimage::file(), entry_path()) else {
        return;
    };
    let Ok(entry) = std::fs::read_to_string(&path) else {
        return;
    };
    let moved = with_command(&entry, &launch_command());
    if moved != entry {
        let _ = std::fs::write(path, moved);
    }
}

/// The entry for another file. What the desktop or the person has added to it
/// stays.
fn with_command(entry: &str, command: &str) -> String {
    let mut out = String::with_capacity(entry.len());
    for line in entry.lines() {
        match line.starts_with("Exec=") {
            true => out += &format!("Exec={command} --minimized"),
            false => out += line,
        }
        out.push('\n');
    }
    out
}

pub fn is_enabled() -> bool {
    entry_path().is_some_and(|p| p.exists())
}

pub fn set(enabled: bool) -> Result<(), String> {
    let path = entry_path().ok_or("cannot find the configuration directory")?;
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Envelope\n\
         Comment=Mail and calendar\n\
         Icon=io.github.burakgon.Envelope\n\
         Exec={} --minimized\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        launch_command()
    );
    std::fs::write(&path, entry).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_removes_the_entry() {
        let dir = std::env::temp_dir().join(format!("envelope-autostart-{}", std::process::id()));
        // SAFETY: this test is the only code in the crate's tests that reads this variable.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };
        assert!(!is_enabled());
        set(true).unwrap();
        assert!(is_enabled());
        let entry = std::fs::read_to_string(dir.join("autostart").join(ENTRY)).unwrap();
        let exe = std::env::current_exe().unwrap();
        let line = format!("Exec=\"{}\" --minimized", exe.display());
        assert!(entry.lines().any(|l| l == line), "{line} is not in {entry}");

        let command = format!("\"{}\"", exe.display());
        assert_eq!(with_command(&entry, &command), entry);
        let off = entry.replace("enabled=true", "enabled=false");
        let moved = with_command(&off, "\"/apps/Envelope.AppImage\"");
        assert_eq!(moved, off.replace(&command, "\"/apps/Envelope.AppImage\""));

        set(false).unwrap();
        assert!(!is_enabled());
        set(false).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
