//! The numbers in front of paragraphs, which Word counts as it shows them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::xml::{Go, Step, walk_file};
use crate::{Archive, Result};

const LEVELS: usize = 9;

#[derive(Clone)]
struct Level {
    start: u32,
    format: String,
    /// `%1.%2)`: the numbers of the levels among other characters.
    text: String,
}

impl Default for Level {
    fn default() -> Level {
        Level {
            start: 1,
            format: "decimal".into(),
            text: String::new(),
        }
    }
}

#[derive(Default)]
struct Kinds {
    /// How the levels of a list look, by its abstract id.
    looks: HashMap<String, Vec<Level>>,
    /// Which of them a list has, and where it starts otherwise.
    lists: HashMap<String, (String, HashMap<usize, u32>)>,
}

/// How far each list is.
#[derive(Default)]
pub struct Lists {
    kinds: Rc<Kinds>,
    counts: HashMap<String, [Option<u32>; LEVELS]>,
    begun: Vec<String>,
}

impl Lists {
    pub fn read(archive: &mut Archive, file: &str) -> Result<Lists> {
        let mut kinds = Kinds::default();
        let mut look: Option<(String, Vec<Level>)> = None;
        let mut list: Option<(String, String, HashMap<usize, u32>)> = None;
        let mut level = 0usize;
        walk_file(archive, file, |step| {
            let number = |a: &crate::xml::Attributes, name| {
                a.get(name).and_then(|v| v.parse::<usize>().ok())
            };
            match step {
                Step::Open("abstractNum", a) => {
                    let id = a.get("abstractNumId").unwrap_or_default();
                    look = Some((id, vec![Level::default(); LEVELS]));
                }
                Step::Close("abstractNum") => kinds.looks.extend(look.take()),
                Step::Open("num", a) => {
                    let id = a.get("numId").unwrap_or_default();
                    list = Some((id, String::new(), HashMap::new()));
                }
                Step::Close("num") => {
                    if let Some((id, look, starts)) = list.take() {
                        kinds.lists.insert(id, (look, starts));
                    }
                }
                Step::Open("abstractNumId", a) => {
                    if let Some(list) = &mut list {
                        list.1 = a.get("val").unwrap_or_default();
                    }
                }
                Step::Open("lvl" | "lvlOverride", a) => {
                    level = number(&a, "ilvl").unwrap_or(0).min(LEVELS - 1);
                }
                Step::Open("startOverride", a) => {
                    if let (Some(list), Some(n)) = (&mut list, number(&a, "val")) {
                        list.2.insert(level, n as u32);
                    }
                }
                Step::Open(name @ ("start" | "numFmt" | "lvlText"), a) => {
                    // One that a list has instead of its look's is rare.
                    if let (Some((_, levels)), Some(value)) = (&mut look, a.get("val")) {
                        let level = &mut levels[level];
                        match name {
                            "start" => level.start = value.parse().unwrap_or(1),
                            "numFmt" => level.format = value,
                            _ => level.text = value,
                        }
                    }
                }
                _ => {}
            }
            Go::On
        })?;
        Ok(Lists {
            kinds: Rc::new(kinds),
            ..Lists::default()
        })
    }

    /// The same lists from the beginning.
    pub fn fresh(&self) -> Lists {
        Lists {
            kinds: self.kinds.clone(),
            ..Lists::default()
        }
    }

    /// What stands in front of the next paragraph of this list, with a space
    /// after it; nothing for a list there is not, such as 0, which means none.
    pub fn next(&mut self, id: &str, level: usize) -> Option<String> {
        let (look, starts) = self.kinds.lists.get(id)?;
        let levels = self.kinds.looks.get(look)?;
        let level = level.min(LEVELS - 1);
        // Lists that look the same go on counting together, unless one says
        // where it starts.
        let counts = self.counts.entry(look.clone()).or_default();
        if !self.begun.contains(&id.to_string()) {
            self.begun.push(id.to_string());
            for (level, start) in starts {
                counts[*level] = Some(start.saturating_sub(1));
                counts[level + 1..].fill(None);
            }
        }
        for (above, count) in counts.iter_mut().enumerate().take(level) {
            count.get_or_insert(levels[above].start);
        }
        let start = levels[level].start;
        counts[level] = Some(counts[level].map_or(start, |n| n.saturating_add(1)));
        counts[level + 1..].fill(None);

        let indent = "  ".repeat(level);
        let shown = &levels[level];
        if shown.format == "bullet" {
            return Some(format!("{indent}- "));
        }
        if shown.format == "none" || shown.text.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut signs = shown.text.chars().peekable();
        while let Some(c) = signs.next() {
            match (c, signs.peek().and_then(|d| d.to_digit(10))) {
                ('%', Some(n @ 1..=9)) => {
                    signs.next();
                    let n = n as usize - 1;
                    let count = counts[n].unwrap_or(levels[n].start);
                    out.push_str(&number(count, &levels[n].format));
                }
                _ => out.push(c),
            }
        }
        Some(format!("{} ", out.trim()))
    }
}

fn number(n: u32, format: &str) -> String {
    match format {
        "lowerLetter" => letters(n).to_lowercase(),
        "upperLetter" => letters(n),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "decimalZero" => format!("{n:02}"),
        "ordinal" => format!("{n}."),
        _ => n.to_string(),
    }
}

/// A … Z, AA, BB: Word repeats the letter.
fn letters(n: u32) -> String {
    let n = n.max(1) - 1;
    let c = char::from(b'A' + (n % 26) as u8);
    c.to_string().repeat((n / 26 + 1).min(20) as usize)
}

fn roman(n: u32) -> String {
    const SIGNS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut left = n.min(9999);
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while left >= value {
            out.push_str(sign);
            left -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_in_word() {
        assert_eq!(number(4, "lowerRoman"), "iv");
        assert_eq!(number(1994, "upperRoman"), "MCMXCIV");
        assert_eq!(number(3, "lowerLetter"), "c");
        assert_eq!(number(28, "upperLetter"), "BB");
        assert_eq!(number(7, "decimalZero"), "07");
    }
}
