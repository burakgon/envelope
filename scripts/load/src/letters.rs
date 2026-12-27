//! Made-up mail. Everything about a message follows from whose it is and its
//! number, so thousands of mailboxes with tens of thousands of messages take
//! no memory and no time to prepare.

use std::fmt::Write;
use std::sync::LazyLock;

/// Numbers that look random and are the same every time (SplitMix64).
#[derive(Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: &[u64]) -> Dice {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        for s in seed {
            dice.0 ^= s.wrapping_mul(0xff51_afd7_ed55_8ccd);
            dice.0 = dice.next();
        }
        dice
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// Between two sizes, small ones far more often than large ones.
    fn size(&mut self, from: usize, to: usize) -> usize {
        (from as f64 * (to as f64 / from as f64).powf(self.unit())) as usize
    }

    /// One of `n`, the first ones most often, as words and senders are.
    fn often(&mut self, n: usize) -> usize {
        ((n as f64 + 1.0).powf(self.unit()) as usize - 1).min(n - 1)
    }
}

/// Text to cut messages from. Its words are made up, but as long, and as
/// often repeated, as those of a language: an index of it is as large as one
/// of real mail.
struct Books {
    words: Vec<String>,
    names: Vec<String>,
    text: String,
    text_lines: Vec<usize>,
    html: String,
    html_lines: Vec<usize>,
    /// Base64 in lines of 76, for attachments.
    data: String,
}

const DATA_LINE: usize = 78;

static BOOKS: LazyLock<Books> = LazyLock::new(|| {
    let mut dice = Dice::new(&[1]);
    let syllables = [
        "a", "ba", "co", "den", "e", "fi", "gor", "hal", "i", "jo", "ka", "lem", "mi", "nor", "o",
        "pre", "qui", "ra", "sen", "ti", "u", "ver", "wo", "xi", "yor", "zu", "st", "ing", "er",
        "ly",
    ];
    let mut words: Vec<String> = Vec::new();
    while words.len() < 20_000 {
        // Common words are short.
        let long = 1 + (words.len() as f64).log10() as usize / 2 + dice.below(3);
        let word: String = (0..long)
            .map(|_| syllables[dice.below(syllables.len())])
            .collect();
        words.push(word);
    }
    let capital = |w: &str| w[..1].to_uppercase() + &w[1..];
    let names = (0..3000)
        .map(|_| {
            let one = capital(&words[100 + dice.below(5000)]);
            format!("{one} {}", capital(&words[100 + dice.below(9000)]))
        })
        .collect();

    let mut text = String::new();
    let mut text_lines = vec![0];
    let mut html = String::new();
    let mut html_lines = vec![0];
    let mut line = String::new();
    while text.len() < 3_000_000 {
        let word = &words[dice.often(words.len())];
        if line.len() + word.len() > 74 {
            text.push_str(&line);
            text.push_str("\r\n");
            if dice.chance(0.15) {
                text.push_str("\r\n");
            }
            text_lines.push(text.len());
            // About a fifth of HTML mail is text, the rest is how it looks.
            let _ = write!(
                html,
                "<tr><td align=\"left\" style=\"padding:{}px 24px;font-family:Arial,Helvetica,sans-serif;\
                 font-size:14px;line-height:22px;color:#33{:04x}\"><a href=\"https://news.example/c/{:016x}\" \
                 style=\"color:#1a73e8;text-decoration:none\">\r\n{line}</a></td></tr>\r\n",
                dice.below(20),
                dice.below(65536),
                dice.next(),
            );
            html_lines.push(html.len());
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut data = String::new();
    for _ in 0..50_000 {
        data.extend((0..76).map(|_| alphabet[dice.below(64)] as char));
        data.push_str("\r\n");
    }
    Books {
        words,
        names,
        text,
        text_lines,
        html,
        html_lines,
        data,
    }
});

/// About `size` bytes of `book`, in whole lines.
fn cut<'a>(book: &'a str, lines: &[usize], dice: &mut Dice, size: usize) -> &'a str {
    let first = dice.below(lines.len() * 9 / 10);
    let from = lines[first];
    let last = lines
        .partition_point(|at| *at <= from + size)
        .max(first + 2)
        - 1;
    &book[from..lines[last.min(lines.len() - 1)]]
}

fn sentence(dice: &mut Dice, words: usize) -> String {
    let books = &*BOOKS;
    let mut out = String::new();
    for i in 0..words {
        let word = &books.words[dice.often(books.words.len())];
        if i == 0 {
            out.push_str(&word[..1].to_uppercase());
            out.push_str(&word[1..]);
        } else {
            out.push(' ');
            out.push_str(word);
        }
    }
    out
}

/// A search somebody might do: a word that is in some of the mail.
pub fn a_word(dice: &mut Dice) -> String {
    BOOKS.words[50 + dice.below(2000)].clone()
}

/// Prepares the text, which takes a moment, before anybody waits for it.
pub fn prepare() {
    LazyLock::force(&BOOKS);
}

/// What names a message: whose, from which folder, and its number there.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Name {
    pub person: u64,
    pub folder: u8,
    pub uid: u32,
}

pub struct Letter {
    /// The header fields a mail client asks for.
    pub header: String,
    pub at: i64,
    /// By seed: read, answered, starred.
    pub flags: u8,
    text: &'static str,
    html: Option<&'static str>,
    file: Option<(String, &'static str)>,
    mark: String,
}

impl Name {
    fn dice(self) -> Dice {
        Dice::new(&[self.person, self.folder as u64, self.uid as u64])
    }

    fn id(self) -> String {
        format!("{:x}.{}.{}@load.test", self.person, self.folder, self.uid)
    }

    /// The message this one answers.
    fn before(self) -> Option<Name> {
        let mut dice = Dice::new(&[self.person, self.folder as u64, self.uid as u64, 7]);
        let back = 1 + dice.often(40) as u32;
        (dice.chance(0.4) && self.uid > back).then(|| Name {
            uid: self.uid - back,
            ..self
        })
    }

    /// The message as it is, or a new one with a subject given to it.
    pub fn letter(self, me: &str, at: i64, subject: Option<&str>) -> Letter {
        let books = &*BOOKS;
        let mut dice = self.dice();
        let mut references = Vec::new();
        let mut first = self;
        if subject.is_none() {
            while let Some(before) = first.before().filter(|_| references.len() < 8) {
                references.push(before.id());
                first = before;
            }
        }
        references.reverse();
        // A conversation is with one person, and about one thing.
        let mut about = first.dice();
        // Every person hears from a hundred of the others.
        let from =
            &books.names[(self.person as usize * 7919 + about.often(100) * 31) % books.names.len()];
        let address = from.to_lowercase().replace(' ', ".") + "@mail.example";
        let bulk = references.is_empty() && dice.chance(0.45);
        let words = 3 + about.below(6);
        let topic = sentence(&mut about, words);
        let subject = match subject {
            Some(subject) => subject.to_owned(),
            None if references.is_empty() => topic,
            None => format!("Re: {topic}"),
        };

        let text = if bulk {
            dice.size(600, 5_000)
        } else {
            dice.size(150, 4_000)
        };
        let text = cut(&books.text, &books.text_lines, &mut dice, text);
        let html = if bulk {
            dice.size(12_000, 90_000)
        } else {
            dice.size(1_000, 12_000)
        };
        let html = (bulk || dice.chance(0.75))
            .then(|| cut(&books.html, &books.html_lines, &mut dice, html));
        let file = (!bulk && dice.chance(0.12)).then(|| {
            let lines = dice.size(20_000, 3_000_000) / DATA_LINE;
            let word = &books.words[dice.below(books.words.len())];
            (format!("{word}.pdf"), &books.data[..lines * DATA_LINE])
        });

        let mark = format!("=_{:016x}", dice.next());
        let kind = match (&html, &file) {
            (_, Some(_)) => format!("multipart/mixed; boundary=\"m{mark}\""),
            (Some(_), None) => format!("multipart/alternative; boundary=\"a{mark}\""),
            (None, None) => "text/plain; charset=utf-8".into(),
        };
        let mut header = String::with_capacity(900);
        let (sender, to) = match self.folder {
            // Sent mail is from the person.
            SENT => (format!("<{me}>"), format!("{from} <{address}>")),
            _ => (format!("{from} <{address}>"), format!("<{me}>")),
        };
        let _ = write!(
            header,
            "From: {sender}\r\nTo: {to}\r\nSubject: {subject}\r\nDate: {}\r\nMessage-ID: <{}>\r\n",
            date(at, true),
            self.id(),
        );
        if let Some(last) = references.last() {
            let _ = write!(header, "In-Reply-To: <{last}>\r\nReferences:");
            for id in &references {
                let _ = write!(header, " <{id}>");
            }
            header.push_str("\r\n");
        }
        if bulk {
            let _ = write!(
                header,
                "List-ID: <news.{:x}.example>\r\nList-Unsubscribe: <https://news.example/u/{:x}>\r\n",
                about.next(),
                dice.next(),
            );
        }
        let _ = write!(header, "Content-Type: {kind}\r\n");

        let mut flags = 0;
        if dice.chance(0.93) {
            flags |= SEEN;
        }
        if dice.chance(0.02) {
            flags |= FLAGGED;
        }
        if !bulk && dice.chance(0.2) {
            flags |= ANSWERED;
        }
        Letter {
            header,
            at,
            flags,
            text,
            html,
            file,
            mark,
        }
    }
}

pub const SEEN: u8 = 1;
pub const ANSWERED: u8 = 2;
pub const FLAGGED: u8 = 4;
pub const DELETED: u8 = 8;
pub const DRAFT: u8 = 16;

pub const INBOX: u8 = 0;
pub const SENT: u8 = 1;

/// What other servers write into a message on its way.
const WAY: &str = "Return-Path: <bounce@mail.example>\r\n\
    Received: from mx1.mail.example (mx1.mail.example [192.0.2.17])\r\n\
    \tby mx.load.test (Postfix) with ESMTPS id 4XyZ12abcdz9sWf\r\n\
    \t(using TLSv1.3 with cipher TLS_AES_256_GCM_SHA384 (256/256 bits))\r\n\
    DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/relaxed; d=mail.example; s=s1;\r\n\
    \tbh=2jUSOH9NhtVGCQWNr9BrIAPreKQjO6Sn7XIkfJVOzv8=;\r\n\
    \tb=dzdVyOfAKCdLXdJOc9G2q8LoXSlEniSbav+yuU4zGeeruD00lszZVoG4ZHRNiYzR\r\n\
    Authentication-Results: mx.load.test; dkim=pass; spf=pass; dmarc=pass\r\n\
    MIME-Version: 1.0\r\n";

const PLAIN: &str = "Content-Type: text/plain; charset=utf-8\r\n\r\n";
const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n\r\n";
const HTML_HEAD: &str =
    "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body><table>\r\n";
const HTML_END: &str = "</table></body></html>\r\n";

/// The message in pieces, so that its size is known without writing it.
enum Piece<'a> {
    Book(&'a str),
    Made(String),
}

impl Piece<'_> {
    fn text(&self) -> &str {
        match self {
            Piece::Book(text) => text,
            Piece::Made(text) => text,
        }
    }
}

impl Letter {
    fn pieces(&self) -> Vec<Piece<'_>> {
        use Piece::{Book, Made};
        let mark = &self.mark;
        let mut out = vec![Book(WAY), Book(&self.header), Book("\r\n")];
        if self.file.is_some() {
            out.push(Made(format!("--m{mark}\r\n")));
            if self.html.is_some() {
                out.push(Made(format!(
                    "Content-Type: multipart/alternative; boundary=\"a{mark}\"\r\n\r\n"
                )));
            } else {
                out.push(Book(PLAIN));
            }
        }
        match self.html {
            Some(html) => out.extend([
                Made(format!("--a{mark}\r\n{PLAIN}")),
                Book(self.text),
                Made(format!("\r\n--a{mark}\r\n{HTML}{HTML_HEAD}")),
                Book(html),
                Made(format!("{HTML_END}\r\n--a{mark}--\r\n")),
            ]),
            None => out.push(Book(self.text)),
        }
        if let Some((name, data)) = &self.file {
            out.extend([
                Made(format!(
                    "\r\n--m{mark}\r\nContent-Type: application/pdf; name=\"{name}\"\r\n\
                     Content-Transfer-Encoding: base64\r\n\
                     Content-Disposition: attachment; filename=\"{name}\"\r\n\r\n"
                )),
                Book(data),
                Made(format!("\r\n--m{mark}--\r\n")),
            ]);
        }
        out
    }

    pub fn size(&self) -> usize {
        self.pieces().iter().map(|p| p.text().len()).sum()
    }

    pub fn whole(&self) -> String {
        self.pieces().iter().map(Piece::text).collect()
    }

    /// `BODYSTRUCTURE`, with the parts numbered as [`Letter::part`] has them.
    pub fn structure(&self) -> String {
        let words = |kind: &str, size: usize, lines: usize| {
            format!(
                "(\"text\" \"{kind}\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" {size} {lines} NIL NIL NIL NIL)"
            )
        };
        let mark = &self.mark;
        let plain = words("plain", self.text.len(), self.text.len() / 70);
        let body = match self.html {
            Some(html) => {
                let size = HTML_HEAD.len() + html.len() + HTML_END.len();
                format!(
                    "({plain}{} \"alternative\" (\"boundary\" \"a{mark}\") NIL NIL NIL)",
                    words("html", size, html.len() / 150)
                )
            }
            None => plain,
        };
        match &self.file {
            Some((name, data)) => format!(
                "({body}(\"application\" \"pdf\" (\"name\" \"{name}\") NIL NIL \"base64\" {} NIL \
                 (\"attachment\" (\"filename\" \"{name}\")) NIL NIL) \"mixed\" (\"boundary\" \"m{mark}\") NIL NIL NIL)",
                data.len()
            ),
            None => body,
        }
    }

    /// One part by its number in the structure.
    pub fn part(&self, number: &str) -> Option<String> {
        let html = || self.html.map(|html| format!("{HTML_HEAD}{html}{HTML_END}"));
        let mixed = self.file.is_some();
        match (number, mixed, self.html.is_some()) {
            ("1", _, false) | ("1", false, true) | ("1.1", true, true) => Some(self.text.into()),
            ("2", false, true) | ("1.2", true, true) => html(),
            ("2", true, _) => self.file.as_ref().map(|(_, data)| (*data).to_owned()),
            _ => None,
        }
    }
}

/// A date as mail writes it: `Fri, 25 Dec 2026 19:51:19 +0000`, or as IMAP
/// does: `25-Dec-2026 19:51:19 +0000`.
pub fn date(at: i64, mail: bool) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let (days, time) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    // Howard Hinnant's days to civil dates.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let month = MONTHS[month as usize - 1];
    let clock = format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60);
    if mail {
        let name = DAYS[days.rem_euclid(7) as usize];
        format!("{name}, {day:02} {month} {year} {clock} +0000")
    } else {
        format!("{day:02}-{month}-{year} {clock} +0000")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_the_same_each_time_and_as_large_as_it_says() {
        assert_eq!(date(1_798_217_479, true), "Fri, 25 Dec 2026 16:51:19 +0000");
        let mut sizes = Vec::new();
        for uid in 1..2000 {
            let name = Name {
                person: 7,
                folder: 0,
                uid,
            };
            let a = name.letter("p7@load.test", 1_798_217_479, None);
            let b = name.letter("p7@load.test", 1_798_217_479, None);
            assert_eq!(a.whole(), b.whole());
            assert_eq!(a.whole().len(), a.size());
            assert!(a.whole().is_ascii() && a.structure().is_ascii());
            for part in ["1", "2", "1.1", "1.2"] {
                if let Some(text) = a.part(part) {
                    assert!(a.whole().contains(&text), "{part}");
                    assert!(a.structure().contains(&text.len().to_string()));
                }
            }
            if a.file.is_none() {
                sizes.push(a.size());
            }
        }
        sizes.sort_unstable();
        let (median, mean) = (
            sizes[sizes.len() / 2],
            sizes.iter().sum::<usize>() / sizes.len(),
        );
        assert!((4_000..20_000).contains(&median), "{median}");
        assert!((12_000..40_000).contains(&mean), "{mean}");
    }
}
