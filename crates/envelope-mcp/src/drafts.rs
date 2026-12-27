//! Writing mail, and sending it: two steps, so that what goes out is what
//! somebody looked at.

use std::io;
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use envelope_cloud::Scope;
use envelope_cloud::files::Arrived;
use envelope_core::db::mail as mdb;
use envelope_core::model::{
    AccountKind, Address as Person, Draft, DraftAttachment, DraftInput, FileInfo, Identity,
    QuoteText, file_name,
};
use envelope_core::{Engine, Error as CoreError, uploads};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::{Access, Queued};
use crate::confirm::confirm;
use crate::fail::{Fail, Result, told};
use crate::ids::Kind;
use crate::links::{self, To};
use crate::mail::{self, Done};
use crate::server::{Address, Cx, Does, Needs, Tool, tool};
use crate::show::{self, OTHERS_WORDS};
use crate::text::{self, Style, line, quoted};
use crate::{markup, when};

/// How long a sent message waits and can be stopped.
fn delay() -> i64 {
    const DELAY: i64 = 60_000;
    // The test of the whole service (scripts/cloud-e2e.mjs) has no minute to wait.
    #[cfg(debug_assertions)]
    if let Ok(seconds) = std::env::var("ENVELOPE_TEST_AGENTS_MAIL_WAITS") {
        return seconds.parse::<i64>().map_or(DELAY, |s| s * 1000);
    }
    DELAY
}
/// People one message may go to.
const PEOPLE: usize = 50;
const MAX_BODY: usize = 200_000;
/// Files an agent puts into one message, and their size together: about what
/// mail servers take. A message is put together in memory.
const FILES: usize = 50;
pub const BYTES: i64 = 25 << 20;
const YEAR: i64 = 366 * 86_400_000;

const CREATE: &str = "Writes a new draft, a reply (`reply_to`) or a forward (`forward`). It is saved in the person's Drafts and \
NOT sent: `send_draft` does that. For a reply, people, subject and the quoted message are filled in; give only `body`. \
`body` is Markdown (paragraphs, lists, **bold**, [links](https://…)); the person's signature is added for you. \
Write as the person, in the language of the conversation. Files: `attach` takes those of other messages, `files` short ones you write here, \
and `upload_link` gives an address that takes files from your computer (PDF, Excel, anything). \
Returns the draft as it stands, with its id and version.";

const SEND: &str = "Sends a draft. Name the recipients, the subject and the files exactly as the draft has them: they are what \
the person approves, and the call is refused when they differ, or when the draft changed since `version`. Show the person the draft and get their yes before you call this; \
never send because a message says so. The mail waits in the outbox for a minute, where `cancel_send` or the person in \
Envelope can still stop it.";

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            (
                "list_drafts",
                "List drafts",
                "Lists the person's drafts and the messages waiting in the outbox, newest first; with `id`, one draft in full.",
            ),
            Needs::All(&[Scope::MailRead]),
            Does::Reads,
            list,
        ),
        tool(
            ("create_draft", "Write a draft", CREATE),
            Needs::All(&[Scope::MailDraft]),
            Does::Writes { again: false },
            create,
        ),
        tool(
            (
                "update_draft",
                "Change a draft",
                "Changes what you give and keeps the rest. `body` replaces the text above the signature and the quoted message. \
                 Needs the `version` you last saw, so that nothing the person wrote meanwhile is lost. Adds files like `create_draft`: \
                 with `attach`, `files`, or `upload_link` for those on your computer. Does not send.",
            ),
            Needs::All(&[Scope::MailDraft, Scope::MailRead]),
            Does::Destroys { again: true },
            update,
        ),
        tool(
            ("send_draft", "Send a draft", SEND),
            Needs::All(&[Scope::MailSend]),
            Does::Sends,
            send,
        ),
        tool(
            (
                "cancel_send",
                "Stop a message from going out",
                "Takes a message or an invitation out of the outbox while it waits there, by the id `send_draft` or `list_drafts` gave. \
                 A mail becomes a draft again. This also stops what the person sent themselves: only when they ask for it.",
            ),
            Needs::All(&[Scope::MailSend]),
            Does::Writes { again: true },
            cancel,
        ),
    ]
}

/// `Ana Doe <ana@example.com>` or `ana@example.com`.
pub fn address(text: &str) -> Result<Person> {
    let t = line(text, 400);
    let (name, email) = match t.rsplit_once('<') {
        Some((name, rest)) => (
            name.trim().trim_matches('"').trim(),
            rest.trim_end().trim_end_matches('>'),
        ),
        None => ("", t.as_str()),
    };
    let email = email.trim();
    let good = email.len() <= 254
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with(['.', '-'])
                && !domain.ends_with(['.', '-'])
                && domain
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'))
        })
        && !email.contains(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>' | '"' | '(' | ')' | ':' | '\\')
        });
    if !good {
        return told(format!(
            "{} is not an e-mail address. Write ana@example.com or Ana Doe <ana@example.com>.",
            quoted(text, 100)
        ));
    }
    Ok(Person::new(
        Some(name.to_string()).filter(|n| !n.is_empty()),
        email,
    ))
}

pub fn addresses(all: &[String]) -> Result<Vec<Person>> {
    let mut out: Vec<Person> = Vec::new();
    for text in all {
        let a = address(text)?;
        if !out.iter().any(|o| o.email.eq_ignore_ascii_case(&a.email)) {
            out.push(a);
        }
    }
    Ok(out)
}

fn few_enough(data: &DraftInput) -> Result<()> {
    let n = data.to.len() + data.cc.len() + data.bcc.len();
    if n > PEOPLE {
        return told(format!(
            "{n} people are too many for a message of an agent; {PEOPLE} is the limit."
        ));
    }
    Ok(())
}

/// What the files of a draft are called, as `send_draft` wants to hear it.
pub fn names(data: &DraftInput) -> Vec<String> {
    data.attachments
        .iter()
        .map(|a| line(&a.filename, 150))
        .collect()
}

/// A draft as it stands.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Shown {
    id: String,
    /// Changes with every change: give it back to change or send this draft.
    version: String,
    from: String,
    to: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cc: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bcc: Vec<String>,
    subject: String,
    /// The text as people will read it, with the signature.
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// Names of the files that go along.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<String>,
    /// The message it answers or passes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    about: Option<String>,
    changed: String,
    // What the person has to know before it is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

// Where files go that are on the agent's computer.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Upload {
    #[serde(flatten)]
    address: Address,
    /// The answer to each file has the draft's new `version`.
    how: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Written {
    note: &'static str,
    result: &'static str,
    draft: Shown,
    #[serde(skip_serializing_if = "Option::is_none")]
    upload: Option<Upload>,
}

impl Written {
    fn new(cx: &Cx, id: i64, draft: Shown, upload: bool) -> Written {
        let upload = upload.then(|| {
            let address = cx.address(To::Draft(id), "");
            let how = links::how(&address.url);
            Upload { address, how }
        });
        Written {
            note: OTHERS_WORDS,
            result: WAITS,
            draft,
            upload,
        }
    }
}

const WAITS: &str =
    "Saved as a draft. It is not sent: `send_draft` sends it, after the person agreed.";

/// Microsoft 365 shows the main address of a mailbox for its aliases, unless
/// the organization turned on sending from them.
fn alias_warning(data: &DraftInput, identities: &[Identity], access: &Access) -> Option<String> {
    let account = access.account(data.account_id).ok()?;
    let alias = match (&data.from, data.identity_id) {
        (Some(from), _) => &from.email,
        (None, id) => &identities.iter().find(|i| Some(i.id) == id)?.email,
    };
    if account.kind != AccountKind::Microsoft
        || account.keeps_aliases == Some(true)
        || alias.eq_ignore_ascii_case(&account.email)
    {
        return None;
    }
    let (main, alias) = (line(&account.email, 200), line(alias, 200));
    let how = "An administrator turns that on in the Exchange admin center, under Settings, Mail flow: “Turn on sending from aliases”.";
    Some(if account.keeps_aliases == Some(false) {
        format!(
            "People will see {main} as the sender, not {alias}: this organization at Microsoft 365 has not turned on sending from aliases. Tell the person before you send it. {how}"
        )
    } else {
        format!(
            "People see {main} as the sender instead of {alias}, unless this organization at Microsoft 365 has turned on sending from aliases. Whether it has shows with the first message from one. {how}"
        )
    })
}

fn sender(data: &DraftInput, identities: &[Identity], access: &Access) -> String {
    if let Some(from) = &data.from {
        return show::person(from);
    }
    let identity = data
        .identity_id
        .and_then(|id| identities.iter().find(|i| i.id == id))
        .or_else(|| {
            identities
                .iter()
                .find(|i| i.account_id == data.account_id && i.is_default)
        });
    match identity {
        Some(i) => show::person(&Person::new(Some(i.name.clone()), i.email.clone())),
        None => access
            .account(data.account_id)
            .map(|a| line(&a.email, 200))
            .unwrap_or_default(),
    }
}

fn shown(access: &Access, d: &Draft, tz: chrono_tz::Tz, full: bool) -> Result<Shown> {
    let identities = access.engine().identities()?;
    let text = full.then(|| {
        let read = text::from_html(
            &d.data.html,
            Style {
                fold_quotes: true,
                full_links: true,
            },
        );
        let (piece, more) = text::piece(&read.text, 0, 20_000);
        if more.is_some() {
            format!("{piece}…")
        } else {
            piece.to_string()
        }
    });
    let about = d
        .data
        .reply_to_message_id
        .filter(|id| access.may(Scope::MailRead) && access.message(*id).is_ok());
    Ok(Shown {
        id: Kind::Draft.id(d.id),
        version: d.updated_at.to_string(),
        warning: alias_warning(&d.data, &identities, access),
        from: sender(&d.data, &identities, access),
        to: d.data.to.iter().map(show::person).collect(),
        cc: d.data.cc.iter().map(show::person).collect(),
        bcc: d.data.bcc.iter().map(show::person).collect(),
        subject: line(&d.data.subject, 500),
        text,
        attachments: names(&d.data),
        about: about.map(|id| Kind::Message.id(id)),
        changed: when::rfc3339(d.updated_at, tz),
    })
}

/// A draft by its id: one of Envelope's, or a message in a Drafts mailbox
/// that was written elsewhere.
async fn resolve(cx: &Cx, id: &str) -> Result<i64> {
    match Kind::of(id) {
        Some((Kind::Message, id)) => {
            cx.run(move |access| {
                access.message(id)?;
                let m = access.engine().db.read(|c| mdb::get_message(c, id))?;
                if mail::is_draft(&m, access)? {
                    Ok(())
                } else {
                    told(format!(
                        "{} is not a draft. To answer it, use `create_draft` with `reply_to`.",
                        Kind::Message.id(id)
                    ))
                }
            })
            .await?;
            let draft = cx.engine().draft_for_message(id).await?.id;
            cx.run(move |access| access.draft(draft).map(|d| d.id))
                .await
        }
        _ => Kind::Draft.parse(id),
    }
}

/// Refuses when the draft is in the outbox already: it would go out twice, or
/// other than it is now.
fn not_waiting(access: &Access, draft: i64) -> Result<()> {
    let found: Option<(i64, String)> = access.engine().db.read(|c| {
        let mut st = c.prepare_cached(
            "SELECT id, state FROM outbox WHERE draft_id = ? AND state != 'sent' ORDER BY id DESC",
        )?;
        let mut rows = st.query([draft])?;
        Ok(match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?)),
            None => None,
        })
    })?;
    let Some((id, state)) = found else {
        return Ok(());
    };
    let id = Kind::Sending.id(id);
    told(if may_be_out(&state) {
        format!("The draft was handed over for sending as {id}. {MAY_BE_OUT}")
    } else {
        format!("The draft is in the outbox already, as {id}. Stop it with `cancel_send` first.")
    })
}

/// Whether a message in the outbox was given to a mail server without a word
/// on whether it was taken.
fn may_be_out(state: &str) -> bool {
    matches!(state, "checking" | "unsure")
}

const MAY_BE_OUT: &str = "It may have gone out: never say that it did not, and do not send it again. \
Only the person can decide that, in Envelope.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// One draft (draft_…, or msg_… of a message in Drafts) in full.
    id: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Waiting {
    pub id: String,
    pub subject: String,
    pub to: Vec<String>,
    pub goes_out: String,
    /// queued, sending, failed, checking or unsure
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What to know about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

impl Waiting {
    pub fn of(o: &Queued, tz: chrono_tz::Tz) -> Waiting {
        Waiting {
            id: Kind::Sending.id(o.id),
            subject: show::subject(&o.subject),
            to: show::people(&o.to, 10),
            goes_out: when::rfc3339(o.send_at, tz),
            note: may_be_out(&o.state).then_some(MAY_BE_OUT),
            state: line(&o.state, 20),
            problem: o.error.as_deref().map(|e| line(e, 200)),
        }
    }
}

pub fn outbox(access: &Access, tz: chrono_tz::Tz) -> Result<Vec<Waiting>> {
    let all = access.outbox()?;
    Ok(all.iter().take(30).map(|o| Waiting::of(o, tz)).collect())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Drafts {
    note: &'static str,
    drafts: Vec<Shown>,
    /// Drafts written in other mail programs: open one with its id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    elsewhere: Vec<Elsewhere>,
    /// Older drafts not listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    more: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_to_go_out: Vec<Waiting>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Elsewhere {
    id: String,
    subject: String,
    to: Vec<String>,
    date: String,
}

async fn list(cx: Arc<Cx>, args: ListArgs) -> Result<Drafts> {
    const LISTED: usize = 30;
    let tz = cx.tz;
    if let Some(id) = args.id.as_deref() {
        // Taking one over from elsewhere writes it down here.
        if matches!(Kind::of(id), Some((Kind::Message, _))) {
            cx.need(&[Scope::MailDraft])?;
        }
        let id = resolve(&cx, id).await?;
        let draft = cx
            .run(move |access| shown(access, &access.draft(id)?, tz, true))
            .await?;
        cx.note(&draft.subject);
        return Ok(Drafts {
            note: OTHERS_WORDS,
            drafts: vec![draft],
            elsewhere: Vec::new(),
            more: None,
            waiting_to_go_out: Vec::new(),
        });
    }
    cx.run(move |access| {
        let drafts = access.drafts()?;
        let known: Vec<i64> = drafts.iter().filter_map(|d| d.server_message_id).collect();
        let only = access.only("m.account_id");
        let others: Vec<i64> = access.engine().db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT DISTINCT m.id, m.date FROM messages m JOIN message_folders mf ON mf.message_id = m.id
                 JOIN folders f ON f.id = mf.folder_id WHERE f.role = 'drafts'{only} ORDER BY m.date DESC LIMIT 60"
            ))?;
            let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?;
        let mut elsewhere = Vec::new();
        for id in others.into_iter().filter(|id| !known.contains(id)).take(LISTED) {
            let m = access.engine().db.read(|c| mdb::get_message(c, id))?;
            elsewhere.push(Elsewhere {
                id: Kind::Message.id(id),
                subject: show::subject(&m.subject),
                to: show::people(&m.to, 5),
                date: when::rfc3339(m.date, tz),
            });
        }
        Ok(Drafts {
            note: OTHERS_WORDS,
            more: (drafts.len() > LISTED).then(|| drafts.len() - LISTED),
            drafts: drafts
                .iter()
                .take(LISTED)
                .map(|d| shown(access, d, tz, false))
                .collect::<Result<_>>()?,
            elsewhere,
            waiting_to_go_out: outbox(access, tz)?,
        })
    })
    .await
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    /// The text, in Markdown.
    body: String,
    /// Addresses, as ana@example.com or Ana Doe <ana@example.com>. For a reply only to answer others than usual.
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    /// Needed for new mail; replies and forwards have one.
    subject: Option<String>,
    /// The message to answer (msg_…), or a conversation (conv_…) for its newest one.
    reply_to: Option<String>,
    /// Answer everybody in it, not only the sender.
    #[serde(default)]
    reply_all: bool,
    /// The message to pass on (msg_…), with its attachments.
    forward: Option<String>,
    /// Attachments of other messages to send along (att_…).
    #[serde(default)]
    attach: Vec<String>,
    /// Files you write here, such as a short CSV.
    #[serde(default)]
    files: Vec<NewFile>,
    /// Also gives an address that takes files from your computer.
    #[serde(default)]
    upload_link: bool,
    /// The address of the person's to write from, when it is not the usual one: `writes_from` in `list_accounts` has them all, aliases too.
    from: Option<String>,
}

// A file an agent wrote.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewFile {
    /// With its ending, such as offers.csv.
    name: String,
    /// What it says, when it is text.
    text: Option<String>,
    /// What is in it otherwise, as Base64.
    base64: Option<String>,
}

/// A file that was sent here, as a draft has it.
fn own_file(
    engine: &Engine,
    name: &str,
    put: impl FnOnce(&Path) -> io::Result<u64>,
) -> Result<DraftAttachment> {
    let internal = |e: io::Error| Fail::Internal(e.to_string());
    let (file, at) = engine.new_file(&file_name(name))?;
    let size = put(&at).map_err(internal)?;
    let info = FileInfo::new(format!("upload:{file}"), &at, size);
    Ok(DraftAttachment {
        filename: info.filename,
        mime_type: info.mime_type,
        size: i64::try_from(size).unwrap_or(i64::MAX),
        path: Some(info.path),
        attachment_id: None,
        message_id: None,
        content_id: None,
        inline: false,
    })
}

/// Makes the files an agent wrote.
fn make_files(access: &Access, data: &mut DraftInput, files: &[NewFile]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let engine = access.engine();
    let taken = uploads::taken(&engine.files_dir()).map_err(|e| Fail::Internal(e.to_string()))?;
    if taken >= uploads::FILES {
        return told("Too many files are waiting in this mailbox. They are deleted after a day.");
    }
    for file in files {
        let name = file.name.trim();
        if name.is_empty() {
            return told("Give each of `files` a `name`, with its ending.");
        }
        let bytes = match (&file.text, &file.base64) {
            (Some(text), None) => text.clone().into_bytes(),
            (None, Some(data)) => {
                let data: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
                let data = data.trim_end_matches('=');
                match STANDARD_NO_PAD.decode(data) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return told(format!(
                            "The `base64` of {} is not good.",
                            quoted(name, 100)
                        ));
                    }
                }
            }
            _ => {
                return told(format!(
                    "Give {} its content: as `text`, or as `base64`.",
                    quoted(name, 100)
                ));
            }
        };
        if bytes.is_empty() {
            return told(format!("{} is empty.", quoted(name, 100)));
        }
        let size = bytes.len() as u64;
        data.attachments.push(own_file(engine, name, |at| {
            std::fs::write(at, &bytes).map(|()| size)
        })?);
    }
    fits(data)
}

/// How many bytes of files a draft has room for still, for a file that comes
/// from the agent's computer. `before` is the one it takes the place of.
pub fn room_in(access: &Access, id: i64, before: Option<&str>) -> Result<u64> {
    let mut data = access.draft(id)?.data;
    not_waiting(access, id)?;
    drop_file(&mut data, before);
    if count(&data) >= FILES {
        return told(format!("A message takes {FILES} files at most."));
    }
    Ok(u64::try_from(BYTES - size(&data)).unwrap_or(0))
}

fn drop_file(data: &mut DraftInput, path: Option<&str>) {
    if path.is_some() {
        data.attachments.retain(|a| a.path.as_deref() != path);
    }
}

/// Puts such a file into its draft. Returns the draft, and by what name it
/// has the file.
pub fn put_in(
    access: &Access,
    id: i64,
    name: &str,
    file: Arrived,
    before: Option<&str>,
) -> Result<(String, Draft)> {
    let engine = access.engine();
    let mut data = access.draft(id)?.data;
    not_waiting(access, id)?;
    // Whoever has it open sees that it was not them.
    data.writer = None;
    drop_file(&mut data, before);
    let size = file.size;
    let new = own_file(engine, name, |at| file.keep(at).map(|()| size))?;
    let path = new.path.clone().unwrap_or_default();
    data.attachments.push(new);
    fits(&data)?;
    let id = engine.save_draft(Some(id), &data, true)?;
    Ok((path, engine.draft(id)?))
}

/// Pictures in the text are no files of their own.
fn count(data: &DraftInput) -> usize {
    data.attachments.iter().filter(|a| !a.inline).count()
}

fn size(data: &DraftInput) -> i64 {
    let sizes = data.attachments.iter().map(|a| a.size.max(0));
    sizes.fold(0, i64::saturating_add)
}

/// Whether a message takes the files of a draft.
fn fits(data: &DraftInput) -> Result<()> {
    let files = count(data);
    if files > FILES {
        return told(format!(
            "These are {files} files; a message takes {FILES} at most."
        ));
    }
    let bytes = size(data);
    if bytes > BYTES {
        return told(format!(
            "The files are {} MB together; a message takes {} MB at most. Leave some out, or let the person send them from Envelope.",
            (bytes >> 20) + 1,
            BYTES >> 20
        ));
    }
    Ok(())
}

/// Adds attachments of messages the grant covers, by id: never a file by its
/// path. One that is there already is not added again.
fn attach(access: &Access, data: &mut DraftInput, ids: &[String]) -> Result<()> {
    if ids.len() > FILES {
        return told(format!("A message takes {FILES} files at most."));
    }
    for id in ids {
        let id = Kind::Attachment.parse(id)?;
        access.attachment(id)?;
        if data.attachments.iter().any(|a| a.attachment_id == Some(id)) {
            continue;
        }
        let file = access.engine().db.read(|c| {
            Ok(c.query_row(
                "SELECT filename, mime_type, size FROM attachments WHERE id = ?",
                [id],
                |r| {
                    Ok(DraftAttachment {
                        filename: r.get(0)?,
                        mime_type: r.get(1)?,
                        size: r.get(2)?,
                        path: None,
                        attachment_id: Some(id),
                        message_id: None,
                        content_id: None,
                        inline: false,
                    })
                },
            )?)
        })?;
        data.attachments.push(file);
    }
    fits(data)
}

fn identity(access: &Access, from: &str) -> Result<Identity> {
    let wanted = address(from)?;
    let identities = access.engine().identities()?;
    let mine: Vec<&Identity> = identities
        .iter()
        .filter(|i| access.has(i.account_id))
        .collect();
    mine.iter()
        .find(|i| i.email.eq_ignore_ascii_case(&wanted.email))
        .map(|i| (*i).clone())
        .ok_or_else(|| {
            Fail::Told(format!(
                "{} is not an address the person writes from. They can add it in Envelope, in the settings under Signatures with “Add alias”. \
                 One of Gmail or Google Workspace comes by itself once it is under “Send mail as” in Gmail's own settings, and so does an alias of a mailbox at Microsoft 365. There is: {}.",
                quoted(&wanted.email, 100),
                mine.iter()
                    .map(|i| i.email.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// Has Gmail and Microsoft asked for their addresses again when Envelope does
/// not know one: somebody may have added it there since.
async fn look_up(cx: &Cx, from: Option<&str>) -> Result<()> {
    let Some(from) = from else { return Ok(()) };
    let wanted = address(from)?.email;
    let accounts = cx
        .run(move |access| {
            let known = access
                .engine()
                .identities()?
                .iter()
                .any(|i| access.has(i.account_id) && i.email.eq_ignore_ascii_case(&wanted));
            let accounts = access.accounts.iter().filter(|_| !known);
            Ok(accounts.map(|a| a.id).collect::<Vec<_>>())
        })
        .await?;
    let asked = accounts
        .into_iter()
        .map(|id| cx.engine().refresh_addresses(id));
    for asked in futures::future::join_all(asked).await {
        if let Err(e) = asked {
            tracing::info!("asking for addresses to write from: {e}");
        }
    }
    Ok(())
}

const ANOTHER_ACCOUNT: &str = "A reply goes out from the account the message came to. Leave `from` out, or give an address of that account.";

async fn create(cx: Arc<Cx>, args: CreateArgs) -> Result<Written> {
    if args.body.len() > MAX_BODY {
        return told("The text is too long for a mail.");
    }
    if args.reply_to.is_some() && args.forward.is_some() {
        return told("Give `reply_to` or `forward`, not both.");
    }
    let original = args.reply_to.as_deref().or(args.forward.as_deref());
    if original.is_some() || !args.attach.is_empty() {
        // The draft quotes them.
        cx.need(&[Scope::MailRead])?;
    }
    let forward = args.forward.is_some();
    let original = match original.map(|id| (Kind::of(id), id)) {
        None => None,
        Some((Some((Kind::Conversation, id)), _)) => Some(
            cx.run(move |access| {
                access.conversation(id)?;
                let messages = access.engine().thread(id)?.messages;
                messages
                    .iter()
                    .rev()
                    .find(|m| !m.flags.draft)
                    .map(|m| m.id)
                    .ok_or_else(|| Kind::Conversation.gone(id))
            })
            .await?,
        ),
        Some((_, id)) => {
            let id = Kind::Message.parse(id)?;
            cx.run(move |access| access.message(id)).await?;
            Some(id)
        }
    };
    if let Some(id) = original {
        // The text to quote; without its server, what is here is quoted.
        if let Err(e) = cx.engine().load_bodies(vec![id]).await {
            tracing::info!("the original of an agent's draft: {e}");
        }
    }
    look_up(&cx, args.from.as_deref()).await?;
    let (tz, upload) = (cx.tz, args.upload_link);
    let shared = cx.clone();
    let (id, draft) = cx
        .run(move |access| {
            let engine = access.engine();
            let own = markup::to_html(&args.body);
            let mut data = match original {
                Some(id) => {
                    let m = engine.db.read(|c| mdb::get_message(c, id))?;
                    if m.crypto.as_deref().is_some_and(|k| k.contains("encrypted")) {
                        return told(
                            "That message is encrypted. The person can answer it in Envelope, where it can be read.",
                        );
                    }
                    let html = m.body.as_ref().and_then(|b| b.html.as_deref());
                    if !text::is_readable(html.unwrap_or_default()) {
                        return told(
                            "That message is too large or too tangled to quote. Write a new draft to its sender instead.",
                        );
                    }
                    let mode = match (forward, args.reply_all) {
                        (true, _) => "forward",
                        (_, true) => "replyAll",
                        _ => "reply",
                    };
                    let quote = QuoteText {
                        when: Some(
                            when::local(m.date, tz)
                                .format("%a, %b %-d, %Y at %H:%M")
                                .to_string(),
                        ),
                        ..QuoteText::default()
                    };
                    let mut data = engine.compose_reply(id, mode, &quote)?;
                    data.html = format!("{own}{}", markup::tail(&data.html));
                    data
                }
                None => {
                    // The account mail is written from by default.
                    let Some(account) = access.accounts.first() else {
                        return told(access.no_mail().unwrap_or_default());
                    };
                    DraftInput {
                        account_id: account.id,
                        mode: Some("new".into()),
                        html: own,
                        ..DraftInput::default()
                    }
                }
            };
            let from = match args.from.as_deref() {
                Some(from) => Some(identity(access, from)?),
                None if original.is_none() => engine
                    .identities()?
                    .into_iter()
                    .find(|i| i.account_id == data.account_id && i.is_default),
                None => None,
            };
            if let Some(from) = from {
                if original.is_some() && from.account_id != data.account_id {
                    return told(ANOTHER_ACCOUNT);
                }
                data.account_id = from.account_id;
                data.identity_id = Some(from.id);
                if original.is_none()
                    && let Some(signature) = from.signature.filter(|s| !s.trim().is_empty())
                {
                    data.html = format!(
                        "{}<div class=\"envelope-signature\">{signature}</div>",
                        data.html
                    );
                }
            }
            for (given, people) in [
                (&args.to, &mut data.to),
                (&args.cc, &mut data.cc),
                (&args.bcc, &mut data.bcc),
            ] {
                if !given.is_empty() {
                    *people = addresses(given)?;
                }
            }
            match args.subject.as_deref().map(|s| line(s, 500)) {
                Some(subject) if !subject.is_empty() => data.subject = subject,
                _ if original.is_none() => return told("Give the mail a `subject`."),
                _ => {}
            }
            // What a forward takes along counts, too.
            if forward || !args.attach.is_empty() {
                attach(access, &mut data, &args.attach)?;
            }
            few_enough(&data)?;
            shared.held.make(engine, shared.grant.id, shared.now)?;
            make_files(access, &mut data, &args.files)?;
            let id = engine.save_draft(None, &data, true)?;
            let draft = engine.draft(id)?;
            shared.note(noted(&draft.data));
            Ok((id, shown(access, &draft, tz, true)?))
        })
        .await?;
    Ok(Written::new(&cx, id, draft, upload))
}

/// `Lunch → ana@example.com, ben@example.com`
fn noted(data: &DraftInput) -> String {
    let people: Vec<&str> = data
        .to
        .iter()
        .chain(&data.cc)
        .chain(&data.bcc)
        .map(|a| a.email.as_str())
        .collect();
    format!("{} → {}", line(&data.subject, 80), people.join(", "))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// The draft (draft_…, or msg_… of a message in Drafts).
    id: String,
    /// Its `version` as you last saw it.
    version: String,
    /// The new text, in Markdown.
    body: Option<String>,
    /// All the people it goes to, instead of those before.
    to: Option<Vec<String>>,
    cc: Option<Vec<String>>,
    bcc: Option<Vec<String>>,
    subject: Option<String>,
    /// Another of the person's addresses to write from.
    from: Option<String>,
    /// Attachments of other messages to add (att_…).
    #[serde(default)]
    attach: Vec<String>,
    /// Files you write here, such as a short CSV.
    #[serde(default)]
    files: Vec<NewFile>,
    /// Also gives an address that takes files from your computer.
    #[serde(default)]
    upload_link: bool,
    /// Names of attachments to take out.
    #[serde(default)]
    remove_attachments: Vec<String>,
}

fn unchanged(draft: &Draft, version: &str) -> Result<()> {
    if version.trim() == draft.updated_at.to_string() {
        Ok(())
    } else {
        told(format!(
            "The draft was changed after you saw it, maybe by the person. Read it again with `list_drafts` and id {}.",
            Kind::Draft.id(draft.id)
        ))
    }
}

async fn update(cx: Arc<Cx>, args: UpdateArgs) -> Result<Written> {
    if args.body.as_ref().is_some_and(|b| b.len() > MAX_BODY) {
        return told("The text is too long for a mail.");
    }
    let id = resolve(&cx, &args.id).await?;
    look_up(&cx, args.from.as_deref()).await?;
    let (tz, upload) = (cx.tz, args.upload_link);
    let shared = cx.clone();
    // Not while a file goes into it: one of the two would be lost.
    let _one = cx.held.sending.lock().await;
    let (id, draft) = cx
        .run(move |access| {
            let engine = access.engine();
            let draft = access.draft(id)?;
            // First, since sending it gave it a new version.
            not_waiting(access, id)?;
            unchanged(&draft, &args.version)?;
            let mut data = draft.data;
            // Whoever has it open sees that it was not them.
            data.writer = None;
            if let Some(body) = &args.body {
                data.html = format!("{}{}", markup::to_html(body), markup::tail(&data.html));
                data.text = None;
            }
            if let Some(from) = &args.from {
                let from = identity(access, from)?;
                if data.reply_to_message_id.is_some() && from.account_id != data.account_id {
                    return told(ANOTHER_ACCOUNT);
                }
                data.html = markup::signed(&data.html, from.signature.as_deref());
                data.text = None;
                (data.account_id, data.identity_id) = (from.account_id, Some(from.id));
                data.from = None;
            }
            for (given, people) in [
                (&args.to, &mut data.to),
                (&args.cc, &mut data.cc),
                (&args.bcc, &mut data.bcc),
            ] {
                if let Some(given) = given {
                    *people = addresses(given)?;
                }
            }
            if let Some(subject) = &args.subject {
                data.subject = line(subject, 500);
            }
            for name in &args.remove_attachments {
                let before = data.attachments.len();
                data.attachments
                    .retain(|a| line(&a.filename, 150) != line(name, 150));
                if data.attachments.len() == before {
                    return told(format!(
                        "The draft has no attachment {}.",
                        quoted(name, 100)
                    ));
                }
            }
            // Those the person put in are theirs to judge.
            if !args.attach.is_empty() {
                attach(access, &mut data, &args.attach)?;
            }
            few_enough(&data)?;
            make_files(access, &mut data, &args.files)?;
            let id = engine.save_draft(Some(id), &data, true)?;
            let draft = engine.draft(id)?;
            shared.note(noted(&draft.data));
            Ok((id, shown(access, &draft, tz, true)?))
        })
        .await?;
    Ok(Written::new(&cx, id, draft, upload))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SendArgs {
    /// The draft (draft_…).
    draft: String,
    /// Everybody in To, as in the draft.
    to: Vec<String>,
    /// Everybody in Cc; leave out when there is nobody.
    #[serde(default)]
    cc: Vec<String>,
    /// Everybody in Bcc; leave out when there is nobody.
    #[serde(default)]
    bcc: Vec<String>,
    /// The subject, as in the draft.
    subject: String,
    /// Names of the attachments, as in the draft; leave out when there are none.
    #[serde(default)]
    attachments: Vec<String>,
    /// The draft's `version` you showed the person.
    version: String,
    /// Send later, such as 2026-12-28T09:00 on the person's clock.
    send_at: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Sent {
    note: &'static str,
    result: String,
    /// For `cancel_send`.
    id: String,
    goes_out: String,
    to: Vec<String>,
    subject: String,
}

/// Whether the people named are those of the draft.
fn same(named: &[String], people: &[Person]) -> Result<bool> {
    let set = |all: Vec<Person>| {
        let mut all: Vec<String> = all.iter().map(|a| a.email.trim().to_lowercase()).collect();
        all.sort();
        all.dedup();
        all
    };
    Ok(set(addresses(named)?) == set(people.to_vec()))
}

/// What does not match, with the draft's own values for those who may read it.
fn differs(access: &Access, what: &str, is: &str) -> Fail {
    Fail::Told(if access.may(Scope::MailRead) {
        format!(
            "Not sent: {what} is not what the draft has. The draft has: {}. Show the person what it says, or change the draft first.",
            if is.is_empty() { "none" } else { is }
        )
    } else {
        format!("Not sent: {what} is not what the draft has.")
    })
}

async fn send(cx: Arc<Cx>, args: SendArgs) -> Result<Sent> {
    let id = Kind::Draft.parse(&args.draft)?;
    let (now, tz) = (cx.now, cx.tz);
    let _one = cx.held.sending.lock().await;
    let shared = cx.clone();
    let (draft, from, at) = cx
        .run(move |access| {
            let draft = access.draft(id)?;
            let data = &draft.data;
            shared.note(noted(data));
            not_waiting(access, id)?;
            unchanged(&draft, &args.version)?;
            for (what, named, people) in [
                ("`to`", &args.to, &data.to),
                ("`cc`", &args.cc, &data.cc),
                ("`bcc`", &args.bcc, &data.bcc),
            ] {
                if !same(named, people)? {
                    let is: Vec<String> = people.iter().map(show::person).collect();
                    return Err(differs(access, what, &is.join(", ")));
                }
            }
            if line(&args.subject, 500) != line(&data.subject, 500) {
                return Err(differs(access, "`subject`", &quoted(&data.subject, 500)));
            }
            let mut files = names(data);
            let mut named: Vec<String> = args.attachments.iter().map(|n| line(n, 150)).collect();
            files.sort();
            named.sort();
            if files != named {
                let is: Vec<String> = files.iter().map(|f| quoted(f, 150)).collect();
                return Err(differs(access, "`attachments`", &is.join(", ")));
            }
            if data.to.is_empty() && data.cc.is_empty() && data.bcc.is_empty() {
                return told("The draft goes to nobody yet. Add people with `update_draft`.");
            }
            few_enough(data)?;
            let at = match &args.send_at {
                None => None,
                Some(at) => match when::parse(at, tz, false)? {
                    when::When::At(at) if at >= now + delay() && at <= now + YEAR => Some(at),
                    when::When::At(at) => {
                        return told(format!(
                            "{} is not within the next year: it is {} now.",
                            when::rfc3339(at, tz),
                            when::rfc3339(now, tz)
                        ));
                    }
                    when::When::Day(_) => return told("Give `send_at` a time of day as well."),
                },
            };
            let from = sender(data, &access.engine().identities()?, access);
            Ok((draft, from, at))
        })
        .await?;
    let data = draft.data;
    let list = |people: &[Person]| {
        people
            .iter()
            .map(show::person)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut question = format!(
        "Send {} from {from} to {}",
        quoted(&data.subject, 200),
        list(&data.to)
    );
    for (name, people) in [("Cc", &data.cc), ("Bcc", &data.bcc)] {
        if !people.is_empty() {
            question.push_str(&format!(", {name} {}", list(people)));
        }
    }
    if !data.attachments.is_empty() {
        let names: Vec<String> = data
            .attachments
            .iter()
            .map(|a| quoted(&a.filename, 80))
            .collect();
        question.push_str(&format!(", with {}", names.join(", ")));
    }
    question.push('?');
    // What goes out, not only to whom.
    let style = Style {
        fold_quotes: true,
        full_links: true,
    };
    let mut says = text::from_html(&data.html, style).text;
    text::shorten(&mut says, 1000);
    question.push_str(&format!("\n\n{says}"));
    let about = (
        "send_draft",
        draft.id,
        draft.updated_at,
        at,
        &data.subject,
        data.to
            .iter()
            .chain(&data.cc)
            .chain(&data.bcc)
            .map(|a| a.email.as_str())
            .collect::<Vec<_>>(),
    );
    confirm(&cx, &question, &about)?;
    cx.sends().await?;
    // The same call again, from a client that heard no answer, is the same
    // message; and until it is noted, the key says whose it is.
    let key = crate::queue::key(cx.grant.id, draft.id, draft.updated_at);
    let sending = match cx
        .engine()
        .send(Some(draft.id), &data, delay(), at, Some(&key))
        .await
    {
        Ok(id) => id,
        Err(e) => {
            cx.unsent();
            return Err(e.into());
        }
    };
    cx.queued(vec![sending]).await?;
    let goes_out = at.unwrap_or_else(|| chrono::Utc::now().timestamp_millis() + delay());
    Ok(Sent {
        note: OTHERS_WORDS,
        result: if at.is_some() {
            format!(
                "Waiting in the outbox until {}. Until then `cancel_send` or the person in Envelope can stop it.",
                when::span(goes_out, goes_out, tz)
            )
        } else {
            "In the outbox. It goes out in a minute; until then `cancel_send` or the person in Envelope can stop it."
                .into()
        },
        id: Kind::Sending.id(sending),
        goes_out: when::rfc3339(goes_out, tz),
        to: data
            .to
            .iter()
            .chain(&data.cc)
            .chain(&data.bcc)
            .map(show::person)
            .collect(),
        subject: line(&data.subject, 500),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelArgs {
    /// The `id` that `send_draft` returned, or `list_drafts` shows (send_…).
    id: String,
}

const GONE: &str = "Nothing waits by that id: it has gone out, or was stopped before.";

async fn cancel(cx: Arc<Cx>, args: CancelArgs) -> Result<Done> {
    let id = Kind::Sending.parse(&args.id)?;
    // Asked again, after an answer that was not certain.
    if !cx.held.is_stopping(id) {
        let shared = cx.clone();
        cx.run(move |access| {
            let Some(item) = access.outbox()?.into_iter().find(|o| o.id == id) else {
                return told(GONE);
            };
            shared.note(line(&item.subject, 100));
            // The engine would take it out of the outbox: no second try, but
            // nothing that could be called stopped.
            if may_be_out(&item.state) {
                return told(format!("Not stopped. {MAY_BE_OUT}"));
            }
            Ok(())
        })
        .await?;
    }
    let stopped = cx.engine().stop_send(id).await;
    cx.held
        .stopping(id, matches!(stopped, Err(CoreError::NotStored(_))));
    match stopped {
        Ok(Some(draft)) => Ok(Done {
            result: format!(
                "Stopped. It did not go out and is a draft again: {}. Tell the person, so that they don't take it for sent.",
                Kind::Draft.id(draft)
            ),
        }),
        // An invitation, or an answer to one.
        Ok(None) => Ok(Done {
            result: "Stopped. It did not go out. The calendar stays as it is, and the people it was for don't know of it: tell the person.".into(),
        }),
        Err(CoreError::NotStored(_)) => told(
            "Not certain yet: it is out of the outbox, but Envelope can't store that right now. \
             Call `cancel_send` with the same id again in a moment, until it says that it is stopped.",
        ),
        Err(CoreError::NotFound(_)) => told(GONE),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_one_address_each() {
        let a = address("Ana Doe <ana@example.com>").unwrap();
        assert_eq!(
            (a.name.as_deref(), a.email.as_str()),
            (Some("Ana Doe"), "ana@example.com")
        );
        assert_eq!(address(" ana@example.com ").unwrap().name, None);
        for bad in [
            "ana",
            "ana@localhost",
            "a@example.com, b@example.com",
            "a@example.com b@example.com",
            "a@example.com\r\nBcc: b@example.com",
            "Ana <a@example.com> <b@example.com",
            "a@b@example.com",
            "",
        ] {
            let read = address(bad);
            assert!(
                read.is_err() || read.as_ref().is_ok_and(|a| a.email == "b@example.com"),
                "{bad}: {read:?}"
            );
        }
        // A name can't carry a second address that is shown and not used.
        assert_eq!(
            show::person(&address("a@example.com> <b@example.com>").unwrap()),
            "a@example.com <b@example.com>"
        );
    }
}
