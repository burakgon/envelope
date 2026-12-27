//! Reads SQLite's write-ahead log beside the connection that writes it.
//!
//! The log starts with a header (32 bytes: magic, version, page size,
//! checkpoint number, two salts, two checksums; big-endian), then frames: a
//! header (24 bytes: page number, size of the database in pages if the frame
//! ends a transaction or else 0, the salts, two checksums) and a page. A frame
//! counts when its salts are the header's and its checksum, which goes on from
//! the one of the frame before, is right; a transaction counts when the frame
//! that ends it does. That is what SQLite goes by after a crash, so whatever
//! counts here was committed, and what does not may still be half written.
//!
//! None of this needs the key of an encrypted database: the checksums are over
//! the pages as they are written.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const HEADER: usize = 32;
const FRAME: usize = 24;

/// A place in the log: after its first `frames` frames. The checksum covers
/// all of them, so two logs that agree on it agree on everything before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Position {
    pub salt: [u32; 2],
    pub frames: u32,
    pub checksum: [u32; 2],
}

pub(crate) struct Log {
    file: File,
    header: [u8; HEADER],
    pub page_size: usize,
    big_endian: bool,
}

/// What was committed after some position.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Committed {
    /// The end of the last transaction taken.
    pub to: Position,
    /// Pages in the database after it.
    pub size: u32,
    /// Each page that changed and the frame with its newest version, by page.
    pub pages: Vec<(u32, u32)>,
    /// It stopped because of the limit; there may be more.
    pub more: bool,
}

/// The log of the database at `path`.
pub(crate) fn path_of(path: &Path) -> PathBuf {
    beside(path, "-wal")
}

pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn word(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_be_bytes(word)
}

fn checksum(big_endian: bool, [mut a, mut b]: [u32; 2], data: &[u8]) -> [u32; 2] {
    let (pairs, _) = data.as_chunks::<8>();
    for [x0, x1, x2, x3, y0, y1, y2, y3] in pairs {
        let (x, y) = if big_endian {
            (
                u32::from_be_bytes([*x0, *x1, *x2, *x3]),
                u32::from_be_bytes([*y0, *y1, *y2, *y3]),
            )
        } else {
            (
                u32::from_le_bytes([*x0, *x1, *x2, *x3]),
                u32::from_le_bytes([*y0, *y1, *y2, *y3]),
            )
        };
        a = a.wrapping_add(x).wrapping_add(b);
        b = b.wrapping_add(y).wrapping_add(a);
    }
    [a, b]
}

impl Log {
    /// Opens a log. None when there is none, or nothing in it yet.
    ///
    /// Opening and closing it does not disturb SQLite: its locks are on the
    /// database and on the `-shm` file.
    pub fn open(path: &Path) -> io::Result<Option<Log>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut header = [0; HEADER];
        if !fill(&mut file, &mut header)? {
            return Ok(None);
        }
        let magic = word(&header, 0);
        let page_size = word(&header, 8);
        let big_endian = magic & 1 == 1;
        let sums = [word(&header, 24), word(&header, 28)];
        let good = magic & !1 == 0x377f_0682
            && word(&header, 4) == 3_007_000
            && page_size.is_power_of_two()
            && (512..=65536).contains(&page_size)
            && checksum(big_endian, [0, 0], &header[..24]) == sums;
        Ok(good.then(|| Log {
            file,
            header,
            page_size: page_size as usize,
            big_endian,
        }))
    }

    /// Before its first frame.
    pub fn start(&self) -> Position {
        Position {
            salt: [word(&self.header, 16), word(&self.header, 20)],
            frames: 0,
            checksum: [word(&self.header, 24), word(&self.header, 28)],
        }
    }

    pub fn salt(&self) -> [u32; 2] {
        self.start().salt
    }

    /// Whether this is still the log it was when it was opened.
    pub fn unchanged(&self) -> io::Result<bool> {
        let mut now = [0; HEADER];
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0))?;
        Ok(fill(&mut file, &mut now)? && now == self.header)
    }

    fn offset(&self, frame: u32) -> u64 {
        HEADER as u64 + u64::from(frame - 1) * (FRAME + self.page_size) as u64
    }

    /// Whether the frame that `position` ends with is the one that was there.
    pub fn holds(&self, position: &Position) -> io::Result<bool> {
        if position.frames == 0 {
            return Ok(*position == self.start());
        }
        let mut header = [0; FRAME];
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.offset(position.frames)))?;
        Ok(fill(&mut file, &mut header)?
            && [word(&header, 8), word(&header, 12)] == position.salt
            && [word(&header, 16), word(&header, 20)] == position.checksum)
    }

    /// Whether everything up to `position` is here and good.
    pub fn contains(&self, position: &Position) -> io::Result<bool> {
        self.leads(self.start(), position)
    }

    /// Whether what follows `from` goes on to `position`, and nothing else was
    /// written there.
    pub fn leads(&self, from: Position, position: &Position) -> io::Result<bool> {
        if position.salt != self.salt() || from.salt != position.salt {
            return Ok(false);
        }
        if from == *position {
            return self.holds(position);
        }
        let mut found = false;
        self.walk(from, |at, _, _| {
            found = at == *position;
            at.frames < position.frames
        })?;
        Ok(found)
    }

    /// Calls `f` with the position after each good frame that follows `from`,
    /// its page, and the size of the database if it ends a transaction, for as
    /// long as `f` says.
    fn walk(
        &self,
        from: Position,
        mut f: impl FnMut(Position, u32, u32) -> bool,
    ) -> io::Result<()> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.offset(from.frames + 1)))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut frame = vec![0; FRAME + self.page_size];
        let mut at = from;
        while fill(&mut reader, &mut frame)? {
            let page = word(&frame, 0);
            if page == 0 || [word(&frame, 8), word(&frame, 12)] != at.salt {
                break;
            }
            let sums = checksum(self.big_endian, at.checksum, &frame[..8]);
            let sums = checksum(self.big_endian, sums, &frame[FRAME..]);
            if sums != [word(&frame, 16), word(&frame, 20)] {
                break;
            }
            at.frames += 1;
            at.checksum = sums;
            if !f(at, page, word(&frame, 4)) {
                break;
            }
        }
        Ok(())
    }

    /// What was committed after `from`, whole transactions of it: as many as
    /// have at most `limit` pages together, but at least one.
    pub fn committed(&self, from: Position, limit: usize) -> io::Result<Committed> {
        let mut out = Committed {
            to: from,
            size: 0,
            pages: Vec::new(),
            more: false,
        };
        let mut pages: HashMap<u32, u32> = HashMap::new();
        let mut open: Vec<(u32, u32)> = Vec::new();
        self.walk(from, |at, page, size| {
            open.push((page, at.frames));
            if size == 0 {
                return true;
            }
            let new = open.iter().filter(|(p, _)| !pages.contains_key(p)).count();
            if out.to != from && pages.len() + new > limit {
                out.more = true;
                return false;
            }
            pages.extend(open.drain(..));
            out.to = at;
            out.size = size;
            out.more = pages.len() > limit;
            !out.more
        })?;
        // What a shrinking database cut off is not part of it any more.
        out.pages = pages.into_iter().filter(|(p, _)| *p <= out.size).collect();
        out.pages.sort_unstable();
        Ok(out)
    }

    /// Takes away what comes after the first `frames` frames of the log at
    /// `path`, for good when it returns.
    pub fn cut(path: &Path, frames: u32) -> io::Result<()> {
        let Some(log) = Log::open(path)? else {
            return Ok(());
        };
        let end = log.offset(frames + 1);
        let file = File::options().write(true).open(path)?;
        if file.metadata()?.len() > end {
            file.set_len(end)?;
            file.sync_data()?;
        }
        Ok(())
    }

    /// Reads the page of a frame that [`Log::committed`] gave.
    pub fn read(&self, (page, frame): (u32, u32), to: &mut [u8]) -> io::Result<()> {
        let mut header = [0; FRAME];
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.offset(frame)))?;
        file.read_exact(&mut header)?;
        if word(&header, 0) != page || [word(&header, 8), word(&header, 12)] != self.salt() {
            return Err(io::Error::other("the log changed while it was read"));
        }
        file.read_exact(to)
    }
}

/// Like `read_exact`, but false when the file ends first.
fn fill(reader: &mut impl Read, to: &mut [u8]) -> io::Result<bool> {
    match reader.read_exact(to) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}
