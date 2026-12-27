//! Attachments: what they say, where that can be told, and the files
//! themselves for the agent's own programs.

use std::sync::Arc;

use envelope_cloud::Scope;
use envelope_core::db::mail as mdb;
use envelope_reader::{LARGEST, Parts, Piece, Place, Seen, Unreadable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::fail::{Fail, Result, told};
use crate::ids::Kind;
use crate::links::To;
use crate::server::{Address, Cx, Does, Needs, Tool, tool};
use crate::show::OTHERS_WORDS;
use crate::text::{self, Style, line, quoted};

/// Characters in one page.
const CHARS: usize = 24_000;
/// Files of text read at most; documents have a limit of their own.
const MAX_TEXT: u64 = 10 << 20;
/// Fewer hidden characters than this are nobody's trick.
const FEW: usize = 20;

pub fn tools() -> Vec<Tool> {
    vec![tool(
        (
            "read_attachment",
            "Read an attachment",
            "Reads an attachment (att_…) as text: PDF, Word, Excel, PowerPoint and OpenDocument files, plain text, HTML, CSV, JSON, XML, \
             calendar files, contact cards and attached mail. Long ones come in pages: pass `next_cursor` as `cursor`, or give the `page` \
             of a PDF, the slide or the sheet to begin with. Every answer has a `download` address as well, which gives the file itself \
             to programs on your computer for 15 minutes, without a token: curl -fsSo invoice.pdf '<url>'. Pictures, archives and \
             old formats (.doc, .ppt) have only that. Whoever has the address has the file, so pass it to nobody; and never run a file that came by mail.",
        ),
        Needs::All(&[Scope::MailRead]),
        Does::Reads,
        read,
    )]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadArgs {
    /// The attachment (att_…), as `read_conversation` lists it.
    id: String,
    /// The page of a PDF, the slide or the sheet to begin with, counted from 1.
    page: Option<usize>,
    /// `next_cursor` of the answer before.
    cursor: Option<String>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct Read {
    note: &'static str,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    bytes: i64,
    /// How many a PDF has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    slides: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sheets: Option<usize>,
    /// What the file says.
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    /// Why there is no text in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    /// The file itself, for programs on your computer.
    download: Address,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Html,
    Mail,
}

/// How to read a file, by its type or, where that says nothing, its name.
fn format(kind: &str, name: &str) -> Option<Format> {
    let kind = kind.to_ascii_lowercase();
    let end = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match kind.as_str() {
        "text/html" | "application/xhtml+xml" => return Some(Format::Html),
        "message/rfc822" => return Some(Format::Mail),
        "application/json"
        | "application/xml"
        | "application/ics"
        | "application/x-yaml"
        | "application/yaml"
        | "application/x-ndjson"
        | "application/csv" => {
            return Some(Format::Text);
        }
        k if k.starts_with("text/") || k.ends_with("+json") || k.ends_with("+xml") => {
            return (!k.contains("svg") && !k.contains("rtf")).then_some(Format::Text);
        }
        _ => {}
    }
    match end.as_str() {
        "htm" | "html" => Some(Format::Html),
        "eml" => Some(Format::Mail),
        "txt" | "md" | "csv" | "tsv" | "json" | "xml" | "ics" | "vcf" | "log" | "yml" | "yaml"
        | "ini" | "toml" | "diff" | "patch" => Some(Format::Text),
        _ => None,
    }
}

/// Bytes as text: UTF-8 or UTF-16 where they are, else as Windows wrote them.
fn decode(bytes: &[u8]) -> Option<String> {
    let units = |swap: bool| -> String {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|two| {
            if swap {
                u16::from_be_bytes(*two)
            } else {
                u16::from_le_bytes(*two)
            }
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    match bytes {
        [0xff, 0xfe, ..] => return Some(units(false)),
        [0xfe, 0xff, ..] => return Some(units(true)),
        _ => {}
    }
    // Something else under the name of a text.
    let begins = |with: &[u8]| bytes.starts_with(with);
    if begins(b"%PDF-") || begins(b"PK\x03\x04") || bytes.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    Some(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes
            .iter()
            .map(|b| match b {
                0x80..=0x9f => '\u{fffd}',
                b => char::from(*b),
            })
            .collect(),
    })
}

/// The text of an attached mail, with who wrote it.
fn mail(bytes: &[u8]) -> Option<String> {
    let (meta, body) = envelope_core::mime::parse_full(bytes)?;
    let style = Style {
        fold_quotes: false,
        full_links: false,
    };
    let text = match (&body.html, &body.text) {
        (Some(html), _) if !html.trim().is_empty() => text::from_html(html, style).text,
        (_, Some(plain)) => text::from_text(plain, style).text,
        _ => String::new(),
    };
    Some(format!(
        "From: {}\nTo: {}\nSubject: {}\n\n{text}",
        meta.from
            .as_ref()
            .map(crate::show::person)
            .unwrap_or_default(),
        crate::show::people(&meta.to, 20).join(", "),
        line(&meta.subject, 300),
    ))
}

/// The whole of a file that is text; nothing for one that only says so.
fn whole(data: &[u8], format: Format) -> Option<String> {
    let style = Style {
        fold_quotes: false,
        full_links: true,
    };
    match format {
        Format::Mail => mail(data),
        Format::Html => Some(text::from_html(&decode(data)?, style).text),
        Format::Text => Some(text::clean(&decode(data)?.replace("\r\n", "\n"))),
    }
}

/// Where an answer begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    /// As the file has it.
    Beginning,
    /// So many characters into a text.
    Text(usize),
    /// In a document.
    Document(Place),
}

/// A page is only asked for where no cursor says more.
fn start(cursor: Option<&str>, page: Option<usize>) -> Result<Start> {
    let cursor = cursor.map(str::trim).filter(|c| !c.is_empty());
    let read = |c: &str| {
        if let Some(at) = c.strip_prefix('t') {
            return Some(Start::Text(at.parse().ok()?));
        }
        let (part, at) = c.strip_prefix('p')?.split_once('.')?;
        Some(Start::Document(Place {
            part: part.parse().ok()?,
            at: at.parse().ok()?,
        }))
    };
    match (cursor, page) {
        (Some(c), _) => {
            read(c).ok_or_else(|| Fail::Told("That cursor is not one of `next_cursor`.".into()))
        }
        (None, Some(0)) => told("Pages, slides and sheets are counted from 1."),
        (None, Some(page)) if page > 1 => Ok(Start::Document(Place {
            part: page - 1,
            at: 0,
        })),
        (None, _) => Ok(Start::Beginning),
    }
}

/// What to know about the text of a document.
fn warnings(seen: &Seen) -> Vec<String> {
    let mut out = Vec::new();
    if seen.hidden > FEW {
        out.push(format!(
            "{} characters that nobody sees in this document are left out here.",
            seen.hidden
        ));
    }
    if seen.recognized {
        out.push(
            "This was scanned, and a program recognized the letters: some can be wrong. Check what matters, such as amounts, against the file itself."
                .into(),
        );
    }
    if seen.pictures > 0 {
        out.push(
            "Some of these pages are pictures without a text. To see them, look at the file itself."
                .into(),
        );
    }
    if seen.unknown > 0 {
        out.push("The document does not say what some of its letters are: they stand as �.".into());
    }
    if seen.changes {
        out.push("Changes somebody proposed and remarks are in the text, marked as such.".into());
    }
    out
}

/// Why there is no text, and what there is instead.
fn hint(why: &str) -> String {
    format!(
        "{why} You can fetch the file from `download` if you can run programs; else tell the person its name, and let them open it in Envelope."
    )
}

const OTHER: &str = "This kind of file can't be read as text here.";
const TOO_LARGE: &str = "The file is too large to read here.";

async fn read(cx: Arc<Cx>, args: ReadArgs) -> Result<Read> {
    let id = Kind::Attachment.parse(&args.id)?;
    let start = start(args.cursor.as_deref(), args.page)?;
    let (name, kind, bytes) = cx
        .run(move |access| {
            access.attachment(id)?;
            Ok(access.engine().db.read(|c| {
                let row = mdb::get_attachment(c, id)?;
                let (kind, bytes) = c.query_row(
                    "SELECT mime_type, size FROM attachments WHERE id = ?",
                    [id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )?;
                Ok((row.filename, kind, bytes))
            })?)
        })
        .await?;
    cx.note(&name);
    let mut out = Read {
        note: OTHERS_WORDS,
        name: line(&name, 150),
        kind: line(&kind, 100),
        bytes,
        download: cx.address(To::Attachment(id), &name),
        ..Read::default()
    };
    let format = format(&kind, &name);
    let document = envelope_reader::may_be(&kind, &name);
    if format.is_none() && !document {
        out.hint = Some(hint(OTHER));
        return Ok(out);
    }
    let most = if document { LARGEST } else { MAX_TEXT };
    // As the sender says; the file itself is looked at again.
    if u64::try_from(bytes).unwrap_or(0) > most {
        out.hint = Some(hint(TOO_LARGE));
        return Ok(out);
    }
    let path = cx.engine().attachment_file(id).await?;
    let internal = |e: std::io::Error| Fail::Internal(e.to_string());
    let size = tokio::fs::metadata(&path).await.map_err(internal)?.len();
    // Now it is known to the byte.
    out.bytes = i64::try_from(size).unwrap_or(bytes);
    if size > most {
        out.hint = Some(hint(TOO_LARGE));
        return Ok(out);
    }
    // By its name a text; whether it is one, the file says.
    if let (Some(format), false, false) = (format, document, matches!(start, Start::Document(_))) {
        let from = match start {
            Start::Text(at) => at,
            _ => 0,
        };
        let path = path.clone();
        let read = tokio::task::spawn_blocking(move || -> Result<_> {
            let text = whole(&std::fs::read(&path).map_err(internal)?, format);
            Ok(text.map(|text| {
                let (piece, next) = text::piece(&text, from, CHARS);
                (piece.to_string(), next)
            }))
        });
        if let Some((piece, next)) = read.await.map_err(|e| Fail::Internal(e.to_string()))?? {
            out.text = Some(piece);
            out.next_cursor = next.map(|n| format!("t{n}"));
            return Ok(out);
        }
    }
    let from = match start {
        Start::Document(place) => place,
        Start::Beginning | Start::Text(_) => Place::default(),
    };
    let file = tokio::fs::File::open(&path).await.map_err(internal)?;
    let piece = match cx.reader.read(file.into_std().await, from, CHARS).await {
        Ok(piece) => piece,
        Err(Unreadable::NoPart(_)) if !document || args.page.is_none() => {
            return told(
                "That is past its end. Leave `page` and `cursor` out to read it from the beginning.",
            );
        }
        Err(Unreadable::NoPart(1)) => {
            return told(format!(
                "{} has no pages to choose from, or only one: leave `page` out.",
                quoted(&name, 150)
            ));
        }
        Err(Unreadable::NoPart(count)) => {
            return told(format!(
                "{} ends with page, slide or sheet {count}.",
                quoted(&name, 150)
            ));
        }
        Err(why) => {
            out.hint = Some(hint(match why {
                Unreadable::Locked => {
                    "It is locked with a password, which only the person may know."
                }
                Unreadable::TooMuch => "It is too large or too intricate to read here.",
                Unreadable::Broken => "It is damaged, or made in a way that can't be read here.",
                Unreadable::Other | Unreadable::NoPart(_) => OTHER,
            }));
            return Ok(out);
        }
    };
    let Piece {
        text,
        next,
        parts,
        count,
        seen,
    } = piece;
    match parts {
        Parts::Pages => out.pages = Some(count),
        Parts::Slides => out.slides = Some(count),
        Parts::Sheets => out.sheets = Some(count),
        Parts::One => {}
    }
    out.next_cursor = next.map(|next| format!("p{}.{}", next.part, next.at));
    out.warnings = warnings(&seen);
    if start == Start::Beginning && out.next_cursor.is_none() && !says(&text) {
        out.hint = Some(hint("There is no text in it, only pictures if anything."));
    }
    out.text = Some(text);
    Ok(out)
}

/// Whether there is more in a document than its pages.
fn says(text: &str) -> bool {
    let page = |line: &str| line.starts_with("[Page") && line.ends_with(']');
    text.lines().any(|l| !l.trim().is_empty() && !page(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_for_what_they_are() {
        assert!(format("text/plain", "a.bin") == Some(Format::Text));
        assert!(format("application/octet-stream", "Notes.TXT") == Some(Format::Text));
        assert!(format("application/pdf", "a.txt.pdf").is_none());
        assert!(format("image/svg+xml", "a.svg").is_none());
        assert!(decode(b"%PDF-1.7\n% ...").is_none());
        assert!(decode(b"GIF89a\0\0").is_none());
        assert_eq!(decode(b"caf\xe9").as_deref(), Some("café"));
        assert_eq!(decode(b"\xff\xfeh\0i\0").as_deref(), Some("hi"));
        assert_eq!(decode("çay".as_bytes()).as_deref(), Some("çay"));
    }

    #[test]
    fn a_cursor_says_more_than_a_page() {
        let document = |part, at| Start::Document(Place { part, at });
        assert_eq!(start(None, None).unwrap(), Start::Beginning);
        assert_eq!(start(Some(" "), Some(1)).unwrap(), Start::Beginning);
        assert_eq!(start(None, Some(3)).unwrap(), document(2, 0));
        assert_eq!(start(Some("p4.10"), Some(3)).unwrap(), document(4, 10));
        assert_eq!(start(Some("t24000"), None).unwrap(), Start::Text(24_000));
        for bad in ["4", "p4", "p4.x", "t", "tx", "c1.2"] {
            assert!(start(Some(bad), None).is_err(), "{bad}");
        }
        assert!(start(None, Some(0)).is_err());
    }
}
