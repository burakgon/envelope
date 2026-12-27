//! The person's address books.

use std::sync::Arc;

use envelope_cloud::Scope;
use envelope_core::contacts::{ContactInput, LabeledValue, view};
use envelope_core::db::contacts as cdb;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::Access;
use crate::fail::{Result, told};
use crate::ids::Kind;
use crate::server::{Cx, Does, Needs, Tool, tool};
use crate::show::{self, OTHERS_WORDS};
use crate::text::{clean, line};

const PAGE: i64 = 20;
const MOST: i64 = 50;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            (
                "search_contacts",
                "Search contacts",
                "Finds people in the person's address books by name, address, company or phone number, with all their details. \
                 For somebody who is in no address book, search their mail with `search_mail` and from:name.",
            ),
            Needs::All(&[Scope::ContactsRead]),
            Does::Reads,
            search,
        ),
        tool(
            (
                "save_contact",
                "Save a contact",
                "Adds somebody to an address book, or changes the contact with `id`: what you give replaces what was there, the rest stays. \
                 Look with `search_contacts` first, so that nobody is there twice.",
            ),
            Needs::All(&[Scope::ContactsWrite, Scope::ContactsRead]),
            Does::Destroys { again: false },
            save,
        ),
    ]
}

/// An address or number with what kind it is.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Labelled {
    value: String,
    /// home, work, mobile, or a word of the person's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Contact {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    emails: Vec<Labelled>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    phones: Vec<Labelled>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    addresses: Vec<Labelled>,
    #[serde(skip_serializing_if = "Option::is_none")]
    company: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<String>,
    /// 1990-05-31, or --05-31 without the year.
    #[serde(skip_serializing_if = "Option::is_none")]
    birthday: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    book: Option<String>,
}

fn out(all: &[LabeledValue]) -> Vec<Labelled> {
    all.iter()
        .take(20)
        .map(|v| Labelled {
            value: line(&v.value, 300),
            label: v.label.as_deref().map(|l| line(l, 40)),
        })
        .collect()
}

fn shown(access: &Access, row: &cdb::ContactRow) -> Result<Contact> {
    let v = view(row, None);
    let books = access.books()?;
    let one = |t: Option<String>, max| t.map(|t| line(&t, max)).filter(|t| !t.is_empty());
    Ok(Contact {
        id: Kind::Contact.id(v.id),
        name: line(&v.name, 200),
        emails: out(&v.emails),
        phones: out(&v.phones),
        addresses: out(&v.addresses),
        company: one(v.organization, 200),
        job: one(v.title, 200),
        birthday: one(v.birthday, 20),
        notes: one(v.notes, 1000),
        book: books
            .iter()
            .find(|b| b.id == v.book_id && books.len() > 1)
            .map(|b| line(&b.name, 80)),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchArgs {
    /// Words of the name, address, company or number; empty lists everybody by name.
    #[serde(default)]
    query: String,
    /// People per page: 20 unless given, 50 at most.
    limit: Option<u32>,
    /// `next_cursor` of the page before, with the same query.
    cursor: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Found {
    note: &'static str,
    contacts: Vec<Contact>,
    /// How many more there are after these.
    more: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

async fn search(cx: Arc<Cx>, args: SearchArgs) -> Result<Found> {
    let at: i64 = match args.cursor.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(c) => match c.strip_prefix('p').and_then(|c| c.parse().ok()) {
            Some(at) if (0..1_000_000).contains(&at) => at,
            _ => return told("That cursor is not one of `next_cursor`."),
        },
    };
    let limit = args.limit.map_or(PAGE, i64::from).clamp(1, MOST);
    crate::query::words(&args.query)?;
    cx.note(&args.query);
    cx.run(move |access| {
        let terms = cdb::search_terms(&args.query);
        let books = access.books()?;
        // All of them at once, or one book after the other when some of the
        // person's are not covered.
        let all = !access.limited();
        let scopes: Vec<Option<i64>> = if all {
            vec![None]
        } else {
            books.iter().map(|b| Some(b.id)).collect()
        };
        let (mut total, mut skip) = (0, at);
        let mut ids = Vec::new();
        for book in scopes {
            let want = limit - ids.len() as i64;
            let (count, rows) = access
                .engine()
                .db
                .read(|c| cdb::list_contacts(c, &terms, book, skip, want.max(0)))?;
            total += count;
            skip = (skip - count).max(0);
            ids.extend(rows.into_iter().map(|r| r.id));
        }
        let mut contacts = Vec::new();
        for id in &ids {
            contacts.push(shown(access, &access.contact(*id)?)?);
        }
        let after = at + ids.len() as i64;
        Ok(Found {
            note: OTHERS_WORDS,
            contacts,
            more: (total - after).max(0),
            next_cursor: (after < total && !ids.is_empty()).then(|| format!("p{after}")),
        })
    })
    .await
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveArgs {
    /// The contact to change (contact_…); leave out to add one.
    id: Option<String>,
    /// Needed for a new one.
    name: Option<String>,
    /// All their addresses, instead of those before.
    emails: Option<Vec<Labelled>>,
    /// All their numbers, instead of those before.
    phones: Option<Vec<Labelled>>,
    company: Option<String>,
    job: Option<String>,
    /// 1990-05-31, or --05-31 without the year.
    birthday: Option<String>,
    notes: Option<String>,
    /// The address book for a new one, by id or name; the first that can be written to unless given.
    book: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Saved {
    note: &'static str,
    result: &'static str,
    contact: Contact,
}

fn labelled(all: Vec<Labelled>) -> Vec<LabeledValue> {
    all.into_iter()
        .take(20)
        .map(|v| LabeledValue {
            value: line(&v.value, 300),
            label: v.label.map(|l| line(&l, 40)).filter(|l| !l.is_empty()),
        })
        .filter(|v| !v.value.is_empty())
        .collect()
}

async fn save(cx: Arc<Cx>, args: SaveArgs) -> Result<Saved> {
    if let Some(emails) = &args.emails {
        for e in emails {
            crate::drafts::address(&e.value)?;
        }
    }
    let id = args
        .id
        .as_deref()
        .map(|id| Kind::Contact.parse(id))
        .transpose()?;
    // The engine writes what it is given: everything not changed goes along,
    // the photo too.
    let photo = match id {
        Some(id) => {
            cx.run(move |access| access.contact(id)).await?;
            cx.engine().contact(id).await?.photo
        }
        None => None,
    };
    let input = cx
        .run(move |access| {
            let books = access.books()?;
            let mut input = match id {
                Some(id) => {
                    let row = access.contact(id)?;
                    let v = view(&row, None);
                    ContactInput {
                        id: Some(id),
                        book_id: v.book_id,
                        name: v.name,
                        given_name: v.given_name,
                        family_name: v.family_name,
                        emails: v.emails,
                        phones: v.phones,
                        addresses: v.addresses,
                        urls: v.urls,
                        organization: v.organization,
                        title: v.title,
                        birthday: v.birthday,
                        notes: v.notes,
                        photo,
                    }
                }
                None => {
                    let book = match args.book.as_deref() {
                        Some(name) => {
                            show::named(&books, Kind::Book, name, |b| b.id, |b| &b.name)?
                        }
                        None => match books.iter().find(|b| !b.read_only) {
                            Some(book) => book.clone(),
                            None => {
                                return told(
                                    "This connection covers no address book that can be written to.",
                                );
                            }
                        },
                    };
                    ContactInput {
                        book_id: book.id,
                        ..ContactInput::default()
                    }
                }
            };
            if books.iter().any(|b| b.id == input.book_id && b.read_only) {
                return told("That address book can only be read.");
            }
            if let Some(name) = &args.name {
                input.name = line(name, 200);
                // The parts of the name before are not those of the new one.
                input.given_name = None;
                input.family_name = None;
            }
            if let Some(emails) = args.emails {
                input.emails = labelled(emails);
            }
            if let Some(phones) = args.phones {
                input.phones = labelled(phones);
            }
            for (given, field) in [
                (&args.company, &mut input.organization),
                (&args.job, &mut input.title),
                (&args.birthday, &mut input.birthday),
            ] {
                if let Some(given) = given {
                    *field = Some(line(given, 200)).filter(|g| !g.is_empty());
                }
            }
            if let Some(birthday) = &input.birthday {
                let full = birthday
                    .strip_prefix("--")
                    .map_or_else(|| birthday.clone(), |md| format!("2000-{md}"));
                if chrono::NaiveDate::parse_from_str(&full, "%Y-%m-%d").is_err() {
                    return told("Write `birthday` as 1990-05-31, or --05-31 without the year.");
                }
            }
            if let Some(notes) = &args.notes {
                input.notes = Some(clean(notes).trim().to_string()).filter(|n| !n.is_empty());
            }
            if input.name.is_empty() && input.emails.is_empty() && input.phones.is_empty() {
                return told("Give the contact a `name`.");
            }
            Ok(input)
        })
        .await?;
    cx.note(&input.name);
    if input.id.is_none() {
        cx.makes().await?;
    }
    let id = cx.engine().save_contact(input).await?;
    let contact = cx
        .run(move |access| shown(access, &access.contact(id)?))
        .await?;
    Ok(Saved {
        note: OTHERS_WORDS,
        result: "Saved.",
        contact,
    })
}
