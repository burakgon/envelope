//! OpenDocument texts and presentations, as LibreOffice writes them.

use std::collections::HashSet;

use crate::word::row;
use crate::xml::{Attributes, Go, Step, walk_file};
use crate::{Archive, Document, Part, Parts, Result, Seen, Unreadable};

const CONTENT: &str = "content.xml";

pub struct Text(Archive);

impl Text {
    pub fn open(archive: Archive) -> Result<Text> {
        Ok(Text(readable(archive)?))
    }
}

/// With a password, what is in the archive is no XML.
fn readable(mut archive: Archive) -> Result<Archive> {
    let mut locked = false;
    walk_file(&mut archive, "META-INF/manifest.xml", |step| {
        if let Step::Open("encryption-data", _) = step {
            locked = true;
            return Go::Stop;
        }
        Go::On
    })?;
    if locked {
        Err(Unreadable::Locked)
    } else {
        Ok(archive)
    }
}

impl Document for Text {
    fn parts(&self) -> (Parts, usize) {
        (Parts::One, 1)
    }

    fn part(&mut self, _: usize, enough: usize, seen: &mut Seen) -> Result<Part> {
        let mut page = Page::default();
        let mut more = false;
        walk_file(&mut self.0, CONTENT, |step| {
            let go = page.step(step);
            if page.written > enough && page.table.is_none() {
                more = true;
                return Go::Stop;
            }
            go
        })?;
        seen.changes |= page.changes;
        seen.hidden += page.hidden;
        Ok(Part {
            name: String::new(),
            text: page.text,
            more,
        })
    }
}

pub struct Slides(Vec<(String, String)>);

impl Slides {
    pub fn open(archive: Archive) -> Result<Slides> {
        let mut archive = readable(archive)?;
        let mut all = Vec::new();
        let mut page = Page::default();
        walk_file(&mut archive, CONTENT, |step| {
            match &step {
                // `draw:page` holds a slide, and one of its notes.
                // It knows no styles: white letters on a dark slide are seen.
                Step::Open("page", _) => page = Page::default(),
                Step::Close("page") => {
                    let said = std::mem::take(&mut page);
                    all.push((said.text, said.notes));
                }
                _ => {}
            }
            page.step(step)
        })?;
        Ok(Slides(all))
    }
}

impl Document for Slides {
    fn parts(&self) -> (Parts, usize) {
        (Parts::Slides, self.0.len())
    }

    fn part(&mut self, n: usize, _: usize, _: &mut Seen) -> Result<Part> {
        let (text, notes) = &self.0[n];
        let mut text = text.clone();
        if !notes.trim().is_empty() {
            text.push_str(&format!("[Notes: {}]\n", notes.trim()));
        }
        Ok(Part {
            name: format!("Slide {}", n + 1),
            text,
            more: false,
        })
    }
}

#[derive(Default)]
struct Page {
    text: String,
    notes: String,
    written: usize,
    /// Paragraphs we are in: that of a remark is inside another.
    paragraphs: Vec<String>,
    heading: usize,
    lists: usize,
    table: Option<(String, Vec<String>)>,
    cell: Option<String>,
    /// Remarks and footnotes: how deep, and what they say.
    aside: Option<String>,
    in_notes: bool,
    changes: bool,
    /// The style that is being described, and those that show nothing.
    style: String,
    unseen: HashSet<String>,
    /// Whether each of the elements we are in, that has a style, is seen.
    sight: Vec<bool>,
    hidden: usize,
}

/// Letters in white, on nothing dark, or too small to read.
fn is_unseen(a: &Attributes) -> bool {
    let is = |name: &str, value: &str| a.get(name).is_some_and(|v| v.eq_ignore_ascii_case(value));
    let size: Option<f64> = a
        .get("font-size")
        .and_then(|s| s.strip_suffix("pt")?.parse().ok());
    let dark = a
        .get("background-color")
        .is_some_and(|c| c != "transparent" && !c.eq_ignore_ascii_case("#ffffff"));
    is("display", "none") || is("color", "#ffffff") && !dark || size.is_some_and(|s| s <= 2.0)
}

impl Page {
    fn step(&mut self, step: Step) -> Go {
        match &step {
            Step::Open("p" | "h" | "span", a) => {
                let seen = self.sight.last().copied().unwrap_or(true);
                let hides = a
                    .get("style-name")
                    .is_some_and(|s| self.unseen.contains(&s));
                self.sight.push(seen && !hides);
            }
            Step::Close("p" | "h" | "span") => {
                self.sight.pop();
            }
            _ => {}
        }
        match step {
            Step::Open(name, a) => match name {
                "style" => self.style = a.get("name").unwrap_or_default(),
                "text-properties" if is_unseen(&a) => {
                    self.unseen.insert(self.style.clone());
                }
                // What was deleted is kept here.
                "tracked-changes" => {
                    self.changes = true;
                    return Go::Past;
                }
                // Who wrote a remark, and when.
                "creator" | "date" | "note-citation" | "forms" => return Go::Past,
                "h" => {
                    self.heading = a
                        .get("outline-level")
                        .and_then(|l| l.parse().ok())
                        .unwrap_or(1);
                    self.paragraphs.push(String::new());
                }
                "p" => {
                    self.heading = 0;
                    self.paragraphs.push(String::new());
                }
                "list" => self.lists += 1,
                "tab" => self.say("\t"),
                "line-break" => self.say("\n"),
                "s" => {
                    let spaces = a.get("c").and_then(|c| c.parse().ok()).unwrap_or(1usize);
                    self.say(&" ".repeat(spaces.min(20)));
                }
                "annotation" | "note" => self.aside = Some(String::new()),
                "notes" => self.in_notes = true,
                "table" => self.table = Some(Default::default()),
                "table-cell" => self.cell = Some(String::new()),
                _ => {}
            },
            Step::Close(name) => match name {
                "h" | "p" => {
                    if let Some(said) = self.paragraphs.pop() {
                        self.end_paragraph(&said);
                    }
                }
                "list" => self.lists = self.lists.saturating_sub(1),
                "annotation" | "note" => {
                    if let Some(said) = self.aside.take()
                        && !said.trim().is_empty()
                    {
                        let what = if name == "note" { "note" } else { "comment" };
                        self.say(&format!(" [{what}: {}]", said.trim()));
                    }
                }
                "notes" => self.in_notes = false,
                "table-cell" => {
                    if let (Some((_, cells)), Some(cell)) = (&mut self.table, self.cell.take()) {
                        cells.push(cell);
                    }
                }
                "table-row" => {
                    if let Some((rows, cells)) = &mut self.table {
                        row(rows, std::mem::take(cells));
                    }
                }
                "table" => {
                    if let Some((rows, _)) = self.table.take() {
                        self.put(&format!("\n{rows}\n"));
                    }
                }
                _ => {}
            },
            Step::Text(text) => {
                // Lines of the file are not lines of the text.
                let text = text.replace(['\n', '\r'], " ");
                if self.sight.last().copied().unwrap_or(true) {
                    self.say(&text);
                } else {
                    self.hidden += text.chars().filter(|c| !c.is_whitespace()).count();
                }
            }
        }
        Go::On
    }

    fn say(&mut self, text: &str) {
        if let Some(p) = self.paragraphs.last_mut() {
            p.push_str(text);
        }
    }

    fn put(&mut self, text: &str) {
        self.written += text.chars().count();
        self.text.push_str(text);
    }

    fn end_paragraph(&mut self, said: &str) {
        let said = said.trim();
        let beside = self.aside.as_mut().or(self.cell.as_mut());
        if let Some(beside) = beside {
            if !beside.is_empty() && !said.is_empty() {
                beside.push_str(" / ");
            }
            beside.push_str(said);
        } else if self.in_notes {
            self.notes.push_str(said);
            self.notes.push('\n');
        } else {
            let before = match (self.heading, self.lists) {
                (0, 0) => String::new(),
                (0, n) if !said.is_empty() => format!("{}- ", "  ".repeat(n - 1)),
                (0, _) => String::new(),
                (level, _) => format!("\n{} ", "#".repeat(level.min(6))),
            };
            self.put(&format!("{before}{said}\n"));
        }
    }
}
