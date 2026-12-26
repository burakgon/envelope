//! Files, as the interface knows them.

use std::path::Path;

use serde::Serialize;

/// The longest name, in bytes, a file made here gets. File systems take 255,
/// and an export goes by a longer one until it is complete.
const MAX_NAME: usize = 200;

/// A file the interface may attach or import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    /// What the interface calls the file by.
    pub path: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
}

impl FileInfo {
    /// About the file `at`, which the interface calls `path`.
    pub fn new(path: String, at: &Path, size: u64) -> FileInfo {
        FileInfo {
            filename: at
                .file_name()
                .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned()),
            mime_type: mime_of(at).into(),
            size,
            path,
        }
    }
}

/// The type of a file by its name.
pub fn mime_of(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "json" => "application/json",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

/// A name that came from a client or a message, as the name of a file: no
/// path nor what looks like one, nothing that Windows or macOS refuse, that
/// cannot be seen or that turns the text around (`exe.pdf` for `fdp.exe`),
/// not hidden, and short enough, its ending kept. The engine opens files with
/// such names ([`Engine::local_file`]).
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| {
            !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            '⁄' | '∕' | '⧸' | '⟋' | '╱' | '／' | '∖' | '⧵' | '⧹' | '⟍' | '╲' | '﹨' | '＼' => '_',
            '․' | '‥' | '…' | '﹒' | '．' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean
        .trim()
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return "file".into();
    }
    if clean.len() <= MAX_NAME {
        return clean.into();
    }
    let ending = clean
        .rfind('.')
        .map(|dot| &clean[dot..])
        .filter(|ending| ending.len() <= 20)
        .unwrap_or_default();
    let mut end = MAX_NAME - ending.len();
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", clean[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_elsewhere_are_only_names() {
        for (given, name) in [
            ("report.pdf", "report.pdf"),
            ("Q3 – Übersicht (final).pdf", "Q3 – Übersicht (final).pdf"),
            ("../../etc/passwd", "_.._etc_passwd"),
            ("/etc/passwd", "_etc_passwd"),
            ("..\\..\\win.ini", "_.._win.ini"),
            ("..", "file"),
            (".", "file"),
            ("", "file"),
            (" . . ", "file"),
            (".bashrc", "bashrc"),
            ("Re: plan?.eml", "Re_ plan_.eml"),
            ("a\0b\nc\r.txt", "a_b_c_.txt"),
            // Reads as "invoiceexe.pdf" where the text direction is obeyed.
            ("invoice\u{202e}fdp.exe", "invoicefdp.exe"),
            ("．．／etc／passwd", "___etc_passwd"),
            ("pass\u{200b}wd\u{2028}.txt", "passwd.txt"),
            ("trailing. . ", "trailing"),
        ] {
            assert_eq!(file_name(given), name, "{given:?}");
        }
    }

    #[test]
    fn long_names_keep_their_ending() {
        let name = file_name(&format!("{}.pdf", "ü".repeat(300)));
        assert!(name.len() <= MAX_NAME && name.ends_with("ü.pdf"), "{name}");
        let name = file_name(&"x".repeat(1000));
        assert_eq!(name.len(), MAX_NAME);
        // What follows the last dot is not always an ending.
        let name = file_name(&format!("a.{}", "ş".repeat(300)));
        assert!(name.len() <= MAX_NAME && name.starts_with("a.ş"), "{name}");
    }
}
