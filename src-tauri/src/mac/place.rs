//! What newer versions take the place of here: the app that this Envelope is,
//! a folder like `/Applications/Envelope.app`.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use objc2_foundation::NSProcessInfo;
use parking_lot::Mutex;

/// The same name in every release: this one is for updates, and people get a
/// disk image.
pub const FILE: &str = "Envelope-macOS.app.tar.gz";

/// Where it is, as far as is known.
static HERE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// The app this Envelope runs from.
pub fn file() -> Option<PathBuf> {
    HERE.lock()
        .get_or_insert_with(|| app_of(&std::env::current_exe().ok()?.canonicalize().ok()?))
        .clone()
}

/// It has moved, and starts from there the next time.
pub fn moved_to(app: PathBuf) {
    *HERE.lock() = Some(Some(app));
}

/// The app that a program is in: `Envelope.app/Contents/MacOS/envelope`.
fn app_of(program: &Path) -> Option<PathBuf> {
    let contents = program.parent()?.parent()?;
    let app = contents.parent()?;
    let is_app = contents.ends_with("Contents")
        && app.extension().is_some_and(|e| e == "app")
        && contents.join("Info.plist").is_file();
    is_app.then(|| app.to_owned())
}

/// The same, where another can take its place. What somebody else has put
/// there is theirs to replace.
pub fn to_replace() -> Option<PathBuf> {
    file().filter(|app| may_write(&app.join("Contents")))
}

pub fn may_write(folder: &Path) -> bool {
    // SAFETY: a path that ends with a zero.
    name(folder).is_ok_and(|folder| unsafe { libc::access(folder.as_ptr(), libc::W_OK) } == 0)
}

/// Whether an app is where it will not stay: in a disk image, or where macOS
/// starts it from when it was unpacked somewhere and never moved (App
/// Translocation).
pub fn is_on_loan(app: &Path) -> bool {
    app.components()
        .any(|part| part.as_os_str() == "AppTranslocation")
        || (app.starts_with("/Volumes") && is_read_only(app))
}

fn is_read_only(place: &Path) -> bool {
    let Ok(place) = name(place) else { return false };
    let mut about = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a path that ends with a zero, and room for the answer, which is
    // looked at only when there is one.
    unsafe {
        libc::statfs(place.as_ptr(), about.as_mut_ptr()) == 0
            && about.assume_init().f_flags & libc::MNT_RDONLY as u32 != 0
    }
}

/// The version of macOS.
pub fn system() -> Option<String> {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    Some(format!(
        "{}.{}.{}",
        version.majorVersion, version.minorVersion, version.patchVersion
    ))
}

/// Has two folders change places, at once.
pub fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    let (one, other) = (name(one)?, name(other)?);
    // SAFETY: two paths that end with a zero.
    if unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // Not every kind of disk can do it.
        Some(libc::ENOTSUP | libc::EINVAL) => Err(io::ErrorKind::Unsupported.into()),
        _ => Err(e),
    }
}

/// What was unpacked comes from us, as its signature says: macOS need not ask
/// the person whether they trust it.
pub fn is_ours(app: &Path) {
    let mut left = vec![app.to_owned()];
    while let Some(path) = left.pop() {
        if let Ok(name) = name(&path) {
            // SAFETY: two texts that end with a zero.
            unsafe {
                libc::removexattr(
                    name.as_ptr(),
                    c"com.apple.quarantine".as_ptr(),
                    libc::XATTR_NOFOLLOW,
                );
            }
        }
        let is_folder = std::fs::symlink_metadata(&path).is_ok_and(|about| about.is_dir());
        if is_folder && let Ok(entries) = std::fs::read_dir(&path) {
            left.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
}

fn name(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = format!("envelope-place-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn knows_the_app_that_a_program_is_in() {
        let folder = Folder::new("app");
        let app = folder.0.join("Post & Kalender.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let program = app.join("Contents/MacOS/envelope");
        assert_eq!(app_of(&program), None, "a folder that only looks like one");
        std::fs::write(app.join("Contents/Info.plist"), "").unwrap();
        assert_eq!(app_of(&program), Some(app));
        assert_eq!(app_of(Path::new("/usr/local/bin/envelope")), None);
        assert_eq!(file(), None, "the tests are none");
    }

    #[test]
    fn two_folders_change_places() {
        let folder = Folder::new("exchange");
        let (one, other) = (folder.0.join("one"), folder.0.join("other"));
        for app in [&one, &other] {
            std::fs::create_dir(app).unwrap();
            std::fs::write(app.join("name"), app.file_name().unwrap().as_bytes()).unwrap();
        }
        exchange(&one, &other).unwrap();
        assert_eq!(std::fs::read(one.join("name")).unwrap(), b"other");
        assert_eq!(std::fs::read(other.join("name")).unwrap(), b"one");
        assert!(exchange(&one, &folder.0.join("nowhere")).is_err());
    }

    #[test]
    fn tells_what_is_on_loan() {
        let translocated = "/private/var/folders/ab/x/T/AppTranslocation/0F/d/Envelope.app";
        assert!(is_on_loan(Path::new(translocated)));
        assert!(!is_on_loan(Path::new("/Applications/Envelope.app")));
        assert!(is_read_only(Path::new("/System")) && !is_read_only(&std::env::temp_dir()));
        let (major, _) = system()
            .unwrap()
            .split_once('.')
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .unwrap();
        assert!(major.parse::<u32>().unwrap() >= 13);
    }

    #[test]
    fn what_is_ours_is_not_asked_about() {
        let folder = Folder::new("ours");
        let file = folder.0.join("Contents/Info.plist");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let marked = |path: &Path| {
            let path = name(path).unwrap();
            let mark = c"com.apple.quarantine".as_ptr();
            // SAFETY: texts that end with a zero, and no room for an answer.
            unsafe { libc::getxattr(path.as_ptr(), mark, std::ptr::null_mut(), 0, 0, 0) >= 0 }
        };
        for path in [&folder.0, &file] {
            let path = name(path).unwrap();
            let value = b"0081;00000000;Test;";
            let mark = c"com.apple.quarantine".as_ptr();
            // SAFETY: as above, with a value of this length.
            unsafe {
                libc::setxattr(
                    path.as_ptr(),
                    mark,
                    value.as_ptr().cast(),
                    value.len(),
                    0,
                    0,
                )
            };
        }
        assert!(marked(&file) && marked(&folder.0));
        is_ours(&folder.0);
        assert!(!marked(&file) && !marked(&folder.0));
    }
}
