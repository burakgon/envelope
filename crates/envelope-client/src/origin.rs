//! Files that came with mail say so, where the system goes by it. macOS then
//! asks before it opens a program among them, and looks whether it knows it to
//! be a bad one.

use std::path::Path;

/// Marks a file as one that came from somewhere else. Where a disk cannot keep
/// that, the file is there all the same.
#[cfg(target_os = "macos")]
pub fn mark(file: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    // As browsers write it: downloaded, when, and by whom.
    let mark = format!("0081;{:08x};Envelope;", now.as_secs());
    let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: two texts that end with a zero, and a value of this length.
    let done = unsafe {
        libc::setxattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            mark.as_ptr().cast(),
            mark.len(),
            0,
            0,
        )
    };
    if done != 0 {
        let e = std::io::Error::last_os_error();
        tracing::debug!("a file does not say that it came with mail: {e}");
    }
}

/// Nothing goes by it here.
#[cfg(not(target_os = "macos"))]
pub fn mark(_: &Path) {}
