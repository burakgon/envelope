//! Whether text shows: what style sheets, `style` attributes and the
//! attributes of old do to hide it, put together as a browser does. Where a
//! value is not understood here, the text counts as hidden if nobody who
//! wants to be read would write it that way, and as shown if they might.

use std::collections::BTreeMap;
use std::rc::Rc;

use scraper::ElementRef;
use scraper::node::Element;

use super::css::{self, Declared, Sheet};

/// Text smaller than this can't be read.
const SMALLEST: f32 = 4.0;
/// Nor can text that is this faint.
const FAINT: f32 = 0.05;
/// Variables one element declares at most: each may stand for many others.
const MAX_NAMES: usize = 1000;

/// How text inside an element looks, as far as hiding it goes. When a style
/// sheet has rules of which it can't be told here whether they apply, text
/// has to show with them and without.
#[derive(Debug, Clone)]
pub struct Look {
    all: State,
    sure: Option<State>,
}

impl Look {
    /// Of a page before its first element.
    pub fn of(sheet: &Sheet) -> Look {
        Look {
            all: State::default(),
            sure: sheet.has_unsure().then(State::default),
        }
    }

    fn both(&self) -> impl Iterator<Item = &State> {
        std::iter::once(&self.all).chain(&self.sure)
    }

    pub fn shows(&self) -> bool {
        self.both().all(State::shows)
    }

    /// Whether people may well not see it though it counts as shown.
    pub fn is_doubtful(&self) -> bool {
        self.both().any(State::is_doubtful)
    }

    /// The look inside an element; nothing when the style sheets take too
    /// long to go through.
    pub fn inside(&self, element: &ElementRef, sheet: &Sheet) -> Option<Look> {
        // Nothing in there can be seen, whatever it says of itself.
        if self.both().any(|s| s.gone) {
            return Some(self.clone());
        }
        let el = element.value();
        Some(Look {
            all: self.all.inside(el, sheet.about(element, false)?),
            sure: match &self.sure {
                Some(state) => Some(state.inside(el, sheet.about(element, true)?)),
                None => None,
            },
        })
    }
}

/// A colour, each part from 0 to 1, and how much it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Colour {
    rgb: [f32; 3],
    alpha: f32,
}

const BLACK: Colour = Colour {
    rgb: [0.0; 3],
    alpha: 1.0,
};
const WHITE: Colour = Colour {
    rgb: [1.0; 3],
    alpha: 1.0,
};
const CLEAR: Colour = Colour {
    rgb: [0.0; 3],
    alpha: 0.0,
};

impl Colour {
    fn over(self, back: Colour) -> Colour {
        let mut rgb = back.rgb;
        for (b, c) in rgb.iter_mut().zip(self.rgb) {
            *b = c * self.alpha + *b * (1.0 - self.alpha);
        }
        Colour { rgb, alpha: 1.0 }
    }

    /// How light it is to the eye.
    fn light(self) -> f32 {
        let part = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b] = self.rgb.map(part);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Whether nobody can tell the two apart in letters: next to no contrast,
    /// and no other hue either.
    fn is_like(self, other: Colour) -> bool {
        let (a, b) = (self.light(), other.light());
        let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        let mut parts = self.rgb.iter().zip(other.rgb);
        contrast < 1.2 && !parts.any(|(a, b)| (a - b).abs() > 0.2)
    }
}

#[derive(Debug, Clone)]
struct State {
    /// Out of sight with all that is in it.
    gone: bool,
    /// `visibility`, which something inside can take back.
    unseen: bool,
    size: f32,
    /// How much smaller or larger all of it is drawn.
    zoom: f32,
    opacity: f32,
    /// Lines of no height, and whether what does not fit is cut off.
    flat: bool,
    cut: bool,
    /// `None` is a colour not known here.
    colour: Option<Colour>,
    /// Letters are filled with this instead of their colour.
    fill: Option<Option<Colour>>,
    /// The colour behind the text, and whether there is something in front of
    /// it that is not known here, such as a picture.
    back: Colour,
    pictured: bool,
    /// Something is done to it that hides text in some cases.
    odd: bool,
    /// `--names` and what they stand for.
    names: Rc<BTreeMap<String, String>>,
}

impl Default for State {
    fn default() -> State {
        State {
            gone: false,
            unseen: false,
            size: 16.0,
            zoom: 1.0,
            opacity: 1.0,
            flat: false,
            cut: false,
            colour: Some(BLACK),
            fill: None,
            back: WHITE,
            pictured: false,
            odd: false,
            names: Rc::default(),
        }
    }
}

/// What a value says once its variables are filled in.
enum Value {
    Is(String),
    /// A variable that stands for nothing: the declaration counts as `unset`.
    Unset,
    /// It can't be told here, and nobody who wants to be read writes it.
    Unclear,
}

/// The declarations for one element, the heaviest last.
type Values<'d> = [(&'d str, String)];

/// The last value of a property that is a value of it: browsers pass over
/// the others.
fn last<'v, T>(
    values: &'v Values<'_>,
    name: &str,
    read: impl Fn(&'v str) -> Option<T>,
) -> Option<T> {
    let mut all = values.iter().rev().filter(|(n, _)| *n == name);
    all.find_map(|(_, v)| read(v))
}

impl State {
    /// What the letters are drawn with, where that is known.
    fn letters(&self) -> Option<Colour> {
        let mut letters = self.fill.unwrap_or(self.colour)?;
        letters.alpha *= self.opacity;
        Some(letters)
    }

    fn blends(&self) -> bool {
        self.letters()
            .is_some_and(|c| c.over(self.back).is_like(self.back))
    }

    fn shows(&self) -> bool {
        !self.gone
            && !self.unseen
            && !(self.flat && self.cut)
            && self.size * self.zoom >= SMALLEST
            && self.opacity > FAINT
            && self.letters().is_none_or(|c| c.alpha > FAINT)
            && (self.pictured || !self.blends())
    }

    fn is_doubtful(&self) -> bool {
        self.odd || (self.pictured && self.blends())
    }

    /// The look inside an element, `sheets` being what the style sheets
    /// declare for it.
    fn inside(&self, el: &Element, sheets: Vec<&Declared>) -> State {
        let mut look = self.clone();
        let own = el.attr("style").map(css::declarations).unwrap_or_default();
        let mut all: Vec<&Declared> = Vec::with_capacity(sheets.len() + own.len());
        for important in [false, true] {
            let these = |d: &&Declared| d.important == important;
            all.extend(sheets.iter().copied().filter(these));
            all.extend(own.iter().filter(these));
        }
        // `all: unset` takes back whatever came before it.
        if let Some(at) = all.iter().rposition(|d| d.name == "all") {
            all.drain(..at);
        }
        look.name(&all);
        let mut values: Vec<(&str, String)> = Vec::with_capacity(all.len());
        for d in all.iter().filter(|d| !d.name.starts_with("--")) {
            match look.resolve(&d.value) {
                Value::Is(value) => values.push((&d.name, value)),
                Value::Unset => values.push((&d.name, "unset".into())),
                Value::Unclear => look.gone = true,
            }
        }
        look.paint(el, &values, self);
        look.write(&values);
        look.place(el, &values);
        look
    }

    /// Takes in the variables an element declares.
    fn name(&mut self, all: &[&Declared]) {
        let own: Vec<&&Declared> = all.iter().filter(|d| d.name.starts_with("--")).collect();
        if own.is_empty() {
            return;
        }
        if own.len() > MAX_NAMES {
            self.gone = true;
            return;
        }
        for d in &own {
            let names = Rc::make_mut(&mut self.names);
            match d.value.as_str() {
                "initial" => {
                    names.remove(&d.name);
                }
                "inherit" | "unset" | "revert" | "revert-layer" => {}
                value => {
                    names.insert(d.name.clone(), value.to_string());
                }
            }
        }
        // Their own variables are filled in here, not where they are used.
        for d in own {
            let Some(value) = self.names.get(&d.name).filter(|v| v.contains("var(")) else {
                continue;
            };
            let value = self.resolve(value);
            let names = Rc::make_mut(&mut self.names);
            match value {
                Value::Is(value) => names.insert(d.name.clone(), value),
                Value::Unset => names.remove(&d.name),
                Value::Unclear => names.insert(d.name.clone(), css::UNCLEAR.into()),
            };
        }
    }

    /// A value with its `var(--name, other)` filled in.
    fn resolve(&self, value: &str) -> Value {
        let mut value = value.to_string();
        for _ in 0..100 {
            let Some((at, inside)) = ["var(", "env("]
                .iter()
                .filter_map(|f| value.rfind(f))
                .max()
                .map(|at| (at, at + 4))
            else {
                break;
            };
            let end = css::closes(&value[inside..]);
            let (name, other) = match value[inside..inside + end].split_once(',') {
                Some((name, other)) => (name.trim(), Some(other)),
                None => (value[inside..inside + end].trim(), None),
            };
            let is = match self.names.get(name) {
                Some(is) => is.as_str(),
                None if name.starts_with("safe-area-inset") => "0px",
                None => match other {
                    Some(other) => other.trim(),
                    None => return Value::Unset,
                },
            };
            let after = value.get(inside + end + 1..).unwrap_or_default();
            value = format!("{}{is}{after}", &value[..at]);
            if value.len() > css::MAX_VALUE {
                return Value::Unclear;
            }
        }
        // Values from elsewhere, or by conditions.
        let unclear = ["var(", "env(", css::UNCLEAR, "if(", "random", "inherit("];
        if unclear.iter().any(|f| value.contains(f)) {
            return Value::Unclear;
        }
        Value::Is(value.trim().to_string())
    }

    /// The colours of an element.
    fn paint(&mut self, el: &Element, values: &Values, outside: &State) {
        // Attributes weigh less than any style sheet.
        let mut plain = el.attr("bgcolor").and_then(of_old).unwrap_or(CLEAR);
        let mut picture = match el.attr("background") {
            Some(from) if !from.trim().is_empty() => Picture::Unknown,
            _ => Picture::None,
        };
        let written = match el.name() {
            "font" => el.attr("color"),
            "body" => el.attr("text"),
            _ => None,
        };
        if let Some(c) = written.and_then(of_old) {
            self.colour = Some(c);
        }
        // Blue, or what the message has for its links.
        if el.name() == "a" && el.attr("href").is_some() {
            self.colour = None;
        }
        let mut cut_out = false;
        for (name, value) in values {
            let value = value.as_str();
            match *name {
                "all" => {
                    (plain, picture) = (CLEAR, Picture::None);
                    self.colour = if value == "initial" {
                        Some(BLACK)
                    } else {
                        outside.colour
                    };
                }
                "color" => match value {
                    "inherit" | "unset" | "currentcolor" => self.colour = outside.colour,
                    "initial" => self.colour = Some(BLACK),
                    value => {
                        if let Some(c) = colour(value) {
                            self.colour = Some(c);
                        } else if is_colour(value) {
                            self.colour = None;
                        }
                    }
                },
                "-webkit-text-fill-color" => match value {
                    "inherit" | "unset" => self.fill = outside.fill,
                    "currentcolor" | "initial" => self.fill = None,
                    value => {
                        if let Some(c) = colour(value) {
                            self.fill = Some(Some(c));
                        } else if is_colour(value) {
                            self.fill = Some(None);
                        }
                    }
                },
                "background" => {
                    if let Some(is) = background(value) {
                        (plain, picture) = is;
                        cut_out = value.split([' ', ',']).any(|p| p == "text");
                    }
                }
                "background-color" => {
                    if let Some(c) = colour(value) {
                        plain = c;
                    } else if is_colour(value) || value == "inherit" {
                        plain = CLEAR;
                        picture = Picture::Unknown;
                    } else if WIDE.contains(&value) {
                        plain = CLEAR;
                    }
                }
                "background-image" => {
                    if WIDE.contains(&value) {
                        picture = Picture::None;
                    } else if let Some(p) = Picture::of(value) {
                        picture = p;
                    }
                }
                "background-clip" | "-webkit-background-clip" => {
                    cut_out = value.split([' ', ',']).any(|p| p == "text");
                }
                _ => {}
            }
        }
        let mut back = plain.over(self.back);
        let mut pictured = self.pictured && plain.alpha < 0.99;
        match picture {
            Picture::None => {}
            Picture::Plain(c) => {
                back = c.over(back);
                pictured &= c.alpha < 0.99;
            }
            Picture::Unknown => pictured = true,
        }
        if cut_out {
            // The background shows through the letters, and only there.
            if self.letters().is_some_and(|c| c.alpha <= FAINT) {
                self.fill = Some((!pictured).then_some(back));
            }
        } else {
            (self.back, self.pictured) = (back, pictured);
        }
    }

    /// The size of its letters and the height of its lines.
    fn write(&mut self, values: &Values) {
        let outer = self.size;
        let flat = |v: &str| match v {
            "normal" | "initial" => Some(false),
            v if v.ends_with('%') || number(v).is_some() => share(v).map(|n| n < 0.1),
            v => length(v).map(|px| px <= 2.0),
        };
        for (name, value) in values {
            match *name {
                "all" if value == "initial" => (self.size, self.flat) = (16.0, false),
                "font-size" => self.size = size(value, outer).unwrap_or(self.size),
                "line-height" => self.flat = flat(value).unwrap_or(self.flat),
                // `italic 700 12px/1.5 Arial`, or `0/0 a`.
                "font" => {
                    let value = value.replace(" /", "/").replace("/ ", "/");
                    for word in css::split(&value, " ") {
                        let parts = css::split(word, "/");
                        // A bare number is a weight, unless it is none at all.
                        if number(parts[0]).is_some_and(|n| n != 0.0) {
                            continue;
                        }
                        if let Some(s) = size(parts[0], outer) {
                            self.size = s;
                            self.flat = parts.get(1).and_then(|l| flat(l)).unwrap_or(false);
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Where an element is, how large, and whether at all.
    fn place(&mut self, el: &Element, values: &Values) {
        // Closed unless a style sheet opens it.
        let closed = el.attr("hidden").is_some()
            || el.attr("popover").is_some()
            || (el.name() == "dialog" && el.attr("open").is_none());
        let display = last(values, "display", |v| match v {
            "none" | "table-column" | "table-column-group" => Some(true),
            "revert" | "revert-layer" => Some(closed),
            v => v
                .split(' ')
                .all(|w| DISPLAYS.contains(&w) || WIDE.contains(&w))
                .then_some(false),
        });
        self.gone |= display.unwrap_or(closed);
        let outside = self.unseen;
        self.unseen = last(values, "visibility", |v| match v {
            "hidden" | "collapse" => Some(true),
            "visible" | "initial" | "revert" => Some(false),
            v => WIDE.contains(&v).then_some(outside),
        })
        .unwrap_or(outside);
        if last(values, "content-visibility", |v| match v {
            "hidden" => Some(true),
            "visible" | "auto" => Some(false),
            v => WIDE.contains(&v).then_some(false),
        }) == Some(true)
        {
            self.gone = true;
        }
        self.cut |= ["overflow", "overflow-x", "overflow-y"].iter().any(|p| {
            let cuts = |v: &str| {
                let mut words = v.split(' ');
                let known = ["visible", "hidden", "clip", "scroll", "auto"];
                if WIDE.contains(&v) {
                    Some(false)
                } else if words.clone().all(|w| known.contains(&w)) {
                    Some(words.any(|w| w == "hidden" || w == "clip"))
                } else {
                    None
                }
            };
            last(values, p, cuts) == Some(true)
        });
        self.gone |= is_squeezed(el, values, self.cut) || is_away(values) || is_clipped(values);

        let opacity = |v: &str| match v {
            "inherit" => Some(self.opacity),
            v if WIDE.contains(&v) => Some(1.0),
            v => share(v),
        };
        let opacity = last(values, "opacity", opacity).unwrap_or(1.0);
        self.opacity *= opacity.clamp(0.0, 1.0);
        for (name, inside) in last(values, "filter", css::functions).unwrap_or_default() {
            match (name, inside.first().and_then(|v| share(v))) {
                ("opacity", Some(o)) => self.opacity *= o.clamp(0.0, 1.0),
                ("blur" | "brightness" | "contrast" | "invert", _) => self.odd = true,
                _ => {}
            }
        }
        let zoom = last(values, "zoom", share).filter(|z| *z > 0.0);
        self.zoom *= zoom.unwrap_or(1.0);
        let scale = last(values, "scale", |v| {
            let all: Option<Vec<f32>> = v.split(' ').map(share).collect();
            all.map(|all| all.iter().take(2).map(|s| s.abs()).fold(1.0, f32::min))
        });
        self.zoom *= scale.unwrap_or(1.0);
        for (name, inside) in last(values, "transform", css::functions).unwrap_or_default() {
            let numbers: Vec<f32> = inside.iter().filter_map(|v| share(v)).collect();
            let seen = match (name, numbers.as_slice()) {
                ("scale" | "scalex" | "scaley", all) => {
                    all.iter().map(|s| s.abs()).fold(1.0, f32::min)
                }
                ("scale3d", [x, y, ..]) => x.abs().min(y.abs()),
                ("matrix", [a, b, c, d, ..]) => a.hypot(*b).min(c.hypot(*d)),
                ("matrix3d", _) => {
                    self.odd = true;
                    1.0
                }
                // Seen from the side it is a line.
                ("rotatex" | "rotatey", _) => {
                    let turns = inside.first().and_then(|v| turns(v)).unwrap_or(0.0);
                    (turns * std::f32::consts::TAU).cos().abs()
                }
                _ => 1.0,
            };
            self.zoom *= seen.min(1.0);
        }
        self.odd |= ODD
            .iter()
            .any(|p| last(values, p, |v| Some(v != "none" && !WIDE.contains(&v))) == Some(true));
    }
}

/// Values every property takes; what `inherit` means depends on it.
const WIDE: &[&str] = &["initial", "inherit", "unset", "revert", "revert-layer"];
const DISPLAYS: &[&str] = &[
    "-webkit-box",
    "-webkit-flex",
    "-webkit-inline-box",
    "-webkit-inline-flex",
    "block",
    "contents",
    "flex",
    "flow",
    "flow-root",
    "grid",
    "inline",
    "inline-block",
    "inline-flex",
    "inline-grid",
    "inline-table",
    "list-item",
    "math",
    "ruby",
    "ruby-text",
    "table",
    "table-caption",
    "table-cell",
    "table-footer-group",
    "table-header-group",
    "table-row",
    "table-row-group",
];
/// What can hide text, though it need not.
const ODD: &[&str] = &[
    "-webkit-mask",
    "-webkit-mask-image",
    "animation",
    "animation-name",
    "mask",
    "mask-image",
    "mix-blend-mode",
    "offset-path",
    "rotate",
];

/// What a background is besides its colour.
#[derive(Debug, Clone, Copy)]
enum Picture {
    None,
    /// A gradient from a colour to itself.
    Plain(Colour),
    Unknown,
}

impl Picture {
    fn of(value: &str) -> Option<Picture> {
        let is = |p: &str| value.starts_with(p) || value.starts_with(&format!("-webkit-{p}"));
        if value == "none" {
            return Some(Picture::None);
        }
        if [
            "url(",
            "image-set(",
            "image(",
            "cross-fade(",
            "element(",
            "paint(",
        ]
        .iter()
        .any(|p| is(p))
        {
            return Some(Picture::Unknown);
        }
        let (_, inside) = value.split_once("gradient(")?;
        let stops: Vec<Option<Colour>> = css::split(&inside[..css::closes(inside)], ",")
            .into_iter()
            .flat_map(|stop| css::split(stop, " "))
            .filter(|word| is_colour(word))
            .map(colour)
            .collect();
        Some(match stops.as_slice() {
            [Some(first), more @ ..]
                if more.iter().all(|c| {
                    c.is_some_and(|c| c.is_like(*first) && (c.alpha - first.alpha).abs() < 0.1)
                }) =>
            {
                Picture::Plain(*first)
            }
            _ => Picture::Unknown,
        })
    }
}

/// A whole `background`; nothing when a browser would pass over it.
fn background(value: &str) -> Option<(Colour, Picture)> {
    const WORDS: &[&str] = &[
        "border-area",
        "border-box",
        "bottom",
        "center",
        "contain",
        "content-box",
        "cover",
        "fixed",
        "left",
        "local",
        "no-repeat",
        "padding-box",
        "repeat",
        "repeat-x",
        "repeat-y",
        "right",
        "round",
        "scroll",
        "space",
        "text",
        "top",
    ];
    if WIDE.contains(&value) {
        return Some((CLEAR, Picture::None));
    }
    let (mut plain, mut picture) = (CLEAR, Picture::None);
    let words = css::split(value, ",")
        .into_iter()
        .flat_map(|layer| css::split(layer, " "))
        .flat_map(|word| css::split(word, "/"));
    for word in words.filter(|w| !w.is_empty()) {
        if let Some(c) = colour(word) {
            plain = c;
        } else if let Some(p) = Picture::of(word) {
            // Of several pictures the first is in front.
            if matches!(picture, Picture::None) {
                picture = p;
            }
        } else if is_colour(word) {
            picture = Picture::Unknown;
        } else if !WORDS.contains(&word) && measure(word).is_none() {
            return None;
        }
    }
    Some((plain, picture))
}

/// A length as `length` has it, or NaN for a word such as `auto`, which is
/// neither small nor large.
fn measure(value: &str) -> Option<f32> {
    const WORDS: &[&str] = &["auto", "none", "fit-content", "max-content", "min-content"];
    if WORDS.contains(&value) || WIDE.contains(&value) || value.starts_with("fit-content(") {
        return Some(f32::NAN);
    }
    length(value)
}

/// Whether nothing is left of an element's box, with the rest cut off.
fn is_squeezed(el: &Element, values: &Values, cut: bool) -> bool {
    let size = |name: &str| last(values, name, measure).filter(|v| v.is_nan() || *v >= 0.0);
    let small = |name: &str| size(name).is_some_and(|v| v <= 2.0);
    let large = |name: &str| size(name).is_some_and(|v| v > 2.0);
    // Cells take the width the table has for them.
    let cell = matches!(el.name(), "td" | "th") && large("width");
    cut && (((small("height") || small("max-height")) && !large("min-height"))
        || ((small("width") || (small("max-width") && !cell)) && !large("min-width")))
}

/// Whether an element is put far off the page.
fn is_away(values: &Values) -> bool {
    let far = |v: f32| v.abs() >= 500.0;
    let off = |v: f32| v <= -500.0 || v >= 5000.0;
    let at = |name: &str| last(values, name, measure);
    let any = |name: &str, is: &dyn Fn(f32) -> bool| {
        let all =
            |v: &str| -> Option<Vec<f32>> { css::split(v, " ").into_iter().map(measure).collect() };
        last(values, name, all).is_some_and(|all| all.into_iter().any(is))
    };
    let placed = last(values, "position", |v| match v {
        "absolute" | "fixed" | "relative" | "sticky" => Some(true),
        "static" => Some(false),
        v => WIDE.contains(&v).then_some(false),
    });
    if placed == Some(true)
        && (["left", "right", "top", "bottom"]
            .iter()
            .any(|p| at(p).is_some_and(off))
            || any("inset", &off))
    {
        return true;
    }
    let moved = last(values, "transform", css::functions).unwrap_or_default();
    ["margin-left", "margin-top"]
        .iter()
        .any(|p| at(p).is_some_and(|v| v <= -500.0))
        || at("text-indent").is_some_and(far)
        || any("margin", &|v| v <= -500.0)
        || any("translate", &far)
        || moved.into_iter().any(|(name, inside)| {
            name.starts_with("translate") && inside.into_iter().filter_map(length).any(far)
        })
}

/// Whether an element is cut to a shape without an inside.
fn is_clipped(values: &Values) -> bool {
    // From top, right, bottom and left as it stands in `rect()`.
    let empty = |sides: &[f32]| match sides {
        [top, right, bottom, left] => bottom - top <= 1.0 || right - left <= 1.0,
        _ => false,
    };
    let read = |inside: &[&str]| -> Vec<f32> {
        let words = inside.iter().flat_map(|part| css::split(part, " "));
        words.filter_map(measure).collect()
    };
    let shape = |v: &str| -> Option<bool> {
        if v == "none" || WIDE.contains(&v) {
            return Some(false);
        }
        let all = css::functions(v)?;
        let Some((name, inside)) = all.first() else {
            // One of the boxes, such as `border-box`.
            return Some(false);
        };
        let is = read(inside);
        Some(match *name {
            "rect" => empty(&is),
            "xywh" => is.get(2..4).is_some_and(|s| s.iter().any(|v| *v <= 1.0)),
            "circle" | "ellipse" => {
                // Without a size it is as large as fits.
                let own = inside.first().is_some_and(|i| !i.starts_with("at "));
                let sizes = if *name == "circle" { 1 } else { 2 };
                own && is.iter().take(sizes).any(|v| *v <= 1.0)
            }
            "inset" => {
                let words = inside
                    .first()
                    .map(|i| css::split(i, " "))
                    .unwrap_or_default();
                let sides: Vec<f32> = words
                    .into_iter()
                    .take_while(|w| *w != "round")
                    // Of an element as large as most are.
                    .filter_map(|w| match w.strip_suffix('%') {
                        Some(n) => number(n).map(|n| n * 10.0),
                        None => length(w),
                    })
                    .collect();
                let side = |n: usize| match (n, sides.len()) {
                    (_, 0) => 0.0,
                    (_, 1) => sides[0],
                    (n, 2) => sides[n % 2],
                    (3, 3) => sides[1],
                    (n, _) => sides[n],
                };
                side(0) + side(2) >= 990.0 || side(1) + side(3) >= 990.0
            }
            "polygon" => {
                let points: Vec<Vec<f32>> = inside
                    .iter()
                    .map(|p| css::split(p, " ").into_iter().filter_map(length).collect())
                    .filter(|p: &Vec<f32>| p.len() == 2)
                    .collect();
                let next = points.iter().cycle().skip(1);
                let area: f32 = points
                    .iter()
                    .zip(next)
                    .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                    .sum();
                area.abs() < 2.0
            }
            // A path, or a drawing: not for text people should read.
            _ => true,
        })
    };
    last(values, "clip", |v| match css::functions(v) {
        Some(all) => match all.first() {
            Some(("rect", inside)) => Some(empty(&read(inside))),
            _ => None,
        },
        None => (v == "auto" || WIDE.contains(&v)).then_some(false),
    }) == Some(true)
        || last(values, "clip-path", shape) == Some(true)
}

/// A number with nothing after it.
fn number(value: &str) -> Option<f32> {
    match unit(value.trim())? {
        (n, "") => Some(n),
        _ => None,
    }
}

/// A number and what follows it.
fn unit(value: &str) -> Option<(f32, &str)> {
    let digits = |s: &str| {
        s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(s.len())
    };
    let mut end = digits(value);
    // `1e-3`, but not `1em`.
    if let Some(power) = value[end..]
        .strip_prefix('e')
        .map(digits)
        .filter(|p| *p > 0)
    {
        end += 1 + power;
    }
    Some((value[..end].parse().ok()?, &value[end..]))
}

/// What a value comes to that may be worked out from others, each read by
/// `one`.
fn worked_out(value: &str, one: &dyn Fn(&str) -> Option<f32>) -> Option<f32> {
    let v = value.trim();
    let inside = |v: &str| worked_out(v, one);
    let plus = css::split(v, " + ");
    if plus.len() > 1 {
        return plus.into_iter().map(inside).sum();
    }
    let minus = css::split(v, " - ");
    if let [first, rest @ ..] = minus.as_slice()
        && !rest.is_empty()
    {
        let rest: Option<f32> = rest.iter().map(|v| inside(v)).sum();
        return Some(inside(first)? - rest?);
    }
    let times = css::split(v, "*");
    if times.len() > 1 {
        return times.into_iter().map(inside).product();
    }
    let over = css::split(v, "/");
    if let [first, rest @ ..] = over.as_slice()
        && !rest.is_empty()
    {
        let rest: Option<f32> = rest.iter().map(|v| inside(v)).product();
        return Some(inside(first)? / rest?);
    }
    let Some((name, args)) = v.split_once('(') else {
        return one(v);
    };
    let args = css::split(args.strip_suffix(')')?, ",");
    let args: Option<Vec<f32>> = args.into_iter().map(inside).collect();
    let args = args?;
    match (name, args.as_slice()) {
        ("" | "calc" | "-webkit-calc", [is]) => Some(*is),
        ("abs", [is]) => Some(is.abs()),
        ("min", all) => all.iter().copied().reduce(f32::min),
        ("max", all) => all.iter().copied().reduce(f32::max),
        ("clamp", [least, is, most]) => Some(is.min(*most).max(*least)),
        // Rounding, roots and the like.
        (
            "round" | "mod" | "rem" | "sin" | "cos" | "tan" | "pow" | "sqrt" | "hypot" | "log"
            | "exp" | "sign" | "calc-size",
            _,
        ) => Some(0.0),
        _ => None,
    }
}

/// A length in pixels, near enough; `None` for what is not one.
pub fn length(value: &str) -> Option<f32> {
    worked_out(value, &|v| {
        let (n, unit) = unit(v)?;
        let factor = match unit {
            "px" => 1.0,
            "pt" => 4.0 / 3.0,
            "pc" | "em" | "rem" | "ch" | "ex" | "lh" | "rlh" | "cap" | "ic" => 16.0,
            "%" | "vmin" | "vmax" | "vi" | "vb" => 10.0,
            unit if unit.ends_with("vw") || unit.ends_with("vh") => 10.0,
            "in" => 96.0,
            "cm" => 37.8,
            "mm" => 3.78,
            "q" => 0.945,
            // Nothing is nothing in any unit; other lengths have to have one,
            // unless they are factors of something that is worked out.
            unit if n == 0.0 && unit.chars().all(|c| c.is_ascii_alphabetic()) => 0.0,
            "" if v.len() < value.trim().len() => 1.0,
            _ => return None,
        };
        Some(n * factor)
    })
}

/// A share of something: `0.5` or `50%`.
fn share(value: &str) -> Option<f32> {
    worked_out(value, &|v| match unit(v)? {
        (n, "") => Some(n),
        (n, "%") => Some(n / 100.0),
        _ => None,
    })
}

/// An angle in turns.
fn turns(value: &str) -> Option<f32> {
    worked_out(value, &|v| match unit(v)? {
        (n, "deg" | "") => Some(n / 360.0),
        (n, "grad") => Some(n / 400.0),
        (n, "rad") => Some(n / std::f32::consts::TAU),
        (n, "turn") => Some(n),
        _ => None,
    })
}

/// A font size in pixels inside text of `outer` pixels; nothing for what is
/// none.
fn size(value: &str, outer: f32) -> Option<f32> {
    Some(match value {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "smaller" => outer / 1.2,
        "medium" | "initial" => 16.0,
        "large" => 18.0,
        "larger" => outer * 1.2,
        "x-large" => 24.0,
        "xx-large" | "xxx-large" => 32.0,
        value if WIDE.contains(&value) => outer,
        value => worked_out(value, &|v| {
            Some(match unit(v)? {
                (n, "em") => n * outer,
                (n, "%") => n * outer / 100.0,
                (n, "ex" | "ch") => n * outer / 2.0,
                (n, "") if v.len() < value.len() => n,
                _ => length(v)?,
            })
        })
        .filter(|s| *s >= 0.0)?,
    })
}

/// Whether a value is a colour at all, though maybe one not known here: what
/// is none counts for nothing.
fn is_colour(value: &str) -> bool {
    const KNOWN: &[&str] = &[
        "alpha(",
        "color(",
        "color-mix(",
        "contrast-color(",
        "device-cmyk(",
        "hsl(",
        "hsla(",
        "hwb(",
        "lab(",
        "lch(",
        "light-dark(",
        "oklab(",
        "oklch(",
        "rgb(",
        "rgba(",
    ];
    colour(value).is_some() || KNOWN.iter().any(|k| value.starts_with(k))
}

fn bytes(rgb: [u8; 3], alpha: f32) -> Colour {
    Colour {
        rgb: rgb.map(|c| f32::from(c) / 255.0),
        alpha,
    }
}

fn named(name: &str) -> Option<Colour> {
    let (r, g, b) = cssparser::color::parse_named_color(name).ok()?;
    Some(bytes([r, g, b], 1.0))
}

/// The colour of an attribute, for which anything at all is one.
fn of_old(value: &str) -> Option<Colour> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() || value == "transparent" {
        return None;
    }
    if let Some(c) = named(&value) {
        return Some(c);
    }
    if value.len() == 4
        && let Some(c) = colour(&value)
    {
        return Some(c);
    }
    let mut digits: Vec<u8> = value
        .chars()
        .take(128)
        .flat_map(|c| {
            if c > '\u{ffff}' {
                vec!['0', '0']
            } else {
                vec![c]
            }
        })
        .take(128)
        .enumerate()
        .filter(|(n, c)| *n > 0 || *c != '#')
        .map(|(_, c)| c.to_digit(16).unwrap_or(0) as u8)
        .collect();
    while digits.is_empty() || !digits.len().is_multiple_of(3) {
        digits.push(0);
    }
    let long = digits.len() / 3;
    let mut parts: Vec<&[u8]> = digits
        .chunks(long)
        .map(|p| &p[long.saturating_sub(8)..])
        .collect();
    while parts[0].len() > 2 && parts.iter().all(|p| p[0] == 0) {
        for p in &mut parts {
            *p = &p[1..];
        }
    }
    let part = |p: &[u8]| match p {
        [a, b, ..] => a * 16 + b,
        [a] => *a,
        [] => 0,
    };
    Some(bytes([part(parts[0]), part(parts[1]), part(parts[2])], 1.0))
}

/// The colour a value names, where it can be told.
fn colour(value: &str) -> Option<Colour> {
    let v = value.trim();
    if let Some(digits) = v.strip_prefix('#') {
        let (r, g, b, alpha) = cssparser::color::parse_hash_color(digits.as_bytes()).ok()?;
        return Some(bytes([r, g, b], alpha));
    }
    let Some((name, inside)) = v.strip_suffix(')').and_then(|v| v.split_once('(')) else {
        return match v {
            "transparent" => Some(CLEAR),
            "canvas" | "window" | "field" | "background" => Some(WHITE),
            "canvastext" | "windowtext" | "fieldtext" | "buttontext" | "text" => Some(BLACK),
            name => named(name),
        };
    };
    if name == "light-dark" {
        return colour(css::split(inside, ",").first()?);
    }
    let (inside, alpha) = match *css::split(inside, "/") {
        [inside, alpha] => (inside, Some(alpha)),
        [inside] => (inside, None),
        _ => return None,
    };
    let mut parts: Vec<&str> = css::split(inside, ",")
        .into_iter()
        .flat_map(|p| css::split(p, " "))
        .filter(|p| !p.is_empty())
        .collect();
    if name == "color" {
        // The space it is in; those differ by less than counts here.
        if !matches!(parts.first(), Some(&("srgb" | "display-p3" | "a98-rgb"))) {
            return None;
        }
        parts.remove(0);
    }
    let alpha = match alpha.or_else(|| parts.get(3).copied()) {
        Some(a) => share(a)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    // Parts are shares, or numbers of which `whole` is all of it.
    let part = |p: &str, whole: f32| match p {
        "none" => Some(0.0),
        p if p.ends_with('%') => share(p),
        p => share(p).map(|n| n / whole),
    };
    let [a, b, c] = *parts.get(..3)? else {
        return None;
    };
    // One of the three parts of a full colour of this hue.
    let hue = |turn: f32, of: f32| {
        let t = (turn + of).rem_euclid(1.0) * 6.0;
        (2.0 - (t - 3.0).abs()).clamp(0.0, 1.0)
    };
    let full = |h: f32| [hue(h, 0.5), hue(h, 1.0 / 6.0), hue(h, 5.0 / 6.0)];
    // A grey of this much light, for the spaces made for the eye: near enough
    // where there is next to no colour in it.
    let grey = |light: f32| {
        let c = if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        [c.clamp(0.0, 1.0); 3]
    };
    let spread = |polar: bool, whole: f32| -> Option<f32> {
        let of = |p| part(p, whole).map(f32::abs);
        if polar {
            of(b)
        } else {
            Some(of(b)?.max(of(c)?))
        }
    };
    let rgb = match name {
        "rgb" | "rgba" => [part(a, 255.0)?, part(b, 255.0)?, part(c, 255.0)?],
        "color" => [part(a, 1.0)?, part(b, 1.0)?, part(c, 1.0)?],
        "hsl" | "hsla" => {
            let (s, l) = (part(b, 100.0)?, part(c, 100.0)?);
            let spread = s * (1.0 - (2.0 * l - 1.0).abs());
            full(turns(a)?).map(|h| l + spread * (h - 0.5))
        }
        "hwb" => {
            let (w, k) = (part(b, 100.0)?, part(c, 100.0)?);
            if w + k >= 1.0 {
                [w / (w + k); 3]
            } else {
                full(turns(a)?).map(|h| h * (1.0 - w - k) + w)
            }
        }
        // White and black are that whatever hue they claim to have.
        "oklab" | "oklch" => {
            let l = part(a, 1.0)?;
            if spread(name == "oklch", 0.4)? > 0.08 && l > 0.01 && l < 0.99 {
                return None;
            }
            grey(l.powi(3))
        }
        "lab" | "lch" => {
            let l = part(a, 100.0)?;
            if spread(name == "lch", 125.0)? > 0.06 && l > 0.01 && l < 0.99 {
                return None;
            }
            grey(((l * 100.0 + 16.0) / 116.0).powi(3))
        }
        _ => return None,
    };
    Some(Colour {
        rgb: rgb.map(|c| c.clamp(0.0, 1.0)),
        alpha,
    })
}
