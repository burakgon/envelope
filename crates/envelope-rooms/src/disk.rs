//! What has to stay free on the disk that everybody's mailboxes share.

use std::path::Path;

/// What stays free on a volume of this size, for the databases of all who are
/// on it. They grow with every message, and without room no mail comes in.
pub(crate) fn kept_free(size: u64) -> u64 {
    (size / 10).max(2 << 30)
}

/// Whether the volume of `dir` has room for files beside that. When it does not
/// say, it has.
pub(crate) fn has_room(dir: &Path, kept_free: fn(u64) -> u64) -> bool {
    match rustix::fs::statvfs(dir) {
        Ok(volume) => {
            volume.f_bavail * volume.f_frsize >= kept_free(volume.f_blocks * volume.f_frsize)
        }
        Err(e) => {
            tracing::warn!("cannot tell how much room {} has: {e}", dir.display());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn databases_keep_their_room() {
        const GB: u64 = 1 << 30;
        assert_eq!(kept_free(30 * GB), 3 * GB);
        assert_eq!(kept_free(8 * GB), 2 * GB);
        let dir = tempfile::tempdir().unwrap();
        assert!(has_room(dir.path(), |_| 0));
        assert!(!has_room(dir.path(), |size| size));
        assert!(has_room(&dir.path().join("not there"), |size| size));
    }
}
