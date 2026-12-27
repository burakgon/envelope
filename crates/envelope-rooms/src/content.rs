//! How bytes that came from elsewhere are handed to a browser. Mail is written
//! by strangers, and it is served from the origin of the app: nothing in it may
//! ever run there. So only a short list of types that cannot is shown in place,
//! and all else is a download of unknown type, whatever it says it is.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// A type a browser may show in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shown {
    pub mime: &'static str,
    /// What the answer may do as a page of its own.
    pub policy: &'static str,
}

/// Nothing: no script, no origin, nothing loaded. Browsers style the page
/// they put a picture on.
const NOTHING: &str =
    "sandbox; default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'self'";
/// The page a browser puts a player on loads the file again, which it may not
/// from a sandbox: there it is a stranger to us, and has no cookie either.
/// Nothing in such a file runs.
const PLAYER: &str = "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'; \
                      frame-ancestors 'self'";
/// Browsers show no PDF in a sandbox. Their viewers run what is in it apart
/// from our origin, and the document itself is no page.
const DOCUMENT: &str = "default-src 'none'; object-src 'self'; style-src 'unsafe-inline'; \
                        frame-ancestors 'self'";

const fn plain(mime: &'static str) -> Shown {
    Shown {
        mime,
        policy: NOTHING,
    }
}

const fn played(mime: &'static str) -> Shown {
    Shown {
        mime,
        policy: PLAYER,
    }
}

/// By the ending of the name.
const BY_NAME: &[(&str, Shown)] = &[
    ("png", plain("image/png")),
    ("jpg", plain("image/jpeg")),
    ("jpeg", plain("image/jpeg")),
    ("jfif", plain("image/jpeg")),
    ("gif", plain("image/gif")),
    ("webp", plain("image/webp")),
    ("avif", plain("image/avif")),
    ("bmp", plain("image/bmp")),
    ("txt", plain("text/plain; charset=utf-8")),
    ("log", plain("text/plain; charset=utf-8")),
    ("pdf", PDF),
    ("mp3", played("audio/mpeg")),
    ("m4a", played("audio/mp4")),
    ("aac", played("audio/aac")),
    ("oga", played("audio/ogg")),
    ("ogg", played("audio/ogg")),
    ("opus", played("audio/ogg")),
    ("wav", played("audio/wav")),
    ("flac", played("audio/flac")),
    ("weba", played("audio/webm")),
    ("mp4", played("video/mp4")),
    ("m4v", played("video/mp4")),
    ("webm", played("video/webm")),
    ("ogv", played("video/ogg")),
    ("mov", played("video/quicktime")),
];

const PDF: Shown = Shown {
    mime: "application/pdf",
    policy: DOCUMENT,
};

/// Other names senders give these types.
const ALSO: &[(&str, &str)] = &[
    ("image/jpg", "image/jpeg"),
    ("image/pjpeg", "image/jpeg"),
    ("image/x-png", "image/png"),
    ("image/x-ms-bmp", "image/bmp"),
    ("application/x-pdf", "application/pdf"),
    ("audio/mp3", "audio/mpeg"),
    ("audio/x-wav", "audio/wav"),
    ("audio/wave", "audio/wav"),
    ("audio/x-m4a", "audio/mp4"),
];

/// For everything that is not shown.
pub(crate) const UNKNOWN: &str = "application/octet-stream";
pub(crate) const NOTHING_AT_ALL: &str = "sandbox; default-src 'none'";

/// What to show a file as, by its name, else by the type its sender gave it;
/// `None` when it may only be downloaded.
pub(crate) fn shown(name: &str, declared: Option<&str>) -> Option<Shown> {
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if let Some(ending) = &ending
        && let Some((_, shown)) = BY_NAME.iter().find(|(e, _)| e == ending)
    {
        return Some(*shown);
    }
    // A name that says it is something else is not argued with: a page that
    // calls itself a picture is still a page once it is saved.
    let own = ending.as_deref().map(|e| {
        envelope_api::mime_of(std::path::Path::new(&format!("a.{e}"))) != UNKNOWN
            || matches!(
                e,
                "svgz" | "xhtml" | "xht" | "xml" | "mht" | "mhtml" | "js" | "mjs"
            )
    });
    if own == Some(true) {
        return None;
    }
    let declared = declared?.split(';').next()?.trim().to_ascii_lowercase();
    let declared = ALSO
        .iter()
        .find(|(also, _)| *also == declared)
        .map_or(declared.as_str(), |(_, mime)| mime);
    BY_NAME
        .iter()
        .map(|(_, shown)| *shown)
        .find(|s| s.mime.split(';').next() == Some(declared))
}

/// RFC 8187: what may stand for itself in `filename*`.
const VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

/// A path segment of an address.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) fn segment(text: &str) -> String {
    utf8_percent_encode(text, SEGMENT).to_string()
}

/// `Content-Disposition` (RFC 6266), the name in ASCII for old clients and as
/// it is for all others.
pub(crate) fn disposition(download: bool, name: &str) -> String {
    let name = envelope_api::file_name(name);
    let kind = if download { "attachment" } else { "inline" };
    let ascii: String = name
        .chars()
        .map(|c| match c {
            // A percent sign is taken for an encoding by some.
            '"' | '\\' | '%' => '_',
            ' '..='~' => c,
            _ => '_',
        })
        .collect();
    let mut out = format!("{kind}; filename=\"{ascii}\"");
    if ascii != name {
        out.push_str("; filename*=UTF-8''");
        out.push_str(&utf8_percent_encode(&name, VALUE).to_string());
    }
    out
}

/// A part of a file that was asked for with `Range`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Part {
    All,
    /// From the first number up to and with the second.
    Bytes(u64, u64),
    /// Past the end: 416.
    None,
}

/// Reads `Range` (RFC 9110). One range is answered; several, and what makes
/// no sense, are as if nothing was asked.
pub(crate) fn part(range: Option<&str>, size: u64) -> Part {
    let Some(spec) = range
        .and_then(|r| r.trim().strip_prefix("bytes="))
        .filter(|spec| !spec.contains(','))
    else {
        return Part::All;
    };
    let number = |s: &str| {
        (!s.is_empty() && s.len() < 19 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    match spec.trim().split_once('-') {
        Some(("", last)) => match number(last) {
            Some(0) => Part::None,
            Some(n) if size > 0 => Part::Bytes(size.saturating_sub(n), size - 1),
            Some(_) => Part::None,
            None => Part::All,
        },
        Some((first, "")) => match number(first) {
            Some(first) if first < size => Part::Bytes(first, size - 1),
            Some(_) => Part::None,
            None => Part::All,
        },
        Some((first, last)) => match (number(first), number(last)) {
            (Some(first), Some(last)) if first > last => Part::All,
            (Some(first), Some(last)) if first < size => Part::Bytes(first, last.min(size - 1)),
            (Some(_), Some(_)) => Part::None,
            _ => Part::All,
        },
        None => Part::All,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_can_run_is_shown() {
        for (name, declared) in [
            ("page.html", None),
            ("page.html", Some("image/png")),
            ("page.htm", Some("text/plain")),
            ("PAGE.HTML", Some("text/html")),
            ("logo.svg", Some("image/svg+xml")),
            ("logo.svg", Some("image/png")),
            ("logo.svgz", Some("image/png")),
            ("feed.xml", Some("text/plain")),
            ("page.xhtml", Some("text/plain")),
            ("app.js", Some("text/plain")),
            ("mail.mht", Some("text/plain")),
            ("noname", Some("text/html")),
            ("noname", Some("image/svg+xml")),
            ("noname", Some("application/xhtml+xml")),
            ("noname", Some("text/xml")),
            ("noname", None),
            ("", Some("text/html")),
            ("invite.ics", Some("text/calendar")),
            ("setup.exe", Some("application/x-msdownload")),
        ] {
            assert_eq!(shown(name, declared), None, "{name:?} {declared:?}");
        }
        for (_, s) in BY_NAME {
            assert!(!s.mime.contains("html") && !s.mime.contains("xml") && !s.mime.contains("svg"));
            assert!(s.policy.contains("default-src 'none'"));
        }
    }

    #[test]
    fn pictures_documents_and_media_are_shown() {
        let mime = |name, declared| shown(name, declared).map(|s| s.mime);
        assert_eq!(mime("a.JPG", None), Some("image/jpeg"));
        assert_eq!(
            mime("a.pdf", Some("application/octet-stream")),
            Some("application/pdf")
        );
        // No ending, or one nobody knows: what the sender said.
        assert_eq!(
            mime("image001", Some("image/PNG; name=\"x\"")),
            Some("image/png")
        );
        assert_eq!(
            mime("Invoice 2024.11", Some("application/x-pdf")),
            Some("application/pdf")
        );
        assert_eq!(mime("note.txt", None), Some("text/plain; charset=utf-8"));
        assert_eq!(mime("clip.mov", None), Some("video/quicktime"));
    }

    #[test]
    fn names_cannot_break_out_of_the_header() {
        assert_eq!(
            disposition(true, "plan.pdf"),
            "attachment; filename=\"plan.pdf\""
        );
        assert_eq!(
            disposition(false, "Übersicht 50%.pdf"),
            "inline; filename=\"_bersicht 50_.pdf\"; filename*=UTF-8''%C3%9Cbersicht%2050%25.pdf"
        );
        for evil in [
            "a\"; filename=\"b.exe",
            "a\r\nSet-Cookie: x=1.txt",
            "../../x.pdf",
            "x\u{202e}fdp.exe",
            "a'b*c.pdf",
        ] {
            let header = disposition(true, evil);
            assert!(http::HeaderValue::from_str(&header).is_ok(), "{header:?}");
            assert_eq!(header.matches('"').count(), 2, "{header}");
            assert!(!header.contains(['/', '\r', '\n', '\\']), "{header}");
        }
    }

    #[test]
    fn ranges() {
        for (range, part_of_100) in [
            (None, Part::All),
            (Some("bytes=0-0"), Part::Bytes(0, 0)),
            (Some("bytes=10-19"), Part::Bytes(10, 19)),
            (Some("bytes=90-"), Part::Bytes(90, 99)),
            (Some("bytes=90-500"), Part::Bytes(90, 99)),
            (Some("bytes=-5"), Part::Bytes(95, 99)),
            (Some("bytes=-500"), Part::Bytes(0, 99)),
            (Some("bytes=100-"), Part::None),
            (Some("bytes=-0"), Part::None),
            // Nothing a client may ask like this: the whole file.
            (Some("bytes=20-10"), Part::All),
            (Some("bytes=0-1,5-6"), Part::All),
            (Some("bytes=a-b"), Part::All),
            (Some("bytes=+1-2"), Part::All),
            (Some("bytes=99999999999999999999-"), Part::All),
            (Some("items=0-1"), Part::All),
            (Some("bytes=5"), Part::All),
        ] {
            assert_eq!(part(range, 100), part_of_100, "{range:?}");
        }
        assert_eq!(part(Some("bytes=0-"), 0), Part::None);
        assert_eq!(part(Some("bytes=-5"), 0), Part::None);
    }
}
