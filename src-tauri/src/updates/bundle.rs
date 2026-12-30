//! An app for macOS comes as an archive of its folder.

use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;

/// Unpacks the one app in `archive` to the folder `into`, whatever it is
/// called in there.
pub fn unpack(archive: &Path, into: &Path) -> io::Result<()> {
    let wrong = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    // One from a computer that stopped meanwhile.
    if into.exists() {
        super::trial::remove(into)?;
    }
    std::fs::create_dir(into)?;
    let mut archive = tar::Archive::new(GzDecoder::new(BufReader::new(File::open(archive)?)));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let within: PathBuf = path.components().skip(1).collect();
        if !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(wrong("a name in it leads out of it"));
        }
        // The folder itself.
        if within.as_os_str().is_empty() {
            continue;
        }
        let to = into.join(within);
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        entry.unpack(&to)?;
    }
    if !super::program(into).is_file() {
        return Err(wrong("there is no Envelope in it"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::program;
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = format!("envelope-bundle-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        /// An archive of files, by names that may be anything.
        fn archive(&self, files: &[(&str, &str)]) -> PathBuf {
            let at = self.0.join("archive");
            let to = flate2::write::GzEncoder::new(File::create(&at).unwrap(), Default::default());
            let mut archive = tar::Builder::new(to);
            for (name, content) in files {
                let mut head = tar::Header::new_ustar();
                head.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
                match content.strip_prefix("-> ") {
                    Some(target) => {
                        head.set_entry_type(tar::EntryType::Symlink);
                        head.set_link_name(target).unwrap();
                        head.set_size(0);
                    }
                    None => head.set_size(content.len() as u64),
                }
                head.set_mode(0o755);
                head.set_cksum();
                let content = if head.size().unwrap() == 0 {
                    ""
                } else {
                    content
                };
                archive.append(&head, content.as_bytes()).unwrap();
            }
            archive.into_inner().unwrap().finish().unwrap();
            at
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_app_is_the_same_by_another_name() {
        let folder = Folder::new("same");
        let into = folder.0.join(".Mail.app.next");
        // Left by a computer that stopped in the middle of the last one.
        std::fs::create_dir(&into).unwrap();
        std::fs::write(into.join("old"), "").unwrap();
        let archive = folder.archive(&[
            ("Envelope.app/Contents/MacOS/envelope", "program"),
            ("Envelope.app/Contents/Frameworks/A/Versions/1/a", "a"),
            ("Envelope.app/Contents/Frameworks/A/Versions/Now", "-> 1"),
        ]);
        unpack(&archive, &into).unwrap();
        assert_eq!(std::fs::read(program(&into)).unwrap(), b"program");
        let mode = std::fs::metadata(program(&into)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o755);
        let now = into.join("Contents/Frameworks/A/Versions/Now");
        assert_eq!(std::fs::read_link(&now).unwrap(), Path::new("1"));
        assert_eq!(std::fs::read(now.join("a")).unwrap(), b"a");
        assert!(!into.join("old").exists());
    }

    #[test]
    fn nothing_gets_out_of_it() {
        let folder = Folder::new("out");
        let into = folder.0.join("into");
        let program = ("Envelope.app/Contents/MacOS/envelope", "program");
        for name in ["Envelope.app/../../out", "/tmp/envelope-out", "../out"] {
            let archive = folder.archive(&[program, (name, "out")]);
            assert!(unpack(&archive, &into).is_err(), "{name}");
        }
        assert!(!folder.0.join("out").exists());
        assert!(!Path::new("/tmp/envelope-out").exists());
        let archive = folder.archive(&[("Envelope.app/Contents/Info.plist", "")]);
        assert!(unpack(&archive, &into).is_err(), "without a program");
        std::fs::write(&archive, "no archive").unwrap();
        assert!(unpack(&archive, &into).is_err());
    }
}
