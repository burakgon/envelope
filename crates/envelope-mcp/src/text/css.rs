//! The style sheets of a message, as far as they can hide text: what they
//! declare for an element, in the order a browser weighs it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser, ToCss, Token,
};
use scraper::{ElementRef, Html, Selector};

/// Style sheet text and selectors of one message, and how often one is tried
/// on an element. What goes beyond is not read in part: the rest could be what
/// hides something.
const MAX_SHEET: usize = 512 << 10;
const MAX_RULES: usize = 10_000;
const MAX_TRIES: usize = 4_000_000;
/// Characters of a selector or a value, and how deep brackets and blocks nest.
pub const MAX_VALUE: usize = 2000;
const MAX_DEEP: usize = 12;
/// Stands for a value that goes beyond that: no browser is asked for one by
/// somebody who wants to be read.
pub const UNCLEAR: &str = "attr(";

/// The properties that can put text out of sight. Everything else in a style
/// sheet is left out when it is read.
const MATTERS: &[&str] = &[
    "-webkit-background-clip",
    "-webkit-mask",
    "-webkit-mask-image",
    "-webkit-text-fill-color",
    "all",
    "animation",
    "animation-name",
    "background",
    "background-clip",
    "background-color",
    "background-image",
    "clip",
    "clip-path",
    "color",
    "content-visibility",
    "display",
    "filter",
    "font",
    "font-size",
    "height",
    "inset",
    "left",
    "line-height",
    "margin",
    "margin-left",
    "margin-top",
    "mask",
    "mask-image",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "mix-blend-mode",
    "offset-path",
    "opacity",
    "overflow",
    "overflow-x",
    "overflow-y",
    "position",
    "right",
    "bottom",
    "rotate",
    "scale",
    "text-indent",
    "top",
    "transform",
    "translate",
    "visibility",
    "width",
    "zoom",
];
/// The same by where text runs to instead of by sides.
const LOGICAL: &[(&str, &str)] = &[
    ("block-size", "height"),
    ("inline-size", "width"),
    ("max-block-size", "max-height"),
    ("max-inline-size", "max-width"),
    ("min-block-size", "min-height"),
    ("min-inline-size", "min-width"),
    ("overflow-block", "overflow-y"),
    ("overflow-inline", "overflow-x"),
    ("margin-block-start", "margin-top"),
    ("margin-inline-start", "margin-left"),
    ("inset-block-start", "top"),
    ("inset-inline-start", "left"),
];
/// What an element is not while a message is read.
const STATES: &[&str] = &[
    "active",
    "after",
    "autofill",
    "backdrop",
    "before",
    "checked",
    "current",
    "disabled",
    "focus",
    "focus-visible",
    "focus-within",
    "fullscreen",
    "hover",
    "indeterminate",
    "invalid",
    "marker",
    "modal",
    "picture-in-picture",
    "placeholder",
    "placeholder-shown",
    "popover-open",
    "read-write",
    "selection",
    "target",
    "target-within",
    "user-invalid",
    "user-valid",
    "visited",
];
/// What the selectors of `scraper` know themselves.
const PLACES: &[&str] = &[
    "empty",
    "first-child",
    "first-of-type",
    "last-child",
    "last-of-type",
    "only-child",
    "only-of-type",
    "root",
];

/// One declaration. Its value is in lower case, without comments, strings
/// and escapes.
#[derive(Debug, Clone, PartialEq)]
pub struct Declared {
    pub name: String,
    pub value: String,
    pub important: bool,
}

struct Rule {
    selector: Selector,
    /// Of two that say different things about an element the one outside of
    /// a layer wins, or in the later one, then the heavier, then the later.
    layer: usize,
    weight: u32,
    place: usize,
    /// Whether it is certain that it applies.
    sure: bool,
    declared: Rc<Vec<Declared>>,
}

pub struct Sheet {
    rules: Vec<Rule>,
    /// The rules by what the last part of their selector names, so that few
    /// have to be tried on an element.
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_name: HashMap<String, Vec<usize>>,
    others: Vec<usize>,
    /// Names of the layers, in their order.
    layers: Vec<String>,
    /// Blocks so far, and selectors.
    places: usize,
    selectors: usize,
    tries: Cell<usize>,
    until: Instant,
}

/// Of rules outside of all layers.
const NO_LAYER: usize = usize::MAX;

impl Sheet {
    fn new(until: Instant) -> Sheet {
        Sheet {
            rules: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_name: HashMap::new(),
            others: Vec::new(),
            layers: Vec::new(),
            places: 0,
            selectors: 0,
            tries: Cell::new(0),
            until,
        }
    }

    /// The style sheets of a page; nothing when they are too large or tangled
    /// to read.
    pub fn of(page: &Html, until: Instant) -> Option<Sheet> {
        let mut sheet = Sheet::new(until);
        let styles = Selector::parse("style").ok()?;
        let mut length = 0;
        for style in page.select(&styles) {
            // Those in a template or a drawing are not the page's.
            let mut outer = style.ancestors().filter_map(ElementRef::wrap);
            if outer
                .any(|a| a.value().name() != "head" && super::SKIPPED.contains(&a.value().name()))
            {
                continue;
            }
            let css: String = style.text().collect();
            length += css.len();
            if length > MAX_SHEET {
                return None;
            }
            let of = |name| style.value().attr(name).unwrap_or_default();
            let kind = of("type").trim();
            if (kind.is_empty() || kind.eq_ignore_ascii_case("text/css"))
                && media_applies(&of("media").to_ascii_lowercase())
            {
                let mut reader = Reader::new(&mut sheet, Vec::new());
                // What is wrong in a sheet is skipped, as browsers do.
                for _ in StyleSheetParser::new(&mut Parser::new(&css), &mut reader) {}
            }
        }
        (sheet.selectors <= MAX_RULES && Instant::now() < until).then_some(sheet)
    }

    /// Whether there are rules of which it is not certain that they apply.
    pub fn has_unsure(&self) -> bool {
        self.rules.iter().any(|r| !r.sure)
    }

    /// What the sheets declare for an element, the heaviest last among those
    /// that are as important; nothing when finding out takes too long.
    pub fn about(&self, element: &ElementRef, only_sure: bool) -> Option<Vec<&Declared>> {
        let el = element.value();
        let classes = el.classes().filter_map(|c| self.by_class.get(c));
        let id = el.id().and_then(|id| self.by_id.get(id));
        let name = self.by_name.get(el.name());
        let mut found: Vec<&Rule> = Vec::new();
        for n in classes.chain(id).chain(name).flatten().chain(&self.others) {
            let tries = self.tries.get() + 1;
            self.tries.set(tries);
            // `:has()` looks at all that is inside an element.
            if tries > MAX_TRIES || (tries.is_multiple_of(32) && Instant::now() > self.until) {
                return None;
            }
            let rule = &self.rules[*n];
            if (rule.sure || !only_sure) && rule.selector.matches(element) {
                found.push(rule);
            }
        }
        found.sort_by_key(|r| (r.layer, r.weight, r.place));
        let mut all: Vec<&Declared> = Vec::new();
        for rule in &found {
            all.extend(rule.declared.iter().filter(|d| !d.important));
        }
        // Among important ones the first layer wins, and any layer over none.
        found.sort_by_key(|r| (usize::MAX - r.layer, r.weight, r.place));
        for rule in &found {
            all.extend(rule.declared.iter().filter(|d| d.important));
        }
        Some(all)
    }

    /// Too much to read all of it.
    fn give_up(&mut self) {
        self.selectors = MAX_RULES + 1;
    }

    fn add(&mut self, written: &str, block: &Block, declared: &Rc<Vec<Declared>>) {
        self.selectors += 1;
        if self.selectors > MAX_RULES || written.len() > MAX_VALUE {
            return self.give_up();
        }
        let mut sure = block.sure;
        let text = match rewritten(&mut Parser::new(written), &mut sure, 0) {
            Ok(Some(text)) => text,
            // Never the case, or wrong.
            Ok(None) => return,
            Err(TooDeep) => return self.give_up(),
        };
        let Ok(selector) = Selector::parse(&text) else {
            return;
        };
        // What was left out of it weighs all the same.
        let (weight, _) = weigh(&mut Parser::new(written));
        let (_, key) = weigh(&mut Parser::new(&text));
        let n = self.rules.len();
        match key {
            Key::Id(id) => self.by_id.entry(id).or_default().push(n),
            Key::Class(class) => self.by_class.entry(class).or_default().push(n),
            Key::Name(name) => self.by_name.entry(name).or_default().push(n),
            Key::Any => self.others.push(n),
        }
        self.rules.push(Rule {
            selector,
            layer: block.layer,
            weight,
            place: block.place,
            sure,
            declared: declared.clone(),
        });
    }

    /// The place of a layer among the others: they count in the order in
    /// which they are first named.
    fn layer(&mut self, name: &str) -> usize {
        let known = self
            .layers
            .iter()
            .position(|l| l == name && !name.is_empty());
        known.unwrap_or_else(|| {
            self.layers.push(name.to_string());
            self.layers.len() - 1
        })
    }
}

struct TooDeep;

/// A selector as `scraper` reads it: without what holds for every element,
/// and nothing when it holds for none while a message is read. `sure` turns
/// false where that can't be told.
fn rewritten(input: &mut Parser, sure: &mut bool, deep: usize) -> Result<Option<String>, TooDeep> {
    if deep > MAX_DEEP {
        return Err(TooDeep);
    }
    let mut out = String::new();
    // Whether something stands where an element is meant.
    let mut named = false;
    while let Ok(token) = input.next_including_whitespace_and_comments().cloned() {
        match token {
            Token::Comment(_) => {}
            Token::WhiteSpace(_) | Token::Delim('>' | '+' | '~') => {
                let at = token.to_css_string();
                if !named && !out.trim_end().is_empty() && !out.ends_with(['>', '+', '~', ' ']) {
                    out.push('*');
                }
                out.push_str(if at.trim().is_empty() { " " } else { &at });
                named = false;
            }
            Token::SquareBracketBlock => {
                let inside: Result<String, ParseError<()>> = input.parse_nested_block(|i| {
                    let start = i.position();
                    while i.next_including_whitespace_and_comments().is_ok() {}
                    Ok(i.slice_from(start).to_string())
                });
                out.push_str(&format!("[{}]", inside.unwrap_or_default()));
                named = true;
            }
            Token::Colon => {
                let mut next = input.next_including_whitespace_and_comments().cloned();
                if matches!(next, Ok(Token::Colon)) {
                    next = input.next_including_whitespace_and_comments().cloned();
                }
                match next {
                    Ok(Token::Ident(name)) => match &*name.to_ascii_lowercase() {
                        name if STATES.contains(&name) => return Ok(None),
                        name if PLACES.contains(&name) => {
                            out.push(':');
                            out.push_str(name);
                            named = true;
                        }
                        "link" | "any-link" => {
                            out.push_str("[href]");
                            named = true;
                        }
                        "defined" | "read-only" => {}
                        // The first line may be all there is; others are not
                        // known here.
                        _ => *sure = false,
                    },
                    Ok(Token::Function(name)) => {
                        let name = name.to_ascii_lowercase();
                        let inside: Result<Result<Option<String>, TooDeep>, ParseError<()>> =
                            input.parse_nested_block(|i| Ok(function(&name, i, sure, deep + 1)));
                        match inside {
                            Ok(Ok(Some(text))) => {
                                named |= !text.is_empty();
                                out.push_str(&text);
                            }
                            Ok(Ok(None)) => return Ok(None),
                            Ok(Err(e)) => return Err(e),
                            Err(_) => *sure = false,
                        }
                    }
                    _ => return Ok(None),
                }
            }
            token => {
                out.push_str(&token.to_css_string());
                named = true;
            }
        }
    }
    if !named {
        out.push('*');
    }
    Ok(Some(out))
}

/// A pseudo-class with something in brackets, as above.
fn function(
    name: &str,
    input: &mut Parser,
    sure: &mut bool,
    deep: usize,
) -> Result<Option<String>, TooDeep> {
    let start = input.position();
    while input.next_including_whitespace_and_comments().is_ok() {}
    let inside = input.slice_from(start);
    if name.starts_with("nth-") && !inside.contains("of") {
        return Ok(Some(format!(":{name}({inside})")));
    }
    let name = match name {
        "not" | "is" | "where" | "has" => name,
        "matches" | "-webkit-any" | "-moz-any" => "is",
        _ => {
            *sure = false;
            return Ok(Some(String::new()));
        }
    };
    let mut parts = Vec::new();
    for part in split(inside, ",") {
        parts.extend(rewritten(&mut Parser::new(part), sure, deep)?);
    }
    Ok(match (name, parts.is_empty()) {
        // Not what is never so.
        ("not", true) => Some(String::new()),
        (_, true) => None,
        _ => Some(format!(":{name}({})", parts.join(","))),
    })
}

/// What the last part of a selector names.
enum Key {
    Id(String),
    Class(String),
    Name(String),
    Any,
}

const ID: u32 = 1 << 20;
const CLASS: u32 = 1 << 10;

/// What a selector weighs: ids, then classes and the like, then elements.
fn weigh(input: &mut Parser) -> (u32, Key) {
    let (mut weight, mut key) = (0, Key::Any);
    while let Ok(token) = input.next_including_whitespace_and_comments().cloned() {
        match token {
            Token::WhiteSpace(_) | Token::Delim('>' | '+' | '~') => key = Key::Any,
            Token::Hash(id) | Token::IDHash(id) => {
                weight += ID;
                key = Key::Id(id.to_string());
            }
            Token::Delim('.') => {
                weight += CLASS;
                if let Ok(class) = input.expect_ident_cloned()
                    && !matches!(key, Key::Id(_))
                {
                    key = Key::Class(class.to_string());
                }
            }
            Token::Ident(name) => {
                weight += 1;
                key = Key::Name(name.to_ascii_lowercase());
            }
            Token::SquareBracketBlock => weight += CLASS,
            Token::Colon => match input.next_including_whitespace_and_comments().cloned() {
                Ok(Token::Colon) => {
                    weight += 1;
                    let _ = input.next();
                }
                Ok(Token::Function(name)) if name.eq_ignore_ascii_case("where") => {}
                Ok(Token::Function(name))
                    if ["is", "not", "has"].contains(&&*name.to_ascii_lowercase()) =>
                {
                    let inside: Result<Vec<u32>, ParseError<()>> = input
                        .parse_nested_block(|i| i.parse_comma_separated(|one| Ok(weigh(one).0)));
                    weight += inside.ok().and_then(|w| w.into_iter().max()).unwrap_or(0);
                }
                _ => weight += CLASS,
            },
            _ => {}
        }
    }
    (weight, key)
}

/// Where a block stands.
#[derive(Clone, Copy)]
struct Block {
    layer: usize,
    place: usize,
    sure: bool,
    deep: usize,
}

/// Reads the rules of a sheet or a block into it.
struct Reader<'s> {
    sheet: &'s mut Sheet,
    /// The selectors this block is for; none outside of all blocks.
    parents: Vec<String>,
    own: Vec<Declared>,
    block: Block,
}

impl Reader<'_> {
    fn new(sheet: &mut Sheet, parents: Vec<String>) -> Reader<'_> {
        Reader {
            sheet,
            parents,
            own: Vec::new(),
            block: Block {
                layer: NO_LAYER,
                place: 0,
                sure: true,
                deep: 0,
            },
        }
    }

    /// Reads a block for these selectors.
    fn block(&mut self, parents: Vec<String>, block: Block, input: &mut Parser) {
        if block.deep >= MAX_DEEP {
            self.sheet.give_up();
            while input.next().is_ok() {}
            return;
        }
        self.sheet.places += 1;
        // What stands in the block itself comes before what nests in it.
        let block = Block {
            place: self.sheet.places,
            deep: block.deep + 1,
            ..block
        };
        let mut inside = Reader {
            sheet: self.sheet,
            parents,
            own: Vec::new(),
            block,
        };
        for _ in RuleBodyParser::new(input, &mut inside) {}
        if !inside.own.is_empty() {
            let own = Rc::new(inside.own);
            for selector in &inside.parents {
                self.sheet.add(selector, &block, &own);
            }
        }
    }
}

type Wrong = ParseError<()>;

impl<'i> QualifiedRuleParser<'i> for Reader<'_> {
    type Prelude = Vec<String>;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Vec<String>, Wrong> {
        let own = input.parse_comma_separated(|one| {
            let start = one.position();
            while one.next_including_whitespace_and_comments().is_ok() {}
            Ok::<_, Wrong>(one.slice_from(start).trim().to_string())
        })?;
        // Several of them count as one, as heavy as the heaviest.
        let parent = match self.parents.as_slice() {
            [] => return Ok(own),
            [one] => one.clone(),
            all => format!(":is({})", all.join(",")),
        };
        let mut all = Vec::new();
        for one in own {
            // `&.big` in `.a` is `.a.big`, and `.big` there `.a .big`.
            all.push(match one.strip_prefix('&') {
                Some(rest) if !rest.contains('&') => format!("{parent}{rest}"),
                _ if one.contains('&') => one.replace('&', &format!(":is({parent})")),
                _ => format!("{parent} {one}"),
            });
            if all.last().is_some_and(|s| s.len() > MAX_VALUE) {
                self.sheet.give_up();
                return Err(ParseError::unexpected_token());
            }
        }
        Ok(all)
    }

    fn parse_block(
        &mut self,
        selectors: Vec<String>,
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), Wrong> {
        self.block(selectors, self.block, input);
        Ok(())
    }
}

/// What stands before the block of an at-rule.
enum At {
    /// The block counts, for certain or not.
    Counts(bool),
    Layer(String),
    Not,
}

impl<'i> AtRuleParser<'i> for Reader<'_> {
    type Prelude = At;
    type AtRule = ();
    type Error = ();

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> Result<At, Wrong> {
        let mut query = String::new();
        plain(input, &mut query, 0)?;
        Ok(match name.to_ascii_lowercase().as_str() {
            "media" if media_applies(&query) => At::Counts(true),
            "supports" => At::Counts(false),
            "layer" => At::Layer(query.trim().to_string()),
            // Envelope leaves the others out when it shows a message.
            _ => At::Not,
        })
    }

    fn rule_without_block(&mut self, at: At, _: &ParserState) -> Result<(), ()> {
        if let At::Layer(names) = at {
            for name in names.split(',') {
                self.sheet.layer(name.trim());
            }
        }
        Ok(())
    }

    fn parse_block(
        &mut self,
        at: At,
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), Wrong> {
        let mut block = self.block;
        match at {
            At::Counts(sure) => block.sure &= sure,
            At::Layer(name) => block.layer = self.sheet.layer(&name),
            At::Not => {
                while input.next().is_ok() {}
                return Ok(());
            }
        }
        self.block(self.parents.clone(), block, input);
        Ok(())
    }
}

impl<'i> DeclarationParser<'i> for Reader<'_> {
    type Declaration = ();
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _: &ParserState,
    ) -> Result<(), Wrong> {
        let mut value = String::new();
        // `a:hover { … }` is no declaration: it fails here and is read as a rule.
        plain(input, &mut value, 0)?;
        self.own.extend(declared(&name, &value));
        Ok(())
    }
}

impl<'i> RuleBodyItemParser<'i, (), ()> for Reader<'_> {
    fn parse_declarations(&self) -> bool {
        !self.parents.is_empty()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

fn declared(name: &str, value: &str) -> Option<Declared> {
    let name = if name.starts_with("--") {
        name.to_string()
    } else {
        let name = name.to_ascii_lowercase();
        let side = LOGICAL.iter().find(|l| l.0 == name);
        side.map_or(name, |l| l.1.to_string())
    };
    if !name.starts_with("--") && !MATTERS.contains(&name.as_str()) {
        return None;
    }
    let (value, important) = match value.rsplit_once('!') {
        Some((value, mark)) if mark.trim() == "important" => (value, true),
        _ => (value, false),
    };
    Some(Declared {
        name,
        value: value.trim().to_string(),
        important,
    })
}

/// The declarations of a `style` attribute.
pub fn declarations(style: &str) -> Vec<Declared> {
    let mut sheet = Sheet::new(Instant::now());
    // A parent of any kind says that this is the inside of a block.
    let mut reader = Reader::new(&mut sheet, vec![String::new()]);
    for _ in RuleBodyParser::new(&mut Parser::new(style), &mut reader) {}
    reader.own
}

/// Writes a value down as one text that always looks the same.
fn plain(input: &mut Parser, out: &mut String, deep: usize) -> Result<(), Wrong> {
    while let Ok(token) = input.next_including_whitespace_and_comments().cloned() {
        if deep > MAX_DEEP || out.len() > MAX_VALUE {
            out.clear();
            out.push_str(UNCLEAR);
            while input.next().is_ok() {}
            return Ok(());
        }
        let ends = match &token {
            Token::WhiteSpace(_) | Token::Comment(_) => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
                continue;
            }
            Token::Function(name) => {
                out.push_str(&name.to_ascii_lowercase());
                out.push('(');
                ")"
            }
            Token::ParenthesisBlock => {
                out.push('(');
                ")"
            }
            Token::SquareBracketBlock => {
                out.push('[');
                "]"
            }
            Token::CurlyBracketBlock
            | Token::BadString(_)
            | Token::CloseParenthesis
            | Token::CloseSquareBracket
            | Token::CloseCurlyBracket => return Err(ParseError::unexpected_token()),
            Token::QuotedString(_) => {
                out.push_str("\"\"");
                continue;
            }
            Token::UnquotedUrl(_) | Token::BadUrl(_) => {
                out.push_str("url()");
                continue;
            }
            Token::Ident(name) if name.starts_with("--") => {
                out.push_str(name);
                continue;
            }
            // A comma, a slash: with or without spaces it is the same.
            Token::Comma | Token::Delim('/' | '*') => {
                out.truncate(out.trim_end().len());
                out.push_str(&token.to_css_string());
                while input
                    .try_parse(|i| i.expect_whitespace().map(|_| ()))
                    .is_ok()
                {}
                continue;
            }
            token => {
                out.push_str(&token.to_css_string().to_ascii_lowercase());
                continue;
            }
        };
        input.parse_nested_block(|inside| plain(inside, out, deep + 1))?;
        out.truncate(out.trim_end().len());
        out.push_str(ends);
    }
    Ok(())
}

/// Where the bracket that `text` is inside of closes, or its end.
pub fn closes(text: &str) -> usize {
    let mut depth = 0_usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth == 0 => return i,
            ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    text.len()
}

/// The functions a value consists of, with what they are given; nothing when
/// it is something else. `none` is no functions at all.
pub fn functions(value: &str) -> Option<Vec<(&str, Vec<&str>)>> {
    let mut out = Vec::new();
    let mut rest = value.trim();
    if matches!(
        rest,
        "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer"
    ) {
        return Some(out);
    }
    while !rest.is_empty() {
        let (name, inside) = rest.split_once('(')?;
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return None;
        }
        let end = closes(inside);
        out.push((name, split(&inside[..end], ",")));
        rest = inside.get(end + 1..).unwrap_or_default().trim_start();
    }
    Some(out)
}

/// Splits where `at` stands outside brackets.
pub fn split<'t>(text: &'t str, at: &str) -> Vec<&'t str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0_i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && i >= start && text[i..].starts_with(at) {
            out.push(text[start..i].trim());
            start = i + at.len();
        }
    }
    out.push(text[start..].trim());
    out
}

/// Whether a media query holds on a computer's screen in a light theme: rules
/// for phones and printers hide things too, just not from this person.
fn media_applies(query: &str) -> bool {
    split(query, ",").into_iter().any(holds)
}

fn holds(query: &str) -> bool {
    let query = query.trim();
    if let Some(rest) = query.strip_prefix("not ") {
        return !holds(rest);
    }
    let any = split(query, " or ");
    if any.len() > 1 {
        return any.into_iter().any(holds);
    }
    let all = split(query, " and ");
    if all.len() > 1 {
        return all.into_iter().all(holds);
    }
    match query.strip_prefix('(').and_then(|q| q.strip_suffix(')')) {
        Some(inside) if inside.contains('(') || inside.trim().starts_with("not ") => holds(inside),
        Some(feature) => screen_has(feature),
        None => matches!(
            query.trim_start_matches("only ").trim(),
            "" | "all" | "screen"
        ),
    }
}

/// Whether the screen has a feature: `min-width: 600px`, `width >= 600px`,
/// `400px <= width < 900px`, `hover`, `orientation: landscape`.
fn screen_has(feature: &str) -> bool {
    const NUMBERS: &[(&str, f32)] = &[
        ("width", 1000.0),
        ("height", 800.0),
        ("device-width", 1000.0),
        ("device-height", 800.0),
        ("resolution", 1.0),
        ("device-pixel-ratio", 1.0),
        ("aspect-ratio", 1.25),
        ("device-aspect-ratio", 1.25),
        ("color", 8.0),
        ("color-index", 0.0),
        ("monochrome", 0.0),
        ("grid", 0.0),
    ];
    const WORDS: &[(&str, &str)] = &[
        ("orientation", "landscape"),
        ("hover", "hover"),
        ("any-hover", "hover"),
        ("pointer", "fine"),
        ("any-pointer", "fine"),
        ("prefers-color-scheme", "light"),
        ("prefers-reduced-motion", "no-preference"),
        ("prefers-reduced-transparency", "no-preference"),
        ("prefers-contrast", "no-preference"),
        ("forced-colors", "none"),
        ("inverted-colors", "none"),
        ("display-mode", "browser"),
        ("update", "fast"),
        ("scripting", "none"),
        ("color-gamut", "srgb"),
        ("dynamic-range", "standard"),
        ("overflow-block", "scroll"),
        ("overflow-inline", "scroll"),
    ];
    let known = |name: &str| {
        let name = name.trim().trim_start_matches("-webkit-");
        NUMBERS.iter().find(|n| n.0 == name).map(|n| n.1)
    };
    let number = |text: &str| -> Option<f32> {
        let text = text.trim();
        if let Some((a, b)) = text.split_once('/') {
            let part = |t: &str| t.trim().parse::<f32>().ok();
            return Some(part(a)? / part(b)?);
        }
        let of = |unit: &str, factor: f32| {
            let n = text.strip_suffix(unit)?.trim().parse::<f32>().ok()?;
            Some(n * factor)
        };
        of("dppx", 1.0)
            .or_else(|| of("dpi", 1.0 / 96.0))
            .or_else(|| of("dpcm", 2.54 / 96.0))
            .or_else(|| of("x", 1.0).filter(|_| !text.ends_with("px")))
            .or_else(|| super::look::length(text))
    };
    if let Some((name, value)) = feature.split_once(':') {
        let name = name.trim().trim_start_matches("-webkit-");
        if let Some((_, is)) = WORDS.iter().find(|w| w.0 == name) {
            return value.trim() == *is;
        }
        let (bound, name) = match name.split_at_checked(4) {
            Some((bound @ ("min-" | "max-"), name)) => (bound, name),
            _ => ("", name),
        };
        return match (known(name), number(value)) {
            (Some(has), Some(value)) => match bound {
                "min-" => has >= value,
                "max-" => has <= value,
                _ => (has - value).abs() < 0.01,
            },
            _ => false,
        };
    }
    // A chain of comparisons, each of which has to hold.
    let mut terms = vec![String::new()];
    let mut signs: Vec<String> = Vec::new();
    for c in feature.chars() {
        let last = terms.len() - 1;
        match c {
            '<' | '>' | '=' if terms[last].is_empty() && !signs.is_empty() => {
                signs[last - 1].push(c);
            }
            '<' | '>' | '=' => {
                signs.push(c.to_string());
                terms.push(String::new());
            }
            c => terms[last].push(c),
        }
    }
    if signs.is_empty() {
        let name = feature.trim();
        return known(name).is_some_and(|n| n != 0.0)
            || WORDS.iter().any(|w| w.0 == name && w.1 != "none");
    }
    let value = |t: &String| known(t).or_else(|| number(t));
    signs.iter().zip(terms.windows(2)).all(|(sign, pair)| {
        let (Some(a), Some(b)) = (value(&pair[0]), value(&pair[1])) else {
            return false;
        };
        match sign.as_str() {
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            ">=" => a >= b,
            "=" => (a - b).abs() < 0.01,
            _ => false,
        }
    })
}
