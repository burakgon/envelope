//! Spreadsheets: each row as its number and its cells, apart by tabs.

use std::io::Cursor;

use calamine::{Data, Reader as _, SheetVisible, open_workbook_from_rs};

use crate::{Document, Part, Parts, Result, Seen, Unreadable};

pub struct Sheets {
    book: calamine::Sheets<Cursor<Vec<u8>>>,
    names: Vec<(String, bool)>,
}

/// How it is written down.
pub enum Kind {
    Xlsx,
    Xlsb,
    Xls,
    Ods,
}

impl Sheets {
    pub fn open(data: Vec<u8>, kind: Kind) -> Result<Sheets> {
        use calamine::{OdsError, XlsError, XlsbError, XlsxError};
        let data = Cursor::new(data);
        let book = match kind {
            Kind::Xlsx => open_workbook_from_rs(data)
                .map(calamine::Sheets::Xlsx)
                .map_err(|e| matches!(e, XlsxError::Password)),
            Kind::Xlsb => open_workbook_from_rs(data)
                .map(calamine::Sheets::Xlsb)
                .map_err(|e| matches!(e, XlsbError::Password)),
            Kind::Xls => open_workbook_from_rs(data)
                .map(calamine::Sheets::Xls)
                .map_err(|e| matches!(e, XlsError::Password)),
            Kind::Ods => open_workbook_from_rs(data)
                .map(calamine::Sheets::Ods)
                .map_err(|e| matches!(e, OdsError::Password)),
        };
        let book = book.map_err(|locked| {
            if locked {
                Unreadable::Locked
            } else {
                Unreadable::Broken
            }
        })?;
        let names = book
            .sheets_metadata()
            .iter()
            .map(|s| (s.name.clone(), s.visible != SheetVisible::Visible))
            .collect();
        Ok(Sheets { book, names })
    }
}

impl Document for Sheets {
    fn parts(&self) -> (Parts, usize) {
        (Parts::Sheets, self.names.len())
    }

    fn part(&mut self, n: usize, enough: usize, _: &mut Seen) -> Result<Part> {
        let (name, hidden) = self.names[n].clone();
        // A chart on a sheet of its own has no cells.
        let range = self.book.worksheet_range(&name).unwrap_or_default();
        let mut named = format!("Sheet {} “{}”", n + 1, name.replace(['“', '”', '\n'], "'"));
        if hidden {
            named.push_str(" (hidden)");
        }
        let mut text = String::new();
        let mut written = 0;
        let mut more = false;
        if let (Some((top, left)), Some((bottom, right))) = (range.start(), range.end()) {
            let cell = |row: u32, column: u32| format!("{}{}", letters(column), row + 1);
            named.push_str(&format!(", {}:{}", cell(top, left), cell(bottom, right)));
            for (row, cells) in range.rows().enumerate() {
                if written > enough {
                    more = true;
                    break;
                }
                let last = cells.iter().rposition(|c| !shown(c).is_empty());
                let Some(last) = last else {
                    continue;
                };
                let mut line = (top as usize + row + 1).to_string();
                for c in &cells[..=last] {
                    line.push('\t');
                    line.push_str(&shown(c));
                }
                line.push('\n');
                written += line.chars().count();
                text.push_str(&line);
            }
        }
        Ok(Part {
            name: named,
            text,
            more,
        })
    }
}

/// `A` for the first column, `AA` for the 27th.
fn letters(mut column: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (column % 26) as u8);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    out.iter().rev().map(|b| char::from(*b)).collect()
}

/// A number with the 15 digits a spreadsheet keeps: 0.1 + 0.2 is 0.3.
fn number(f: f64) -> String {
    if f == 0.0 || !f.is_finite() {
        return "0".into();
    }
    let whole = f.abs().log10().floor() as i32;
    if !(-15..15).contains(&whole) {
        return format!("{f:e}");
    }
    let text = format!("{f:.*}", (14 - whole).clamp(0, 20) as usize);
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text,
    }
}

fn shown(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::Int(n) => n.to_string(),
        Data::Float(f) => number(*f),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Data::String(s) => one_line(s),
        Data::DateTimeIso(s) | Data::DurationIso(s) => one_line(s),
        Data::Error(e) => e.to_string(),
        Data::DateTime(at) if at.is_duration() => {
            let minutes = (at.as_f64() * 1440.0).round() as i64;
            format!("{}:{:02}", minutes / 60, minutes.abs() % 60)
        }
        Data::DateTime(at) => {
            let (year, month, day, hour, minute, second, _) = at.to_ymd_hms_milli();
            let date = format!("{year}-{month:02}-{day:02}");
            match (hour, minute, second) {
                (0, 0, 0) => date,
                // Below one day, it is a time.
                (h, m, _) if at.as_f64() < 1.0 => format!("{h:02}:{m:02}"),
                (h, m, 0) => format!("{date} {h:02}:{m:02}"),
                (h, m, s) => format!("{date} {h:02}:{m:02}:{s:02}"),
            }
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_written_as_people_see_them() {
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(1234.5), "1234.5");
        assert_eq!(number(-20.0), "-20");
        assert_eq!(number(1e20), "1e20");
        assert_eq!(number(0.0), "0");
        assert_eq!(
            [0, 25, 26, 701, 702].map(letters),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
        assert_eq!(shown(&Data::String("two\nlines ".into())), "two lines");
    }
}
