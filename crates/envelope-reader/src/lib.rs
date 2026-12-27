//! The text of documents that people send each other: PDF, Word, Excel,
//! PowerPoint, OpenDocument. For whoever can't open them, such as an agent.
//!
//! A document is what a stranger sent. So it is read by programs without a
//! line of C, in a process of its own that can take only so much memory and
//! time ([`Reader`]), and what a person would not see in it is left out and
//! counted: white words on white, letters too small to read, text beside the
//! page or under something else.

mod clean;
mod open;
mod pdf;
mod process;
mod sheet;
mod slides;
mod word;
mod xml;

use std::io::{Cursor, Read as _};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

pub use clean::{clean, shows_nothing};
pub use process::{Reader, WORD, child};

/// Documents larger than this are not read.
pub const LARGEST: u64 = 25 << 20;
/// After this no other page is begun: the next piece starts with it.
const ENOUGH: Duration = Duration::from_secs(4);

/// Where reading goes on: in which page, slide or sheet, counted from 0, and
/// after how many characters of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Place {
    pub part: usize,
    pub at: usize,
}

/// What a document is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Parts {
    Pages,
    Slides,
    Sheets,
    /// It flows: where its pages end, only a printer knows.
    One,
}

/// Some of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub text: String,
    pub next: Option<Place>,
    pub parts: Parts,
    /// How many there are.
    pub count: usize,
    pub seen: Seen,
}

/// What there is to know about the text of a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Seen {
    /// Characters nobody sees, which are not in the text.
    pub hidden: usize,
    /// Letters of a scan, as a program recognized them.
    pub recognized: bool,
    /// Pages that are pictures without a text.
    pub pictures: usize,
    /// Letters that the document does not say the meaning of.
    pub unknown: usize,
    /// Somebody's changes and remarks are in it.
    pub changes: bool,
}

/// Why there is no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unreadable {
    /// It is no document of a kind that is read here.
    Other,
    /// It takes a password.
    Locked,
    Broken,
    /// It takes more memory or time than one document gets.
    TooMuch,
    /// It has only so many pages, slides or sheets.
    NoPart(usize),
}

type Result<T, E = Unreadable> = std::result::Result<T, E>;

/// The text of one page, slide or sheet, or as much of it as was asked for.
struct Part {
    /// `Page 3`
    name: String,
    text: String,
    /// There is more than that.
    more: bool,
}

trait Document {
    fn parts(&self) -> (Parts, usize);

    /// Part `n`, up to some `enough` characters or a little more. The same as
    /// long as it goes, however much is asked for.
    fn part(&mut self, n: usize, enough: usize, seen: &mut Seen) -> Result<Part>;
}

/// Whether it is worth looking into a file, by its type or its name.
pub fn may_be(kind: &str, name: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    const ENDS: [&str; 15] = [
        "pdf", "docx", "docm", "dotx", "xlsx", "xlsm", "xlsb", "xls", "xltx", "pptx", "pptm",
        "ppsx", "odt", "ods", "odp",
    ];
    kind == "application/pdf"
        || kind == "application/x-pdf"
        || kind == "application/vnd.ms-excel"
        || kind.contains("openxmlformats-officedocument")
        || kind.contains("opendocument")
        || end.is_some_and(|e| ENDS.contains(&e.as_str()))
}

type Archive = ZipArchive<Cursor<Vec<u8>>>;

/// By what is in it: a name says what its sender likes.
fn open(data: Vec<u8>) -> Result<Box<dyn Document>> {
    // Some have a line of their mail program before the beginning.
    let start = &data[..data.len().min(1024)];
    if start.windows(5).any(|w| w == b"%PDF-") {
        return Ok(Box::new(pdf::Pages::open(data)?));
    }
    if data.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        // The container of old Office files, and of new ones with a password.
        let has = |name: &str| {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            data.windows(name.len()).any(|w| w == name)
        };
        if has("EncryptedPackage") {
            return Err(Unreadable::Locked);
        }
        if has("WordDocument") || has("PowerPoint Document") {
            return Err(Unreadable::Other);
        }
        return match sheet::Sheets::open(data, sheet::Kind::Xls) {
            // A message, a picture of a disk, or what else is in one.
            Err(Unreadable::Broken) => Err(Unreadable::Other),
            other => Ok(Box::new(other?)),
        };
    }
    if !data.starts_with(b"PK") {
        return Err(Unreadable::Other);
    }
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| Unreadable::Broken)?;
    let unpacked = |a: Archive| a.into_inner().into_inner();
    let mut kind = String::new();
    if let Ok(file) = archive.by_name("mimetype") {
        let _ = file.take(200).read_to_string(&mut kind);
    }
    if let Some(kind) = kind
        .trim()
        .strip_prefix("application/vnd.oasis.opendocument.")
    {
        return Ok(match kind.split('-').next() {
            Some("spreadsheet") => {
                Box::new(sheet::Sheets::open(unpacked(archive), sheet::Kind::Ods)?)
            }
            Some("text") => Box::new(open::Text::open(archive)?),
            Some("presentation") => Box::new(open::Slides::open(archive)?),
            _ => return Err(Unreadable::Other),
        });
    }
    // Which file of it is the document, only its relations say.
    let main = xml::relations(&mut archive, "")?
        .into_iter()
        .find(|r| r.kind.ends_with("/officeDocument"))
        .ok_or(Unreadable::Other)?
        .target;
    if main.ends_with(".bin") {
        let sheets = sheet::Sheets::open(unpacked(archive), sheet::Kind::Xlsb)?;
        return Ok(Box::new(sheets));
    }
    Ok(match xml::root(&mut archive, &main)?.as_deref() {
        Some("document") => Box::new(word::Word::open(archive, main)?),
        Some("presentation") => Box::new(slides::Slides::open(archive, &main)?),
        Some("workbook") => Box::new(sheet::Sheets::open(unpacked(archive), sheet::Kind::Xlsx)?),
        _ => return Err(Unreadable::Other),
    })
}

/// The text of a document from a place on, at most `room` characters of it.
/// Pages, slides and sheets stay whole, unless one alone is too long.
///
/// Runs in this process, with nothing to hold it: see [`Reader`].
pub fn read(data: Vec<u8>, from: Place, room: usize) -> Result<Piece> {
    let started = Instant::now();
    let mut document = open(data)?;
    let (parts, count) = document.parts();
    if from.part >= count.max(1) {
        return Err(Unreadable::NoPart(count));
    }
    let mut seen = Seen::default();
    let mut text = String::new();
    let mut left = room;
    let mut next = None;
    // The first of some pages in a row that are pictures.
    let mut pictures: Option<usize> = None;
    let say_pictures = |text: &mut String, pictures: &mut Option<usize>, end: usize| {
        if let Some(first) = pictures.take() {
            let last = end;
            text.push_str(&if first + 1 == last {
                format!("[Page {last}: a picture without text]\n\n")
            } else {
                format!("[Pages {} to {last}: pictures without text]\n\n", first + 1)
            });
        }
    };
    for n in from.part..count {
        let at = if n == from.part { from.at } else { 0 };
        if n > from.part && (left < room / 20 || started.elapsed() > ENOUGH) {
            next = Some(Place { part: n, at: 0 });
            break;
        }
        let mut here;
        let mut enough = at + left + 1;
        let (part, whole) = loop {
            here = seen;
            let mut part = document.part(n, enough, &mut here)?;
            part.text = clean(part.text.trim_end());
            let long = part.text.chars().count();
            // What shows nothing was asked for, too, and is gone now.
            if !part.more || long > at + left {
                break (part, long);
            }
            enough *= 2;
        };
        if n > from.part && whole > left {
            next = Some(Place { part: n, at: 0 });
            break;
        }
        if part.text.is_empty() && here.pictures > seen.pictures {
            pictures.get_or_insert(n);
            seen = here;
            continue;
        }
        say_pictures(&mut text, &mut pictures, n);
        seen = here;
        let (piece, more) = cut(&part.text, at, left);
        if parts != Parts::One {
            let goes_on = if at > 0 { ", continued" } else { "" };
            text.push_str(&format!("[{}{goes_on}]\n", part.name));
        }
        text.push_str(piece);
        text.push_str("\n\n");
        left = left.saturating_sub(piece.chars().count() + part.name.len() + 4);
        if let Some(at) = more {
            next = Some(Place { part: n, at });
            break;
        }
    }
    say_pictures(&mut text, &mut pictures, next.map_or(count, |p| p.part));
    text.truncate(text.trim_end().len());
    Ok(Piece {
        text,
        next,
        parts,
        count,
        seen,
    })
}

/// At most `max` characters from character `from` on, ending with a line
/// where one ends in the second half; and where the rest starts.
fn cut(text: &str, from: usize, max: usize) -> (&str, Option<usize>) {
    let start = text
        .char_indices()
        .nth(from)
        .map_or(text.len(), |(at, _)| at);
    let rest = &text[start..];
    let Some((mut end, _)) = rest.char_indices().nth(max) else {
        return (rest, None);
    };
    if let Some(line) = rest[..end].rfind('\n').filter(|at| *at > end / 2) {
        end = line + 1;
    }
    (&rest[..end], Some(from + rest[..end].chars().count()))
}

#[cfg(test)]
mod tests;
