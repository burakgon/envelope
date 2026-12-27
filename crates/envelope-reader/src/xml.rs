//! The XML in office files, step by step: names without their prefixes, and
//! text with its characters written out.

use std::borrow::Cow;
use std::io::{BufReader, Read};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::{Archive, Result, Unreadable};

/// Bytes of one file in a document, unpacked. A document that is all text has
/// a few.
const LARGEST: u64 = 300 << 20;

pub enum Step<'a> {
    Open(&'a str, Attributes<'a>),
    Close(&'a str),
    Text(Cow<'a, str>),
}

pub struct Attributes<'a>(&'a BytesStart<'a>);

impl Attributes<'_> {
    /// By its name without a prefix.
    pub fn get(&self, name: &str) -> Option<String> {
        self.0
            .attributes()
            .flatten()
            .find(|a| a.key.local_name().as_ref() == name)
            .and_then(|a| {
                a.normalized_value(XmlVersion::Implicit1_0)
                    .ok()
                    .map(Cow::into_owned)
            })
    }

    /// All of this name, whatever their prefixes.
    pub fn all(&self, name: &str) -> Vec<String> {
        self.0
            .attributes()
            .flatten()
            .filter(|a| a.key.local_name().as_ref() == name)
            .filter_map(|a| {
                a.normalized_value(XmlVersion::Implicit1_0)
                    .ok()
                    .map(Cow::into_owned)
            })
            .collect()
    }

    /// Whether something that is on by its name alone is.
    pub fn is_on(&self) -> bool {
        !matches!(
            self.get("val").as_deref(),
            Some("0" | "false" | "off" | "none")
        )
    }
}

/// What to do after a step.
#[derive(PartialEq, Eq)]
pub enum Go {
    On,
    /// Past what was just opened.
    Past,
    Stop,
}

pub fn walk(from: impl Read, mut each: impl FnMut(Step) -> Go) -> Result<()> {
    let mut reader = Reader::from_reader(BufReader::with_capacity(64 << 10, from.take(LARGEST)));
    let config = reader.config_mut();
    config.expand_empty_elements = true;
    config.check_end_names = false;
    let mut buffer = Vec::new();
    // How deep we are in something that is passed over.
    let mut past = 0usize;
    loop {
        buffer.clear();
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|_| Unreadable::Broken)?;
        if past > 0 {
            match event {
                Event::Start(_) => past += 1,
                Event::End(_) => past -= 1,
                Event::Eof => return Ok(()),
                _ => {}
            }
            continue;
        }
        let go = match &event {
            Event::Start(e) => each(Step::Open(e.local_name().as_ref(), Attributes(e))),
            Event::End(e) => each(Step::Close(e.local_name().as_ref())),
            Event::Text(e) => each(Step::Text(e.xml10_content())),
            Event::CData(e) => each(Step::Text(e.xml10_content())),
            Event::GeneralRef(e) => {
                let c = match e.xml10_content().as_ref() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => e.resolve_char_ref().ok().flatten(),
                };
                match c {
                    Some(c) => each(Step::Text(Cow::Owned(c.to_string()))),
                    None => Go::On,
                }
            }
            Event::Eof => return Ok(()),
            _ => Go::On,
        };
        match go {
            Go::On => {}
            Go::Past => past = 1,
            Go::Stop => return Ok(()),
        }
    }
}

/// Goes through a file of the archive; nothing happens when it is not there.
pub fn walk_file(archive: &mut Archive, name: &str, each: impl FnMut(Step) -> Go) -> Result<()> {
    match archive.by_name(name) {
        Ok(file) => walk(file, each),
        Err(zip::result::ZipError::FileNotFound) => Ok(()),
        Err(_) => Err(Unreadable::Broken),
    }
}

/// What a file of the archive begins with.
pub fn root(archive: &mut Archive, name: &str) -> Result<Option<String>> {
    let mut root = None;
    walk_file(archive, name, |step| match step {
        Step::Open(name, _) => {
            root = Some(name.to_string());
            Go::Stop
        }
        _ => Go::On,
    })?;
    Ok(root)
}

/// Where the relations of a file lead, by their ids: names in the archive.
/// Those of the whole archive are the ones of no file.
pub fn relations(archive: &mut Archive, name: &str) -> Result<Vec<Relation>> {
    let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
    let mut out = Vec::new();
    let list = format!("{dir}/_rels/{file}.rels");
    walk_file(archive, list.trim_start_matches('/'), |step| {
        if let Step::Open("Relationship", a) = step
            && let (Some(id), Some(target)) = (a.get("Id"), a.get("Target"))
            && a.get("TargetMode").as_deref() != Some("External")
        {
            out.push(Relation {
                id,
                kind: a.get("Type").unwrap_or_default(),
                target: resolved(dir, &target),
            });
        }
        Go::On
    })?;
    Ok(out)
}

pub struct Relation {
    pub id: String,
    /// The end of it says what the target is.
    pub kind: String,
    pub target: String,
}

/// `../notes/n1.xml` seen from `ppt/slides` is `ppt/notes/n1.xml`.
fn resolved(dir: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            step => parts.push(step),
        }
    }
    parts.join("/")
}
