//! Envelope as an AppImage: one file that nobody installs. So it sees to its
//! place in the menu itself, and to being what opens mail and calendar files
//! there, from the first start on. The entry hides when the file is gone.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// What the desktop knows Envelope by.
pub const ID: &str = "io.github.burakgon.Envelope";
const ENTRY: &str = include_str!("../../../packaging/linux/io.github.burakgon.Envelope.desktop");

macro_rules! icon {
    ($size:literal, $end:literal) => {
        (
            concat!(
                "icons/hicolor/",
                $size,
                "/apps/io.github.burakgon.Envelope.",
                $end
            ),
            include_bytes!(concat!(
                "../../../packaging/icons/hicolor/",
                $size,
                "/apps/io.github.burakgon.Envelope.",
                $end
            )),
        )
    };
}
const ICONS: [(&str, &[u8]); 5] = [
    icon!("32x32", "png"),
    icon!("48x48", "png"),
    icon!("128x128", "png"),
    icon!("256x256", "png"),
    icon!("scalable", "svg"),
];
/// What the entry shows, by night and by day. A desktop remembers what it has
/// drawn by the name of the file: another drawing needs another one.
const SHOWN: [(&str, &[u8]); 2] = [
    (
        "io.github.burakgon.Envelope-night",
        include_bytes!("../../../packaging/icons/envelope.svg"),
    ),
    (
        "io.github.burakgon.Envelope-day",
        include_bytes!("../../../packaging/icons/envelope-light.svg"),
    ),
];

/// The folder with our icons, once they are there.
static LAID_OUT: OnceLock<PathBuf> = OnceLock::new();

/// The icon that goes with the desktop, for what is told of one. By its name
/// there is only the one that everybody else knows, as from a package.
pub fn icon() -> String {
    let file = LAID_OUT.get().map(|data| drawing(data, goes_with_it()));
    let file = file.and_then(|file| url::Url::from_file_path(file).ok());
    file.map_or_else(|| ID.to_owned(), String::from)
}

fn goes_with_it() -> &'static str {
    SHOWN[usize::from(super::icon::by_day())].0
}

fn drawing(data: &Path, name: &str) -> PathBuf {
    data.join(format!("icons/hicolor/scalable/apps/{name}.svg"))
}

/// The file this Envelope runs from, when it is an AppImage.
pub fn file() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    // The variables can also come from another AppImage that started this
    // Envelope: a terminal, an editor.
    let dir = var("APPDIR")?.canonicalize().ok()?;
    if !std::env::current_exe().ok()?.starts_with(dir) {
        return None;
    }
    var("APPIMAGE").filter(|file| file.is_absolute() && file.is_file())
}

/// The folder in which Envelope was started. An AppImage goes on to a folder
/// of its own, where its libraries look for what they need.
pub fn started_in() -> PathBuf {
    let own = file().and_then(|_| std::env::var_os("OWD"));
    own.map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| "/".into())
}

/// Puts Envelope into the menu, or where the file is now and the icon that goes
/// with the desktop into its entry.
pub fn join_menu() {
    let (Some(file), Some(data)) = (file(), dirs::data_dir()) else {
        return;
    };
    let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let shared = shared.split(':').map(Path::new);
    if is_there(&file, &data, shared) {
        return;
    }
    let joined = join(&file, &data, goes_with_it());
    if joined.is_ok() {
        let _ = LAID_OUT.set(data.clone());
    }
    match joined {
        Ok(false) => {}
        Ok(true) => {
            tracing::info!("the menu has this Envelope now: {}", file.display());
            // What opens what is looked up in an index.
            let mut index = Command::new("update-desktop-database");
            index
                .arg(data.join("applications"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            super::desktop::outside(&mut index);
            let _ = index.status();
        }
        Err(e) => tracing::warn!("Envelope could not be put into the menu: {e}"),
    }
}

/// Whether the menu has Envelope without us: from a package, whose entry ours
/// would hide, or from a program that looks after AppImages.
fn is_there<'a>(file: &Path, data: &Path, shared: impl Iterator<Item = &'a Path>) -> bool {
    let ours = format!("{ID}.desktop");
    let mut packages = shared.map(|dir| dir.join("applications").join(&ours));
    if packages.any(|entry| entry.is_file()) {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(data.join("applications")) else {
        return false;
    };
    let names_it = |line: &str| {
        let command = line.strip_prefix("Exec=");
        command.is_some_and(|c| file.to_str().is_some_and(|file| c.contains(file)))
    };
    entries
        .flatten()
        .filter(|entry| *entry.file_name() != *ours)
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .any(|text| text.lines().any(names_it))
}

/// Whether anything had to be written for it.
fn join(file: &Path, data: &Path, shown: &str) -> io::Result<bool> {
    let path = file
        .to_str()
        .filter(|path| !path.contains(char::is_control))
        .ok_or_else(|| io::Error::other("its path cannot be written into an entry"))?;
    let mut new = false;
    for (name, icon) in ICONS {
        new |= keep(&data.join(name), icon)?;
    }
    for (name, icon) in SHOWN {
        new |= keep(&drawing(data, name), icon)?;
    }
    // By its path: a desktop that runs already does not know of icons that
    // came after it started, and would show none until the next login.
    let icon = drawing(data, shown);
    let icon = icon.to_str().unwrap_or(ID);
    let entry = data.join("applications").join(format!("{ID}.desktop"));
    new |= keep(&entry, entry_for(path, icon).as_bytes())?;
    Ok(new)
}

/// Writes a file unless that is in it already.
fn keep(at: &Path, content: &[u8]) -> io::Result<bool> {
    if std::fs::read(at).is_ok_and(|old| old == content) {
        return Ok(false);
    }
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Whoever watches the folder never sees half of it.
    let next = at.with_extension("next");
    std::fs::write(&next, content)?;
    std::fs::rename(next, at)?;
    Ok(true)
}

/// Our entry of the menu, for the file at `path` and with the icon at `icon`.
fn entry_for(path: &str, icon: &str) -> String {
    let command = word(path);
    let mut entry = String::with_capacity(ENTRY.len() + 3 * path.len() + icon.len());
    for line in ENTRY.lines() {
        if let Some(rest) = line.strip_prefix("Exec=envelope") {
            entry += &format!("Exec={command}{rest}");
        } else if line.starts_with("Icon=") {
            entry += &format!("Icon={}", icon.replace('\\', "\\\\"));
        } else {
            entry += line;
        }
        entry.push('\n');
        // Not shown once the file is gone.
        if line == "Type=Application" {
            entry += &format!("TryExec={}\n", path.replace('\\', "\\\\"));
        }
    }
    entry
}

/// A path as a word of an `Exec` line (Desktop Entry Specification).
pub fn word(path: &str) -> String {
    let mut quoted = String::with_capacity(path.len() + 2);
    for c in path.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    // And the values of keys have escapes of their own.
    format!("\"{}\"", quoted.replace('\\', "\\\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_words_whatever_is_in_them() {
        assert_eq!(word("/a/Envelope.AppImage"), r#""/a/Envelope.AppImage""#);
        assert_eq!(word("/my apps/100%/x"), r#""/my apps/100%%/x""#);
        assert_eq!(word(r#"/$HOME/"q"\"#), r#""/\\$HOME/\\"q\\"\\\\""#);
    }

    #[test]
    fn leaves_the_menu_to_who_has_it_there() {
        let root = std::env::temp_dir().join(format!("envelope-there-{}", std::process::id()));
        let (data, usr) = (root.join("data"), root.join("usr"));
        let file = Path::new("/home/me/Apps/Envelope.AppImage");
        let entry = |dir: &Path, name: &str, text: &str| {
            std::fs::create_dir_all(dir.join("applications")).unwrap();
            std::fs::write(dir.join("applications").join(name), text).unwrap();
        };
        let there = || is_there(file, &data, [Path::new(""), &usr].into_iter());
        assert!(!there(), "nothing is there at all");
        assert!(join(file, &data, ID).unwrap());
        assert!(!there(), "ours alone, which follows the file");
        entry(&data, "other.desktop", "[Desktop Entry]\nExec=other %u\n");
        assert!(!there());
        let launcher = "[Desktop Entry]\nExec=/home/me/Apps/Envelope.AppImage %u\n";
        entry(&data, "appimagekit_1a2b-Envelope.desktop", launcher);
        assert!(there(), "another program sees to it");
        std::fs::remove_dir_all(&data).unwrap();
        entry(
            &usr,
            "io.github.burakgon.Envelope.desktop",
            "[Desktop Entry]\n",
        );
        assert!(there(), "a package has it");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn joins_the_menu_once_and_follows_the_file() {
        let data = std::env::temp_dir().join(format!("envelope-menu-{}", std::process::id()));
        let entry = data.join("applications/io.github.burakgon.Envelope.desktop");
        let [night, day] = SHOWN.map(|(name, _)| name);
        assert!(join(Path::new("/opt/my apps/Envelope.AppImage"), &data, night).unwrap());
        let text = std::fs::read_to_string(&entry).unwrap();
        for line in [
            "TryExec=/opt/my apps/Envelope.AppImage",
            r#"Exec="/opt/my apps/Envelope.AppImage" %u"#,
            r#"Exec="/opt/my apps/Envelope.AppImage" --compose"#,
            "StartupWMClass=io.github.burakgon.Envelope",
        ] {
            assert!(text.lines().any(|l| l == line), "{line} is not in {text}");
        }
        let icon = |text: &str| {
            let icon = text.lines().find_map(|l| l.strip_prefix("Icon="));
            std::fs::read(icon.unwrap()).unwrap()
        };
        assert_eq!(icon(&text), SHOWN[0].1);
        assert!(text.contains("x-scheme-handler/mailto;"), "{text}");
        assert!(!text.contains("Exec=envelope"), "{text}");

        // As it is, nothing is written: the desktop would read its menu anew.
        assert!(!join(Path::new("/opt/my apps/Envelope.AppImage"), &data, night).unwrap());
        assert!(join(Path::new("/home/me/Envelope.AppImage"), &data, night).unwrap());
        let text = std::fs::read_to_string(&entry).unwrap();
        assert!(!text.contains("/opt/"), "{text}");
        // By day there is another icon.
        assert!(join(Path::new("/home/me/Envelope.AppImage"), &data, day).unwrap());
        let text = std::fs::read_to_string(&entry).unwrap();
        assert_eq!(icon(&text), SHOWN[1].1);
        assert!(join(Path::new("/home/me/two\nlines"), &data, day).is_err());
        std::fs::remove_dir_all(data).unwrap();
    }
}
