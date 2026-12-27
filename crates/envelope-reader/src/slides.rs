//! PowerPoint: the text of each slide, and what the speaker noted down.

use crate::word::row;
use crate::xml::{Go, Step, relations, walk_file};
use crate::{Archive, Document, Part, Parts, Result, Seen};

pub struct Slides {
    archive: Archive,
    /// The files of the slides, in the order they are shown.
    files: Vec<String>,
}

impl Slides {
    pub fn open(mut archive: Archive, main: &str) -> Result<Slides> {
        let relations = relations(&mut archive, main)?;
        let mut files = Vec::new();
        walk_file(&mut archive, main, |step| {
            if let Step::Open("sldId", a) = step {
                // `id` and `r:id`: the second one leads somewhere.
                let leads = a.all("id");
                let file = relations.iter().find(|r| leads.contains(&r.id));
                files.extend(file.map(|r| r.target.clone()));
            }
            Go::On
        })?;
        Ok(Slides { archive, files })
    }
}

impl Document for Slides {
    fn parts(&self) -> (Parts, usize) {
        (Parts::Slides, self.files.len())
    }

    fn part(&mut self, n: usize, _: usize, _: &mut Seen) -> Result<Part> {
        let file = self.files[n].clone();
        let mut slide = Slide::default();
        walk_file(&mut self.archive, &file, |step| slide.step(step))?;
        let mut name = format!("Slide {}", n + 1);
        if slide.hidden {
            name.push_str(" (hidden)");
        }
        let mut text = slide.text;
        let notes = relations(&mut self.archive, &file)?
            .into_iter()
            .find(|r| r.kind.ends_with("/notesSlide"));
        if let Some(notes) = notes {
            let mut page = Slide {
                notes: true,
                ..Slide::default()
            };
            walk_file(&mut self.archive, &notes.target, |step| page.step(step))?;
            if !page.text.trim().is_empty() {
                text.push_str(&format!("[Notes: {}]\n", page.text.trim()));
            }
        }
        Ok(Part {
            name,
            text,
            more: false,
        })
    }
}

#[derive(Default)]
struct Slide {
    text: String,
    hidden: bool,
    /// These are the speaker's notes, with a picture of the slide.
    notes: bool,
    paragraph: String,
    in_text: bool,
    /// What a box is for: its title, the number of the slide.
    kind: String,
    /// The rows of a table, and the cells of the one we are in.
    table: Option<(String, Vec<String>)>,
    cell: Option<String>,
}

impl Slide {
    fn step(&mut self, step: Step) -> Go {
        match step {
            Step::Open(name, a) => match name {
                "Fallback" => return Go::Past,
                "sld" => self.hidden = a.get("show").is_some_and(|s| s == "0" || s == "false"),
                "sp" | "graphicFrame" => self.kind.clear(),
                "ph" => {
                    self.kind = a.get("type").unwrap_or_default();
                    let edge = matches!(self.kind.as_str(), "sldNum" | "dt" | "ftr" | "hdr");
                    let others = self.notes && self.kind != "body";
                    if edge || others {
                        self.kind = "none".into();
                    }
                }
                "t" => self.in_text = true,
                "br" => self.paragraph.push('\n'),
                "tab" if self.in_text => self.paragraph.push('\t'),
                "tbl" => self.table = Some(Default::default()),
                "tc" => self.cell = Some(String::new()),
                _ => {}
            },
            Step::Close(name) => match name {
                "t" => self.in_text = false,
                "p" => self.end_paragraph(),
                "tc" => {
                    if let (Some((_, cells)), Some(cell)) = (&mut self.table, self.cell.take()) {
                        cells.push(cell);
                    }
                }
                "tr" => {
                    if let Some((rows, cells)) = &mut self.table {
                        row(rows, std::mem::take(cells));
                    }
                }
                "tbl" => {
                    if let Some((rows, _)) = self.table.take() {
                        self.text.push_str(&rows);
                    }
                }
                _ => {}
            },
            Step::Text(text) if self.in_text => self.paragraph.push_str(&text),
            Step::Text(_) => {}
        }
        Go::On
    }

    fn end_paragraph(&mut self) {
        let said = std::mem::take(&mut self.paragraph);
        let said = said.trim();
        if said.is_empty() || self.kind == "none" {
            return;
        }
        if let Some(cell) = &mut self.cell {
            if !cell.is_empty() {
                cell.push_str(" / ");
            }
            cell.push_str(&said.split_whitespace().collect::<Vec<_>>().join(" "));
            return;
        }
        if matches!(self.kind.as_str(), "title" | "ctrTitle") {
            self.text.push_str("# ");
        }
        self.text.push_str(said);
        self.text.push('\n');
    }
}
