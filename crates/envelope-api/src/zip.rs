//! Writes zip files: files one after the other as they are (what people
//! attach is mostly compressed already), copied through piece by piece. No
//! zip64, so 4 GB at most.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use chrono::{Datelike, NaiveDateTime, Timelike};

/// The version of the format that has all of this (2.0).
const VERSION: u16 = 20;
/// Names are UTF-8.
const UTF8: u16 = 1 << 11;
/// How much is copied at a time: a moment's work.
const PIECE: usize = 256 * 1024;

pub(crate) struct Zip {
    out: BufWriter<File>,
    entries: Vec<Entry>,
    /// The checksum and size so far of the last entry, while it is added.
    crc: crc32fast::Hasher,
    size: u64,
    piece: Vec<u8>,
    /// When the files are said to be from: the date and time of MS-DOS.
    date: u16,
    time: u16,
}

struct Entry {
    name: String,
    /// Where it starts in the file.
    offset: u32,
    crc: u32,
    size: u32,
}

fn too_large() -> io::Error {
    io::Error::other("these files are too large for one download, save them one by one")
}

/// A number as a zip file has it. The highest says "see the zip64 record".
fn within(n: u64) -> io::Result<u32> {
    u32::try_from(n)
        .ok()
        .filter(|n| *n < u32::MAX)
        .ok_or_else(too_large)
}

impl Zip {
    pub fn create(path: &Path, now: NaiveDateTime) -> io::Result<Zip> {
        let years = u16::try_from(now.year() - 1980).unwrap_or(0).min(127);
        Ok(Zip {
            out: BufWriter::with_capacity(64 * 1024, File::create(path)?),
            entries: Vec::new(),
            crc: crc32fast::Hasher::new(),
            size: 0,
            piece: vec![0; PIECE],
            date: years << 9 | (now.month() as u16) << 5 | now.day() as u16,
            time: ((now.hour() as u16) << 11)
                | ((now.minute() as u16) << 5)
                | (now.second() as u16 / 2),
        })
    }

    /// Begins a file: [`Zip::take`] until it has all, then [`Zip::end`]. Names
    /// are the caller's to keep apart.
    pub fn begin(&mut self, name: &str) -> io::Result<()> {
        let entry = Entry {
            name: name.to_owned(),
            offset: within(self.out.stream_position()?)?,
            crc: 0,
            size: 0,
        };
        self.header(&entry)?;
        self.entries.push(entry);
        self.crc = crc32fast::Hasher::new();
        self.size = 0;
        Ok(())
    }

    /// Copies the next piece of the file. False when there is none left.
    pub fn take(&mut self, from: &mut impl Read) -> io::Result<bool> {
        let n = loop {
            match from.read(&mut self.piece) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                read => break read?,
            }
        };
        let piece = &self.piece[..n];
        self.crc.update(piece);
        self.out.write_all(piece)?;
        self.size += n as u64;
        Ok(n > 0)
    }

    /// Ends the file begun last.
    pub fn end(&mut self) -> io::Result<()> {
        let Some(mut entry) = self.entries.pop() else {
            return Ok(());
        };
        entry.crc = std::mem::take(&mut self.crc).finalize();
        entry.size = within(self.size)?;
        // Now that they are known. Readers that go through a file from its
        // start need them there.
        let end = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(entry.offset.into()))?;
        self.header(&entry)?;
        self.out.seek(SeekFrom::Start(end))?;
        self.entries.push(entry);
        Ok(())
    }

    fn header(&mut self, entry: &Entry) -> io::Result<()> {
        self.out.write_all(b"PK\x03\x04")?;
        self.about(entry)?;
        self.out.write_all(entry.name.as_bytes())
    }

    /// What the header of a file and its line in the directory both say.
    fn about(&mut self, entry: &Entry) -> io::Result<()> {
        let name = u16::try_from(entry.name.len()).map_err(io::Error::other)?;
        // Needs version 2.0; nothing compressed; no extra fields.
        for n in [VERSION, UTF8, 0, self.time, self.date] {
            self.out.write_all(&n.to_le_bytes())?;
        }
        for n in [entry.crc, entry.size, entry.size] {
            self.out.write_all(&n.to_le_bytes())?;
        }
        for n in [name, 0] {
            self.out.write_all(&n.to_le_bytes())?;
        }
        Ok(())
    }

    /// Writes the directory: only with it is this a zip file.
    pub fn finish(mut self) -> io::Result<()> {
        let count = u16::try_from(self.entries.len())
            .ok()
            .filter(|n| *n < u16::MAX)
            .ok_or_else(too_large)?;
        let start = within(self.out.stream_position()?)?;
        for entry in std::mem::take(&mut self.entries) {
            self.out.write_all(b"PK\x01\x02")?;
            // Made on Unix, for the permissions below.
            self.out.write_all(&(3 << 8 | VERSION).to_le_bytes())?;
            self.about(&entry)?;
            // No comment, on the first disk, nothing known about the content.
            self.out.write_all(&[0; 6])?;
            self.out.write_all(&(0o100_644_u32 << 16).to_le_bytes())?;
            self.out.write_all(&entry.offset.to_le_bytes())?;
            self.out.write_all(entry.name.as_bytes())?;
        }
        let size = within(self.out.stream_position()?)? - start;
        self.out.write_all(b"PK\x05\x06\0\0\0\0")?;
        self.out.write_all(&count.to_le_bytes())?;
        self.out.write_all(&count.to_le_bytes())?;
        self.out.write_all(&size.to_le_bytes())?;
        self.out.write_all(&start.to_le_bytes())?;
        self.out.write_all(&[0; 2])?;
        self.out.flush()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Reads a zip file as programs do, by its directory, and checks what the
    /// headers of the files say against it.
    pub(crate) fn read(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let u16 = |at: usize| u16::from_le_bytes(zip[at..at + 2].try_into().unwrap()) as usize;
        let u32 = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) as usize;
        let end = zip.len() - 22;
        assert_eq!(&zip[end..end + 4], b"PK\x05\x06");
        let mut at = u32(end + 16);
        assert_eq!(at + u32(end + 12), end);
        let mut files = Vec::new();
        for _ in 0..u16(end + 10) {
            assert_eq!(&zip[at..at + 4], b"PK\x01\x02");
            let (crc, size, name) = (u32(at + 16), u32(at + 24), u16(at + 28));
            let start = u32(at + 42);
            assert_eq!(&zip[start..start + 4], b"PK\x03\x04");
            // Version to name length are the same in both.
            assert_eq!(zip[start + 4..start + 30], zip[at + 6..at + 32]);
            let title = &zip[at + 46..at + 46 + name];
            assert_eq!(&zip[start + 30..start + 30 + name], title);
            let content = &zip[start + 30 + name..start + 30 + name + size];
            assert_eq!(crc32fast::hash(content) as usize, crc);
            files.push((String::from_utf8(title.to_vec()).unwrap(), content.to_vec()));
            at += 46 + name;
        }
        assert_eq!(at, end);
        files
    }

    #[test]
    fn writes_what_other_programs_read() {
        let path = std::env::temp_dir().join(format!("envelope-{}.zip", uuid::Uuid::new_v4()));
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 25)
            .and_then(|d| d.and_hms_opt(19, 45, 31))
            .unwrap();
        let mut zip = Zip::create(&path, now).unwrap();
        // Larger than what is read at once.
        let large: Vec<u8> = (0..200_000_u32).flat_map(u32::to_le_bytes).collect();
        for (name, mut content) in [("empty.txt", &b""[..]), ("Übersicht.bin", &large)] {
            zip.begin(name).unwrap();
            while zip.take(&mut content).unwrap() {}
            zip.end().unwrap();
        }
        zip.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            read(&bytes),
            [
                ("empty.txt".to_owned(), Vec::new()),
                ("Übersicht.bin".to_owned(), large),
            ]
        );
        // 19:45:30 on 25 December 2026, to two seconds as MS-DOS had it.
        assert_eq!(bytes[10..14], [0xaf, 0x9d, 0x99, 0x5d]);
    }

    #[test]
    fn says_what_does_not_fit() {
        assert_eq!(within(4_294_967_294).unwrap(), 4_294_967_294);
        assert!(within(4_294_967_295).is_err());
        assert!(within(5_000_000_000).is_err());
    }
}
