//! What somebody else wrote on its way out in a message of ours: quoted in a
//! reply, passed on in a forward, kept in a draft.
//!
//! It arrives under the person's name, in mail programs of which some take care
//! and some don't. So only what shows a text goes along: nothing that runs, asks
//! for input, holds another page or lies over the words around it, and no
//! picture that is only there to tell its server who reads the mail. Pictures
//! that can be seen stay, for a forward has to look like what was forwarded.
//!
//! The HTML is read as browsers read it and written anew from lists of what may
//! stay. Nothing is cut out of the text: that is how cleaned HTML comes alive
//! again. Every tag is closed where it was opened, so a message can't end the
//! quote it is in and go on in the person's words.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use cssparser::{Delimiter, ParseError, Parser, ToCss as _, Token};
use ego_tree::NodeRef;
use ego_tree::iter::Edge;
use html5ever::tendril::TendrilSink as _;
use reqwest::Url;
use scraper::node::Element;
use scraper::{Html, HtmlTreeSink, Node};

/// More than this is not read: the parser has no limits of its own, and a few
/// kilobytes written for it can keep it busy for minutes.
const MAX_HTML: usize = 8 << 20;
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 600;
const MAX_TIME: Duration = Duration::from_secs(5);
/// Bytes read between two looks at what has become of them.
const STEP: usize = 64;

/// The elements a text is made of, sorted. Of others only what is in them stays.
const TAGS: &[&str] = &[
    "a",
    "abbr",
    "acronym",
    "address",
    "area",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "data",
    "dd",
    "del",
    "details",
    "dfn",
    "dir",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "main",
    "map",
    "mark",
    "menu",
    "nav",
    "nobr",
    "ol",
    "p",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];
/// Those of them that hold nothing and are not closed.
const EMPTY: &[&str] = &["area", "br", "col", "hr", "img", "wbr"];
/// Elements that go with all that is in them: it isn't text, or never shows.
const GONE: &[&str] = &[
    "applet",
    "datalist",
    "embed",
    "frame",
    "frameset",
    "head",
    "iframe",
    "math",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
    "script",
    "style",
    "svg",
    "template",
    "title",
    "xmp",
];
/// Attributes that stay as they are, sorted. Some others are looked at one by one.
const ATTRIBUTES: &[&str] = &[
    "align",
    "alt",
    "aria-hidden",
    "aria-label",
    "bgcolor",
    "border",
    "bordercolor",
    "cellpadding",
    "cellspacing",
    "clear",
    "color",
    "cols",
    "colspan",
    "compact",
    "coords",
    "datetime",
    "dir",
    "face",
    "height",
    "hspace",
    "lang",
    "noshade",
    "nowrap",
    "open",
    "reversed",
    "rowspan",
    "rules",
    "scope",
    "shape",
    "size",
    "span",
    "start",
    "summary",
    "title",
    "type",
    "valign",
    "value",
    "vspace",
    "width",
];
/// Names by which mail programs know what is quoted, and a signature. Others
/// mean something only together with a style sheet, and in a browser they could
/// mean something to the sheets of the page the mail is read in.
const CLASSES: &[&str] = &[
    "envelope-forward",
    "envelope-quote",
    "envelope-signature",
    "gmail_attr",
    "gmail_quote",
    "gmail_quote_container",
    "gmail_signature",
    "moz-cite-prefix",
    "moz-forward-container",
    "moz-signature",
    "protonmail_quote",
    "yahoo_quoted",
];
const MARKS: &[&str] = &["appendonsend", "divRplyFwdMsg"];
/// Kinds of links that go somewhere.
const LINKS: &[&str] = &["http", "https", "mailto", "tel", "webcal", "webcals"];
/// Pictures written into the text. Not SVG: it becomes a file of its own when
/// the message is sent, and a browser would run what is in it.
const PICTURES: &[&str] = &[
    "image/apng",
    "image/avif",
    "image/bmp",
    "image/gif",
    "image/jpeg",
    "image/jpg",
    "image/png",
    "image/webp",
];
/// Parts of addresses that only count who opens a mail (as in html.ts).
const TRACKERS: &[&str] = &[
    "list-manage.com/track",
    "mailchimp.com/track",
    "sendgrid.net/wf/open",
    "mandrillapp.com/track",
    "open.convertkit",
    "track.hubspot",
    "hubspotlinks",
    "t.co/i/",
    "pixel.",
    "mailtrack.io",
    "mixmax.com/api/track",
    "yesware.com/t",
    "streak.com/pixel",
    "bananatag",
    "getnotify.com",
    "superhuman.com",
    "mailstat.us",
    "email.mg.",
    "/open.aspx",
    "tracking.",
    "trk.",
    "/wf/open",
    "beacon",
    "emltrk",
    "facebook.com/tr",
    "google-analytics.com/collect",
];

/// Styles that stay inside their element, by the first part of their name...
const FAMILIES: &[&str] = &[
    "background",
    "border",
    "font",
    "list-style",
    "margin",
    "padding",
];
/// ... and by their whole name, sorted. Not here: what places an element
/// (`position`, `transform`), or paints outside of it (`box-shadow`, `outline`).
const PROPERTIES: &[&str] = &[
    "-ms-text-size-adjust",
    "-webkit-text-size-adjust",
    "align-content",
    "align-items",
    "align-self",
    "box-sizing",
    "caption-side",
    "clear",
    "color",
    "column-gap",
    "direction",
    "display",
    "empty-cells",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "float",
    "gap",
    "height",
    "justify-content",
    "letter-spacing",
    "line-height",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "mso-border-alt",
    "mso-hide",
    "mso-line-height-rule",
    "mso-margin-bottom-alt",
    "mso-margin-top-alt",
    "mso-padding-alt",
    "mso-table-lspace",
    "mso-table-rspace",
    "object-fit",
    "opacity",
    "overflow",
    "overflow-wrap",
    "overflow-x",
    "overflow-y",
    "row-gap",
    "table-layout",
    "text-align",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-style",
    "text-indent",
    "text-overflow",
    "text-transform",
    "unicode-bidi",
    "vertical-align",
    "visibility",
    "white-space",
    "width",
    "word-break",
    "word-spacing",
    "word-wrap",
    "writing-mode",
];
/// Functions in them that only reckon with numbers and colours.
const FUNCTIONS: &[&str] = &[
    "-moz-linear-gradient",
    "-webkit-gradient",
    "-webkit-linear-gradient",
    "calc",
    "clamp",
    "color",
    "color-mix",
    "color-stop",
    "conic-gradient",
    "from",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "linear-gradient",
    "max",
    "min",
    "oklab",
    "oklch",
    "radial-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "rgb",
    "rgba",
    "to",
];

/// A stranger's message as it is quoted or passed on, with the colours, the font
/// and the direction it sets for its whole page. `None` when it is too much to
/// be read.
pub(crate) fn quote(html: &str) -> Option<String> {
    let page = parse(html)?;
    let mut about = String::new();
    let mut look = String::new();
    for el in elements(&page).filter(|el| matches!(el.name(), "html" | "body")) {
        for (name, property) in [("bgcolor", "background-color"), ("text", "color")] {
            if let Some(colour) = el.attr(name) {
                let hex =
                    matches!(colour.len(), 3 | 6) && colour.bytes().all(|b| b.is_ascii_hexdigit());
                let sharp = if hex { "#" } else { "" };
                let colour = format!("{property}:{sharp}{colour}");
                look.push_str(&style(&colour, of_a_page, true, &mut Seen::default()));
            }
        }
        if let Some(text) = el.attr("style") {
            look.push_str(&style(text, of_a_page, true, &mut Seen::default()));
        }
        for name in ["dir", "lang"] {
            if let Some(value) = el.attr(name) {
                attribute(name, value, &mut about);
            }
        }
    }
    if !look.is_empty() {
        attribute("style", &look, &mut about);
    }
    let text = write(&page);
    Some(if about.is_empty() {
        text
    } else {
        format!("<div{about}>{text}</div>")
    })
}

/// HTML that was not written here, held to what may go out. `None` when it is
/// too much to be read.
pub(crate) fn clean(html: &str) -> Option<String> {
    parse(html).map(|page| write(&page))
}

/// The text of a message that is about to go out. What it quotes has been
/// through here already, but drafts are kept from before that was so, and
/// anything with the person's key can write one. What they wrote themselves
/// goes as it is: it is only written anew when something in it could run.
pub(crate) fn settled(html: String) -> String {
    let Some(page) = parse(&html) else {
        tracing::warn!("a message too large to be looked over goes out as it is");
        return html;
    };
    if elements(&page).any(is_active) {
        write(&page)
    } else {
        html
    }
}

/// Whether an element runs something, asks for input or takes the reader away.
fn is_active(el: &Element) -> bool {
    const ACTIVE: &[&str] = &[
        "applet", "base", "embed", "form", "frame", "frameset", "iframe", "link", "object",
        "script", "template",
    ];
    ACTIVE.contains(&el.name())
        || !is_html(el)
        || el.attrs().any(|(name, value)| match name {
            "srcdoc" | "formaction" | "ping" => true,
            "http-equiv" => value.trim().eq_ignore_ascii_case("refresh"),
            "href" | "src" | "background" => {
                address(value)
                    .is_some_and(|url| matches!(url.scheme(), "javascript" | "vbscript" | "data"))
                    && picture(value).is_none()
            }
            name => name.starts_with("on"),
        })
}

/// The elements of a page, or nothing when there are too many of them.
pub(crate) fn parse(html: &str) -> Option<Html> {
    if html.len() > MAX_HTML {
        return None;
    }
    let until = Instant::now() + MAX_TIME;
    let mut parser = html5ever::driver::parse_document(
        HtmlTreeSink::new(Html::new_document()),
        html5ever::ParseOpts::default(),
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

fn elements(page: &Html) -> impl Iterator<Item = &Element> {
    page.tree.values().filter_map(Node::as_element)
}

/// Not of SVG or MathML, whose elements have the same names and other habits.
fn is_html(el: &Element) -> bool {
    &*el.name.ns == "http://www.w3.org/1999/xhtml"
}

/// Whether nothing of an element shows.
pub(crate) fn is_unseen(el: &Element) -> bool {
    let mut seen = Seen::default();
    if let Some(text) = el.attr("style") {
        style(text, may_say, true, &mut seen);
    }
    !is_html(el)
        || GONE.contains(&el.name())
        || el.attr("hidden").is_some()
        || seen.is_gone(el.name())
}

/// What becomes of an element.
enum Fate {
    /// It stays, and ends with this.
    Stays(&'static str),
    /// What is in it stays.
    Opened,
    /// Nothing of it stays.
    Gone,
}

struct Writer {
    out: String,
    /// The places in the message that its own links lead to.
    places: HashSet<String>,
}

fn write(page: &Html) -> String {
    let places = elements(page)
        .flat_map(|el| [el.attr("href"), el.attr("usemap")])
        .flatten()
        .filter_map(|to| to.trim().strip_prefix('#'))
        .map(str::to_string)
        .collect();
    let mut writer = Writer {
        out: String::new(),
        places,
    };
    // One for every element we are in, and the one that is left out.
    let mut ends: Vec<Option<&'static str>> = Vec::new();
    let mut out_of = None;
    for edge in page.tree.root().traverse() {
        match edge {
            Edge::Open(node) if out_of.is_none() => match node.value() {
                Node::Text(text) => escape(text, false, &mut writer.out),
                Node::Element(el) => match writer.open(node, el) {
                    Fate::Stays(tag) => ends.push(Some(tag)),
                    Fate::Opened => ends.push(None),
                    Fate::Gone => out_of = Some(node.id()),
                },
                _ => {}
            },
            Edge::Close(node) if out_of == Some(node.id()) => out_of = None,
            Edge::Close(node) if out_of.is_none() && node.value().is_element() => {
                if let Some(tag) = ends.pop().flatten().filter(|t| !EMPTY.contains(t)) {
                    writer.out.push_str("</");
                    writer.out.push_str(tag);
                    writer.out.push('>');
                }
            }
            _ => {}
        }
    }
    writer.out
}

impl Writer {
    fn open(&mut self, node: NodeRef<'_, Node>, el: &Element) -> Fate {
        let name = el.name();
        if !is_html(el) || GONE.contains(&name) {
            return Fate::Gone;
        }
        if matches!(name, "html" | "body") {
            return Fate::Opened;
        }
        let mut seen = Seen::default();
        let mut look = el
            .attr("style")
            .map(|text| style(text, may_say, true, &mut seen))
            .unwrap_or_default();
        // Without its sheets the message can't bring it out again, and the
        // person would send what they never saw.
        if el.attr("hidden").is_some() || seen.is_gone(name) {
            return Fate::Gone;
        }
        let width = seen.width.or_else(|| el.attr("width").and_then(dimension));
        let height = seen
            .height
            .or_else(|| el.attr("height").and_then(dimension));
        let dot = match (width, height) {
            (Some(w), Some(h)) => w == 0.0 || h == 0.0 || (w <= 3.0 && h <= 3.0),
            (Some(side), None) | (None, Some(side)) => side <= 3.0,
            (None, None) => false,
        };
        if dot && look.contains("url(") {
            let text = el.attr("style").unwrap_or_default();
            look = style(text, may_say, false, &mut seen);
        }
        let shown = |src: &str| {
            picture(src).filter(|src| {
                !src.starts_with("http")
                    || !(dot || seen.veiled || (is_tracker(src) && width.is_none()))
            })
        };

        // Of a film the picture that stands for it, when there is nothing else.
        if name == "video"
            && let Some(poster) = el.attr("poster").and_then(shown)
            && !node.descendants().any(|n| is_named(n, "img"))
        {
            self.out.push_str("<img");
            attribute("src", &poster, &mut self.out);
            for name in ["width", "height"] {
                if let Some(value) = el.attr(name) {
                    attribute(name, value, &mut self.out);
                }
            }
            self.out.push('>');
            return Fate::Gone;
        }
        let Ok(tag) = TAGS.binary_search(&name).map(|at| TAGS[at]) else {
            return Fate::Opened;
        };
        let src = (tag == "img")
            .then(|| el.attr("src").and_then(shown))
            .flatten();
        // One that is not shown is known by the words that stand for it. A
        // pixel has none to say, or none that are true.
        if tag == "img" && src.is_none() {
            let counts = el.attr("src").and_then(picture).is_some();
            if counts || el.attr("alt").is_none_or(|alt| alt.trim().is_empty()) {
                return Fate::Gone;
            }
        }

        self.out.push('<');
        self.out.push_str(tag);
        for (name, value) in el.attrs() {
            let value = match name {
                "background" => shown(value).filter(|src| !is_tracker(src)),
                "class" => Some(known(value)).filter(|classes| !classes.is_empty()),
                "href" if matches!(tag, "a" | "area") => match value.trim().strip_prefix('#') {
                    Some(place) => Some(format!("#{}", own_place(place))),
                    None => link(value),
                },
                "id" if MARKS.contains(&value) => Some(value.to_string()),
                "id" => self.places.contains(value).then(|| own_place(value)),
                "name" if matches!(tag, "a" | "map") => {
                    self.places.contains(value).then(|| own_place(value))
                }
                "role" => matches!(value, "none" | "presentation").then(|| value.to_string()),
                "src" => src.clone(),
                "style" => Some(std::mem::take(&mut look)).filter(|look| !look.is_empty()),
                "usemap" => value
                    .trim()
                    .strip_prefix('#')
                    .map(|place| format!("#{}", own_place(place))),
                name if ATTRIBUTES.binary_search(&name).is_ok() => Some(value.to_string()),
                _ => None,
            };
            if let Some(value) = value {
                attribute(name, &value, &mut self.out);
            }
        }
        self.out.push('>');
        // The first line end in it is not read.
        if tag == "pre"
            && let Some(Node::Text(text)) = node.first_child().map(|n| n.value())
            && text.starts_with('\n')
        {
            self.out.push('\n');
        }
        Fate::Stays(tag)
    }
}

fn is_named(node: NodeRef<'_, Node>, name: &str) -> bool {
    node.value()
        .as_element()
        .is_some_and(|el| el.name() == name)
}

/// The classes that other mail programs know.
fn known(classes: &str) -> String {
    let kept: Vec<&str> = classes
        .split_ascii_whitespace()
        .filter(|class| CLASSES.contains(class))
        .collect();
    kept.join(" ")
}

/// A name inside the message. In a browser names stand next to those of the page
/// the mail is read in, and of the other messages quoted in this one.
fn own_place(name: &str) -> String {
    if name.starts_with("q-") {
        name.to_string()
    } else {
        format!("q-{name}")
    }
}

/// An address as browsers read it, without the line ends and tabs that hide what
/// kind it is. `None` for one that is only right next to a page: in a mail read
/// in a browser that would be a page of the reader's mail program.
fn address(text: &str) -> Option<Url> {
    static NOWHERE: std::sync::LazyLock<Url> =
        std::sync::LazyLock::new(|| Url::parse("https://nowhere.invalid/").expect("valid URL"));
    NOWHERE
        .join(text)
        .ok()
        .filter(|url| url.host_str() != NOWHERE.host_str())
}

/// Where a link goes.
pub(crate) fn link(href: &str) -> Option<String> {
    address(href)
        .filter(|url| LINKS.contains(&url.scheme()))
        .map(String::from)
}

/// Where a picture comes from: the message itself, or the web.
fn picture(src: &str) -> Option<String> {
    let src = src.trim();
    let after = |scheme: &str| {
        src.get(..scheme.len())
            .filter(|start| start.eq_ignore_ascii_case(scheme))
            .map(|_| &src[scheme.len()..])
    };
    if let Some(id) = after("cid:") {
        let plain = !id.is_empty() && !id.contains(|c: char| c.is_control() || c.is_whitespace());
        return plain.then(|| format!("cid:{id}"));
    }
    if let Some(data) = after("data:") {
        let (kind, data) = data.split_once(";base64,")?;
        let kind = kind.split(';').next()?.trim().to_ascii_lowercase();
        let data = percent_encoding::percent_decode_str(data)
            .decode_utf8()
            .ok()?;
        let data: String = data.split_ascii_whitespace().collect();
        let base64 = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
        return (PICTURES.contains(&kind.as_str()) && data.bytes().all(base64))
            .then(|| format!("data:{kind};base64,{data}"));
    }
    address(src)
        .filter(|url| matches!(url.scheme(), "http" | "https") && !is_near(url))
        .map(String::from)
}

/// Whether an address is one of the reader's own network. Pictures that lead
/// there have switched off routers.
fn is_near(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => !envelope_net::is_public(ip),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

fn is_tracker(src: &str) -> bool {
    let src = src.to_ascii_lowercase();
    src.starts_with("http") && TRACKERS.iter().any(|part| src.contains(part))
}

/// A width or height as HTML reads it: the number it starts with. `None` for a
/// share of the space there is.
fn dimension(text: &str) -> Option<f32> {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    text[end..]
        .chars()
        .next()
        .is_none_or(|c| c != '%')
        .then(|| text[..end].parse().ok())
        .flatten()
}

/// What the styles of an element say about whether it can be seen.
#[derive(Default)]
struct Seen {
    /// It takes no space.
    none: bool,
    /// Its space is empty.
    veiled: bool,
    /// What doesn't fit into it is cut off.
    clips: bool,
    width: Option<f32>,
    height: Option<f32>,
}

impl Seen {
    fn note(&mut self, name: &str, value: &str) {
        let value = value.split_whitespace().next().unwrap_or_default();
        let is = |word: &str| value.eq_ignore_ascii_case(word);
        let smaller = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match name {
            "display" => self.none = is("none"),
            "visibility" => self.veiled = is("hidden") || is("collapse"),
            "opacity" => self.veiled = length(value) == Some(0.0),
            "overflow" => self.clips = is("hidden") || is("clip"),
            "width" | "max-width" => self.width = smaller(self.width, length(value)),
            "height" | "max-height" => self.height = smaller(self.height, length(value)),
            _ => {}
        }
    }

    /// Whether nothing in it shows. The cells of a table grow with what is in
    /// them, and a height means nothing to words in a line.
    fn is_gone(&self, tag: &str) -> bool {
        self.none
            || (tag == "div" && self.clips && (self.width == Some(0.0) || self.height == Some(0.0)))
    }
}

/// A length in pixels, about. `None` for one that goes by the space there is.
fn length(text: &str) -> Option<f32> {
    let unit =
        text.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    let value: f32 = text[..text.len() - unit.len()].parse().ok()?;
    pixels(value, unit)
}

fn pixels(value: f32, unit: &str) -> Option<f32> {
    let one = match unit.to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "pt" => 4.0 / 3.0,
        "pc" | "em" | "rem" => 16.0,
        "ex" | "ch" => 8.0,
        "in" => 96.0,
        "cm" => 37.8,
        "mm" => 3.78,
        _ => return None,
    };
    Some(value * one)
}

fn may_say(name: &str) -> bool {
    PROPERTIES.binary_search(&name).is_ok()
        || FAMILIES.iter().any(|family| {
            name.strip_prefix(family)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
}

/// What a page says about all that is on it.
fn of_a_page(name: &str) -> bool {
    matches!(name, "color" | "direction" | "line-height" | "text-align")
        || ((name.starts_with("background") || name.starts_with("font")) && may_say(name))
}

/// How far a length may go. What is moved up or left lies over what is written
/// there, and so do letters that are much higher than their line.
struct Bounds {
    low: f32,
    high: f32,
}

impl Bounds {
    fn of(name: &str) -> Option<Bounds> {
        let (low, high) = match name {
            "text-indent" => (-100.0, f32::INFINITY),
            "font" | "font-size" => (0.0, 100.0),
            _ if name.starts_with("margin") || name.starts_with("mso-margin") => {
                (0.0, f32::INFINITY)
            }
            _ => return None,
        };
        Some(Bounds { low, high })
    }
}

/// The styles of an element, read as browsers read them and written anew: what
/// is not known goes. `pictures`: whether it may have one behind it.
fn style(text: &str, may: fn(&str) -> bool, pictures: bool, seen: &mut Seen) -> String {
    let mut css = Parser::new(text);
    let mut out = String::new();
    while !css.is_exhausted() {
        let start = out.len();
        let read = css.parse_until_after(Delimiter::Semicolon, |css| {
            let name = css.expect_ident_cloned()?.to_ascii_lowercase();
            css.expect_colon()?;
            if !may(&name) {
                return Err(unknown());
            }
            out.push_str(&name);
            out.push(':');
            let from = out.len();
            let rules = Rules {
                pictures: matches!(name.as_str(), "background" | "background-image")
                    .then_some(pictures),
                bounds: Bounds::of(&name),
                weights: name == "font",
            };
            rules.value(css, &mut out)?;
            seen.note(&name, &out[from..]);
            out.push(';');
            Ok(())
        });
        if read.is_err() {
            out.truncate(start);
        }
    }
    out
}

fn unknown() -> ParseError<()> {
    ParseError::unexpected_token()
}

struct Rules {
    /// Whether a picture belongs here at all, and whether one may be shown.
    pictures: Option<bool>,
    bounds: Option<Bounds>,
    /// A bare number is how heavy the letters are, not how high.
    weights: bool,
}

impl Rules {
    fn value(&self, css: &mut Parser<'_>, out: &mut String) -> Result<(), ParseError<()>> {
        while let Ok(token) = css.next_including_whitespace_and_comments().cloned() {
            match token {
                // A comment parts what stands beside it, as a space does.
                Token::WhiteSpace(_) | Token::Comment(_) => {
                    if !out.ends_with([' ', ':', '(']) {
                        out.push(' ');
                    }
                }
                Token::Number { value, .. } => {
                    self.number(&token, (!self.weights).then_some(value), out);
                }
                Token::Percentage { unit_value, .. } => {
                    self.number(&token, (unit_value < 0.0).then_some(unit_value), out);
                }
                Token::Dimension {
                    value, ref unit, ..
                } => {
                    let size = pixels(value, unit).or((value < 0.0).then_some(value));
                    self.number(&token, size, out);
                }
                Token::Ident(_)
                | Token::Hash(_)
                | Token::IDHash(_)
                | Token::Comma
                | Token::Delim('/' | '*' | '+' | '-' | '!') => {
                    token.to_css(out).map_err(|_| unknown())?;
                }
                Token::QuotedString(text) => string(&text, out),
                Token::UnquotedUrl(to) => self.picture(&to, out)?,
                Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                    let to = css
                        .parse_nested_block(|css| Ok(css.expect_string_cloned()?))
                        .map_err(|_: ParseError<()>| unknown())?;
                    self.picture(&to, out)?;
                }
                Token::Function(name) => {
                    let name = name.to_ascii_lowercase();
                    if self.bounds.is_some() || !FUNCTIONS.contains(&name.as_str()) {
                        return Err(unknown());
                    }
                    out.push_str(&name);
                    out.push('(');
                    css.parse_nested_block(|css| self.value(css, out))?;
                    out.push(')');
                }
                Token::ParenthesisBlock if self.bounds.is_none() => {
                    out.push('(');
                    css.parse_nested_block(|css| self.value(css, out))?;
                    out.push(')');
                }
                _ => return Err(unknown()),
            }
        }
        Ok(())
    }

    fn number(&self, token: &Token<'_>, size: Option<f32>, out: &mut String) {
        match (&self.bounds, size) {
            (Some(b), Some(size)) if size < b.low => out.push('0'),
            (Some(b), Some(size)) if size > b.high => {
                let _ = write!(out, "{}px", b.high);
            }
            _ => out.push_str(&token.to_css_string()),
        }
    }

    fn picture(&self, to: &str, out: &mut String) -> Result<(), ParseError<()>> {
        match picture(to) {
            _ if self.pictures.is_none() => return Err(unknown()),
            Some(src) if self.pictures == Some(true) && !is_tracker(&src) => {
                out.push_str("url(");
                string(&src, out);
                out.push(')');
            }
            _ => out.push_str("none"),
        }
        Ok(())
    }
}

/// Words in a style. What could end them is written as a number.
fn string(text: &str, out: &mut String) {
    out.push('\'');
    for c in text.chars() {
        if c.is_control() || matches!(c, '\'' | '"' | '\\' | '<' | '>') {
            let _ = write!(out, "\\{:x} ", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out.push('\'');
}

fn attribute(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(value, true, out);
    out.push('"');
}

fn escape(text: &str, quoted: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quoted => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '\n' | '\r' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests;
