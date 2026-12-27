//! What the service writes to its log, without anybody's address. The crates
//! that do the work name people by numbers, but what a library says about a
//! failed request has the whole address in it, and that of a calendar is often
//! the address of its owner.

use std::io::{self, Write};

use tracing_subscriber::fmt::MakeWriter;

const HIDDEN: &str = "…@…";

/// Writes the lines of a log without mail addresses, and URLs without what
/// follows their question mark.
pub struct Masked<M>(pub M);

impl<'a, M: MakeWriter<'a>> MakeWriter<'a> for Masked<M> {
    type Writer = Line<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        Line(self.0.make_writer())
    }
}

pub struct Line<W>(W);

impl<W: Write> Write for Line<W> {
    /// `line` is a whole one: that is how `tracing_subscriber` hands them over.
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(line);
        self.0.write_all(masked(&text).as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn masked(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    // None of these is in an address or a URL, and a line of JSON stays one without the rest.
    let ends = |c: char| c.is_whitespace() || c.is_control() || "\"\\<>()[]{},;'`|".contains(c);
    let mut rest = line;
    while let Some(at) = rest.find(ends) {
        mask(&rest[..at], &mut out);
        let (mark, after) = rest[at..].split_at(mark(&rest[at..]));
        out.push_str(mark);
        rest = after;
    }
    mask(rest, &mut out);
    out
}

/// The length of what ends a word: a character, or something longer of which
/// no letter belongs to the next word: what JSON escapes, `\n` or `\u001b`,
/// and a colour in a terminal.
fn mark(text: &str) -> usize {
    match text.as_bytes() {
        [b'\\', b'u', code @ ..]
            if code.iter().take_while(|c| c.is_ascii_hexdigit()).count() >= 4 =>
        {
            6
        }
        [b'\\', next, ..] if next.is_ascii() => 2,
        [0x1b, b'[', code @ ..] => code
            .iter()
            .position(u8::is_ascii_alphabetic)
            .map_or(2, |at| at + 3),
        _ => text.chars().next().map_or(0, char::len_utf8),
    }
}

fn mask(word: &str, out: &mut String) {
    if !word.starts_with('/') && !word.contains("://") {
        // All of it: an address can have most characters before its `@`.
        out.push_str(if address(word) { HIDDEN } else { word });
        return;
    }
    let path = word.find(['?', '#']).map_or(word, |at| &word[..=at]);
    // One of the parts is the host, with a name and a password before it.
    for part in path.split_inclusive('/') {
        let name = part.trim_end_matches(['/', '?', '#']);
        out.push_str(if address(name) { HIDDEN } else { name });
        out.push_str(&part[name.len()..]);
    }
    if path.len() < word.len() {
        out.push('…');
    }
}

/// `%40` is an `@` in a URL, `%2540` one that was put into a URL twice.
fn address(text: &str) -> bool {
    ["@", "%40", "%2540"].iter().any(|at| text.contains(at))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn nobodys_address_is_left() {
        for (line, left) in [
            (
                "no answer from jane@example.com, again",
                "no answer from …@…, again",
            ),
            ("<jane.doe+work@example.com>;x", "<…@…>;x"),
            ("to=jane@example.com&n=1 refused", "…@… refused"),
            ("bounce+jane=example.com@lists.example.org", "…@…"),
            ("jane/office@example.com", "…@…"),
            (
                "error sending request for url (https://www.googleapis.com/calendar/v3/calendars/jane%40example.com/events?syncToken=CPjf&key=1)",
                "error sending request for url (https://www.googleapis.com/calendar/v3/calendars/…@…/events?…)",
            ),
            (
                "https://dav.example.com/jane%2540example.com/",
                "https://dav.example.com/…@…/",
            ),
            (
                "https://jane:secret@dav.example.com/work/",
                "https://…@…/work/",
            ),
            (
                "https://jane%40example.com:secret@dav.example.com",
                "https://…@…",
            ),
            (
                "GET /oauth/google/callback?code=4%2F0Ab&state=x 302",
                "GET /oauth/google/callback?… 302",
            ),
            ("https://example.com/in#token=x", "https://example.com/in#…"),
            (
                "\u{1b}[2mto=\u{1b}[0mjane@example.com",
                "\u{1b}[2mto=\u{1b}[0m…@…",
            ),
            (r"CORP\\ursula@example.com", r"CORP\\…@…"),
            (
                r"x\njane@example.com\u001bjane@example.com",
                r"x\n…@…\u001b…@…",
            ),
            // What names nobody stays as it is.
            (
                "GET https://dav.example.com:8443/work/?",
                "GET https://dav.example.com:8443/work/?",
            ),
            ("what is it? 1/2: a=b", "what is it? 1/2: a=b"),
            ("Übersicht „fertig“…\n", "Übersicht „fertig“…\n"),
            ("", ""),
        ] {
            assert_eq!(masked(line), left);
        }
    }

    #[test]
    fn a_line_of_json_stays_one() {
        #[derive(Clone, Default)]
        struct Kept(Arc<Mutex<Vec<u8>>>);
        impl Write for Kept {
            fn write(&mut self, line: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().write(line)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let kept = Kept::default();
        let to = kept.clone();
        let log = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_writer(Masked(move || to.clone()))
            .finish();
        tracing::subscriber::with_default(log, || {
            let error = "\"jane@example.com\" was\\refused\nby https://x.example/a?b=\"c\"\njane@x";
            tracing::warn!(account = 7, %error, "sync of jane@example.com failed");
            tracing::info!("next");
        });
        let text = String::from_utf8(kept.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(lines[0]["account"], 7);
        assert_eq!(lines[0]["message"], "sync of …@… failed");
        assert_eq!(
            lines[0]["error"],
            "\"…@…\" was\\refused\nby https://x.example/a?…\"c\"\n…@…"
        );
        assert_eq!(lines[1]["message"], "next");
    }
}
