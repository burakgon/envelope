//! Attachments as text, where they hold any.

use std::sync::Arc;

use envelope_cloud::Scope;
use envelope_core::db::mail as mdb;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::fail::{Fail, Result, told};
use crate::ids::Kind;
use crate::server::{Cx, Does, Needs, Tool, tool};
use crate::show::OTHERS_WORDS;
use crate::text::{self, Style, line, quoted};

/// Characters in one page.
const CHARS: usize = 24_000;
/// Files read at most.
const MAX_BYTES: i64 = 10 << 20;

pub fn tools() -> Vec<Tool> {
    vec![tool(
        (
            "read_attachment",
            "Read an attachment",
            "Reads an attachment (att_…) as text: plain text, HTML, CSV, JSON, XML, calendar files, contact cards and attached mail. \
             Long ones come in pages. Pictures, PDF and office files can't be read here: tell the person their name and let them open it.",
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
    /// `next_cursor` of the page before.
    cursor: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Read {
    note: &'static str,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    bytes: i64,
    /// What the file says.
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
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
    if bytes.iter().take(8192).any(|b| *b == 0) {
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
fn mail(bytes: &[u8]) -> Result<String> {
    let (meta, body) = envelope_core::mime::parse_full(bytes)
        .ok_or_else(|| Fail::Told("The attached mail can't be read.".into()))?;
    let style = Style {
        fold_quotes: false,
        full_links: false,
    };
    let text = match (&body.html, &body.text) {
        (Some(html), _) if !html.trim().is_empty() => text::from_html(html, style).text,
        (_, Some(plain)) => text::from_text(plain, style).text,
        _ => String::new(),
    };
    Ok(format!(
        "From: {}\nTo: {}\nSubject: {}\n\n{text}",
        meta.from
            .as_ref()
            .map(crate::show::person)
            .unwrap_or_default(),
        crate::show::people(&meta.to, 20).join(", "),
        line(&meta.subject, 300),
    ))
}

async fn read(cx: Arc<Cx>, args: ReadArgs) -> Result<Read> {
    let id = Kind::Attachment.parse(&args.id)?;
    let from: usize = match args.cursor.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(c) => c
            .strip_prefix('t')
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| Fail::Told("That cursor is not one of `next_cursor`.".into()))?,
    };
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
    let Some(format) = format(&kind, &name) else {
        return told(format!(
            "{} ({}, {bytes} bytes) can't be read as text here. The person can open it in Envelope.",
            quoted(&name, 150),
            line(&kind, 80)
        ));
    };
    if bytes > MAX_BYTES {
        return told(format!("{} is too large to read here.", quoted(&name, 150)));
    }
    let path = cx.engine().attachment_file(id).await?;
    let (piece, next) = tokio::task::spawn_blocking(move || -> Result<_> {
        let internal = |e: std::io::Error| Fail::Internal(e.to_string());
        // The size in the message is the sender's word.
        if std::fs::metadata(&path).map_err(internal)?.len() > MAX_BYTES as u64 {
            return told("The attachment is too large to read here.");
        }
        let data = std::fs::read(&path).map_err(internal)?;
        let text = if format == Format::Mail {
            mail(&data)?
        } else {
            let Some(text) = decode(&data) else {
                return told("The attachment is not text, whatever its name says.");
            };
            let style = Style {
                fold_quotes: false,
                full_links: true,
            };
            if format == Format::Html {
                text::from_html(&text, style).text
            } else {
                text::clean(&text.replace("\r\n", "\n"))
            }
        };
        let (piece, next) = text::piece(&text, from, CHARS);
        Ok((piece.to_string(), next))
    })
    .await
    .map_err(|e| Fail::Internal(e.to_string()))??;
    Ok(Read {
        note: OTHERS_WORDS,
        name: line(&name, 150),
        kind: line(&kind, 100),
        bytes,
        text: piece,
        next_cursor: next.map(|n| format!("t{n}")),
    })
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
        assert!(decode(b"%PDF\0\0").is_none());
        assert_eq!(decode(b"caf\xe9").as_deref(), Some("café"));
        assert_eq!(decode(b"\xff\xfeh\0i\0").as_deref(), Some("hi"));
        assert_eq!(decode("çay".as_bytes()).as_deref(), Some("çay"));
    }
}
