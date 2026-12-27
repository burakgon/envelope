//! Earlier messages quoted in a reply: every reply repeats them, and in a
//! conversation they stand above it already.

use scraper::node::Element;

use super::Readable;

/// Whether an element holds a quoted earlier message. A plain `blockquote`
/// does only inside something a mail program marked as a reply.
pub fn is_quote(el: &Element, inside: bool) -> bool {
    let classes = || el.classes();
    let marked = classes().any(|c| {
        matches!(
            c,
            "yahoo_quoted"
                | "protonmail_quote"
                | "envelope-quote"
                | "gmail_attr"
                | "moz-cite-prefix"
                | "zmail_extra"
                | "tutanota_quote"
        )
    });
    marked
        || (el.name() == "blockquote"
            && (inside
                || el
                    .attr("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("cite"))
                || el.attr("cite").is_some()
                || classes().any(|c| c.to_ascii_lowercase().contains("quote"))))
}

/// Whether the earlier message starts here and runs to the end: Outlook puts
/// a mark between the two.
pub fn rest_is_quoted(el: &Element) -> bool {
    el.id()
        .is_some_and(|id| id.ends_with("divRplyFwdMsg") || id.ends_with("appendonsend"))
}

/// The line that stands for a quotation left out.
pub fn folded(lines: usize) -> String {
    format!(
        "[{lines} quoted {} of earlier messages]",
        if lines == 1 { "line" } else { "lines" }
    )
}

/// Whether a quotation is a message passed on, not one answered: Gmail marks
/// both alike.
pub fn is_forwarded(quote: &str) -> bool {
    const WORDS: &[&str] = &[
        "forwarded message",
        "weitergeleitete nachricht",
        "message transféré",
        "mensaje reenviado",
        "messaggio inoltrato",
        "mensagem encaminhada",
        "iletilen",
        "yönlendirilen",
        "doorgestuurd bericht",
        "пересылаемое сообщение",
        "转发",
        "転送",
    ];
    quote.lines().take(2).any(|l| {
        let l = l.to_lowercase();
        WORDS.iter().any(|w| l.contains(w))
    })
}

const FROM: &[&str] = &[
    "from",
    "von",
    "de",
    "da",
    "kimden",
    "gönderen",
    "van",
    "från",
    "fra",
    "от",
    "差出人",
    "发件人",
];
const SENT: &[&str] = &[
    "sent",
    "date",
    "gesendet",
    "datum",
    "envoyé",
    "enviado",
    "enviado el",
    "enviada em",
    "data",
    "inviato",
    "gönderildi",
    "gönderme tarihi",
    "tarih",
    "verzonden",
    "skickat",
    "sendt",
    "отправлено",
    "дата",
    "送信日時",
    "发送时间",
    "fecha",
];
const SUBJECT: &[&str] = &[
    "subject",
    "betreff",
    "objet",
    "asunto",
    "assunto",
    "oggetto",
    "konu",
    "onderwerp",
    "ämne",
    "emne",
    "тема",
    "件名",
    "主题",
];

/// Whether a line is a header such as `From: Ana`, by one of these names.
fn header(line: &str, names: &[&str]) -> bool {
    let bare = line.trim_start_matches([' ', '*', '|', '>']);
    bare.split_once([':', '：']).is_some_and(|(name, value)| {
        let name = name.trim().trim_end_matches('*').to_lowercase();
        !value.trim().is_empty() && names.contains(&name.as_str())
    })
}

/// Whether the headers of an earlier message start at `lines[at]`.
fn headers_at(lines: &[&str], at: usize) -> bool {
    header(lines[at], FROM) && {
        let next = &lines[at + 1..lines.len().min(at + 9)];
        next.iter().any(|l| header(l, SENT)) && next.iter().any(|l| header(l, SUBJECT))
    }
}

/// `On Monday, Ana wrote:`, in the languages people write in.
fn attribution(line: &str) -> bool {
    let l = line.trim_end().to_lowercase();
    l.len() < 400
        && [
            "wrote:",
            "schrieb:",
            "a écrit :",
            "a écrit:",
            "escribió:",
            "ha scritto:",
            "escreveu:",
            "yazdı:",
            "şunu yazdı:",
            "schreef:",
            "skrev:",
            "написал:",
            "написал(а):",
            "写道：",
            "写道:",
            "のメール:",
        ]
        .iter()
        .any(|end| l.ends_with(end))
}

/// Folds quotations in text: `>` lines with the line that introduces them, and
/// the headers Outlook writes above an earlier message with all below them.
/// A message that is nothing but a quotation stays as it is.
pub fn fold(found: &mut Readable) {
    let lines: Vec<&str> = found.text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut folded_lines = 0;
    let mut i = 0;
    while i < lines.len() {
        // The rest is an earlier message.
        let dashes = lines[i].starts_with("---") && lines[i].trim_end().ends_with("---");
        let below = i + 1 + usize::from(lines.get(i + 1).is_some_and(|l| l.trim().is_empty()));
        let starts = headers_at(&lines, i)
            || (dashes && below < lines.len() && headers_at(&lines, below))
            || (lines[i].trim_matches('_').is_empty()
                && lines[i].len() > 10
                && below < lines.len()
                && headers_at(&lines, below));
        if starts {
            if is_forwarded(lines[i]) {
                break;
            }
            let count = lines[i..].iter().filter(|l| !l.trim().is_empty()).count();
            folded_lines += count;
            out.push(folded(count));
            i = lines.len();
            break;
        }
        if lines[i].starts_with('>') {
            let start = i;
            while i < lines.len()
                && (lines[i].starts_with('>')
                    || (lines[i].trim().is_empty()
                        && lines.get(i + 1).is_some_and(|l| l.starts_with('>'))))
            {
                i += 1;
            }
            let mut count = lines[start..i]
                .iter()
                .filter(|l| !l.trim().is_empty())
                .count();
            // `On … wrote:` may be broken over two lines, with one empty below.
            while out.last().is_some_and(|l| l.trim().is_empty()) {
                out.pop();
            }
            if out.last().is_some_and(|l| attribution(l)) {
                out.pop();
                count += 1;
                let long = |l: &String| {
                    let l = l.trim();
                    !l.is_empty() && l.chars().count() > 30 && !l.ends_with(['.', '!', '?', ','])
                };
                if out
                    .last()
                    .is_some_and(|l| long(l) && l.contains(|c: char| c.is_ascii_digit()))
                {
                    out.pop();
                    count += 1;
                }
            }
            folded_lines += count;
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push(folded(count));
            if lines.get(i).is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            continue;
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    out.extend(lines[i..].iter().map(ToString::to_string));
    let text = out.join("\n").trim().to_string();
    if folded_lines > 0 && says_more(&text) {
        found.quoted_lines += folded_lines;
        found.text = text;
    }
}

/// Whether there is text besides the lines that stand for quotations.
pub fn says_more(text: &str) -> bool {
    text.lines().any(|l| {
        !l.trim().is_empty() && !(l.starts_with('[') && l.ends_with("of earlier messages]"))
    })
}
