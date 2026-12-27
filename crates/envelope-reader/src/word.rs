//! Word documents. What people talk about in them is there: the numbers of
//! clauses, which are nowhere in the text, changes somebody proposes, remarks
//! and footnotes at the place they belong to.

mod lists;

use std::collections::HashMap;

use lists::Lists;

use crate::xml::{Attributes, Go, Relation, Step, relations, walk_file};
use crate::{Archive, Document, Part, Parts, Result, Seen};

/// Characters of one header or footer.
const EDGE: usize = 600;

pub struct Word {
    archive: Archive,
    /// The file with its text, and those that belong to it.
    main: String,
    others: Vec<Relation>,
    styles: HashMap<String, StyleOf>,
    lists: Lists,
}

/// What a paragraph gets from its style.
#[derive(Default, Clone)]
struct StyleOf {
    /// 1 for the largest heading.
    heading: Option<usize>,
    list: Option<(String, usize)>,
    based_on: Option<String>,
}

impl Word {
    pub fn open(mut archive: Archive, main: String) -> Result<Word> {
        let others = relations(&mut archive, &main)?;
        let file = |kind| named(&others, kind).next().unwrap_or_default().to_string();
        let styles = styles(&mut archive, &file("/styles"))?;
        let lists = Lists::read(&mut archive, &file("/numbering"))?;
        Ok(Word {
            archive,
            main,
            others,
            styles,
            lists,
        })
    }

    fn page<'w>(&'w mut self, notes: &'w Notes) -> (Page<'w>, &'w mut Archive) {
        let page = Page {
            styles: &self.styles,
            lists: self.lists.fresh(),
            notes,
            blocks: vec![Block::default()],
            paragraphs: Vec::new(),
            runs: Vec::new(),
            tables: Vec::new(),
            list: None,
            in_text: false,
            found: Vec::new(),
            written: 0,
            enough: usize::MAX,
            hidden: 0,
            changes: false,
        };
        (page, &mut self.archive)
    }

    /// Remarks, footnotes and endnotes by what kind they are and their ids.
    fn notes(&mut self) -> Result<Notes> {
        let mut notes = Notes::default();
        let none = Notes::default();
        for (files, kind) in [
            ("/comments", "comment"),
            ("/footnotes", "footnote"),
            ("/endnotes", "endnote"),
        ] {
            let Some(file) = named(&self.others, files).next().map(str::to_string) else {
                continue;
            };
            let (mut page, archive) = self.page(&none);
            walk_file(archive, &file, |step| page.step(step))?;
            for (id, author, text) in page.found {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    continue;
                }
                let said = match (kind, author) {
                    ("comment", Some(who)) => format!("[comment by {who}: {text}]"),
                    ("comment", None) => format!("[comment: {text}]"),
                    _ => format!("[note: {text}]"),
                };
                notes.0.insert((kind, id), said);
            }
        }
        Ok(notes)
    }

    /// What stands at the edge of every page.
    fn edges(&mut self) -> Result<String> {
        let none = Notes::default();
        let mut out = String::new();
        for (kind, called) in [("/header", "Header"), ("/footer", "Footer")] {
            let files: Vec<String> = named(&self.others, kind).map(str::to_string).collect();
            for file in files.iter().take(6) {
                let (mut page, archive) = self.page(&none);
                walk_file(archive, file, |step| page.step(step))?;
                let text = page.blocks.pop().unwrap_or_default().text;
                let text: String = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(EDGE)
                    .collect();
                // A page number alone says nothing.
                let line = format!("[{called} of the pages: {text}]\n");
                if text.chars().any(char::is_alphabetic) && !out.contains(&line) {
                    out.push_str(&line);
                }
            }
        }
        Ok(out)
    }
}

impl Document for Word {
    fn parts(&self) -> (Parts, usize) {
        (Parts::One, 1)
    }

    fn part(&mut self, _: usize, enough: usize, seen: &mut Seen) -> Result<Part> {
        let notes = self.notes()?;
        let edges = self.edges()?;
        let main = self.main.clone();
        let (mut page, archive) = self.page(&notes);
        page.enough = enough;
        walk_file(archive, &main, |step| page.step(step))?;
        seen.hidden += page.hidden;
        seen.changes |= page.changes;
        let more = page.written > page.enough;
        let text = page.blocks.into_iter().next().unwrap_or_default().text;
        Ok(Part {
            name: String::new(),
            text: format!("{edges}{text}"),
            more,
        })
    }
}

#[derive(Default)]
struct Notes(HashMap<(&'static str, String), String>);

/// The files of a kind, which is the end of a long name.
fn named<'a>(files: &'a [Relation], kind: &'a str) -> impl Iterator<Item = &'a str> {
    files
        .iter()
        .filter(move |f| f.kind.ends_with(kind))
        .map(|f| f.target.as_str())
}

fn styles(archive: &mut Archive, file: &str) -> Result<HashMap<String, StyleOf>> {
    let mut all: HashMap<String, StyleOf> = HashMap::new();
    let mut now: Option<(String, StyleOf)> = None;
    walk_file(archive, file, |step| {
        match step {
            Step::Open("style", a) => {
                now = a.get("styleId").map(|id| (id, StyleOf::default()));
            }
            Step::Close("style") => all.extend(now.take()),
            Step::Open(name, a) => {
                if let Some((_, style)) = &mut now {
                    match name {
                        // In English whatever language it is shown in.
                        "name" => {
                            let name = a.get("val").unwrap_or_default().to_lowercase();
                            style.heading = match name.as_str() {
                                "title" => Some(1),
                                n => n
                                    .strip_prefix("heading ")
                                    .and_then(|n| n.parse().ok())
                                    .filter(|n| (1..=9).contains(n)),
                            }
                            .or(style.heading);
                        }
                        "basedOn" => style.based_on = a.get("val"),
                        "outlineLvl" => {
                            let level: Option<usize> = a.get("val").and_then(|v| v.parse().ok());
                            style.heading =
                                style.heading.or(level.filter(|l| *l < 9).map(|l| l + 1));
                        }
                        "numId" => {
                            style.list.get_or_insert_default().0 = a.get("val").unwrap_or_default();
                        }
                        "ilvl" => {
                            let level = a.get("val").and_then(|v| v.parse().ok());
                            style.list.get_or_insert_default().1 = level.unwrap_or(0);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Go::On
    })?;
    Ok(all)
}

/// Text that is being put together: that of the page, of a cell, of a box.
#[derive(Default)]
struct Block {
    text: String,
}

#[derive(Default)]
struct Paragraph {
    text: String,
    style: Option<String>,
    list: Option<(String, usize)>,
    /// The text of boxes that hang on it.
    after: String,
    shaded: bool,
}

/// Letters in one hand.
#[derive(Default)]
struct RunOf {
    hidden: bool,
    white: bool,
    tiny: bool,
    shaded: bool,
}

#[derive(Default)]
struct Table {
    rows: String,
    cells: Vec<String>,
    /// The colour behind the cell we are in.
    shaded: bool,
}

struct Page<'w> {
    styles: &'w HashMap<String, StyleOf>,
    lists: Lists,
    notes: &'w Notes,
    blocks: Vec<Block>,
    paragraphs: Vec<Paragraph>,
    runs: Vec<RunOf>,
    tables: Vec<Table>,
    list: Option<(String, usize)>,
    in_text: bool,
    /// Remarks and notes: their ids, who made them, and what they say.
    found: Vec<(String, Option<String>, String)>,
    written: usize,
    enough: usize,
    hidden: usize,
    changes: bool,
}

/// A colour that is there and is not white.
fn is_shade(a: &Attributes) -> bool {
    let fill = a.get("fill").unwrap_or_default();
    !matches!(fill.to_ascii_lowercase().as_str(), "" | "auto" | "ffffff")
}

fn is_white(colour: &str) -> bool {
    u32::from_str_radix(colour, 16).is_ok_and(|c| {
        colour.len() == 6 && [c >> 16, c >> 8 & 0xff, c & 0xff].iter().all(|p| *p > 0xf2)
    })
}

impl Page<'_> {
    fn say(&mut self, text: &str) {
        if let Some(p) = self.paragraphs.last_mut() {
            p.text.push_str(text);
        }
    }

    /// Whether what this run says is seen.
    fn is_seen(&self) -> bool {
        let Some(run) = self.runs.last() else {
            return true;
        };
        let shaded = run.shaded
            || self.paragraphs.last().is_some_and(|p| p.shaded)
            || self.tables.last().is_some_and(|t| t.shaded)
            // What colour a box has is not looked up.
            || self.paragraphs.len() > 1;
        !(run.hidden || run.tiny || run.white && !shaded)
    }

    fn step(&mut self, step: Step) -> Go {
        match step {
            Step::Open(name, a) => return self.open(name, &a),
            Step::Close(name) => self.close(name),
            Step::Text(text) if self.in_text => {
                if self.is_seen() {
                    self.say(&text);
                } else {
                    self.hidden += text.chars().filter(|c| !c.is_whitespace()).count();
                }
            }
            Step::Text(_) => {}
        }
        if self.written > self.enough && self.tables.is_empty() {
            Go::Stop
        } else {
            Go::On
        }
    }

    fn open(&mut self, name: &str, a: &Attributes) -> Go {
        let in_run = !self.runs.is_empty();
        match name {
            // The same again, for programs from before 2010; and how something
            // looked before somebody changed it.
            "Fallback" => return Go::Past,
            name if name.ends_with("PrChange") => return Go::Past,
            "p" => {
                self.paragraphs.push(Paragraph::default());
                self.list = None;
            }
            "r" => self.runs.push(RunOf::default()),
            "t" | "delText" => self.in_text = true,
            "txbxContent" => self.blocks.push(Block::default()),
            "tbl" => self.tables.push(Table::default()),
            "tc" => {
                self.blocks.push(Block::default());
                if let Some(t) = self.tables.last_mut() {
                    t.shaded = false;
                }
            }
            "comment" | "footnote" | "endnote" => {
                self.blocks.push(Block::default());
                let id = a.get("id").unwrap_or_default();
                let author = a.get("author").filter(|a| !a.trim().is_empty());
                self.found.push((id, author, String::new()));
            }
            "ins" | "moveTo" if !self.paragraphs.is_empty() && !in_run => {
                self.changes = true;
                self.say("[inserted: ");
            }
            "del" | "moveFrom" if !self.paragraphs.is_empty() && !in_run => {
                self.changes = true;
                self.say("[deleted: ");
            }
            "tab" if in_run => self.say("\t"),
            "br" | "cr" if in_run => self.say("\n"),
            "noBreakHyphen" if in_run => self.say("-"),
            "sym" if in_run => {
                let sign = match a
                    .get("char")
                    .unwrap_or_default()
                    .to_ascii_uppercase()
                    .as_str()
                {
                    // Boxes to tick, in the fonts of signs.
                    "F0FE" | "F053" | "2612" => "☒",
                    "F0FC" | "F0FB" => "✓",
                    "F0A8" | "F06F" | "2610" => "☐",
                    _ => "•",
                };
                self.say(sign);
            }
            "commentReference" => self.note("comment", a),
            "footnoteReference" => self.note("footnote", a),
            "endnoteReference" => self.note("endnote", a),
            "vanish" if in_run => self.hand(|r| r.hidden = a.is_on()),
            "color" if in_run => {
                let white = a.get("val").is_some_and(|c| is_white(&c));
                self.hand(|r| r.white = white);
            }
            // In half points.
            "sz" if in_run => {
                let size: Option<f64> = a.get("val").and_then(|v| v.parse().ok());
                self.hand(|r| r.tiny = size.is_some_and(|s| s <= 3.0));
            }
            "highlight" if in_run => {
                let on = a.is_on() && a.get("val").as_deref() != Some("white");
                self.hand(|r| r.shaded |= on);
            }
            "shd" if is_shade(a) => {
                if in_run {
                    self.hand(|r| r.shaded = true);
                } else if let Some(p) = self.paragraphs.last_mut() {
                    p.shaded = true;
                } else if let Some(t) = self.tables.last_mut() {
                    t.shaded = true;
                }
            }
            "pStyle" => {
                let style = a.get("val");
                if let Some(p) = self.paragraphs.last_mut() {
                    p.style = style;
                }
            }
            "numId" => self.list.get_or_insert_default().0 = a.get("val").unwrap_or_default(),
            "ilvl" => {
                let level = a.get("val").and_then(|v| v.parse().ok());
                self.list.get_or_insert_default().1 = level.unwrap_or(0);
            }
            _ => {}
        }
        Go::On
    }

    fn hand(&mut self, set: impl FnOnce(&mut RunOf)) {
        if let Some(run) = self.runs.last_mut() {
            set(run);
        }
    }

    fn note(&mut self, kind: &'static str, a: &Attributes) {
        let id = a.get("id").unwrap_or_default();
        if let Some(said) = self.notes.0.get(&(kind, id)) {
            let said = format!(" {said}");
            self.say(&said);
        }
    }

    fn close(&mut self, name: &str) {
        let in_run = !self.runs.is_empty();
        match name {
            "t" | "delText" => self.in_text = false,
            "r" => {
                self.runs.pop();
            }
            "pPr" => {
                if let (Some(p), Some(list)) = (self.paragraphs.last_mut(), self.list.take()) {
                    p.list = Some(list);
                }
            }
            "ins" | "moveTo" | "del" | "moveFrom" if !self.paragraphs.is_empty() && !in_run => {
                self.end_change();
            }
            "p" => {
                if let Some(p) = self.paragraphs.pop() {
                    self.paragraph(p);
                }
            }
            "txbxContent" => {
                let text = self.blocks.pop().unwrap_or_default().text;
                if let Some(p) = self.paragraphs.last_mut() {
                    p.after.push_str(&text);
                }
            }
            "tc" => {
                let text = self.blocks.pop().unwrap_or_default().text;
                if let Some(t) = self.tables.last_mut() {
                    let lines: Vec<&str> = text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect();
                    t.cells.push(lines.join(" / "));
                }
            }
            "tr" => {
                if let Some(t) = self.tables.last_mut() {
                    row(&mut t.rows, std::mem::take(&mut t.cells));
                }
            }
            "tbl" => {
                if let Some(t) = self.tables.pop()
                    && !t.rows.is_empty()
                {
                    self.put(&format!("\n{}\n", t.rows));
                }
            }
            "comment" | "footnote" | "endnote" => {
                let text = self.blocks.pop().unwrap_or_default().text;
                if let Some(found) = self.found.last_mut() {
                    found.2 = text;
                }
            }
            _ => {}
        }
    }

    /// Closes what was opened for a change, or takes it back when there is
    /// nothing in it: the end of a line was inserted, say.
    fn end_change(&mut self) {
        if let Some(p) = self.paragraphs.last_mut() {
            for start in ["[inserted: ", "[deleted: "] {
                if p.text.ends_with(start) {
                    p.text.truncate(p.text.len() - start.len());
                    return;
                }
            }
            p.text.push(']');
        }
    }

    fn put(&mut self, text: &str) {
        self.written += text.chars().count();
        if let Some(block) = self.blocks.last_mut() {
            block.text.push_str(text);
        }
    }

    fn paragraph(&mut self, p: Paragraph) {
        let mut heading = None;
        let mut list = p.list;
        // A style is made of others.
        let mut style = p.style;
        for _ in 0..10 {
            let Some(of) = style.as_ref().and_then(|s| self.styles.get(s)) else {
                break;
            };
            heading = heading.or(of.heading);
            list = list.or_else(|| of.list.clone());
            style = of.based_on.clone();
        }
        let text = p.text.trim_end();
        // The number counts also when there is nothing beside it.
        let number = list.and_then(|(id, level)| self.lists.next(&id, level));
        let mut line = String::new();
        if !text.trim().is_empty() {
            if let Some(level) = heading {
                line.push_str(&"#".repeat(level.min(6)));
                line.push(' ');
            }
            if let Some(number) = number {
                line.push_str(&number);
            }
            line.push_str(text);
        }
        line.push('\n');
        if heading.is_some() && line.len() > 1 {
            line.insert(0, '\n');
        }
        if !p.after.trim().is_empty() {
            line.push_str(p.after.trim_end());
            line.push('\n');
        }
        self.put(&line);
    }
}

/// A row of a table. One that only puts text in its place is that text.
pub fn row(rows: &mut String, cells: Vec<String>) {
    let mut there = cells.iter().filter(|c| !c.is_empty());
    match (there.next(), there.next()) {
        (None, _) => {}
        (Some(only), None) if cells[0] == *only => {
            rows.push_str(only);
            rows.push('\n');
        }
        _ => {
            rows.push_str("| ");
            rows.push_str(&cells.join(" | "));
            rows.push_str(" |\n");
        }
    }
}
