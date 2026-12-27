//! vCard 2.1 / 3.0 / 4.0 parsing and serialization (RFC 2426, RFC 6350).
//!
//! Parsing understands quoted-printable values with `CHARSET` (2.1), the
//! various `TYPE` syntaxes (`TYPE=WORK,VOICE`, `TYPE=work;TYPE=voice`,
//! `TYPE="work,voice"`, bare 2.1 `WORK;VOICE`), `PREF`, Apple's grouped
//! labels (`item1.EMAIL` + `item1.X-ABLabel`), birthdays without a year and
//! photos as base64, `data:` URIs or URLs.
//!
//! New cards are written as vCard 3.0, the version with the widest CardDAV
//! support. [`upsert_contact`] edits existing cards in place, keeping
//! unknown properties and the card's version (2.1 is upgraded to 3.0).
//!
//! Contact groups are cards too: vCard 4.0 `KIND:group` with `MEMBER`
//! properties, or Apple's vCard 3.0 `X-ADDRESSBOOKSERVER-KIND:group` with
//! `X-ADDRESSBOOKSERVER-MEMBER` (iCloud's). Their members are read into
//! [`Contact::members`], and new groups are written in either style
//! ([`group_to_vcard`]).

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate};

use crate::charset;
use crate::component::{Component, Param, Property};
use crate::error::{Error, Result};
use crate::model::{Contact, ContactAddress, ContactField};
use crate::mutate::PRODID;
use crate::parser::{ParseOptions, decode_bytes, parse_with};
use crate::text::{escape_text, split_unescaped, text_list, unescape_text};
use crate::writer::write_components;

/// Year used for birthdays without a year (`BDAY:--0415`). 1604 is a leap
/// year, so February 29 can be represented; it is also Apple's convention
/// (`X-APPLE-OMIT-YEAR=1604`).
pub const NO_YEAR: i32 = 1604;

/// A member of a group card (vCard 4.0).
const MEMBER: &str = "MEMBER";
/// A member of a group card in Apple's style.
const APPLE_MEMBER: &str = "X-ADDRESSBOOKSERVER-MEMBER";
/// Apple's `KIND`, which makes a vCard 3.0 card a group.
const APPLE_KIND: &str = "X-ADDRESSBOOKSERVER-KIND";

/// How many e-mail addresses of a contact are read, and as many phone
/// numbers, links and postal addresses. Changing a contact compares all its
/// old ones with all its new ones.
const MAX_FIELDS: usize = 1_000;

fn parse_cards(text: &str) -> Vec<Component> {
    parse_with(
        text,
        ParseOptions {
            quoted_printable: true,
        },
    )
    .into_iter()
    .filter(|c| c.is("VCARD"))
    .collect()
}

/// Parses every card of a vCard stream. Malformed input yields fewer (or
/// no) contacts but never fails.
///
/// ```
/// let contacts = envelope_ical::vcard::parse_vcards(
///     "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada Lovelace\r\nEMAIL;TYPE=INTERNET,HOME:ada@example.org\r\nEND:VCARD\r\n",
/// );
/// assert_eq!(contacts[0].name, "Ada Lovelace");
/// assert_eq!(contacts[0].emails[0].kind.as_deref(), Some("home"));
/// ```
pub fn parse_vcards(text: &str) -> Vec<Contact> {
    parse_cards(text).iter().map(contact_from_vcard).collect()
}

/// [`parse_vcards`] from raw bytes (byte-level unfolding, legacy charsets).
pub fn parse_vcards_bytes(bytes: &[u8]) -> Vec<Contact> {
    parse_vcards(&decode_bytes(bytes))
}

/// Parses the first card of a vCard stream.
pub fn parse_vcard(text: &str) -> Result<Contact> {
    parse_cards(text)
        .first()
        .map(contact_from_vcard)
        .ok_or(Error::NoVCard)
}

/// Like [`parse_vcard`], but also returns the card's lower-cased `KIND`
/// (`individual`, `group`, `org`, …; Apple's `X-ADDRESSBOOKSERVER-KIND` is
/// recognised too), so that contact groups can be told apart from people.
pub fn parse_vcard_with_kind(text: &str) -> Result<(Contact, Option<String>)> {
    let cards = parse_cards(text);
    let card = cards.first().ok_or(Error::NoVCard)?;
    let kind = card
        .value("KIND")
        .or_else(|| card.value(APPLE_KIND))
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty());
    Ok((contact_from_vcard(card), kind))
}

/// How a contact group card says that it is one and who is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupStyle {
    /// vCard 4.0 `KIND:group` with `MEMBER` properties (RFC 6350).
    Standard,
    /// vCard 3.0 with Apple's `X-ADDRESSBOOKSERVER-KIND:group` and
    /// `X-ADDRESSBOOKSERVER-MEMBER`, which Apple's apps and iCloud use.
    Apple,
}

fn is_group_kind(card: &Component, name: &str) -> bool {
    card.value(name)
        .is_some_and(|k| k.trim().eq_ignore_ascii_case("group"))
}

/// The style of the first card of `text`, or `None` when it is not a group.
pub fn group_style(text: &str) -> Option<GroupStyle> {
    let cards = parse_cards(text);
    let card = cards.first()?;
    if is_group_kind(card, APPLE_KIND) {
        Some(GroupStyle::Apple)
    } else if is_group_kind(card, "KIND") {
        Some(GroupStyle::Standard)
    } else {
        None
    }
}

/// The part of a member or UID after a `urn:uuid:` prefix.
fn without_urn_uuid(value: &str) -> &str {
    let value = value.trim();
    match value.get(..9) {
        Some(prefix) if prefix.eq_ignore_ascii_case("urn:uuid:") => value[9..].trim(),
        _ => value,
    }
}

/// The member value that refers to the card with this `UID`
/// (`urn:uuid:…`, as Apple and Thunderbird write it).
pub fn member_for_uid(uid: &str) -> String {
    format!("urn:uuid:{}", without_urn_uuid(uid))
}

/// The member value for an e-mail address that is not a card.
pub fn member_for_email(email: &str) -> String {
    format!("mailto:{}", email.trim())
}

/// Whether `member` refers to the card with this `UID`; `urn:uuid:` prefixes
/// and the case of the letters do not matter.
pub fn member_is_uid(member: &str, uid: &str) -> bool {
    let uid = without_urn_uuid(uid);
    !uid.is_empty() && without_urn_uuid(member).eq_ignore_ascii_case(uid)
}

/// The address of a `mailto:` member.
pub fn member_email(member: &str) -> Option<&str> {
    let member = member.trim();
    let rest = match member.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("mailto:") => &member[7..],
        _ => return None,
    };
    let address = rest.split('?').next().unwrap_or_default().trim();
    address.contains('@').then_some(address)
}

fn is_quoted_printable(property: &Property) -> bool {
    property
        .param_values("ENCODING")
        .iter()
        .any(|e| e.eq_ignore_ascii_case("QUOTED-PRINTABLE"))
        || property
            .params
            .iter()
            .any(|p| p.values.is_empty() && p.name == "QUOTED-PRINTABLE")
}

fn is_base64(property: &Property) -> bool {
    property
        .param_values("ENCODING")
        .iter()
        .any(|e| e.eq_ignore_ascii_case("B") || e.eq_ignore_ascii_case("BASE64"))
        || property
            .params
            .iter()
            .any(|p| p.values.is_empty() && p.name == "BASE64")
}

fn decode_quoted_printable(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if let Some(byte) = raw
                .get(i + 1..i + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                out.push(byte);
                i += 3;
                continue;
            }
            // A stray '=' (e.g. a trailing soft break): drop it.
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// The property's raw value with quoted-printable and charset decoded.
fn raw_value(property: &Property) -> String {
    if is_quoted_printable(property) {
        charset::decode(
            &decode_quoted_printable(&property.value),
            property.param("CHARSET"),
        )
    } else {
        property.value.clone()
    }
}

fn text_of(property: &Property) -> String {
    unescape_text(&raw_value(property))
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

/// Lower-cased `TYPE` values in all their syntaxes.
fn types_of(property: &Property) -> Vec<String> {
    let mut types = Vec::new();
    for param in &property.params {
        if param.name == "TYPE" {
            for value in &param.values {
                types.extend(
                    value
                        .split(',')
                        .map(|t| t.trim().to_ascii_lowercase())
                        .filter(|t| !t.is_empty()),
                );
            }
        } else if param.values.is_empty()
            && !matches!(
                param.name.as_str(),
                "QUOTED-PRINTABLE" | "BASE64" | "8BIT" | "7BIT"
            )
        {
            types.push(param.name.to_ascii_lowercase());
        }
    }
    types
}

/// Kind label of an Apple `X-ABLabel` (`_$!<Work>!$_` → `work`).
fn apple_label(label: &str) -> String {
    let label = label.trim();
    let inner = label
        .strip_prefix("_$!<")
        .and_then(|l| l.strip_suffix(">!$_"))
        .unwrap_or(label);
    match inner.to_ascii_lowercase().as_str() {
        "mobile" | "iphone" => "cell".to_owned(),
        "homefax" | "workfax" | "otherfax" => "fax".to_owned(),
        other => other.to_owned(),
    }
}

/// The kind of a typed property, which decides the `TYPE` values that are
/// not labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed {
    Email,
    Phone,
    Address,
    Url,
}

impl Typed {
    fn ignored(self) -> &'static [&'static str] {
        match self {
            Typed::Phone => &["pref", "voice", "msg", "text", "video", "internet"],
            Typed::Address => &["pref", "dom", "intl", "postal", "parcel", "internet"],
            Typed::Email | Typed::Url => &["pref", "internet", "x400"],
        }
    }
}

/// Kind label and preference of a typed property (`TYPE`, `PREF` and Apple
/// group labels).
fn kind_of(
    property: &Property,
    labels: &HashMap<String, String>,
    typed: Typed,
) -> (Option<String>, bool) {
    let types = types_of(property);
    let preferred = types.iter().any(|t| t == "pref")
        || property.param("PREF").is_some_and(|p| p.trim() == "1");
    let ignored = typed.ignored();
    let meaningful: Vec<&String> = types
        .iter()
        .filter(|t| !ignored.contains(&t.as_str()))
        .collect();
    let telephone = typed == Typed::Phone;
    let kind = if telephone
        && meaningful
            .iter()
            .any(|t| matches!(t.as_str(), "cell" | "mobile" | "iphone"))
    {
        Some("cell".to_owned())
    } else if telephone && meaningful.iter().any(|t| t.as_str() == "fax") {
        Some("fax".to_owned())
    } else {
        meaningful.first().map(|t| (*t).clone())
    };
    let kind = kind.or_else(|| {
        property
            .group
            .as_ref()
            .and_then(|g| labels.get(&g.to_ascii_lowercase()))
            .map(|l| apple_label(l))
            .filter(|l| !l.is_empty())
    });
    (kind, preferred)
}

fn field(
    property: &Property,
    value: String,
    labels: &HashMap<String, String>,
    typed: Typed,
) -> ContactField {
    let (kind, preferred) = kind_of(property, labels, typed);
    ContactField {
        value,
        kind,
        preferred,
    }
}

/// The value of an `EMAIL`, `TEL` or `URL` property as stored in a
/// [`ContactField`].
fn field_value(property: &Property, typed: Typed) -> String {
    let value = text_of(property);
    let stripped = match typed {
        Typed::Email => value
            .strip_prefix("mailto:")
            .or_else(|| value.strip_prefix("MAILTO:")),
        Typed::Phone => value
            .strip_prefix("tel:")
            .or_else(|| value.strip_prefix("TEL:")),
        Typed::Address | Typed::Url => None,
    };
    stripped.unwrap_or(&value).trim().to_owned()
}

/// One component of an `ADR` value.
fn address_component(raw: &str) -> String {
    unescape_text(raw)
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_address(property: &Property, labels: &HashMap<String, String>) -> Option<ContactAddress> {
    let raw = raw_value(property);
    let parts: Vec<String> = split_unescaped(&raw, ';')
        .into_iter()
        .map(address_component)
        .collect();
    let part = |i: usize| parts.get(i).cloned().unwrap_or_default();
    let (kind, preferred) = kind_of(property, labels, Typed::Address);
    let mut address = ContactAddress {
        kind,
        preferred,
        po_box: part(0),
        extended: part(1),
        street: part(2),
        locality: part(3),
        region: part(4),
        postal_code: part(5),
        country: part(6),
    };
    if address.is_empty() {
        // vCard 4.0 may carry only the formatted label (`ADR;LABEL="…":;;;;;;`).
        let label = property.param("LABEL").map(|l| l.replace("\\n", "\n"))?;
        address.street = address_component(&label);
    }
    (!address.is_empty()).then_some(address)
}

fn parse_birthday(property: &Property) -> Option<NaiveDate> {
    if property
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("text"))
    {
        return None;
    }
    let raw = raw_value(property);
    let date_part = raw.trim().split(['T', 't']).next().unwrap_or("").trim();
    if let Some(rest) = date_part.strip_prefix("--") {
        let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
        if digits.len() != 4 {
            return None;
        }
        let month = digits[..2].parse().ok()?;
        let day = digits[2..].parse().ok()?;
        return NaiveDate::from_ymd_opt(NO_YEAR, month, day);
    }
    let digits: String = date_part.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 8 {
        return None;
    }
    NaiveDate::from_ymd_opt(
        digits[..4].parse().ok()?,
        digits[4..6].parse().ok()?,
        digits[6..].parse().ok()?,
    )
}

/// MIME type of base64 image data, from its `TYPE` parameter or magic bytes.
fn image_mime(type_param: Option<&str>, base64: &str) -> String {
    if let Some(t) = type_param.map(|t| t.trim().to_ascii_lowercase()) {
        if t.contains('/') {
            return t;
        }
        match t.as_str() {
            "jpeg" | "jpg" => return "image/jpeg".to_owned(),
            "png" => return "image/png".to_owned(),
            "gif" => return "image/gif".to_owned(),
            "bmp" => return "image/bmp".to_owned(),
            "webp" => return "image/webp".to_owned(),
            "heic" => return "image/heic".to_owned(),
            _ => {}
        }
    }
    let mime = if base64.starts_with("/9j/") {
        "image/jpeg"
    } else if base64.starts_with("iVBORw0KGgo") {
        "image/png"
    } else if base64.starts_with("R0lGOD") {
        "image/gif"
    } else if base64.starts_with("UklGR") {
        "image/webp"
    } else if base64.starts_with("Qk") {
        "image/bmp"
    } else {
        "image/jpeg"
    };
    mime.to_owned()
}

fn parse_photo(property: &Property) -> Option<String> {
    let raw = raw_value(property);
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    let lower = compact.to_ascii_lowercase();
    if lower.starts_with("data:") {
        return Some(compact);
    }
    let is_uri = property
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("uri") || v.eq_ignore_ascii_case("url"));
    if lower.starts_with("http://") || lower.starts_with("https://") || is_uri {
        return Some(raw.trim().to_owned());
    }
    let looks_base64 = compact
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if is_base64(property) || (looks_base64 && compact.len() > 32) {
        let type_param = property
            .param_values("TYPE")
            .first()
            .copied()
            .or_else(|| {
                property
                    .params
                    .iter()
                    .find(|p| {
                        p.values.is_empty()
                            && matches!(p.name.as_str(), "JPEG" | "PNG" | "GIF" | "BMP")
                    })
                    .map(|p| p.name.as_str())
            })
            .or_else(|| property.param("MEDIATYPE"));
        let mime = image_mime(type_param, &compact);
        return Some(format!("data:{mime};base64,{compact}"));
    }
    None
}

/// Converts one `VCARD` component into a [`Contact`].
pub fn contact_from_vcard(card: &Component) -> Contact {
    let labels: HashMap<String, String> = card
        .properties
        .iter()
        .filter(|p| p.name == "X-ABLABEL")
        .filter_map(|p| Some((p.group.as_ref()?.to_ascii_lowercase(), text_of(p))))
        .collect();
    let mut contact = Contact {
        uid: card
            .value("UID")
            .map(|u| u.trim().to_owned())
            .unwrap_or_default(),
        ..Contact::default()
    };
    let mut structured: Vec<String> = Vec::new();
    let mut members = HashSet::new();
    for property in &card.properties {
        match property.name.as_str() {
            "FN" => {
                if contact.name.is_empty() {
                    contact.name = text_of(property);
                }
            }
            "N" if structured.is_empty() => {
                structured = split_unescaped(&raw_value(property), ';')
                    .into_iter()
                    .map(|part| unescape_text(part).trim().to_owned())
                    .collect();
            }
            "NICKNAME" if contact.nickname.is_none() => {
                contact.nickname = text_list(&raw_value(property)).into_iter().next();
            }
            "EMAIL" => {
                let value = field_value(property, Typed::Email);
                if !value.is_empty() && contact.emails.len() < MAX_FIELDS {
                    contact
                        .emails
                        .push(field(property, value, &labels, Typed::Email));
                }
            }
            "TEL" => {
                let value = field_value(property, Typed::Phone);
                if !value.is_empty() && contact.phones.len() < MAX_FIELDS {
                    contact
                        .phones
                        .push(field(property, value, &labels, Typed::Phone));
                }
            }
            "URL" => {
                let value = field_value(property, Typed::Url);
                if !value.is_empty() && contact.urls.len() < MAX_FIELDS {
                    contact
                        .urls
                        .push(field(property, value, &labels, Typed::Url));
                }
            }
            "ADR" => {
                if contact.addresses.len() < MAX_FIELDS
                    && let Some(address) = parse_address(property, &labels)
                {
                    contact.addresses.push(address);
                }
            }
            "ORG" if contact.organization.is_none() => {
                contact.organization = split_unescaped(&raw_value(property), ';')
                    .first()
                    .map(|org| unescape_text(org).trim().to_owned())
                    .filter(|org| !org.is_empty());
            }
            "TITLE" if contact.title.is_none() => {
                contact.title = Some(text_of(property)).filter(|t| !t.is_empty());
            }
            "NOTE" if contact.note.is_none() => {
                contact.note = Some(text_of(property)).filter(|t| !t.is_empty());
            }
            "BDAY" if contact.birthday.is_none() => contact.birthday = parse_birthday(property),
            "PHOTO" if contact.photo.is_none() => contact.photo = parse_photo(property),
            MEMBER | APPLE_MEMBER => {
                let member = text_of(property);
                if !member.is_empty() && members.insert(member.clone()) {
                    contact.members.push(member);
                }
            }
            _ => {}
        }
    }
    let component = |index: usize| {
        structured
            .get(index)
            .map(|s| s.replace(',', " ").trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    contact.family_name = component(0);
    contact.given_name = component(1);
    if contact.name.is_empty() {
        let parts: Vec<String> = [3, 1, 2, 0, 4]
            .iter()
            .filter_map(|&i| component(i))
            .collect();
        contact.name = if !parts.is_empty() {
            parts.join(" ")
        } else if let Some(org) = &contact.organization {
            org.clone()
        } else {
            contact
                .emails
                .first()
                .map(|e| e.value.clone())
                .unwrap_or_default()
        };
    }
    contact
}

/// vCard dialect used when writing managed properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Version {
    V3,
    V4,
}

/// `TYPE` values other clients understand. Other labels are written as
/// Apple-style group labels (`item1.X-ABLabel`), which Apple, Google and
/// most CardDAV clients show.
fn is_standard_type(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "home"
            | "work"
            | "other"
            | "cell"
            | "fax"
            | "pager"
            | "voice"
            | "text"
            | "textphone"
            | "video"
            | "main"
            | "iphone"
            | "msg"
            | "internet"
            | "x400"
            | "dom"
            | "intl"
            | "postal"
            | "parcel"
    )
}

/// Builds `EMAIL`/`TEL`/`URL` properties. Kinds that are not simple tokens
/// become Apple-style group labels, which most clients display.
fn field_properties(
    name: &str,
    field: &ContactField,
    version: Version,
    next_group: &mut usize,
) -> Vec<Property> {
    let property = if name == "URL" {
        // URIs are not TEXT values: commas and semicolons stay unescaped.
        Property::new(name, field.value.replace(['\r', '\n'], ""))
    } else {
        Property::text(name, &field.value)
    };
    typed_properties(
        property,
        field.kind.as_deref(),
        field.preferred,
        version,
        next_group,
    )
}

/// The `ADR` value of an address.
fn address_value(address: &ContactAddress) -> String {
    [
        &address.po_box,
        &address.extended,
        &address.street,
        &address.locality,
        &address.region,
        &address.postal_code,
        &address.country,
    ]
    .iter()
    .map(|c| escape_text(c.trim()))
    .collect::<Vec<_>>()
    .join(";")
}

fn address_properties(
    address: &ContactAddress,
    version: Version,
    next_group: &mut usize,
) -> Vec<Property> {
    typed_properties(
        Property::new("ADR", address_value(address)),
        address.kind.as_deref(),
        address.preferred,
        version,
        next_group,
    )
}

/// Adds `TYPE`/`PREF` parameters (or a group label for free-text kinds) to
/// a property.
fn typed_properties(
    mut property: Property,
    kind: Option<&str>,
    preferred: bool,
    version: Version,
    next_group: &mut usize,
) -> Vec<Property> {
    let mut extra = Vec::new();
    let mut types: Vec<String> = Vec::new();
    if property.name == "EMAIL" && version == Version::V3 {
        types.push("INTERNET".to_owned());
    }
    match kind.map(str::trim).filter(|k| !k.is_empty()) {
        Some(kind) if is_standard_type(kind) => types.push(match version {
            Version::V3 => kind.to_ascii_uppercase(),
            Version::V4 => kind.to_ascii_lowercase(),
        }),
        Some(label) => {
            let group = format!("item{next_group}");
            *next_group += 1;
            property.group = Some(group.clone());
            let mut label_property = Property::text("X-ABLabel", label);
            label_property.group = Some(group);
            extra.push(label_property);
        }
        None => {}
    }
    if preferred && version == Version::V3 {
        types.push("PREF".to_owned());
    }
    if !types.is_empty() {
        property.params.push(Param::with_values("TYPE", types));
    }
    if preferred && version == Version::V4 {
        property.set_param("PREF", "1");
    }
    let mut out = vec![property];
    out.extend(extra);
    out
}

fn birthday_property(date: NaiveDate, version: Version) -> Property {
    if date.year() == NO_YEAR {
        return match version {
            Version::V3 => Property::new("BDAY", date.format("%Y-%m-%d").to_string())
                .with_param("X-APPLE-OMIT-YEAR", NO_YEAR.to_string()),
            Version::V4 => Property::new("BDAY", date.format("--%m%d").to_string()),
        };
    }
    match version {
        Version::V3 => Property::new("BDAY", date.format("%Y-%m-%d").to_string()),
        Version::V4 => Property::new("BDAY", date.format("%Y%m%d").to_string()),
    }
}

fn photo_property(photo: &str, version: Version) -> Option<Property> {
    let photo = photo.trim();
    if photo.is_empty() {
        return None;
    }
    let lower = photo.to_ascii_lowercase();
    if version == Version::V4 {
        return Some(Property::new("PHOTO", photo));
    }
    if let Some(rest) = lower.strip_prefix("data:") {
        let (meta, _) = rest.split_once(',')?;
        let data = &photo[photo.find(',')? + 1..];
        let mime = meta.split(';').next().unwrap_or("image/jpeg");
        let kind = mime
            .strip_prefix("image/")
            .unwrap_or("jpeg")
            .to_ascii_uppercase();
        if !meta.contains("base64") {
            return None;
        }
        return Some(
            Property::new("PHOTO", data)
                .with_param("ENCODING", "b")
                .with_param("TYPE", kind),
        );
    }
    Some(Property::new("PHOTO", photo).with_param("VALUE", "uri"))
}

/// The `N` value. vCard 3.0 requires `N`; contacts without structured
/// names get an empty one (`N:;;;;`), as Apple writes for companies.
fn structured_name(contact: &Contact) -> String {
    format!(
        "{};{};;;",
        escape_text(contact.family_name.as_deref().unwrap_or("")),
        escape_text(contact.given_name.as_deref().unwrap_or(""))
    )
}

/// Serializes a [`Contact`] as a vCard 3.0 card (folded, CRLF).
pub fn contact_to_vcard(contact: &Contact) -> String {
    let mut card = Component::new("VCARD");
    card.push(Property::new("VERSION", "3.0"));
    card.push(Property::new("PRODID", PRODID));
    if !contact.uid.trim().is_empty() {
        card.push(Property::new("UID", contact.uid.trim()));
    }
    card.push(Property::text("FN", contact.name.trim()));
    card.push(Property::new("N", structured_name(contact)));
    if let Some(nickname) = contact.nickname.as_deref().filter(|n| !n.is_empty()) {
        card.push(Property::text("NICKNAME", nickname));
    }
    let mut group = 1;
    for email in &contact.emails {
        card.properties
            .extend(field_properties("EMAIL", email, Version::V3, &mut group));
    }
    for phone in &contact.phones {
        card.properties
            .extend(field_properties("TEL", phone, Version::V3, &mut group));
    }
    for address in &contact.addresses {
        card.properties
            .extend(address_properties(address, Version::V3, &mut group));
    }
    for url in &contact.urls {
        card.properties
            .extend(field_properties("URL", url, Version::V3, &mut group));
    }
    if let Some(org) = contact.organization.as_deref().filter(|o| !o.is_empty()) {
        card.push(Property::new("ORG", escape_text(org)));
    }
    if let Some(title) = contact.title.as_deref().filter(|t| !t.is_empty()) {
        card.push(Property::text("TITLE", title));
    }
    if let Some(note) = contact.note.as_deref().filter(|n| !n.is_empty()) {
        card.push(Property::text("NOTE", note));
    }
    if let Some(birthday) = contact.birthday {
        card.push(birthday_property(birthday, Version::V3));
    }
    if let Some(photo) = contact
        .photo
        .as_deref()
        .and_then(|p| photo_property(p, Version::V3))
    {
        card.push(photo);
    }
    card.to_ical()
}

/// Serializes a contact group (its name, `UID` and members) as a new group
/// card in `style`. Apple's style is vCard 3.0, which wants an `N`: Apple
/// writes the group's name there too.
pub fn group_to_vcard(group: &Contact, style: GroupStyle) -> String {
    let mut card = Component::new("VCARD");
    let name = group.name.trim();
    let member_property = match style {
        GroupStyle::Standard => {
            card.push(Property::new("VERSION", "4.0"));
            card.push(Property::new("PRODID", PRODID));
            card.push(Property::new("KIND", "group"));
            card.push(Property::text("FN", name));
            MEMBER
        }
        GroupStyle::Apple => {
            card.push(Property::new("VERSION", "3.0"));
            card.push(Property::new("PRODID", PRODID));
            card.push(Property::new("N", format!("{};;;;", escape_text(name))));
            card.push(Property::text("FN", name));
            card.push(Property::new(APPLE_KIND, "group"));
            APPLE_MEMBER
        }
    };
    for member in &group.members {
        // Members are URIs, not text: nothing is escaped.
        card.push(Property::new(member_property, member.trim()));
    }
    if !group.uid.trim().is_empty() {
        card.push(Property::new("UID", group.uid.trim()));
    }
    card.to_ical()
}

/// Upgrades a vCard 2.1 card in place to 3.0 syntax: decodes
/// quoted-printable values, turns bare type parameters into `TYPE=` and
/// re-escapes text values.
fn upgrade_from_21(card: &mut Component) {
    const TEXT: [&str; 6] = ["FN", "NOTE", "TITLE", "NICKNAME", "LABEL", "ROLE"];
    const STRUCTURED: [&str; 3] = ["N", "ADR", "ORG"];
    for property in &mut card.properties {
        if is_quoted_printable(property) {
            property.value = raw_value(property);
            property.params.retain(|p| {
                !(p.name == "ENCODING"
                    || p.name == "CHARSET"
                    || (p.values.is_empty() && p.name == "QUOTED-PRINTABLE"))
            });
        }
        let mut types = Vec::new();
        let mut encoding_b = false;
        property.params.retain(|p| {
            if !p.values.is_empty() {
                return true;
            }
            match p.name.as_str() {
                "BASE64" => encoding_b = true,
                "8BIT" | "7BIT" | "QUOTED-PRINTABLE" => {}
                other => types.push(other.to_owned()),
            }
            false
        });
        if property
            .param("ENCODING")
            .is_some_and(|e| e.eq_ignore_ascii_case("BASE64"))
        {
            encoding_b = true;
        }
        if encoding_b {
            property.set_param("ENCODING", "b");
        }
        if !types.is_empty() {
            let mut all: Vec<String> = property
                .param_values("TYPE")
                .iter()
                .map(|t| (*t).to_owned())
                .collect();
            all.extend(types);
            property.set_param_values("TYPE", all);
        }
        if TEXT.contains(&property.name.as_str()) {
            property.value = escape_text(&unescape_text(&property.value));
        } else if STRUCTURED.contains(&property.name.as_str()) {
            property.value = split_unescaped(&property.value, ';')
                .into_iter()
                .map(|part| escape_text(&unescape_text(part)))
                .collect::<Vec<_>>()
                .join(";");
        }
    }
    card.set(Property::new("VERSION", "3.0"));
}

/// Inserts or updates `contact` in existing vCard text, keeping every
/// property the [`Contact`] model does not cover (addresses, URLs,
/// `X-` extensions, …).
///
/// The card with the contact's UID is edited (or the first card when the
/// contact has no UID); other cards in the stream are left untouched.
/// Only fields whose value changed are rewritten, in the syntax of the
/// card's version (3.0 or 4.0; 2.1 cards are upgraded to 3.0). Empty
/// `existing` text produces a new 3.0 card.
pub fn upsert_contact(existing: &str, contact: &Contact) -> Result<String> {
    if existing.trim().is_empty() {
        return Ok(contact_to_vcard(contact));
    }
    let mut cards = parse_cards(existing);
    if cards.is_empty() {
        return Err(Error::NoVCard);
    }
    let uid = contact.uid.trim();
    let index = cards
        .iter()
        .position(|c| !uid.is_empty() && c.value("UID").map(str::trim) == Some(uid))
        .unwrap_or(0);
    let card = &mut cards[index];
    if card.value("VERSION").map(str::trim) == Some("2.1") {
        upgrade_from_21(card);
    }
    let version = if card.value("VERSION").map(str::trim) == Some("4.0") {
        Version::V4
    } else {
        Version::V3
    };
    let old = contact_from_vcard(card);

    if old.uid != contact.uid && !uid.is_empty() {
        card.set(Property::new("UID", uid));
    }
    if old.name != contact.name {
        card.set(Property::text("FN", contact.name.trim()));
    }
    if old.family_name != contact.family_name || old.given_name != contact.given_name {
        let mut parts: Vec<String> = card
            .property("N")
            .map(|n| {
                split_unescaped(&n.value, ';')
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        parts.resize(parts.len().max(5), String::new());
        parts[0] = escape_text(contact.family_name.as_deref().unwrap_or(""));
        parts[1] = escape_text(contact.given_name.as_deref().unwrap_or(""));
        card.set(Property::new("N", parts.join(";")));
    }
    if old.nickname != contact.nickname {
        match contact.nickname.as_deref().filter(|n| !n.is_empty()) {
            Some(nickname) => card.set(Property::text("NICKNAME", nickname)),
            None => {
                card.remove_all("NICKNAME");
            }
        }
    }
    merge_lists(card, &old, contact, version);
    if old.organization != contact.organization {
        match contact.organization.as_deref().filter(|o| !o.is_empty()) {
            Some(org) => {
                let mut parts: Vec<String> = card
                    .property("ORG")
                    .map(|o| {
                        split_unescaped(&o.value, ';')
                            .into_iter()
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                if parts.is_empty() {
                    parts.push(String::new());
                }
                parts[0] = escape_text(org);
                card.set(Property::new("ORG", parts.join(";")));
            }
            None => {
                card.remove_all("ORG");
            }
        }
    }
    for (name, old_value, new_value) in [
        ("TITLE", &old.title, &contact.title),
        ("NOTE", &old.note, &contact.note),
    ] {
        if old_value != new_value {
            match new_value.as_deref().filter(|v| !v.is_empty()) {
                Some(value) => card.set(Property::text(name, value)),
                None => {
                    card.remove_all(name);
                }
            }
        }
    }
    if old.birthday != contact.birthday {
        match contact.birthday {
            Some(date) => card.set(birthday_property(date, version)),
            None => {
                card.remove_all("BDAY");
            }
        }
    }
    if old.photo != contact.photo {
        match contact
            .photo
            .as_deref()
            .and_then(|p| photo_property(p, version))
        {
            Some(photo) => card.set(photo),
            None => {
                card.remove_all("PHOTO");
            }
        }
    }
    if old.members != contact.members {
        merge_members(card, &contact.members);
    }
    Ok(write_components(&cards))
}

fn is_member(property: &Property) -> bool {
    property.name.eq_ignore_ascii_case(MEMBER) || property.name.eq_ignore_ascii_case(APPLE_MEMBER)
}

/// Rewrites the members of a group card: members that stay keep their
/// properties (and with them members Envelope does not know), new ones are
/// written the way the card already writes them (both ways when it uses
/// both), or as its `KIND` asks.
fn merge_members(card: &mut Component, wanted: &[String]) {
    let existing: Vec<Property> = card
        .properties
        .iter()
        .filter(|p| is_member(p))
        .cloned()
        .collect();
    let mut names: Vec<&str> = Vec::new();
    for property in &existing {
        let name = if property.name.eq_ignore_ascii_case(APPLE_MEMBER) {
            APPLE_MEMBER
        } else {
            MEMBER
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() {
        names.push(if is_group_kind(card, APPLE_KIND) {
            APPLE_MEMBER
        } else {
            MEMBER
        });
    }
    let mut by_member: HashMap<String, Vec<&Property>> = HashMap::new();
    for property in &existing {
        by_member
            .entry(text_of(property))
            .or_default()
            .push(property);
    }
    let mut out = Vec::new();
    // Once each: a card can have the same member any number of times.
    let mut written = HashSet::new();
    for member in wanted {
        if !written.insert(member.trim()) {
            continue;
        }
        match by_member.get(member.trim()) {
            Some(kept) => out.extend(kept.iter().map(|p| (*p).clone())),
            None => out.extend(names.iter().map(|name| Property::new(*name, member.trim()))),
        }
    }
    let position = card.properties.iter().position(is_member);
    card.properties.retain(|p| !is_member(p));
    let index = position
        .unwrap_or(card.properties.len())
        .min(card.properties.len());
    card.properties.splice(index..index, out);
}

/// Rewrites the `EMAIL`, `TEL`, `URL` and `ADR` properties whose lists
/// changed: entries that did not change keep their original property
/// (group, label, parameters); orphaned group labels are removed.
fn merge_lists(card: &mut Component, old: &Contact, contact: &Contact, version: Version) {
    let labels: HashMap<String, String> = card
        .properties
        .iter()
        .filter(|p| p.name == "X-ABLABEL")
        .filter_map(|p| Some((p.group.as_ref()?.to_ascii_lowercase(), text_of(p))))
        .collect();
    let mut next_group = card
        .properties
        .iter()
        .filter_map(|p| p.group.as_ref()?.strip_prefix("item")?.parse::<u32>().ok())
        .max()
        .map_or(1, |last| last as usize + 1);
    let mut changed = false;
    for (name, typed, old_list, wanted) in [
        ("EMAIL", Typed::Email, &old.emails, &contact.emails),
        ("TEL", Typed::Phone, &old.phones, &contact.phones),
        ("URL", Typed::Url, &old.urls, &contact.urls),
    ] {
        if old_list != wanted {
            changed = true;
            merge_property_list(
                card,
                name,
                wanted,
                |p| Some(field(p, field_value(p, typed), &labels, typed)),
                |f, group| field_properties(name, f, version, group),
                &mut next_group,
            );
        }
    }
    if old.addresses != contact.addresses {
        changed = true;
        merge_property_list(
            card,
            "ADR",
            &contact.addresses,
            |p| parse_address(p, &labels),
            |a, group| address_properties(a, version, group),
            &mut next_group,
        );
    }
    if !changed {
        return;
    }
    // Drop labels whose group no longer has any other property.
    let groups_in_use: HashSet<String> = card
        .properties
        .iter()
        .filter(|p| p.name != "X-ABLABEL")
        .filter_map(|p| p.group.as_ref().map(|g| g.to_ascii_lowercase()))
        .collect();
    card.properties.retain(|p| {
        p.name != "X-ABLABEL"
            || p.group
                .as_ref()
                .is_none_or(|g| groups_in_use.contains(&g.to_ascii_lowercase()))
    });
}

/// Replaces the properties called `name` by ones for `wanted`, reusing every
/// existing property that already says the same.
fn merge_property_list<T: PartialEq>(
    card: &mut Component,
    name: &str,
    wanted: &[T],
    parse: impl Fn(&Property) -> Option<T>,
    build: impl Fn(&T, &mut usize) -> Vec<Property>,
    next_group: &mut usize,
) {
    // More of them were not read either.
    let existing = card.properties_named(name).take(MAX_FIELDS);
    let existing: Vec<Property> = existing.cloned().collect();
    let parsed: Vec<Option<T>> = existing.iter().map(&parse).collect();
    let mut used = vec![false; existing.len()];
    let mut out = Vec::new();
    for item in wanted {
        let reuse = parsed
            .iter()
            .enumerate()
            .position(|(i, p)| !used[i] && p.as_ref() == Some(item));
        match reuse {
            Some(i) => {
                used[i] = true;
                out.push(existing[i].clone());
            }
            None => out.extend(build(item, next_group)),
        }
    }
    // Labels are separate properties; keep them out of the list.
    let (fields, new_labels): (Vec<Property>, Vec<Property>) =
        out.into_iter().partition(|p| p.name == name);
    card.set_all(name, fields);
    card.properties.extend(new_labels);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_printable_and_charset() {
        let text = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=C3=96zt=C3=BCrk;Ay=C5=9Fe;;;\r\nFN;CHARSET=ISO-8859-9;ENCODING=QUOTED-PRINTABLE:Ay=FEe =D6zt=FCrk\r\nNOTE;ENCODING=QUOTED-PRINTABLE:line one=0D=0A=\r\nline two\r\nEND:VCARD\r\n";
        let contact = parse_vcard(text).expect("card");
        assert_eq!(contact.family_name.as_deref(), Some("Öztürk"));
        assert_eq!(contact.given_name.as_deref(), Some("Ayşe"));
        assert_eq!(contact.name, "Ayşe Öztürk");
        assert_eq!(contact.note.as_deref(), Some("line one\nline two"));
    }

    #[test]
    fn birthdays() {
        let bday = |line: &str| {
            parse_vcard(&format!(
                "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:X\r\n{line}\r\nEND:VCARD\r\n"
            ))
            .expect("card")
            .birthday
        };
        assert_eq!(bday("BDAY:19850415"), NaiveDate::from_ymd_opt(1985, 4, 15));
        assert_eq!(
            bday("BDAY:1985-04-15"),
            NaiveDate::from_ymd_opt(1985, 4, 15)
        );
        assert_eq!(
            bday("BDAY:1985-04-15T00:00:00Z"),
            NaiveDate::from_ymd_opt(1985, 4, 15)
        );
        assert_eq!(bday("BDAY:--0415"), NaiveDate::from_ymd_opt(NO_YEAR, 4, 15));
        assert_eq!(
            bday("BDAY:--04-15"),
            NaiveDate::from_ymd_opt(NO_YEAR, 4, 15)
        );
        assert_eq!(bday("BDAY:--0229"), NaiveDate::from_ymd_opt(NO_YEAR, 2, 29));
        assert_eq!(
            bday("BDAY;X-APPLE-OMIT-YEAR=1604:1604-04-15"),
            NaiveDate::from_ymd_opt(NO_YEAR, 4, 15)
        );
        assert_eq!(bday("BDAY;VALUE=text:circa 1800"), None);
        assert_eq!(bday("BDAY:1985-04"), None);
    }

    #[test]
    fn serialization_round_trip() {
        let contact = Contact {
            uid: "c-1".into(),
            name: "Ayşe Öztürk".into(),
            given_name: Some("Ayşe".into()),
            family_name: Some("Öztürk".into()),
            nickname: Some("Ayşo".into()),
            emails: vec![
                ContactField {
                    value: "ayse@example.com".into(),
                    kind: Some("work".into()),
                    preferred: true,
                },
                ContactField {
                    value: "a@home.example".into(),
                    kind: Some("Personal mail".into()),
                    preferred: false,
                },
            ],
            phones: vec![ContactField {
                value: "+90 532 000 00 00".into(),
                kind: Some("cell".into()),
                preferred: false,
            }],
            organization: Some("Örnek A.Ş., İstanbul".into()),
            title: Some("Engineer; Lead".into()),
            note: Some("Line 1\nLine 2".into()),
            birthday: NaiveDate::from_ymd_opt(NO_YEAR, 2, 29),
            photo: Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==".into()),
            addresses: vec![
                ContactAddress {
                    kind: Some("home".into()),
                    preferred: true,
                    street: "Bağdat Cd. 123; Daire 4\nKat 2".into(),
                    locality: "Kadıköy".into(),
                    region: "İstanbul".into(),
                    postal_code: "34710".into(),
                    country: "Türkiye".into(),
                    ..ContactAddress::default()
                },
                ContactAddress::from_text("Somewhere, far away", Some("summer house".into())),
            ],
            urls: vec![ContactField {
                value: "https://example.com/a,b;c".into(),
                kind: Some("work".into()),
                preferred: false,
            }],
            members: Vec::new(),
        };
        let text = contact_to_vcard(&contact);
        assert!(text.contains("VERSION:3.0\r\n"));
        assert!(text.contains("EMAIL;TYPE=INTERNET,WORK,PREF:ayse@example.com\r\n"));
        assert!(text.contains("item1.X-ABLABEL:Personal mail\r\n"));
        assert!(text.contains("PHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUg==\r\n"));
        let unfolded = text.replace("\r\n ", "");
        assert!(unfolded.contains(
            "ADR;TYPE=HOME,PREF:;;Bağdat Cd. 123\\; Daire 4\\nKat 2;Kadıköy;İstanbul;34710;Türkiye\r\n"
        ));
        assert!(unfolded.contains("item2.ADR:;;Somewhere\\, far away;;;;\r\n"));
        assert!(unfolded.contains("item2.X-ABLABEL:summer house\r\n"));
        assert!(unfolded.contains("URL;TYPE=WORK:https://example.com/a,b;c\r\n"));
        let parsed = parse_vcard(&text).expect("card");
        assert_eq!(
            parsed,
            Contact {
                emails: vec![
                    contact.emails[0].clone(),
                    ContactField {
                        kind: Some("personal mail".into()),
                        ..contact.emails[1].clone()
                    }
                ],
                ..contact.clone()
            }
        );
    }

    #[test]
    fn empty_input() {
        assert_eq!(parse_vcard("").unwrap_err(), Error::NoVCard);
        assert!(parse_vcards("garbage").is_empty());
        let created = upsert_contact(
            "",
            &Contact {
                name: "X".into(),
                ..Contact::default()
            },
        )
        .expect("card");
        assert!(created.contains("FN:X\r\n"));
    }

    #[test]
    fn addresses_and_urls() {
        let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:A\r\n\
item1.ADR;type=HOME;type=pref:;;Bağdat Cd. 123;Kadıköy;İstanbul;34710;Türkiye\r\n\
item1.X-ABADR:tr\r\n\
ADR;TYPE=WORK,POSTAL:PO Box 7;Suite 9;1 Infinite Loop;Cupertino;CA;95014;USA\r\n\
item2.ADR:;;Ferienhaus\\nAm See 3;;;;\r\n\
item2.X-ABLabel:Summer\r\n\
ADR:;;;;;;\r\n\
item3.URL:https\\://kaya-hukuk.com.tr\r\n\
item3.X-ABLabel:_$!<HomePage>!$_\r\n\
URL;TYPE=WORK:https://example.com/?a=1,2\r\n\
END:VCARD\r\n";
        let contact = parse_vcard(text).expect("card");
        assert_eq!(contact.addresses.len(), 3, "empty ADR values are skipped");
        let home = &contact.addresses[0];
        assert_eq!(home.kind.as_deref(), Some("home"));
        assert!(home.preferred);
        assert_eq!(home.street, "Bağdat Cd. 123");
        assert_eq!(home.locality, "Kadıköy");
        assert_eq!(
            home.formatted(),
            "Bağdat Cd. 123\nKadıköy, İstanbul 34710\nTürkiye"
        );
        let work = &contact.addresses[1];
        assert_eq!(work.kind.as_deref(), Some("work"), "POSTAL is not a label");
        assert_eq!(
            work.formatted(),
            "PO Box 7\nSuite 9\n1 Infinite Loop\nCupertino, CA 95014\nUSA"
        );
        let summer = &contact.addresses[2];
        assert_eq!(summer.kind.as_deref(), Some("summer"));
        assert_eq!(summer.formatted(), "Ferienhaus\nAm See 3");
        assert_eq!(
            contact.urls,
            [
                ContactField {
                    value: "https://kaya-hukuk.com.tr".into(),
                    kind: Some("homepage".into()),
                    preferred: false,
                },
                ContactField {
                    value: "https://example.com/?a=1,2".into(),
                    kind: Some("work".into()),
                    preferred: false,
                },
            ]
        );

        // Editing one address keeps the other properties untouched.
        let mut edited = contact.clone();
        edited.addresses[1] = ContactAddress::from_text("Moda Cd. 12\n34710 Kadıköy", None);
        edited.urls.remove(1);
        let updated = upsert_contact(text, &edited).expect("upsert");
        let unfolded = updated.replace("\r\n ", "");
        assert!(unfolded.contains("item1.ADR;TYPE=HOME;TYPE=pref:;;Bağdat Cd. 123;"));
        assert!(unfolded.contains("item1.X-ABADR:tr"));
        assert!(unfolded.contains("ADR:;;Moda Cd. 12\\n34710 Kadıköy;;;;\r\n"));
        assert!(unfolded.contains("item2.X-ABLABEL:Summer"));
        assert!(unfolded.contains("item3.URL:https\\://kaya-hukuk.com.tr"));
        assert!(!unfolded.contains("example.com"));
        assert_eq!(parse_vcard(&updated).expect("card"), edited);

        // vCard 4.0: an address given only as a label.
        let v4 = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:B\r\n\
ADR;TYPE=home;LABEL=\"Hauptstr. 1\\n10115 Berlin\":;;;;;;\r\nEND:VCARD\r\n";
        let contact = parse_vcard(v4).expect("card");
        assert_eq!(
            contact.addresses[0].formatted(),
            "Hauptstr. 1\n10115 Berlin"
        );
    }

    #[test]
    fn free_text_addresses_keep_their_text() {
        let address = ContactAddress::from_text("  Line one \r\n\r\nLine two\n", None);
        assert_eq!(address.formatted(), "Line one\nLine two");
        assert!(ContactAddress::from_text(" \n ", None).is_empty());
        let region_less = ContactAddress {
            street: "Rosenthaler Str. 40".into(),
            locality: "Berlin".into(),
            postal_code: "10178".into(),
            ..ContactAddress::default()
        };
        assert_eq!(region_less.formatted(), "Rosenthaler Str. 40\n10178 Berlin");
    }

    #[test]
    fn group_cards_are_recognised() {
        let (group, kind) = parse_vcard_with_kind(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Family\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nEND:VCARD\r\n",
        )
        .expect("card");
        assert_eq!(group.name, "Family");
        assert_eq!(kind.as_deref(), Some("group"));
        let (_, kind) = parse_vcard_with_kind(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:X\r\nKIND:Individual\r\nEND:VCARD\r\n",
        )
        .expect("card");
        assert_eq!(kind.as_deref(), Some("individual"));
        let (_, kind) =
            parse_vcard_with_kind("BEGIN:VCARD\r\nFN:Y\r\nEND:VCARD\r\n").expect("card");
        assert_eq!(kind, None);
    }

    const APPLE_GROUP: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Apple Inc.//iOS 17.4//EN\r\n\
N:Family\r\nFN:Family\r\nX-ADDRESSBOOKSERVER-KIND:group\r\n\
X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zeynep-1\r\n\
X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:GONE-0000\r\n\
X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zeynep-1\r\n\
REV:2026-10-01T10:00:00Z\r\nUID:family\r\nEND:VCARD\r\n";

    const STANDARD_GROUP: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:Design team\r\n\
MEMBER:urn:uuid:03a0e51f-d1aa-4385-8a53-e29025acd8af\r\nMEMBER:mailto:sofia@example.com\r\n\
X-UNKNOWN:kept\r\nUID:urn:uuid:team-1\r\nEND:VCARD\r\n";

    #[test]
    fn group_members_are_read_in_both_styles() {
        let (family, kind) = parse_vcard_with_kind(APPLE_GROUP).expect("card");
        assert_eq!(kind.as_deref(), Some("group"));
        assert_eq!(
            family.members,
            ["urn:uuid:zeynep-1", "urn:uuid:GONE-0000"],
            "a member listed twice counts once"
        );
        assert_eq!(group_style(APPLE_GROUP), Some(GroupStyle::Apple));
        let team = parse_vcard(STANDARD_GROUP).expect("card");
        assert_eq!(team.name, "Design team");
        assert_eq!(
            team.members,
            [
                "urn:uuid:03a0e51f-d1aa-4385-8a53-e29025acd8af",
                "mailto:sofia@example.com"
            ]
        );
        assert_eq!(group_style(STANDARD_GROUP), Some(GroupStyle::Standard));
        assert_eq!(
            group_style("BEGIN:VCARD\r\nVERSION:4.0\r\nKIND:individual\r\nFN:A\r\nEND:VCARD\r\n"),
            None
        );
        // Escaped colons, as Apple writes in URLs, read the same.
        let escaped = parse_vcard(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:G\r\nX-ADDRESSBOOKSERVER-KIND:group\r\n\
X-ADDRESSBOOKSERVER-MEMBER:urn\\:uuid\\:a-1\r\nEND:VCARD\r\n",
        )
        .expect("card");
        assert_eq!(escaped.members, ["urn:uuid:a-1"]);
    }

    #[test]
    fn member_references() {
        assert_eq!(member_for_uid("zeynep-1"), "urn:uuid:zeynep-1");
        assert_eq!(member_for_uid(" urn:uuid:A-1 "), "urn:uuid:A-1");
        assert_eq!(member_for_uid("URN:UUID:A-1"), "urn:uuid:A-1");
        assert!(member_is_uid("urn:uuid:ABC-1", "abc-1"));
        assert!(member_is_uid("URN:UUID:abc-1", "urn:uuid:ABC-1"));
        assert!(member_is_uid("https://x.example/1", "https://x.example/1"));
        assert!(!member_is_uid("urn:uuid:abc-1", "abc-2"));
        assert!(!member_is_uid("urn:uuid:", ""));
        assert_eq!(
            member_for_email(" ada@example.com"),
            "mailto:ada@example.com"
        );
        assert_eq!(
            member_email("MAILTO:ada@example.com?subject=Hi"),
            Some("ada@example.com")
        );
        assert_eq!(member_email("urn:uuid:ada@example.com"), None);
        assert_eq!(member_email("mailto:"), None);
        assert_eq!(member_email("ü"), None);
    }

    #[test]
    fn new_groups_in_both_styles() {
        let group = Contact {
            uid: "g-1".into(),
            name: "Design; team".into(),
            members: vec!["urn:uuid:a-1".into(), "mailto:b@example.com".into()],
            ..Contact::default()
        };
        let standard = group_to_vcard(&group, GroupStyle::Standard);
        for line in [
            "VERSION:4.0\r\n",
            "KIND:group\r\n",
            "FN:Design\\; team\r\n",
            "MEMBER:urn:uuid:a-1\r\n",
            "MEMBER:mailto:b@example.com\r\n",
            "UID:g-1\r\n",
        ] {
            assert!(standard.contains(line), "{line} missing in\n{standard}");
        }
        assert!(!standard.contains("\r\nN:"), "vCard 4.0 needs no N");
        let apple = group_to_vcard(&group, GroupStyle::Apple);
        for line in [
            "VERSION:3.0\r\n",
            "N:Design\\; team;;;;\r\n",
            "FN:Design\\; team\r\n",
            "X-ADDRESSBOOKSERVER-KIND:group\r\n",
            "X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a-1\r\n",
            "X-ADDRESSBOOKSERVER-MEMBER:mailto:b@example.com\r\n",
        ] {
            assert!(apple.contains(line), "{line} missing in\n{apple}");
        }
        assert!(!apple.contains("\r\nKIND:"));
        for (text, style) in [(standard, GroupStyle::Standard), (apple, GroupStyle::Apple)] {
            let (back, kind) = parse_vcard_with_kind(&text).expect("card");
            assert_eq!(kind.as_deref(), Some("group"));
            assert_eq!(group_style(&text), Some(style));
            assert_eq!(back.name, group.name);
            assert_eq!(back.members, group.members);
            assert_eq!(back.uid, group.uid);
        }
    }

    #[test]
    fn group_edits_keep_the_card_style_and_unknown_members() {
        // Apple: a member added and one taken out; the member Envelope does
        // not know (GONE-0000) stays, and so does the rest of the card.
        let mut family = parse_vcard(APPLE_GROUP).expect("card");
        family.members = vec!["urn:uuid:GONE-0000".into(), "urn:uuid:can-1".into()];
        family.name = "Relatives".into();
        let updated = upsert_contact(APPLE_GROUP, &family).expect("upsert");
        assert!(updated.contains("FN:Relatives\r\n"), "{updated}");
        assert!(updated.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:GONE-0000\r\n"));
        assert!(updated.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:can-1\r\n"));
        assert!(!updated.contains("zeynep-1"), "{updated}");
        assert!(!updated.contains("\r\nMEMBER:"), "{updated}");
        assert!(updated.contains("X-ADDRESSBOOKSERVER-KIND:group\r\n"));
        assert!(updated.contains("REV:2026-10-01T10:00:00Z\r\n"));
        assert_eq!(parse_vcard(&updated).expect("card").members, family.members);

        // vCard 4.0: new members are MEMBER properties.
        let mut team = parse_vcard(STANDARD_GROUP).expect("card");
        team.members.remove(0);
        team.members.push("urn:uuid:new-1".into());
        let updated = upsert_contact(STANDARD_GROUP, &team).expect("upsert");
        assert!(updated.contains("MEMBER:mailto:sofia@example.com\r\nMEMBER:urn:uuid:new-1\r\n"));
        assert!(!updated.contains("03a0e51f"));
        assert!(updated.contains("X-UNKNOWN:kept\r\n"));
        assert!(updated.contains("KIND:group\r\n"));

        // A card that writes members both ways goes on writing both.
        let both = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Both\r\nKIND:group\r\nX-ADDRESSBOOKSERVER-KIND:group\r\n\
MEMBER:urn:uuid:a-1\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a-1\r\nEND:VCARD\r\n";
        let mut group = parse_vcard(both).expect("card");
        assert_eq!(group.members, ["urn:uuid:a-1"]);
        group.members.push("urn:uuid:b-2".into());
        let updated = upsert_contact(both, &group).expect("upsert");
        assert!(updated.contains("MEMBER:urn:uuid:a-1\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a-1\r\nMEMBER:urn:uuid:b-2\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:b-2\r\n"), "{updated}");

        // An empty Apple group gets Apple's member properties.
        let empty = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:E\r\nFN:E\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nUID:e\r\nEND:VCARD\r\n";
        let mut group = parse_vcard(empty).expect("card");
        group.members.push("urn:uuid:a-1".into());
        let updated = upsert_contact(empty, &group).expect("upsert");
        assert!(
            updated.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a-1\r\n"),
            "{updated}"
        );
    }
}
