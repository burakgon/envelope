//! The plain text that goes beside the HTML of a message we send: for readers
//! and filters that look at nothing else, and for whoever answers by it. It
//! reads as the HTML does, with the marks people have always used in mail.

use ego_tree::iter::Edge;
use scraper::Node;
use scraper::node::Element;

use crate::quoted;

/// So many quotes and lists inside each other get their marks. With all of them
/// a few lines very deep in others would make a message of megabytes.
const MAX_MARKS: usize = 20;

/// Elements with an empty line around them.
const PARAGRAPHS: &[&str] = &["dl", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "p"];
/// Elements that begin on a new line.
const LINES: &[&str] = &[
    "address",
    "article",
    "aside",
    "caption",
    "center",
    "dd",
    "details",
    "div",
    "dt",
    "fieldset",
    "figcaption",
    "footer",
    "form",
    "header",
    "main",
    "nav",
    "section",
    "summary",
    "table",
];

/// The text of a message. `None` when it is too much to be read.
pub(crate) fn text(html: &str) -> Option<String> {
    let page = quoted::parse(html)?;
    let mut writer = Writer::default();
    let mut out_of = None;
    for edge in page.tree.root().traverse() {
        match edge {
            Edge::Open(node) if out_of.is_none() => match node.value() {
                Node::Text(text) => writer.say(text),
                Node::Element(el) if quoted::is_unseen(el) => out_of = Some(node.id()),
                Node::Element(el) => writer.open(el),
                _ => {}
            },
            Edge::Close(node) if out_of == Some(node.id()) => out_of = None,
            Edge::Close(node) if out_of.is_none() => {
                if let Some(el) = node.value().as_element() {
                    writer.close(el.name());
                }
            }
            _ => {}
        }
    }
    Some(writer.out)
}

/// What the lines of a quote or a list item begin with.
struct Mark {
    first: String,
    then: String,
    /// Nothing is written in it yet.
    fresh: bool,
}

/// A cell of a table.
struct Cell {
    /// How long the text was before it.
    start: usize,
    /// Nothing stands before it in its row.
    first: bool,
}

struct Link {
    to: String,
    /// Its words, without the gaps between them.
    said: String,
}

#[derive(Default)]
struct Writer {
    out: String,
    /// What comes before the next word: line ends, or the gap between two
    /// cells of a table or two words.
    lines: usize,
    cell: bool,
    space: bool,
    marks: Vec<Mark>,
    /// How the last line would go on.
    before: String,
    /// The lists we are in: the number of the next item, or none.
    lists: Vec<Option<i64>>,
    cells: Vec<Cell>,
    /// How the only cell of the row would have ended.
    after: usize,
    link: Option<Link>,
    /// Inside how many `<pre>`.
    pre: usize,
}

impl Writer {
    fn open(&mut self, el: &Element) {
        match el.name() {
            "br" => self.end_line(),
            "hr" => {
                self.leave(2);
                self.say("---");
                self.leave(2);
            }
            "img" => self.say(el.attr("alt").unwrap_or_default()),
            "a" => {
                self.link = el.attr("href").and_then(shown).map(|to| Link {
                    to,
                    said: String::new(),
                });
            }
            "blockquote" => self.mark("> ".into(), "> ".into()),
            "ul" | "menu" | "dir" => self.list(None),
            "ol" => {
                let start = el.attr("start").and_then(|n| n.trim().parse().ok());
                self.list(Some(start.unwrap_or(1)));
            }
            "li" => {
                let first = match self.lists.last_mut() {
                    Some(Some(next)) => {
                        if let Some(n) = el.attr("value").and_then(|n| n.trim().parse().ok()) {
                            *next = n;
                        }
                        let mark = format!("{next}. ");
                        *next = next.saturating_add(1);
                        mark
                    }
                    _ => "- ".to_string(),
                };
                let then = " ".repeat(first.len());
                self.mark(first, then);
            }
            "pre" => {
                self.leave(2);
                self.pre += 1;
            }
            "tr" => self.leave(1),
            "td" | "th" => self.cells.push(Cell {
                start: self.out.len(),
                first: !self.cell,
            }),
            name => self.around(name),
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "a" => {
                if let Some(link) = self.link.take().filter(|l| !l.is_said()) {
                    self.out.push_str(" <");
                    self.out.push_str(&link.to);
                    self.out.push('>');
                }
            }
            "blockquote" => {
                self.marks.pop();
                self.leave(1);
            }
            "ul" | "menu" | "dir" | "ol" => {
                self.lists.pop();
                self.leave(if self.lists.is_empty() { 2 } else { 1 });
            }
            "li" => {
                self.marks.pop();
                // Items stand together, whatever is in them.
                self.lines = 0;
                self.leave(1);
            }
            "pre" => {
                self.pre = self.pre.saturating_sub(1);
                self.leave(2);
            }
            "tr" => {
                let after = std::mem::take(&mut self.after);
                self.leave(after.max(1));
            }
            // What is in the cells of a row stands in one line, also when it is
            // in paragraphs.
            "td" | "th" => {
                if let Some(cell) = self.cells.pop().filter(|c| c.start < self.out.len()) {
                    let lines = std::mem::take(&mut self.lines);
                    self.after = if cell.first { lines } else { 0 };
                    self.cell = true;
                }
            }
            name => self.around(name),
        }
    }

    fn around(&mut self, name: &str) {
        if PARAGRAPHS.contains(&name) {
            self.leave(2);
        } else if LINES.contains(&name) {
            self.leave(1);
        }
    }

    fn list(&mut self, first: Option<i64>) {
        if self.lists.is_empty() {
            self.leave(2);
        } else {
            self.lines = 0;
            self.leave(1);
        }
        self.lists.push(first);
    }

    fn mark(&mut self, first: String, then: String) {
        self.lines = self.lines.max(1);
        self.cell = false;
        self.space = false;
        self.marks.push(Mark {
            first,
            then,
            fresh: true,
        });
    }

    /// Ends the line before the next word; with `lines` of 2 there is an empty
    /// one between them.
    fn leave(&mut self, lines: usize) {
        if self.is_at_cell() {
            return;
        }
        // What stands first in a quote or an item stands at its mark.
        let lines = match self.marks.last() {
            Some(mark) if mark.fresh => 1,
            _ => lines,
        };
        self.lines = self.lines.max(lines);
        self.cell = false;
        self.space = false;
    }

    fn end_line(&mut self) {
        if self.is_at_cell() {
            return;
        }
        self.lines = (self.lines + 1).min(2);
        self.cell = false;
        self.space = false;
    }

    /// Whether nothing is written yet in the cell we are in.
    fn is_at_cell(&self) -> bool {
        self.cells
            .last()
            .is_some_and(|cell| cell.start == self.out.len())
    }

    fn say(&mut self, text: &str) {
        if self.pre > 0 {
            for (n, line) in text.split('\n').enumerate() {
                if n > 0 {
                    self.end_line();
                }
                if !line.is_empty() {
                    self.begin();
                    self.out.push_str(line);
                    if let Some(link) = &mut self.link {
                        link.said.extend(line.split_whitespace());
                    }
                }
            }
            return;
        }
        for c in text.chars() {
            if c.is_ascii_whitespace() || c == '\u{a0}' {
                self.space = true;
                continue;
            }
            self.begin();
            self.out.push(c);
            if let Some(link) = &mut self.link {
                link.said.push(c);
            }
        }
    }

    /// Writes what comes before the next word.
    fn begin(&mut self) {
        if self.out.is_empty() || self.lines > 0 {
            let (mut line, mut then) = (String::new(), String::new());
            for (n, mark) in self.marks.iter_mut().enumerate() {
                if n < MAX_MARKS {
                    line.push_str(if mark.fresh { &mark.first } else { &mark.then });
                    then.push_str(&mark.then);
                }
                mark.fresh = false;
            }
            if !self.out.is_empty() {
                self.out.push('\n');
                if self.lines > 1 {
                    // An empty line belongs to the quotes that go on after it.
                    let shared = self
                        .before
                        .bytes()
                        .zip(then.bytes())
                        .take_while(|(a, b)| a == b)
                        .count();
                    self.out.push_str(then[..shared].trim_end());
                    self.out.push('\n');
                }
            }
            self.out.push_str(&line);
            self.before = then;
        } else if self.cell {
            self.out.push('\t');
        } else if self.space {
            self.out.push(' ');
        }
        self.lines = 0;
        self.cell = false;
        self.space = false;
    }
}

impl Link {
    /// Whether its words are its address already, or there are none.
    fn is_said(&self) -> bool {
        fn bare(text: &str) -> String {
            let text = text.to_lowercase();
            let text = text
                .strip_prefix("https://")
                .or_else(|| text.strip_prefix("http://"))
                .unwrap_or(&text);
            text.trim_start_matches("www.")
                .trim_end_matches('/')
                .to_string()
        }
        let digits = |text: &str| -> String { text.chars().filter(char::is_ascii_digit).collect() };
        let number = self.to.chars().all(|c| c.is_ascii_digit() || c == '+');
        self.said.is_empty()
            || bare(&self.said) == bare(&self.to)
            || (number && digits(&self.said) == digits(&self.to))
    }
}

/// The address of a link as people write it down. `None` when it leads nowhere
/// from here, as one inside the message does.
fn shown(href: &str) -> Option<String> {
    let to = quoted::link(href)?;
    if let Some(to) = to
        .strip_prefix("mailto:")
        .or_else(|| to.strip_prefix("tel:"))
    {
        return Some(to.split('?').next().unwrap_or_default().to_string());
    }
    // As it was written, when that stays in one piece.
    let href = href.trim();
    let whole = !href.contains(|c: char| c.is_whitespace() || c.is_control() || "<>".contains(c));
    Some(if whole { href.to_string() } else { to })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_as_the_html_does() {
        for (html, expected) in [
            (
                "<p>Hi Elif,</p><p>two things:</p><ul><li>one</li><li>two</li></ul><p>Alex</p>",
                "Hi Elif,\n\ntwo things:\n\n- one\n- two\n\nAlex",
            ),
            // As the editor writes lists.
            (
                "<ol><li><p>one</p></li><li><p>two</p><ul><li><p>a<br>b</p></li><li><p>c</p></li></ul></li><li><p>three</p></li></ol>",
                "1. one\n2. two\n   - a\n     b\n   - c\n3. three",
            ),
            (
                "<ol start=9><li>nine<li>ten<p>more</p></ol>end",
                "9. nine\n10. ten\n\n    more\n\nend",
            ),
            (
                "<p>Yes.</p><div class=envelope-quote><div>On Monday, Elif wrote:</div><blockquote><p>a</p><p>b</p><blockquote>c</blockquote></blockquote></div><p>Alex</p>",
                "Yes.\n\nOn Monday, Elif wrote:\n> a\n>\n> b\n>\n> > c\n\nAlex",
            ),
            ("<div>a</div><div><br></div><div>b</div>", "a\n\nb"),
            ("<p>a</p><p></p><p><br></p><p>&nbsp;</p><p>b</p>", "a\n\nb"),
            ("a<br>b<br><br><br><br>c<br>", "a\nb\n\nc"),
            ("  <b> a </b>\n b&nbsp; <i>c</i>.", "a b c."),
            (
                "<table><tr><td>Pen</td><td>1</td></tr><tr><td><p>Cup</p></td><td><p>2</p></td></tr></table>x",
                "Pen\t1\nCup\t2\nx",
            ),
            (
                "a<table><tr><td><table><tr><td><br></td></tr></table></td><td>b<ul><li>c<li>d</ul></td><td>e</td></tr></table>",
                "a\nb\n\n- c\n- d\te",
            ),
            // As newsletters are laid out.
            (
                "<table><tr><td><table><tr><td><p>a</p></td></tr></table></td></tr><tr><td></td></tr><tr><td><p>b</p><p>c</p></td></tr></table>d",
                "a\n\nb\n\nc\n\nd",
            ),
            (
                "<p>a</p><pre>x\n  y\n\n\n\nz</pre>b",
                "a\n\nx\n  y\n\nz\n\nb",
            ),
            ("a<hr>b", "a\n\n---\n\nb"),
            (
                "<div style=\"display:none\">not seen</div><style>p{}</style><p>a <img src=x alt=\"😀\"></p>",
                "a 😀",
            ),
            ("", ""),
        ] {
            assert_eq!(text(html).unwrap(), expected, "{html}");
        }
    }

    #[test]
    fn links_say_where_they_go() {
        for (html, expected) in [
            (
                "See <a href=\"https://x.test/a?b=1&amp;c=2\">the notes</a>.",
                "See the notes <https://x.test/a?b=1&c=2>.",
            ),
            (
                "<a href=\"https://x.test/\">x.test</a>, <a href=\"http://www.x.test/A\">www.x.test/A</a>",
                "x.test, www.x.test/A",
            ),
            (
                "<a href=\"https://evil.test/\">https://bank.test</a>",
                "https://bank.test <https://evil.test/>",
            ),
            (
                "<a href=\"mailto:a@x.test?subject=Hi\">Elif</a>, <a href=\"mailto:a@x.test\">a@x.test</a>",
                "Elif <a@x.test>, a@x.test",
            ),
            (
                "<a href=\"tel:+902121234567\">+90 (212) 123 45 67</a>",
                "+90 (212) 123 45 67",
            ),
            (
                "<a href=\"#top\">up</a> <a href=\"javascript:x()\">x</a> <a href=\"https://x.test\"></a>",
                "up x",
            ),
            (
                "<a href=\"https://x.test/a b\">a <div>b</div></a>c",
                "a\nb <https://x.test/a%20b>\nc",
            ),
        ] {
            assert_eq!(text(html).unwrap(), expected, "{html}");
        }
    }

    #[test]
    fn stays_small_and_quick() {
        let started = std::time::Instant::now();
        let deep = format!("{}{}", "<blockquote>".repeat(500), "a<br>".repeat(40_000));
        assert!(text(&deep).unwrap().len() < 40_000 * (2 * MAX_MARKS + 2));
        assert!(text(&"<ul><li>".repeat(5_000)).is_none());
        let long = "<p>Some words of a long, long text.</p>".repeat(20_000);
        assert_eq!(text(&long).unwrap().lines().count(), 39_999);
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }
}
