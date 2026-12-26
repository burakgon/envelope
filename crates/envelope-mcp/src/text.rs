//! Mail as text an agent can read: what the person would see, and nothing
//! they would not. Senders hide text from people that programs still read
//! (white on white, a font of no size, an element off the page, invisible
//! characters), which is how a message talks to an agent behind the person's
//! back. That text is left out here, and links show where they really go.
//!
//! This keeps out what is hidden. It says nothing about what is in plain
//! sight, so everything that comes out is still a stranger's words.

mod css;
mod look;
mod quotes;

use std::time::{Duration, Instant};

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use scraper::{ElementRef, Html, HtmlTreeSink, Node};
use url::Url;

use css::Sheet;
use look::Look;

/// HTML read at most; mail beyond this is generated, not written.
const MAX_HTML: usize = 8 << 20;
/// Elements and texts of one message, and how deep they nest. A parser goes
/// over everything that is open for each new element, and opens elements again
/// on its own: a few kilobytes made for it would keep it busy for minutes, or
/// fill the memory. No mail somebody wrote comes near these.
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 600;
/// HTML given to the parser between two looks at what it made of it.
const STEP: usize = 64;
/// For what else takes long, such as a tag of a hundred thousand attributes.
const MAX_TIME: Duration = Duration::from_secs(5);
/// Said instead of a text that could not be read as people see it. Showing
/// the rest would show what is hidden in it.
const TOO_MUCH: &str = "[The HTML of this message is too large or too tangled to read here. The person can open it in Envelope.]";
/// Characters of a link shown unless all of them are asked for: links in
/// newsletters run to hundreds, all of them tracking.
const SHORT_LINK: usize = 90;
const MAX_WARNINGS: usize = 5;
const FAINT: &str = "Part of this text may not be visible to the person: it has the colour of the page and stands on a picture, or it is hidden by an effect.";

/// How to write a message out.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// Quoted earlier messages become one line saying how long they were.
    pub fold_quotes: bool,
    /// Links in full, whatever their length.
    pub full_links: bool,
}

/// A message as text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Readable {
    pub text: String,
    /// Lines of quoted earlier messages left out.
    pub quoted_lines: usize,
    /// Characters left out because people don't see them.
    pub hidden: usize,
    /// Links that show one address and go to another, and text the person
    /// may not see.
    pub warnings: Vec<String>,
}

/// Characters that show nothing: zero-width ones, direction marks, fillers
/// and the tag characters text can be smuggled in.
fn shows_nothing(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
        || (c.is_control() && c != '\n' && c != '\t')
}

/// Text without the characters that show nothing. A joiner stays between two
/// characters of a script or an emoji that needs it.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut before = ' ';
    while let Some(c) = chars.next() {
        if shows_nothing(c) {
            let shown = !before.is_ascii() && !shows_nothing(before);
            let stays = match c {
                // Asks for the picture of a character that has one.
                '\u{fe0f}' => shown,
                '\u{200c}' | '\u{200d}' => {
                    (shown || before == '\u{fe0f}')
                        && chars.peek().is_some_and(|n| {
                            !n.is_ascii() && !shows_nothing(*n) && !n.is_whitespace()
                        })
                }
                _ => false,
            };
            if stays {
                out.push(c);
                before = c;
            } else if matches!(c, '\u{2028}' | '\u{2029}') {
                out.push('\n');
            }
            continue;
        }
        out.push(c);
        before = c;
    }
    out
}

/// One line of clean text, cut at `max` characters.
pub fn line(text: &str, max: usize) -> String {
    let cleaned = clean(text);
    let mut out = String::new();
    for (n, word) in cleaned.split_whitespace().enumerate() {
        if n > 0 {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > max * 4 {
            break;
        }
    }
    shorten(&mut out, max);
    out
}

/// Somebody's text within a sentence of ours, between marks it can't close:
/// where it ends must not be its own to say.
pub fn quoted(text: &str, max: usize) -> String {
    let inside: String = line(text, max)
        .chars()
        .map(|c| match c {
            '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '″' | '‶' | 'ʺ' | '˝' | '❝' | '❞' | '〝'
            | '〞' | '〟' | '＂' | '⹂' => '\'',
            c => c,
        })
        .collect();
    format!("“{inside}”")
}

/// Cuts at `max` characters and says so with an ellipsis.
pub fn shorten(text: &mut String, max: usize) {
    if let Some((at, _)) = text.char_indices().nth(max) {
        text.truncate(at);
        text.push('…');
    }
}

/// Whether a subject says the message passes another one on: what it quotes
/// is then what it is about.
pub fn is_forward(subject: &str) -> bool {
    let start = subject.trim_start().to_lowercase();
    [
        "fw:", "fwd:", "wg:", "tr:", "rv:", "enc:", "i:", "ilt:", "i̇lt:", "doorst:", "vb:", "vs:",
        "转发:", "転送:",
    ]
    .iter()
    .any(|p| start.starts_with(p))
}

/// Plain text mail.
pub fn from_text(text: &str, style: Style) -> Readable {
    let mut out = Readable {
        text: tidy(&clean(&text.replace("\r\n", "\n").replace('\r', "\n"))),
        ..Readable::default()
    };
    if style.fold_quotes {
        quotes::fold(&mut out);
    }
    out
}

/// No spaces at the ends of lines, no more than one empty line in a row.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut empty = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim_start().is_empty() {
            empty += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if empty > 0 { "\n\n" } else { "\n" });
        }
        empty = 0;
        out.push_str(line);
    }
    out
}

/// Where text goes while the tree is walked.
#[derive(Default)]
struct Writer {
    out: String,
    /// Line breaks owed before the next text.
    breaks: usize,
    /// A space owed before the next text.
    space: bool,
    /// Text was written in the current table row.
    cell: bool,
    /// Where the last line for a quotation left out starts, and how many
    /// lines it stands for.
    folded: Option<(usize, usize)>,
}

impl Writer {
    fn block(&mut self, breaks: usize) {
        self.breaks = self.breaks.max(breaks);
        self.space = false;
    }

    fn owed(&mut self) {
        if self.breaks > 0 {
            if !self.out.is_empty() {
                self.out.extend(std::iter::repeat_n('\n', self.breaks));
            }
            self.breaks = 0;
        } else if self.space && !self.out.is_empty() && !self.out.ends_with(['\n', ' ']) {
            self.out.push(' ');
        }
        self.space = false;
    }

    fn raw(&mut self, text: &str) {
        self.owed();
        self.out.push_str(text);
    }

    fn text(&mut self, text: &str, pre: bool) {
        if pre {
            for (n, line) in text.split('\n').enumerate() {
                if n > 0 {
                    self.breaks = (self.breaks + 1).min(2);
                }
                if !line.trim().is_empty() {
                    self.raw(line);
                    self.cell = true;
                }
            }
            return;
        }
        if text.starts_with(char::is_whitespace) {
            self.space = true;
        }
        for (n, word) in text.split_whitespace().enumerate() {
            if n > 0 {
                self.space = true;
            }
            self.raw(word);
            self.cell = true;
        }
        if text.ends_with(char::is_whitespace) {
            self.space = true;
        }
    }
}

/// An element that is open.
struct Open {
    look: Look,
    pre: bool,
    /// Lists: the number of the next item, 0 for bullets.
    list: Option<usize>,
    /// A visible link: where its text starts in the writer, and its target.
    link: Option<(usize, String)>,
    /// This element started a quotation.
    quotes: bool,
}

/// Elements whose content is not text of the message.
const SKIPPED: &[&str] = &[
    "head", "script", "style", "title", "template", "object", "embed", "iframe", "noscript", "svg",
    "math", "canvas", "audio", "video", "select", "datalist", "textarea", "map",
];
const PARAGRAPHS: &[&str] = &[
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "ul",
    "ol",
    "dl",
    "hr",
    "figure",
    "table",
    "article",
    "section",
];
const LINES: &[&str] = &[
    "div",
    "li",
    "tr",
    "dt",
    "dd",
    "address",
    "center",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "form",
    "fieldset",
    "figcaption",
    "caption",
    "details",
    "summary",
    "body",
    "tbody",
    "thead",
    "tfoot",
];

/// The elements of HTML, or nothing when there are too many of them.
fn parse(html: &str, until: Instant) -> Option<Html> {
    if html.len() > MAX_HTML {
        return None;
    }
    let mut parser = html5ever::driver::parse_document(
        HtmlTreeSink::new(Html::new_document()),
        html5ever::ParseOpts {
            // As where mail is shown: nothing runs there.
            tree_builder: TreeBuilderOpts {
                scripting_enabled: false,
                ..TreeBuilderOpts::default()
            },
            ..html5ever::ParseOpts::default()
        },
    );
    let mut rest = html;
    while !rest.is_empty() {
        let mut step = rest.len().min(STEP);
        while !rest.is_char_boundary(step) {
            step += 1;
        }
        let (now, later) = rest.split_at(step);
        parser.process(now.into());
        rest = later;
        let page = parser.tokenizer.sink.sink.0.borrow();
        let newest = page.tree.nodes().next_back();
        if page.tree.values().len() > MAX_NODES
            || newest.is_some_and(|n| n.ancestors().nth(MAX_DEPTH).is_some())
            || Instant::now() > until
        {
            return None;
        }
    }
    Some(parser.finish())
}

/// Whether HTML can be read in a moment: the engine quotes it with a parser
/// that has no limits of its own.
pub fn is_readable(html: &str) -> bool {
    parse(html, Instant::now() + MAX_TIME).is_some()
}

/// HTML mail as the person would see it.
pub fn from_html(html: &str, style: Style) -> Readable {
    written(html, style, Instant::now() + MAX_TIME).unwrap_or_else(|| Readable {
        text: TOO_MUCH.into(),
        ..Readable::default()
    })
}

fn written(html: &str, style: Style, until: Instant) -> Option<Readable> {
    let page = parse(html, until)?;
    let sheet = Sheet::of(&page, until)?;

    let mut main = Writer::default();
    let mut quoted = Writer::default();
    let mut found = Readable::default();
    let mut doubtful = false;
    let mut stack = vec![Open {
        look: Look::of(&sheet),
        pre: false,
        list: None,
        link: None,
        quotes: false,
    }];
    // Inside how many quotations, and whether everything from here on is one
    // (Outlook puts the earlier message after the new one, not inside it).
    let mut depth = 0_usize;
    let mut rest = false;

    let root = page.tree.root();
    let mut node = root;
    'walk: loop {
        // Opening a node.
        let mut into = true;
        match node.value() {
            Node::Text(text) => {
                let top = stack.last().expect("the document is always open");
                if top.look.shows() {
                    let w = if depth > 0 || rest {
                        &mut quoted
                    } else {
                        &mut main
                    };
                    w.text(&clean(text), top.pre);
                    doubtful |= top.look.is_doubtful() && !text.trim().is_empty();
                } else {
                    found.hidden += text.chars().filter(|c| !c.is_whitespace()).count();
                }
            }
            Node::Element(el) => {
                if Instant::now() > until {
                    return None;
                }
                let name = el.name();
                let top = stack.last().expect("the document is always open");
                if SKIPPED.contains(&name) {
                    into = false;
                } else {
                    let look = top.look.inside(&ElementRef::wrap(node)?, &sheet)?;
                    if !rest && depth == 0 && quotes::rest_is_quoted(el) {
                        rest = true;
                    }
                    let quotes = quotes::is_quote(el, depth > 0);
                    if quotes {
                        depth += 1;
                    }
                    let (pre, list) = (top.pre || name == "pre", top.list);
                    let w = if depth > 0 || rest {
                        &mut quoted
                    } else {
                        &mut main
                    };
                    let shows = look.shows();
                    let mut open = Open {
                        look,
                        pre,
                        list: match name {
                            "ul" => Some(0),
                            "ol" => Some(
                                el.attr("start")
                                    .and_then(|s| s.trim().parse().ok())
                                    .filter(|n| (1..100_000).contains(n))
                                    .unwrap_or(1),
                            ),
                            _ => None,
                        },
                        link: None,
                        quotes,
                    };
                    match name {
                        "br" => w.breaks = (w.breaks + 1).min(2),
                        "img" if shows => {
                            let alt = el.attr("alt").map(|a| line(a, 120)).unwrap_or_default();
                            let spacer = ["width", "height"]
                                .iter()
                                .any(|a| matches!(el.attr(a).map(str::trim), Some("0" | "1")));
                            if !alt.is_empty() && !spacer {
                                w.text(&format!(" [image: {alt}] "), false);
                            }
                        }
                        "hr" if shows => {
                            w.block(2);
                            w.raw("---");
                            w.block(2);
                        }
                        "a" if shows => {
                            if let Some(href) = el.attr("href") {
                                w.owed();
                                open.link = Some((w.out.len(), href.to_string()));
                            }
                        }
                        "li" if shows => {
                            w.block(1);
                            match list {
                                Some(n) if n > 0 => {
                                    w.raw(&format!("{n}. "));
                                    if let Some(top) = stack.last_mut() {
                                        top.list = Some(n + 1);
                                    }
                                }
                                _ => w.raw("- "),
                            }
                        }
                        "tr" => {
                            w.block(1);
                            w.cell = false;
                        }
                        "td" | "th" => {
                            // Cells of a row side by side, unless one holds blocks.
                            if w.cell && w.breaks == 0 && !w.out.ends_with("| ") {
                                w.space = false;
                                w.out.push_str(" | ");
                            }
                        }
                        n if n.len() == 2 && n.starts_with('h') && PARAGRAPHS.contains(&n) => {
                            w.block(2);
                            if shows {
                                w.raw("## ");
                            }
                        }
                        n if PARAGRAPHS.contains(&n) => w.block(2),
                        n if LINES.contains(&n) => w.block(1),
                        _ => {}
                    }
                    stack.push(open);
                }
            }
            _ => {}
        }
        if into && let Some(child) = node.first_child() {
            node = child;
            continue;
        }
        // Closing it, and its parents as long as it was the last child.
        loop {
            if let Node::Element(el) = node.value()
                && !SKIPPED.contains(&el.name())
                && let Some(open) = stack.pop()
            {
                let w = if depth > 0 || rest {
                    &mut quoted
                } else {
                    &mut main
                };
                if let Some((start, href)) = open.link {
                    close_link(w, start, &href, style, &mut found.warnings);
                }
                match el.name() {
                    n if PARAGRAPHS.contains(&n) => w.block(2),
                    n if LINES.contains(&n) => w.block(1),
                    _ => {}
                }
                if open.quotes {
                    depth -= 1;
                    if depth == 0 && !rest {
                        put_quote(&mut main, &mut quoted, style, &mut found.quoted_lines);
                    }
                }
            }
            if let Some(next) = node.next_sibling() {
                node = next;
                break;
            }
            match node.parent() {
                Some(parent) => node = parent,
                None => break 'walk,
            }
        }
    }
    put_quote(&mut main, &mut quoted, style, &mut found.quoted_lines);
    if doubtful {
        found.warnings.push(FAINT.into());
    }
    found.text = tidy(&main.out);
    if style.fold_quotes {
        quotes::fold(&mut found);
        // Nothing of its own: what it quotes is the message.
        if found.quoted_lines > 0 && !quotes::says_more(&found.text) {
            let whole = Style {
                fold_quotes: false,
                ..style
            };
            return written(html, whole, until);
        }
    }
    Some(found)
}

/// A quotation is over: it joins the text, or a line that says how long it was.
fn put_quote(main: &mut Writer, quoted: &mut Writer, style: Style, lines: &mut usize) {
    let quote = tidy(&std::mem::take(quoted).out);
    if quote.is_empty() {
        return;
    }
    if style.fold_quotes && !quotes::is_forwarded(&quote) {
        let mut count = quote.lines().filter(|l| !l.trim().is_empty()).count();
        *lines += count;
        match main.folded {
            // "Ana wrote:" and what Ana wrote are two elements, and one line.
            Some((at, before)) if main.out.len() == at + quotes::folded(before).len() => {
                main.out.truncate(at);
                count += before;
            }
            _ => {
                main.block(2);
                main.owed();
            }
        }
        main.folded = Some((main.out.len(), count));
        main.out.push_str(&quotes::folded(count));
    } else {
        main.block(2);
        main.raw(&quote);
    }
    main.block(2);
}

/// Ends a link: its text, then where it goes.
fn close_link(w: &mut Writer, start: usize, href: &str, style: Style, warnings: &mut Vec<String>) {
    let Some(to) = target(href) else { return };
    // Text can be taken back only as far as this writer got.
    let start = start.min(w.out.len());
    let written = w.out.split_off(start);
    let shown = written.trim();
    w.out
        .push_str(&written[..written.len() - written.trim_start().len()]);
    if let Some(claimed) = host_in(shown)
        && let Some(host) = to.host_str()
        && !same_site(&claimed, host)
        && warnings.len() < MAX_WARNINGS
    {
        let warning = format!(
            "A link that shows {} goes to {host}.",
            quoted(&claimed, 100)
        );
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    let full = to.as_str().trim_end_matches('/');
    let bare = |s: &str| {
        s.trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("mailto:")
            .trim_end_matches('/')
            .to_lowercase()
    };
    let mut address = to.to_string();
    if !style.full_links && address.chars().count() > SHORT_LINK {
        let mut short = to.clone();
        short.set_query(None);
        short.set_fragment(None);
        address = short.to_string();
        shorten(&mut address, SHORT_LINK);
        if !address.ends_with('…') {
            address.push('…');
        }
    }
    if shown.is_empty() {
        w.out.push_str(&format!("[link]({address})"));
    } else if bare(shown) == bare(full) {
        w.out.push_str(&address);
    } else if shown.contains('\n') {
        w.out.push_str(&format!("{shown} ({address})"));
    } else {
        w.out.push_str(&format!("[{shown}]({address})"));
    }
    w.cell = true;
}

/// Where a link goes: only addresses a person could follow, without a name in
/// front of the host that pretends to be it, and past the services that wrap
/// every link of a message.
fn target(href: &str) -> Option<Url> {
    let trimmed: String = href
        .chars()
        .filter(|c| !shows_nothing(*c) && !matches!(c, '\n' | '\t'))
        .collect();
    let mut url = Url::parse(trimmed.trim()).ok()?;
    for _ in 0..3 {
        let host = url.host_str().unwrap_or_default().to_string();
        let names: &[&str] = if host.ends_with(".safelinks.protection.outlook.com") {
            &["url"]
        } else if host == "www.google.com" && url.path() == "/url" {
            &["q", "url"]
        } else if host == "l.facebook.com" || host == "l.instagram.com" {
            &["u"]
        } else {
            break;
        };
        let Some(inner) = url
            .query_pairs()
            .find(|(k, _)| names.contains(&k.as_ref()))
            .and_then(|(_, v)| Url::parse(&v).ok())
        else {
            break;
        };
        url = inner;
    }
    if !matches!(url.scheme(), "http" | "https" | "mailto" | "tel") {
        return None;
    }
    if url.has_host() {
        // Cannot fail: these schemes with a host take both.
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    Some(url)
}

/// The host a link's text claims to go to, when it looks like an address.
fn host_in(shown: &str) -> Option<String> {
    let text = shown.trim().to_lowercase();
    if text.contains(char::is_whitespace) || text.contains('@') {
        return None;
    }
    let host = text
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', '?', '#', ':'])
        .next()?
        .trim_matches('.');
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels.last()?;
    let looks = labels.len() >= 2
        && last.len() >= 2
        && last.chars().all(char::is_alphabetic)
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
    if !looks {
        return None;
    }
    // As the target is written: letters of other scripts in punycode.
    Url::parse(&format!("https://{host}/"))
        .ok()?
        .host_str()
        .map(str::to_string)
}

/// Whether two hosts are of the same site, near enough: the last two labels,
/// or three where those are a public suffix such as `co.uk`.
fn same_site(a: &str, b: &str) -> bool {
    let site = |h: &str| -> String {
        let labels: Vec<&str> = h.trim_start_matches("www.").split('.').collect();
        let n = labels.len();
        let short_suffix = n >= 3 && labels[n - 2].len() <= 3 && labels[n - 1].len() == 2;
        labels[n.saturating_sub(if short_suffix { 3 } else { 2 })..].join(".")
    };
    site(a) == site(b)
}

/// A piece of a long text: from character `from`, at most `max` characters,
/// ending with a line where one ends in its second half. Returns where the
/// next piece starts, if there is more.
pub fn piece(text: &str, from: usize, max: usize) -> (&str, Option<usize>) {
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
    let taken = rest[..end].chars().count();
    (&rest[..end], Some(from + taken))
}

#[cfg(test)]
mod tests;
