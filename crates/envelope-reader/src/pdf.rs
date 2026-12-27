//! The text of a PDF. There is none in it, only letters and where they go: so
//! the pages are drawn onto a sheet that remembers the letters, and lines and
//! words are made of what is next to each other. As they are drawn, it also
//! shows which of them nobody sees.

use std::iter::once;

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::hayro_syntax::object::{
    Array, Dict, Name, Object, Rect as Corners, String as Bytes,
};
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape as _};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, Paint, RenderContent, SoftMask, interpret_page,
};
use unicode_normalization::UnicodeNormalization as _;

use crate::{Document, Part, Parts, Result, Seen, Unreadable};

/// Letters of one page. A page full of small print has some ten thousand.
const LETTERS: usize = 200_000;
/// Areas of one page that are looked at for what is behind a letter.
const AREAS: usize = 20_000;
/// Points. What is smaller is a trick, or a speck.
const TOO_SMALL: f64 = 1.0;
/// How far colours are apart that look the same, of 1.
const SAME: f32 = 0.05;

pub struct Pages(Pdf);

impl Pages {
    pub fn open(data: Vec<u8>) -> Result<Pages> {
        match Pdf::new(data) {
            Ok(pdf) if pdf.pages().is_empty() => Err(Unreadable::Broken),
            Ok(pdf) => Ok(Pages(pdf)),
            Err(LoadPdfError::Decryption(_)) => Err(Unreadable::Locked),
            Err(_) => Err(Unreadable::Broken),
        }
    }
}

impl Document for Pages {
    fn parts(&self) -> (Parts, usize) {
        (Parts::Pages, self.0.pages().len())
    }

    fn part(&mut self, n: usize, _enough: usize, seen: &mut Seen) -> Result<Part> {
        let page = &self.0.pages()[n];
        let (width, height) = page.render_dimensions();
        let whole = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut sheet = Sheet::new(whole);
        let cache = InterpreterCache::new();
        let start = Affine::new(page.initial_transform(true).as_coeffs());
        // What is filled into a form is drawn after everything else.
        for content in [RenderContent::PAGE, RenderContent::ANNOTATIONS] {
            let settings = InterpreterSettings {
                render_content: content,
                ..InterpreterSettings::default()
            };
            let mut context = Context::new(start, whole, &cache, page.xref(), settings);
            sheet.filled_in = content == RenderContent::ANNOTATIONS;
            interpret_page(page, &mut context, &mut sheet);
        }
        let (values, notes) = beside(page, start);
        let mut text = sheet.text(values, seen);
        if !notes.is_empty() {
            seen.changes = true;
            text = format!("{}\n\n{notes}", text.trim_end());
        }
        Ok(Part {
            name: format!("Page {}", n + 1),
            text,
            more: false,
        })
    }
}

/// What programs show of a page that is not drawn in it: what was filled into
/// a form by a program that left the drawing to others, and the remarks people
/// stuck to it.
fn beside(page: &Page, start: Affine) -> (Vec<Run>, String) {
    const MARKS: [&str; 13] = [
        "Text",
        "Highlight",
        "Underline",
        "StrikeOut",
        "Squiggly",
        "Caret",
        "Ink",
        "Square",
        "Circle",
        "Polygon",
        "PolyLine",
        "Line",
        "Stamp",
    ];
    /// Not shown, by one flag or the other.
    const HIDDEN: u32 = 1 << 1 | 1 << 5;
    let mut values = Vec::new();
    let mut notes = String::new();
    let all = page.raw().get::<Array>("Annots");
    for one in all.iter().flat_map(Array::filter_iter::<Dict>).take(2000) {
        let Some(kind) = one.get::<Name>("Subtype") else {
            continue;
        };
        if one.get::<u32>("F").unwrap_or(0) & HIDDEN != 0 {
            continue;
        }
        let drawn = one.get::<Dict>("AP").is_some_and(|a| a.contains_key("N"));
        let says = |key: &str| {
            one.get::<Bytes>(key)
                .map(|s| written_out(&s))
                .unwrap_or_default()
        };
        let value = match kind.as_str() {
            "Widget" if !drawn => value_of(&one),
            "FreeText" if !drawn => says("Contents"),
            kind if MARKS.contains(&kind) => {
                let said = says("Contents");
                let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
                if !said.is_empty() {
                    let who = says("T");
                    let by = if who.trim().is_empty() { "" } else { " by " };
                    notes.push_str(&format!("[note{by}{}: {said}]\n", who.trim()));
                }
                continue;
            }
            _ => continue,
        };
        let Some(place) = one.get::<Corners>("Rect") else {
            continue;
        };
        let place = start.transform_rect_bbox(Rect::new(place.x0, place.y0, place.x1, place.y1));
        let size = place.height().clamp(1.0, 10.0);
        for (n, line) in value.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            values.push(Run {
                from: place.x0,
                to: place.x0 + 0.5 * size * line.chars().count() as f64,
                across: (place.y0 + size * (n as f64 + 1.0)).min(place.y1 - 0.2 * size),
                size,
                direction: (1.0, 0.0),
                text: line.trim().to_string(),
                filled_in: true,
                last: None,
                backwards: false,
            });
        }
    }
    (values, notes)
}

/// What somebody filled into a field.
fn value_of(field: &Dict) -> String {
    let mut kind: Option<String> = None;
    let mut value: Option<String> = None;
    let mut at = Some(field.clone());
    // What several fields have in common is in what they belong to.
    for _ in 0..8 {
        let Some(field) = at else { break };
        kind = kind.or_else(|| field.get::<Name>("FT").map(|n| n.as_str().to_string()));
        value = value.or_else(|| match field.get::<Object>("V")? {
            Object::String(s) => Some(written_out(&s)),
            Object::Name(n) => Some(n.as_str().to_string()),
            Object::Array(a) => {
                let all: Vec<String> = a.filter_iter::<Bytes>().map(|s| written_out(&s)).collect();
                Some(all.join(", "))
            }
            _ => None,
        });
        at = field.get::<Dict>("Parent");
    }
    match (kind.as_deref(), value) {
        (Some("Tx" | "Ch"), Some(value)) => value,
        (Some("Btn"), Some(state)) if state != "Off" && !state.is_empty() => "☒".into(),
        _ => String::new(),
    }
}

/// A text among the objects of a PDF, in one of its three encodings.
fn written_out(text: &[u8]) -> String {
    if let Some(rest) = text.strip_prefix(&[0xfe, 0xff]) {
        let units = rest.as_chunks().0.iter().map(|c| u16::from_be_bytes(*c));
        return char::decode_utf16(units)
            .map(|c| c.unwrap_or('\u{fffd}'))
            .collect();
    }
    if let Some(rest) = text.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    // Latin 1, but for these.
    const OTHERS: [char; 31] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž',
    ];
    text.iter()
        .map(|b| match b {
            0x80..=0x9e => OTHERS[usize::from(b - 0x80)],
            0xa0 => '€',
            b => char::from(*b),
        })
        .collect()
}

/// Whether somebody sees a letter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    Seen,
    Hidden,
    /// Drawn with nothing: the text of a scan, as a program recognized it, is
    /// put over its picture so.
    Unpainted,
}

struct Letter {
    /// Where it starts on its line, in the direction it is written.
    along: f64,
    /// And across: from line to line.
    across: f64,
    width: f64,
    size: f64,
    direction: (f64, f64),
    middle: Point,
    text: BfString,
    sight: Sight,
    filled_in: bool,
}

/// Something painted, which letters may stand on or be under.
struct Area {
    place: Rect,
    /// Nothing certain: a picture, a pattern, or something one sees through.
    colour: Option<[f32; 3]>,
    /// It fills its place.
    square: bool,
}

struct Sheet {
    whole: Rect,
    letters: Vec<Letter>,
    areas: Vec<Area>,
    clips: Vec<Rect>,
    /// How much is seen of what is in the groups we are in.
    groups: Vec<f32>,
    /// How much of the page is under pictures.
    pictures: f64,
    unknown: usize,
    filled_in: bool,
}

const WHITE: [f32; 3] = [1.0; 3];

fn alike(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < SAME)
}

/// Whether a path is a rectangle that lies straight.
fn is_square(path: &BezPath) -> bool {
    let mut corners: Vec<Point> = Vec::with_capacity(5);
    for step in path.elements() {
        match step {
            PathEl::MoveTo(p) if corners.is_empty() => corners.push(*p),
            PathEl::LineTo(p) if corners.len() < 5 => corners.push(*p),
            PathEl::ClosePath => {}
            _ => return false,
        }
    }
    let straight = |w: &[Point]| (w[0].x - w[1].x).abs() < 0.01 || (w[0].y - w[1].y).abs() < 0.01;
    corners.len() >= 4 && corners.windows(2).all(straight)
}

impl Sheet {
    fn new(whole: Rect) -> Sheet {
        Sheet {
            whole,
            letters: Vec::new(),
            areas: Vec::new(),
            clips: Vec::new(),
            groups: Vec::new(),
            pictures: 0.0,
            unknown: 0,
            filled_in: false,
        }
    }

    fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(self.whole)
    }

    fn opacity(&self) -> f32 {
        self.groups.iter().product()
    }

    /// Whether something of this colour is seen there.
    fn stands_out(&self, colour: [f32; 3], at: Point) -> bool {
        for area in self.areas.iter().rev() {
            if !area.place.contains(at) {
                continue;
            }
            match area.colour {
                None => return true,
                Some(behind) if !alike(behind, colour) => return true,
                // Another shape may leave this very place free.
                Some(_) if !area.square => {}
                Some(_) => return false,
            }
        }
        !alike(WHITE, colour)
    }

    fn paint(&mut self, path: &BezPath, props: &DrawProps) {
        let place = props
            .transform
            .transform_rect_bbox(path.bounding_box())
            .intersect(self.clip());
        if place.width() < 1.0 || place.height() < 1.0 || self.areas.len() >= AREAS {
            return;
        }
        let colour = match &props.paint {
            Paint::Color(c) => {
                let [r, g, b, alpha] = c.to_rgba().components();
                let solid = alpha * self.opacity() > 0.98
                    && props.blend_mode == BlendMode::Normal
                    && props.soft_mask.is_none();
                solid.then_some([r, g, b])
            }
            Paint::Pattern(_) => None,
        };
        let square = is_square(path);
        // A note that lies open on the page can be moved away.
        if square && colour.is_some() && !self.filled_in {
            // Whatever was there is under it now.
            for letter in &mut self.letters {
                if letter.sight == Sight::Seen && place.contains(letter.middle) {
                    letter.sight = Sight::Hidden;
                }
            }
        }
        self.areas.push(Area {
            place,
            colour,
            square,
        });
    }

    /// The text of the page, and what there is to know about it.
    fn text(mut self, values: Vec<Run>, seen: &mut Seen) -> String {
        let shows = |l: &&Letter| !blank(&l.text);
        let unpainted = self
            .letters
            .iter()
            .filter(shows)
            .filter(|l| l.sight == Sight::Unpainted)
            .count();
        let mut hidden = self
            .letters
            .iter()
            .filter(shows)
            .filter(|l| l.sight == Sight::Hidden)
            .count();
        let scan = self.pictures > 0.3 * self.whole.area();
        if scan && unpainted > 0 {
            seen.recognized = true;
        } else {
            hidden += unpainted;
        }
        self.letters
            .retain(|l| l.sight == Sight::Seen || scan && l.sight == Sight::Unpainted);
        seen.hidden += hidden;
        seen.unknown += self.unknown;
        let mut runs = runs(self.letters);
        runs.extend(values);
        if runs.is_empty() && self.pictures > 0.05 * self.whole.area() {
            seen.pictures += 1;
        }
        written(runs)
    }
}

fn blank(text: &BfString) -> bool {
    match text {
        BfString::Char(c) => c.is_whitespace(),
        BfString::String(s) => s.trim().is_empty(),
    }
}

impl<'a> Device<'a> for Sheet {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if matches!(mode, DrawMode::Fill(_) | DrawMode::FillAndStroke(..)) {
            self.paint(path, &props);
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        self.push_clip_rect(&clip.path.bounding_box());
    }

    fn push_clip_rect(&mut self, rect: &Rect) {
        let clip = self.clip().intersect(*rect);
        self.clips.push(clip);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
        self.groups.push(opacity);
    }

    fn pop_transparency_group(&mut self) {
        self.groups.pop();
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let all = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
        let place = props
            .transform
            .transform_rect_bbox(all)
            .intersect(self.clip());
        if place.width() < 1.0 || place.height() < 1.0 {
            return;
        }
        self.pictures += place.area();
        if self.areas.len() < AREAS {
            // Letters under it stay: some put the text of a scan there.
            self.areas.push(Area {
                place,
                colour: None,
                square: true,
            });
        }
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let (colour, alpha) = match &props.paint {
            Paint::Color(c) => {
                let [r, g, b, alpha] = c.to_rgba().components();
                (Some([r, g, b]), alpha)
            }
            Paint::Pattern(_) => (None, 1.0),
        };
        let faint = alpha * self.opacity() < 0.05;
        let clip = self.clip().inflate(1.0, 1.0);
        for glyph in run.glyphs() {
            if self.letters.len() >= LETTERS {
                return;
            }
            // In thousandths of the size of the font.
            let width = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            };
            let width = f64::from(width.unwrap_or(500.0));
            let place = props.transform * glyph.transform();
            let start = place * Point::ZERO;
            let [a, b, c, d, ..] = place.as_coeffs();
            let (across, up) = (a.hypot(b), c.hypot(d));
            let size = up * 1000.0;
            let middle = place * Point::new(width / 2.0, 300.0);
            if !start.is_finite() || !middle.is_finite() || !size.is_finite() || across == 0.0 {
                continue;
            }
            let Some(text) = glyph.as_unicode() else {
                if clip.contains(middle) {
                    self.unknown += 1;
                }
                continue;
            };
            let sight = if size < TOO_SMALL || faint || !clip.contains(middle) {
                Sight::Hidden
            } else if matches!(mode, DrawMode::Invisible) {
                Sight::Unpainted
            } else if colour.is_some_and(|c| !blank(&text) && !self.stands_out(c, middle)) {
                Sight::Hidden
            } else {
                Sight::Seen
            };
            let direction = (a / across, b / across);
            self.letters.push(Letter {
                along: start.x * direction.0 + start.y * direction.1,
                across: start.y * direction.0 - start.x * direction.1,
                width: across * width,
                size,
                direction,
                middle,
                text,
                sight,
                filled_in: self.filled_in,
            });
        }
    }
}

/// Letters next to each other on one line.
struct Run {
    from: f64,
    to: f64,
    across: f64,
    size: f64,
    direction: (f64, f64),
    text: String,
    filled_in: bool,
    /// Where the last letter is, when they stand under each other.
    last: Option<(f64, f64)>,
    /// Hebrew or Arabic letters came one to the right of the other: as they
    /// lie on the page, and so from the end to the beginning.
    backwards: bool,
}

impl Run {
    fn level(&self) -> bool {
        self.direction.0 > 0.99
    }

    fn goes_with(&self, direction: (f64, f64)) -> bool {
        self.direction.0 * direction.0 + self.direction.1 * direction.1 > 0.99
    }

    fn on_line(&self, across: f64, size: f64) -> bool {
        let (small, large) = (self.size.min(size), self.size.max(size));
        // Small ones stand higher or lower: x² and H₂O.
        let apart = if small < 0.85 * large {
            0.6 * large
        } else {
            0.4 * small
        };
        (self.across - across).abs() < apart
    }
}

/// Written from right to left.
fn leftward(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Of a script that is also written from top to bottom.
fn stacks(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}')
}

fn runs(letters: Vec<Letter>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut before: Option<Letter> = None;
    for l in letters {
        // Drawn twice, a hair apart, to look bold.
        let again = before.as_ref().is_some_and(|b| {
            b.text == l.text
                && (b.along - l.along).abs() < (0.1 * l.size).min(0.3 * l.width)
                && (b.across - l.across).abs() < 0.1 * l.size
        });
        if again {
            continue;
        }
        let mut one = [0; 4];
        let text: &str = match &l.text {
            BfString::Char(c) => c.encode_utf8(&mut one),
            BfString::String(s) => s,
        };
        let space = text.trim().is_empty();
        let run = out.last_mut();
        if let Some(run) = run.filter(|r| r.goes_with(l.direction) && r.filled_in == l.filled_in) {
            if run.on_line(l.across, l.size) && run.last.is_none() {
                let mut gap = l.along - run.to;
                let mut turned = false;
                // The next letter of a script that goes to the left.
                let theirs = text.chars().next().is_some_and(leftward);
                if theirs || run.text.trim_end().ends_with(leftward) {
                    let left = run.from - (l.along + l.width);
                    if left.abs() < gap.abs() {
                        gap = left;
                        turned = true;
                    }
                }
                let size = run.size.max(l.size);
                if gap > -0.5 * size && gap < 1.5 * size {
                    let apart = gap > 0.15 * l.size || space;
                    if apart && !run.text.ends_with(' ') {
                        run.text.push(' ');
                    }
                    if gap > size && !space && !run.text.ends_with("  ") {
                        run.text.push(' ');
                    }
                    if !space {
                        run.text.push_str(text);
                    }
                    if turned {
                        run.from = l.along;
                    } else {
                        run.to = run.to.max(l.along + l.width);
                        run.backwards |=
                            theirs && run.text.chars().filter(|c| leftward(*c)).count() > 1;
                    }
                    // The line is where its large letters are.
                    if l.size > 1.1 * run.size {
                        run.across = l.across;
                        run.size = l.size;
                    }
                    before = Some(l);
                    continue;
                }
            }
            // From top to bottom, one letter under the other.
            let above = run.last.or_else(|| {
                let mut there = run.text.chars();
                let one = there.next().is_some_and(stacks) && there.next().is_none();
                one.then_some((run.from, run.across))
            });
            if let Some((along, across)) = above {
                let down = l.across - across;
                if (l.along - along).abs() < 0.6 * l.size
                    && down > 0.3 * l.size
                    && down < 1.6 * l.size
                {
                    if space {
                        run.text.push(' ');
                    } else {
                        run.text.push_str(text);
                    }
                    run.last = Some((l.along, l.across));
                    before = Some(l);
                    continue;
                }
            }
        }
        if space {
            continue;
        }
        let mut run = Run {
            from: l.along,
            to: l.along + l.width,
            across: l.across,
            size: l.size,
            direction: l.direction,
            text: String::new(),
            filled_in: l.filled_in,
            last: None,
            backwards: false,
        };
        run.text.push_str(text);
        out.push(run);
        before = Some(l);
    }
    // The same words twice at the same place: a shadow.
    out.dedup_by(|b, a| {
        a.text == b.text
            && (a.from - b.from).abs() < 0.15 * a.size
            && (a.across - b.across).abs() < 0.15 * a.size
    });
    for run in &mut out {
        run.text.truncate(run.text.trim_end().len());
        if run.backwards {
            run.text = turned(&run.text);
        }
        run.text = plain(&run.text);
    }
    out
}

/// From the end to the beginning; numbers and words of other scripts stay as
/// they are.
fn turned(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut kept: Vec<char> = Vec::new();
    let signs: Vec<char> = text.chars().rev().collect();
    for (at, c) in signs.iter().enumerate() {
        let theirs = |c: &char| c.is_alphanumeric() && !leftward(*c);
        // A point or a space within a number or a name.
        let within = !kept.is_empty()
            && !leftward(*c)
            && signs[at + 1..]
                .iter()
                .find(|c| !matches!(c, ' ' | '.' | ',' | '-' | '/' | ':'))
                .is_some_and(theirs);
        if theirs(c) || within {
            kept.push(*c);
            continue;
        }
        out.extend(kept.drain(..).rev());
        out.push(match c {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            '{' => '}',
            '}' => '{',
            '«' => '»',
            '»' => '«',
            c => *c,
        });
    }
    out.extend(kept.drain(..).rev());
    out
}

/// Letters as they are typed: `ﬁ` is two, and Arabic ones look different at the
/// beginning, in the middle and at the end of a word.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{fb00}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' => out.extend(once(c).nfkc()),
            '\u{a0}' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Whether the order the runs were drawn in is one nobody would read them in:
/// a table column by column.
fn is_mixed_up(runs: &[Run]) -> bool {
    let level: Vec<&Run> = runs.iter().filter(|r| r.level()).collect();
    let up = |a: &Run, b: &Run| b.across < a.across - 0.5 * a.size.max(b.size);
    // The runs between two steps back up the page.
    let columns: Vec<&[&Run]> = level.chunk_by(|a, b| !up(a, b)).collect();
    if columns.len() < 2 {
        return false;
    }
    if columns.len() > 5.max(level.len() / 8) {
        return true;
    }
    // Two next to each other whose lines are at the same heights, and short.
    columns.windows(2).any(|two| {
        let (a, b) = (two[0], two[1]);
        if a.len() < 3 || b.len() < 3 {
            return false;
        }
        let same = b
            .iter()
            .filter(|r| {
                a.iter()
                    .any(|o| (o.across - r.across).abs() < 0.15 * r.size)
            })
            .count();
        let letters =
            |c: &[&Run]| c.iter().map(|r| r.text.chars().count()).sum::<usize>() / c.len();
        same * 10 >= b.len() * 7 && letters(a).min(letters(b)) < 25
    })
}

/// Puts what was filled in, and is drawn last, after what it stands next to.
fn fill_in(runs: Vec<Run>) -> Vec<Run> {
    let (filled, page): (Vec<Run>, Vec<Run>) = runs.into_iter().partition(|r| r.filled_in);
    if filled.is_empty() || page.is_empty() {
        return if page.is_empty() { filled } else { page };
    }
    let mut filled: Vec<(usize, Run)> = filled
        .into_iter()
        .map(|f| {
            // Best is what ends to the left of it, then what is above it.
            let far = |r: &Run| {
                let (right, down) = (f.from - r.to, f.across - r.across);
                let size = r.size.max(f.size);
                let aside = (r.from - f.from).abs();
                if !r.level() {
                    f64::MAX
                } else if down.abs() < 0.7 * size && right > -size {
                    right.max(0.0)
                } else if down > 0.0 {
                    10_000.0 + 4.0 * down + aside
                } else {
                    20_000.0 - 4.0 * down + aside
                }
            };
            let nearest = page
                .iter()
                .enumerate()
                .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
                .map_or(0, |(n, _)| n);
            (nearest, f)
        })
        .collect();
    filled.sort_by(|(a, f), (b, g)| {
        a.cmp(b)
            .then(f.across.total_cmp(&g.across))
            .then(f.from.total_cmp(&g.from))
    });
    let mut filled = filled.into_iter().peekable();
    let mut out = Vec::new();
    for (n, run) in page.into_iter().enumerate() {
        out.push(run);
        while let Some((_, f)) = filled.next_if(|(at, _)| *at == n) {
            out.push(f);
        }
    }
    out
}

/// Lines of what is on the page.
fn written(runs: Vec<Run>) -> String {
    let mut runs = fill_in(runs);
    if is_mixed_up(&runs) {
        // Line by line, from left to right; what stands upright comes after.
        let (mut level, rest): (Vec<Run>, Vec<Run>) = runs.into_iter().partition(Run::level);
        level.sort_by(|a, b| a.across.total_cmp(&b.across));
        let mut lines: Vec<Vec<Run>> = Vec::new();
        for run in level {
            match lines.last_mut() {
                Some(line) if line[0].on_line(run.across, run.size) => line.push(run),
                _ => lines.push(vec![run]),
            }
        }
        for line in &mut lines {
            line.sort_by(|a, b| a.from.total_cmp(&b.from));
            let across = line[0].across;
            line.iter_mut().for_each(|r| r.across = across);
        }
        runs = lines.into_iter().flatten().chain(rest).collect();
    }
    let mut out = String::new();
    let mut last: Option<&Run> = None;
    for run in &runs {
        if let Some(l) = last {
            let size = l.size.max(run.size);
            if l.goes_with(run.direction) && l.on_line(run.across, run.size) {
                let gap = run.from - l.to;
                if gap > size || gap < -size {
                    out.push_str("  ");
                } else if gap > 0.15 * size {
                    out.push(' ');
                }
            } else if out.ends_with('\u{ad}') {
                // The rest of a word that was cut at the end of the line.
                out.pop();
            } else {
                let down = run.across - l.across;
                out.push_str(if down > 1.9 * size || down < -size {
                    "\n\n"
                } else {
                    "\n"
                });
            }
        }
        out.push_str(&run.text);
        last = Some(run);
    }
    out
}
