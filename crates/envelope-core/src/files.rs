//! Opening saved messages (`.eml`) and calendar files (`.ics`) handed to the
//! app by the file manager.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use chrono_tz::Tz;
use envelope_ical::{Event, EventTime};
use serde::Serialize;

use crate::db::calendar as cdb;
use crate::db::mail;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::mime;
use crate::model::{Address, EngineEvent};
use crate::uploads::safe_file_name;

/// Files larger than this are not opened (a message this size would not
/// be accepted by any mail server either).
const MAX_FILE: u64 = 200 * 1024 * 1024;
/// How many people are read from a file. Address books stop earlier (Google's
/// at 25,000 contacts).
const MAX_CONTACTS: usize = 50_000;
/// How many events are read from a file: decades of a very full calendar.
const MAX_EVENTS: usize = 50_000;
/// How large the text of a message may get by the pictures put into it: more
/// than mail servers let through. A few kilobytes of text can name the same
/// picture a thousand times.
const MAX_EMBEDDED: usize = 100 << 20;
/// The same on a server, which many share: a message of 25 MB with every
/// picture in its place.
const HOSTED_EMBEDDED: usize = 30 << 20;

/// What a file turned out to contain.
#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OpenedFile {
    Message(FileMessage),
    Calendar(FileCalendar),
    Contacts(FileContacts),
}

/// A message read from a file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMessage {
    pub path: String,
    pub subject: String,
    pub from: Option<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub date: i64,
    /// Inline pictures are embedded as `data:` URLs.
    pub html: Option<String>,
    pub text: Option<String>,
    pub attachments: Vec<FileAttachment>,
    /// The message was encrypted and is shown decrypted.
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAttachment {
    pub part_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
}

/// The events of a calendar file, ready to be added to a calendar.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCalendar {
    pub path: String,
    /// `X-WR-CALNAME`, when the file names its calendar.
    pub name: Option<String>,
    pub events: Vec<FileEvent>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEvent {
    pub uid: String,
    pub summary: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: Option<String>,
    pub recurring: bool,
    /// Already on one of the user's calendars.
    pub exists: bool,
}

/// The people in a vCard file, ready to be added to an address book.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContacts {
    pub path: String,
    pub contacts: Vec<FileContact>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContact {
    /// Position in the file, for choosing which to add.
    pub index: usize,
    pub name: String,
    pub email: Option<String>,
    pub organization: Option<String>,
    /// Someone with this address is already in an address book.
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub added: usize,
    /// Events that were already on a calendar.
    pub skipped: usize,
}

enum Kind {
    Message,
    Calendar,
    Contacts,
}

fn kind_of(path: &Path, data: &[u8]) -> Option<Kind> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "eml" | "mht" | "mhtml" => return Some(Kind::Message),
        "ics" | "ical" | "icalendar" | "ifb" | "vcs" => return Some(Kind::Calendar),
        // Address book exports (Gmail, Outlook, Thunderbird).
        "vcf" | "vcard" | "csv" => return Some(Kind::Contacts),
        _ => {}
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(4096)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    let upper = head.to_ascii_uppercase();
    if upper.starts_with("BEGIN:VCALENDAR") {
        return Some(Kind::Calendar);
    }
    if upper.starts_with("BEGIN:VCARD") {
        return Some(Kind::Contacts);
    }
    // A message starts with header lines.
    let first = head.lines().next().unwrap_or("");
    let looks_like_header = first
        .split_once(':')
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains(' '));
    looks_like_header.then_some(Kind::Message)
}

/// Reads a file the person knows as `shown`.
async fn read(path: &Path, shown: &Path) -> Result<Vec<u8>> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|_| Error::NotFound(format!("{} could not be opened.", shown.display())))?;
    if meta.len() > MAX_FILE {
        return Err(Error::Invalid("This file is too large to open.".into()));
    }
    Ok(tokio::fs::read(path).await?)
}

/// Puts the message's own pictures into its text, as `data:` URLs.
fn embed_inline_parts(
    html: &str,
    raw: &[u8],
    parts: &[mail::AttachmentMeta],
    hosted: bool,
) -> String {
    let pictures: HashMap<&str, &mail::AttachmentMeta> = parts
        .iter()
        .rev()
        .filter(|p| p.mime_type.starts_with("image/"))
        .filter_map(|p| Some((p.content_id.as_deref()?, p)))
        .collect();
    if pictures.is_empty() {
        return html.to_string();
    }
    let Some(message) = mime::Parts::of(raw) else {
        return html.to_string();
    };
    let load = |p: &&mail::AttachmentMeta| Some((p.mime_type.clone(), message.get(&p.part_id)?));
    embed_pictures(html, &pictures, hosted, load)
}

/// Where a text refers to one of `ids` by `cid:`, and to which. A reference is
/// whole: not one that only begins a longer one (`cid:part1` in `cid:part10`).
pub(crate) fn references<'a, T>(
    html: &'a str,
    ids: &'a HashMap<&str, T>,
) -> impl Iterator<Item = (std::ops::Range<usize>, &'a T)> {
    let ends = |c: char| !(c.is_alphanumeric() || "._@-$%+=".contains(c));
    html.match_indices("cid:").filter_map(move |(start, _)| {
        let from = start + "cid:".len();
        let rest = &html[from..];
        // Few ids have other characters in them, and then few.
        let mut stops = rest.match_indices(ends).map(|(i, _)| i).chain([rest.len()]);
        let found = stops
            .by_ref()
            .take(5)
            .find_map(|n| Some((n, ids.get(&rest[..n])?)));
        found.map(|(n, id)| (start..from + n, id))
    })
}

/// Puts pictures as `data:` URLs in the place of the references to them.
/// `load` gives the type and the content of one. Those that make the text
/// larger than [`MAX_EMBEDDED`] are left out.
pub(crate) fn embed_pictures<T>(
    html: &str,
    ids: &HashMap<&str, T>,
    hosted: bool,
    load: impl Fn(&T) -> Option<(String, Vec<u8>)>,
) -> String {
    let most = if hosted {
        HOSTED_EMBEDDED
    } else {
        MAX_EMBEDDED
    };
    let mut room = most.saturating_sub(html.len());
    let mut left_out = HashSet::new();
    let mut out = String::with_capacity(html.len());
    let mut done = 0;
    for (at, id) in references(html, ids) {
        let reference = &html[at.clone()];
        if at.start < done || left_out.contains(reference) {
            continue;
        }
        let picture = load(id).map(|(kind, data)| (format!("data:{kind};base64,"), data));
        let size = |(kind, data): &(String, Vec<u8>)| kind.len() + data.len().div_ceil(3) * 4;
        let Some((kind, data)) = picture.filter(|p| size(p) <= room) else {
            left_out.insert(reference);
            continue;
        };
        out.push_str(&html[done..at.start]);
        let before = out.len();
        out.push_str(&kind);
        base64::engine::general_purpose::STANDARD.encode_string(data, &mut out);
        room -= out.len() - before;
        done = at.end;
    }
    out.push_str(&html[done..]);
    out
}

/// A copy of an imported event that cannot send anything: the guests and
/// organizer are dropped (a calendar server would otherwise mail them
/// invitations).
fn importable(mut event: Event, tz: &envelope_ical::TzContext, here: Tz) -> Event {
    // A changed occurrence without its series is an event of its own.
    event.uid = import_uid(&event, tz, here);
    event.recurrence_id = None;
    event.attendees.clear();
    event.organizer = None;
    utc_where_unknown(&mut event, tz, here);
    event
}

/// The UID an event is added under: its own, or for a lone changed
/// occurrence one of its own (several can share their series' UID). `here`
/// is the person's zone.
fn import_uid(event: &Event, tz: &envelope_ical::TzContext, here: Tz) -> String {
    match &event.recurrence_id {
        Some(rid) => format!(
            "{}-{}",
            event.uid,
            envelope_ical::to_utc(rid, tz, here).timestamp()
        ),
        None => event.uid.clone(),
    }
}

/// Times in zones without an IANA name become UTC, so that they keep their
/// instant wherever the event is stored. `here` is the person's zone.
pub(crate) fn utc_where_unknown(event: &mut Event, tz: &envelope_ical::TzContext, here: Tz) {
    let fix = |time: &mut EventTime| {
        if let EventTime::Zoned { tzid, .. } = time
            && tzid.parse::<chrono_tz::Tz>().is_err()
        {
            // A known zone under another name keeps its clock changes.
            if let Some(zone) = envelope_ical::resolve_tzid(tzid) {
                *tzid = zone.name().to_owned();
            } else {
                *time = EventTime::Utc {
                    at: envelope_ical::to_utc(time, tz, here),
                };
            }
        }
    };
    fix(&mut event.start);
    fix(&mut event.end);
}

/// The events of a calendar file worth adding: series and single events,
/// plus changed occurrences whose series is not in the file.
fn file_events(data: &envelope_ical::CalendarData) -> Vec<&Event> {
    let whole: HashSet<&str> = data
        .events
        .iter()
        .filter(|e| e.recurrence_id.is_none())
        .map(|e| e.uid.as_str())
        .collect();
    data.events
        .iter()
        .filter(|e| e.recurrence_id.is_none() || !whole.contains(e.uid.as_str()))
        .take(MAX_EVENTS)
        .collect()
}

impl Engine {
    /// Whether an event from a file is already on one of the user's own
    /// calendars (subscribed feeds do not count).
    fn already_on_calendar(&self, event: &Event, tz: &envelope_ical::TzContext) -> Result<bool> {
        let uid = import_uid(event, tz, self.time_zone());
        self.db.read(|c| {
            Ok(cdb::on_own_calendar(c, &uid, true)?
                // A lone occurrence whose whole series is already there.
                || (event.recurrence_id.is_some()
                    && cdb::on_own_calendar(c, &event.uid, false)?))
        })
    }

    /// Reads a message or calendar file. This and the other functions here
    /// take the path as the interface has it ([`Engine::local_file`]).
    pub async fn open_file(&self, path: &Path) -> Result<OpenedFile> {
        let _large = self.large().await;
        let data = self.read_given(path).await?;
        let display = path.to_string_lossy().into_owned();
        match kind_of(path, &data) {
            Some(Kind::Message) => {
                let decrypted = self.decrypt_file_message(&data).await?;
                self.heavy(|| self.message_of(display, &data, decrypted)).await?
            }
            Some(Kind::Calendar) => self.heavy(|| self.calendar_of(display, &data)).await?,
            Some(Kind::Contacts) => self.heavy(|| self.contacts_of(display, &data)).await?,
            None => Err(Error::Invalid(
                "Envelope opens saved messages (.eml), calendar files (.ics), contact cards (.vcf) and contact lists (.csv).".into(),
            )),
        }
    }

    /// The message in a file, with its content when it was `decrypted`.
    fn message_of(
        &self,
        path: String,
        data: &[u8],
        decrypted: Option<Vec<u8>>,
    ) -> Result<OpenedFile> {
        let unreadable = || Error::Invalid("This file is not a readable message.".into());
        let (meta, outer_body) = mime::parse_full(data).ok_or_else(unreadable)?;
        // Encrypted mail is shown from its decrypted content, whose
        // protected headers carry the real subject.
        let content = decrypted.as_deref().unwrap_or(data);
        let (inner, body) = match &decrypted {
            Some(d) => mime::parse_full(d).ok_or_else(unreadable)?,
            None => (meta.clone(), outer_body),
        };
        let html = body
            .html
            .as_deref()
            .map(|h| embed_inline_parts(h, content, &body.attachments, self.hosted));
        let shown = [&html, &body.text].into_iter().flatten();
        let size: usize = shown.map(|text| crate::mail_api::in_json(text)).sum();
        if self.hosted && size > crate::mail_api::MAX_ANSWER {
            return Err(Error::Invalid(
                "This message is too large to be shown.".into(),
            ));
        }
        let subject = if decrypted.is_some() && !inner.subject.is_empty() {
            inner.subject
        } else {
            meta.subject
        };
        Ok(OpenedFile::Message(FileMessage {
            path,
            subject,
            from: meta.from,
            to: meta.to,
            cc: meta.cc,
            reply_to: meta.reply_to,
            date: meta.date,
            html,
            text: body.text,
            attachments: body
                .attachments
                .into_iter()
                .filter(|a| !a.inline && !envelope_smime::mime::is_smime_type(&a.mime_type))
                .map(|a| FileAttachment {
                    part_id: a.part_id,
                    filename: a.filename,
                    mime_type: a.mime_type,
                    size: a.size,
                })
                .collect(),
            // Opaque S/MIME signed data is unwrapped too, but not
            // encrypted.
            encrypted: decrypted.is_some()
                && crate::crypto::Protection::detect(data)
                    .is_some_and(crate::crypto::Protection::is_encrypted),
        }))
    }

    /// The events in a calendar file.
    fn calendar_of(&self, path: String, data: &[u8]) -> Result<OpenedFile> {
        let here = self.time_zone();
        let none = || Error::Invalid("This file has no calendar events.".into());
        let cal = envelope_ical::parse_calendar_bytes(data).map_err(|_| none())?;
        let name = cal
            .components
            .iter()
            .find(|c| c.is("VCALENDAR"))
            .and_then(|c| c.value("X-WR-CALNAME"))
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        let mut events = Vec::new();
        for event in file_events(&cal) {
            let exists = self.already_on_calendar(event, &cal.tz)?;
            events.push(FileEvent {
                uid: import_uid(event, &cal.tz, here),
                summary: event.summary.clone(),
                start: envelope_ical::to_utc(&event.start, &cal.tz, here).timestamp_millis(),
                end: envelope_ical::to_utc(&event.end, &cal.tz, here).timestamp_millis(),
                all_day: event.is_all_day(),
                location: event.location.clone(),
                recurring: event.is_recurring(),
                exists,
            });
        }
        if events.is_empty() {
            return Err(none());
        }
        Ok(OpenedFile::Calendar(FileCalendar { path, name, events }))
    }

    /// The people in a file.
    fn contacts_of(&self, path: String, data: &[u8]) -> Result<OpenedFile> {
        let contacts = file_contacts(data)?;
        let known = self.contacts_known(&contacts)?;
        Ok(OpenedFile::Contacts(FileContacts {
            path,
            contacts: contacts
                .iter()
                .zip(known)
                .enumerate()
                .map(|(index, (c, exists))| FileContact {
                    index,
                    name: crate::contacts::display_name(c),
                    email: c.emails.first().map(|e| e.value.clone()),
                    organization: c.organization.clone(),
                    exists,
                })
                .collect(),
        }))
    }

    /// The events of a calendar file to add (all, or those with `uids`), and
    /// how many are left out because they are on a calendar already.
    fn new_events(
        &self,
        data: &[u8],
        uids: Option<&HashSet<String>>,
    ) -> Result<(Vec<Event>, usize)> {
        let here = self.time_zone();
        let cal = envelope_ical::parse_calendar_bytes(data)
            .map_err(|_| Error::Invalid("This file has no calendar events.".into()))?;
        let mut seen = HashSet::new();
        let (mut events, mut skipped) = (Vec::new(), 0);
        for event in file_events(&cal) {
            let uid = import_uid(event, &cal.tz, here);
            if uids.is_some_and(|u| !u.contains(&uid)) {
                continue;
            }
            // A file can have the same event twice.
            if !seen.insert(uid) || self.already_on_calendar(event, &cal.tz)? {
                skipped += 1;
                continue;
            }
            events.push(importable(event.clone(), &cal.tz, here));
        }
        Ok((events, skipped))
    }

    /// Adds the events of a calendar file to a calendar, skipping those
    /// already on one. With `uids`, only those events are added.
    pub async fn import_calendar_file(
        &self,
        path: &Path,
        calendar_id: i64,
        uids: Option<Vec<String>>,
    ) -> Result<ImportResult> {
        let uids: Option<HashSet<String>> = uids.map(|u| u.into_iter().collect());
        let target = self.db.read(|c| cdb::get_calendar(c, calendar_id))?;
        if target.read_only {
            return Err(Error::Invalid("This calendar is read-only.".into()));
        }
        let (events, skipped) = {
            let _large = self.large().await;
            let data = self.read_given(path).await?;
            self.heavy(|| self.new_events(&data, uids.as_ref()))
                .await??
        };
        let mut result = ImportResult { added: 0, skipped };
        for event in events {
            crate::sync::calendar::write_create(self, &target, &event, false).await?;
            result.added += 1;
        }
        if result.added > 0 {
            self.emit(EngineEvent::CalendarChanged {
                calendar_ids: vec![calendar_id],
            });
        }
        Ok(result)
    }

    /// Adds the people of a vCard file (or only those at `indices`) to an
    /// address book, leaving out the ones already known.
    pub async fn import_contacts_file(
        &self,
        path: &Path,
        book_id: i64,
        indices: Option<Vec<usize>>,
    ) -> Result<ImportResult> {
        let indices: Option<HashSet<usize>> = indices.map(|i| i.into_iter().collect());
        let contacts = {
            let _large = self.large().await;
            let data = self.read_given(path).await?;
            self.heavy(|| file_contacts(&data)).await??
        };
        let chosen: Vec<_> = contacts
            .into_iter()
            .enumerate()
            .filter(|(i, _)| indices.as_ref().is_none_or(|wanted| wanted.contains(i)))
            .map(|(_, c)| c)
            .collect();
        let (added, skipped) = self.import_contacts(book_id, chosen).await?;
        Ok(ImportResult { added, skipped })
    }

    /// Reads the file behind a path of the interface.
    async fn read_given(&self, path: &Path) -> Result<Vec<u8>> {
        let file = self.given_file(path)?;
        read(&file, self.shown_file(path)).await
    }

    /// Writes an attachment of a message file to the cache and returns its
    /// path, for opening or saving it (hosted: `<id>/<name>` in
    /// [`Engine::files_dir`]).
    pub async fn file_part(&self, path: &Path, part_id: &str) -> Result<PathBuf> {
        let _large = self.large().await;
        let mut data = self.read_given(path).await?;
        if let Some(decrypted) = self.decrypt_file_message(&data).await? {
            data = decrypted;
        }
        let find = || {
            let (_, body) = mime::parse_full(&data)
                .ok_or_else(|| Error::Invalid("This file is not a readable message.".into()))?;
            let mut parts = body.attachments.into_iter();
            let part = parts.find(|a| a.part_id == part_id);
            part.zip(mime::extract_part(&data, part_id))
                .ok_or_else(|| Error::NotFound("attachment".into()))
        };
        let (part, bytes) = self.heavy(find).await??;
        let out = if self.hosted {
            self.new_file(&part.filename)?.1
        } else {
            let dir = self
                .files_dir()
                .join(format!(
                    "{:016x}",
                    fxhash(path.to_string_lossy().as_bytes())
                ))
                .join(part_id.replace(':', "-"));
            tokio::fs::create_dir_all(&dir).await?;
            dir.join(safe_file_name(&part.filename))
        };
        tokio::fs::write(&out, bytes).await?;
        Ok(out)
    }
}

/// The people of a vCard file (contact groups left out) or of a CSV export.
fn file_contacts(data: &[u8]) -> Result<Vec<envelope_ical::Contact>> {
    // Unfolded, with older cards' legacy character sets decoded.
    let text = envelope_ical::decode_bytes(data);
    let mut people = Vec::new();
    if !text.to_ascii_uppercase().contains("BEGIN:VCARD") {
        let text = crate::contacts::csv::decode(data);
        if crate::contacts::csv::looks_like_contacts(&text) {
            people = crate::contacts::csv::parse(&text, MAX_CONTACTS);
        }
    }
    for card in split_vcards(&text) {
        if let Ok((contact, kind)) = envelope_ical::vcard::parse_vcard_with_kind(card)
            && !kind.is_some_and(|k| k.eq_ignore_ascii_case("group"))
        {
            people.push(contact);
        }
    }
    if people.is_empty() {
        return Err(Error::Invalid("This file has no contacts.".into()));
    }
    Ok(people)
}

/// The `BEGIN:VCARD` … `END:VCARD` blocks of a file, [`MAX_CONTACTS`] of
/// them.
fn split_vcards(text: &str) -> Vec<&str> {
    let upper = text.to_ascii_uppercase();
    let mut cards = Vec::new();
    let mut from = 0;
    while cards.len() < MAX_CONTACTS
        && let Some(start) = upper[from..].find("BEGIN:VCARD").map(|i| from + i)
    {
        let Some(end) = upper[start..]
            .find("END:VCARD")
            .map(|i| start + i + "END:VCARD".len())
        else {
            break;
        };
        cards.push(&text[start..end]);
        from = end;
    }
    cards
}

/// A stable 64-bit FNV-1a hash, to give each opened file its own folder.
fn fxhash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_files_by_name_and_content() {
        assert!(matches!(
            kind_of(Path::new("a.EML"), b""),
            Some(Kind::Message)
        ));
        assert!(matches!(
            kind_of(Path::new("invite"), b"\xef\xbb\xbfBEGIN:VCALENDAR\r\n"),
            Some(Kind::Calendar)
        ));
        assert!(matches!(
            kind_of(
                Path::new("saved"),
                b"Return-Path: <a@b.c>\r\nSubject: x\r\n\r\nhi"
            ),
            Some(Kind::Message)
        ));
        assert!(kind_of(Path::new("notes.txt"), b"just some words").is_none());
    }

    #[test]
    fn imported_events_send_no_invitations() {
        let data = envelope_ical::parse_calendar(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m1\r\n\
             DTSTART;TZID=Custom Zone:20261102T090000\r\nDTEND;TZID=Custom Zone:20261102T100000\r\n\
             SUMMARY:Planning\r\nORGANIZER:mailto:boss@example.com\r\n\
             ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.com\r\n\
             RRULE:FREQ=WEEKLY\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:m1\r\nRECURRENCE-ID:20261109T060000Z\r\n\
             DTSTART:20261109T070000Z\r\nDTEND:20261109T080000Z\r\nSUMMARY:Planning (moved)\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:o1\r\nRECURRENCE-ID:20261110T060000Z\r\n\
             DTSTART:20261110T070000Z\r\nDTEND:20261110T080000Z\r\nSUMMARY:One of a series\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:z1\r\nDTSTART;TZID=Europe/Istanbul:20261103T090000\r\n\
             DTEND;TZID=Europe/Istanbul:20261103T100000\r\nSUMMARY:Review\r\nEND:VEVENT\r\n\
             END:VCALENDAR\r\n",
        )
        .unwrap();
        let events = file_events(&data);
        // A changed occurrence of a series in the file is left out (the series is
        // added as planned); a lone occurrence is added on its own.
        assert_eq!(
            events.iter().map(|e| e.uid.as_str()).collect::<Vec<_>>(),
            ["m1", "o1", "z1"]
        );
        let event = importable(events[0].clone(), &data.tz, Tz::UTC);
        assert!(event.attendees.is_empty() && event.organizer.is_none());
        assert!(matches!(event.start, EventTime::Utc { .. }));
        assert!(matches!(event.end, EventTime::Utc { .. }));
        assert_eq!(event.rrule.as_deref(), Some("FREQ=WEEKLY"));
        // The lone occurrence becomes an event of its own.
        let lone = importable(events[1].clone(), &data.tz, Tz::UTC);
        assert!(lone.uid.starts_with("o1-") && lone.recurrence_id.is_none());
        let event = importable(events[2].clone(), &data.tz, Tz::UTC);
        assert!(matches!(&event.start, EventTime::Zoned { tzid, .. } if tzid == "Europe/Istanbul"));
    }

    #[test]
    fn replaces_whole_references_only() {
        let embed = |html: &str, ids: &[&str]| {
            let ids = ids.iter().map(|id| (*id, *id)).collect();
            embed_pictures(html, &ids, true, |id| {
                Some(("x".into(), id.as_bytes().to_vec()))
            })
        };
        assert_eq!(
            embed(r#"<img src="cid:part1"><img src="cid:part10">"#, &["part1"]),
            r#"<img src="data:x;base64,cGFydDE="><img src="cid:part10">"#
        );
        assert_eq!(embed("url(cid:a@b)", &["a@b"]), "url(data:x;base64,YUBi)");
        assert_eq!(
            embed("'cid:{1!2}'cid:é", &["{1!2}", "é"]),
            "'data:x;base64,ezEhMn0='data:x;base64,w6k="
        );
        assert_eq!(
            embed("cid:cid:a cid:", &["a"]),
            "cid:data:x;base64,YQ== cid:"
        );
    }

    /// A picture of a megabyte named ten thousand times would be ten gigabytes
    /// of text, and looking for each of thousands in it takes long.
    #[test]
    fn pictures_do_not_fill_the_memory() {
        let begun = std::time::Instant::now();
        let html = "<img src=\"cid:a\">".repeat(10_000);
        let picture = vec![0; 1_000_000];
        let shown = embed_pictures(&html, &HashMap::from([("a", ())]), true, |()| {
            Some(("image/png".into(), picture.clone()))
        });
        assert!(shown.len() <= HOSTED_EMBEDDED + html.len());
        assert!(shown.matches("data:image/png").count() > 20);
        assert!(shown.ends_with("<img src=\"cid:a\">"));
        assert_eq!(shown.matches("<img").count(), 10_000);

        let mut raw = String::from("Content-Type: multipart/related; boundary=b\r\n\r\n");
        let text: String = (0..3_000)
            .map(|n| format!("<img src=\"cid:{n}\">"))
            .collect();
        raw += &format!("--b\r\nContent-Type: text/html\r\n\r\n{text}\r\n");
        for n in 0..3_000 {
            raw += &format!(
                "--b\r\nContent-Type: image/png\r\nContent-ID: <{n}>\r\n\
                 Content-Disposition: inline\r\n\r\n{}\r\n",
                "x".repeat(1_000)
            );
        }
        raw += "--b--\r\n";
        let (_, body) = mime::parse_full(raw.as_bytes()).unwrap();
        let html = body.html.unwrap();
        let shown = embed_inline_parts(&html, raw.as_bytes(), &body.attachments, true);
        assert_eq!(shown.matches("data:image/png").count(), 3_000);
        assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
    }

    /// Each changed occurrence was looked up among all others.
    #[test]
    fn long_files_are_read_in_time() {
        let begun = std::time::Instant::now();
        let mut data = envelope_ical::CalendarData::default();
        let event = envelope_ical::parse_calendar(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261109T060000Z\r\n\
             DTSTART:20261109T070000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        )
        .unwrap()
        .events
        .remove(0);
        data.events = vec![event; 100_000];
        assert_eq!(file_events(&data).len(), MAX_EVENTS);
        let cards = "BEGIN:VCARD\nFN:A\nEND:VCARD\n".repeat(200_000);
        assert_eq!(file_contacts(cards.as_bytes()).unwrap().len(), MAX_CONTACTS);
        assert!(begun.elapsed().as_secs() < 60, "{:?}", begun.elapsed());
    }

    #[test]
    fn inline_pictures_become_data_urls() {
        let raw = b"From: a@example.com\r\nSubject: Pic\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=b\r\n\r\n--b\r\nContent-Type: text/html\r\n\r\n\
<p><img src=\"cid:logo@x\"></p>\r\n--b\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\n\
Content-Transfer-Encoding: base64\r\nContent-Disposition: inline\r\n\r\niVBORw0KGgo=\r\n--b--\r\n";
        let (_, body) = mime::parse_full(raw).unwrap();
        let html = embed_inline_parts(body.html.as_deref().unwrap(), raw, &body.attachments, true);
        assert!(
            html.contains("src=\"data:image/png;base64,iVBORw0KGgo=\""),
            "{html}"
        );
    }
}
