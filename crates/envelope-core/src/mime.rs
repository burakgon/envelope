//! MIME helpers: header and body extraction, part decoding, snippets.

use std::sync::LazyLock;

use envelope_imap::BodyPart;
use mail_parser::{Charset, HeaderForm, HeaderName, Message, MessageParser, MessagePart, PartKind};

use crate::db::mail::{AttachmentMeta, MessageMeta};
use crate::model::{Address, Flags, UnsubscribeInfo};

/// Header fields requested during header synchronization.
pub const SYNC_HEADER_FIELDS: &str = "DATE FROM SENDER REPLY-TO TO CC BCC SUBJECT MESSAGE-ID IN-REPLY-TO REFERENCES \
     LIST-UNSUBSCRIBE LIST-UNSUBSCRIBE-POST LIST-ID AUTO-SUBMITTED CONTENT-TYPE AUTOCRYPT \
     IMPORTANCE X-PRIORITY X-MSMAIL-PRIORITY PRIORITY";

/// How important the sender marked a message: 1 high, -1 low, 0 normal.
/// `Importance` (Outlook and most programs) wins over `X-Priority` (1–2
/// high, 4–5 low), `X-MSMail-Priority` and `Priority` (`urgent`).
pub fn importance(get: impl Fn(&str) -> Option<String>) -> i64 {
    let value = |name: &str| {
        get(name)
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
    };
    if let Some(v) = value("Importance") {
        return match v.as_str() {
            "high" => 1,
            "low" => -1,
            _ => 0,
        };
    }
    if let Some(v) = value("X-Priority") {
        return match v.chars().next() {
            Some('1' | '2') => 1,
            Some('4' | '5') => -1,
            _ => 0,
        };
    }
    match value("X-MSMail-Priority")
        .or_else(|| value("Priority"))
        .as_deref()
    {
        Some("high" | "urgent") => 1,
        Some("low" | "non-urgent") => -1,
        _ => 0,
    }
}

/// The most that is read of a list in a message: the addresses in a header,
/// the messages it refers to, its attachments. Mail servers let through a
/// thousand recipients or so; a message could name millions.
const MAX_LIST: usize = 5_000;

fn addresses(list: Option<mail_parser::AddressList<'_>>) -> Vec<Address> {
    let Some(list) = list else {
        return Vec::new();
    };
    list.mailboxes()
        .filter_map(|m| {
            let email = m.address()?.trim().to_string();
            if email.is_empty() {
                return None;
            }
            Some(Address::new(m.name().map(|n| n.trim().to_string()), email))
        })
        .take(MAX_LIST)
        .collect()
}

fn clean_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

/// Extracts list/search metadata from a parsed message (headers only is fine).
pub fn meta_from_message(msg: &Message<'_>) -> MessageMeta {
    let headers = msg.headers();
    let from = addresses(msg.from())
        .into_iter()
        .next()
        .or_else(|| addresses(msg.sender()).into_iter().next());
    let list_unsubscribe = headers
        .get("List-Unsubscribe")
        .map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_string())
        .filter(|s| !s.is_empty());
    let unsubscribe_post = headers.get("List-Unsubscribe-Post").is_some_and(|h| {
        String::from_utf8_lossy(h.raw_value())
            .to_ascii_lowercase()
            .contains("one-click")
    });
    let list_id = headers
        .get("List-Id")
        .map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_string())
        .filter(|s| !s.is_empty());
    let importance = importance(|name| {
        headers
            .get(name)
            .map(|h| String::from_utf8_lossy(h.raw_value()).into_owned())
    });
    let is_auto = headers.get("Auto-Submitted").is_some_and(|h| {
        let v = String::from_utf8_lossy(h.raw_value())
            .trim()
            .to_ascii_lowercase();
        !v.is_empty() && v != "no"
    });
    let date = msg.date().map(|d| d.to_timestamp() * 1000).unwrap_or(0);
    let content_type = msg.content_type();
    let calendar_method = content_type.as_ref().and_then(|ct| {
        (ct.ctype().eq_ignore_ascii_case("text")
            && ct
                .subtype()
                .is_some_and(|s| s.eq_ignore_ascii_case("calendar")))
        .then(|| ct.attribute("method").map(|m| m.to_ascii_uppercase()))
        .flatten()
    });
    let likely_attachments = content_type.as_ref().is_some_and(|ct| {
        ct.ctype().eq_ignore_ascii_case("multipart")
            && ct
                .subtype()
                .is_some_and(|s| s.eq_ignore_ascii_case("mixed"))
    });
    // Autocrypt: a message with more than one header must be ignored.
    let autocrypt = {
        let mut values = headers
            .all("Autocrypt")
            .map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_string());
        match (values.next(), values.next()) {
            (Some(v), None) if !v.is_empty() => Some(v),
            _ => None,
        }
    };
    MessageMeta {
        message_id: msg.message_id().map(clean_id).filter(|s| !s.is_empty()),
        in_reply_to: msg
            .in_reply_to()
            .and_then(|l| l.first().map(clean_id))
            .filter(|s| !s.is_empty()),
        references: msg
            .references()
            .map(|l| {
                // The last is the message this one answers.
                let ids = l.iter().skip(l.len().saturating_sub(MAX_LIST));
                ids.map(clean_id).filter(|s| !s.is_empty()).collect()
            })
            .unwrap_or_default(),
        subject: msg.subject().unwrap_or("").trim().to_string(),
        from,
        to: addresses(msg.to()),
        cc: addresses(msg.cc()),
        bcc: addresses(msg.bcc()),
        reply_to: addresses(msg.reply_to()),
        date,
        list_unsubscribe,
        unsubscribe_post,
        list_id,
        is_auto,
        calendar_method,
        has_attachments: likely_attachments,
        autocrypt,
        importance,
        ..Default::default()
    }
}

/// The most that is read of a message's own headers, in bytes. Mail servers
/// take some hundred kilobytes of them.
const HEADERS: usize = 1 << 20;

/// From this size on, a message is read with less of everything.
const LARGE: usize = 2 << 20;

/// The most lines read of a large message: one of 150 MB has two million.
const MAX_LINES: usize = 2_000_000;

/// The headers of a message, without what it contains.
pub(crate) fn headers_of(raw: &[u8]) -> Option<Message<'_>> {
    MessageParser::new().parse_headers(&raw[..raw.len().min(HEADERS)])
}

/// Takes a message apart. What the parser makes of headers takes up to 35
/// times their room, and a message from a stranger can contain 25 MB of
/// nothing else. So in a large one addresses and the like stay as they are
/// written, wherever they are: its own are in [`headers_of`].
fn parts_of(raw: &[u8]) -> Option<Message<'_>> {
    static PLAIN: LazyLock<MessageParser> = LazyLock::new(|| {
        use HeaderName as H;
        let lists = [
            H::From,
            H::To,
            H::Cc,
            H::Bcc,
            H::ReplyTo,
            H::Sender,
            H::ResentTo,
            H::ResentFrom,
            H::ResentBcc,
            H::ResentCc,
            H::ResentSender,
            H::ListArchive,
            H::ListHelp,
            H::ListId,
            H::ListOwner,
            H::ListPost,
            H::ListSubscribe,
            H::ListUnsubscribe,
            H::MessageId,
            H::References,
            H::InReplyTo,
            H::ReturnPath,
            H::ResentMessageId,
            H::Keywords,
            H::ContentLanguage,
            H::Received,
        ];
        lists
            .into_iter()
            .fold(MessageParser::new(), |parser, name| {
                parser.header(name, HeaderForm::Raw)
            })
    });
    if raw.len() < LARGE {
        return MessageParser::new().parse(raw);
    }
    let mut lines = raw.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
    let end = lines.nth(MAX_LINES).map_or(raw.len(), |(at, _)| at);
    PLAIN.parse(&raw[..end])
}

/// Parses a header block (as returned by `BODY[HEADER.FIELDS (…)]`).
pub fn meta_from_headers(raw: &[u8]) -> MessageMeta {
    let mut data = raw[..raw.len().min(HEADERS)].to_vec();
    if !data.ends_with(b"\r\n\r\n") && !data.ends_with(b"\n\n") {
        data.extend_from_slice(b"\r\n\r\n");
    }
    match MessageParser::new().parse(&data) {
        Some(m) => meta_from_message(&m),
        None => MessageMeta::default(),
    }
}

/// How many keywords of a message are kept, and how long one is. They come
/// with every list the message is in.
const MAX_KEYWORDS: usize = 100;
const MAX_KEYWORD: usize = 255;

/// Converts IMAP system flags + keywords into our flag bits and extra keywords.
pub fn flags_from_imap(flags: &[String]) -> (i64, Vec<String>) {
    let mut bits = 0;
    let mut keywords = Vec::new();
    for f in flags {
        match f.to_ascii_lowercase().as_str() {
            "\\seen" => bits |= Flags::SEEN,
            "\\flagged" => bits |= Flags::FLAGGED,
            "\\answered" => bits |= Flags::ANSWERED,
            "\\draft" => bits |= Flags::DRAFT,
            "$forwarded" | "forwarded" => bits |= Flags::FORWARDED,
            "\\recent" | "\\deleted" | "$hasattachment" | "$hasnoattachment" => {}
            _ if keywords.len() < MAX_KEYWORDS && f.len() <= MAX_KEYWORD => {
                keywords.push(f.clone());
            }
            _ => {}
        }
    }
    (bits, keywords)
}

/// Content extracted from a full message.
#[derive(Debug, Clone, Default)]
pub struct ParsedBody {
    pub html: Option<String>,
    pub text: Option<String>,
    pub snippet: String,
    pub attachments: Vec<AttachmentMeta>,
    /// `(METHOD, iCalendar text)` of an attached invitation.
    pub calendar: Option<(String, String)>,
}

/// How much text of a message a server keeps, as HTML and as plain text each.
/// Nobody reads that much, but every answer with the message has it, and a few
/// kilobytes in the database can be a hundred megabytes of it.
const MAX_TEXT: usize = 7 << 20;

/// How much of a text as it was sent a server looks at for that. In
/// quoted-printable a letter takes up to three bytes, and a line some more.
pub(crate) const MAX_SENT: usize = 4 * MAX_TEXT;

/// Cuts a text that is longer, and drops the control characters, which no
/// browser shows and JSON writes with six bytes each.
fn shorten(text: &mut String, html: bool) {
    text.retain(|c| c >= ' ' || matches!(c, '\t' | '\n' | '\r' | '\u{c}'));
    if text.len() <= MAX_TEXT {
        return;
    }
    let note = "This message is too long to be shown in full. Save it to read all of it.";
    let mut end = text.floor_char_boundary(MAX_TEXT);
    if html {
        // Not in the middle of a tag.
        end = text[..end].rfind('>').map_or(end, |i| i + 1);
    }
    text.truncate(end);
    text.push_str(&if html {
        format!("<p>{note}</p>")
    } else {
        format!("\n\n{note}\n")
    });
    text.shrink_to_fit();
}

/// What a server keeps of the text of a message.
pub(crate) fn shorten_body(html: &mut Option<String>, text: &mut Option<String>) {
    html.iter_mut().for_each(|h| shorten(h, true));
    text.iter_mut().for_each(|t| shorten(t, false));
}

/// Parses a complete RFC 5322 message.
pub fn parse_full(raw: &[u8]) -> Option<(MessageMeta, ParsedBody)> {
    crate::heavy::reading(raw.len(), || read_full(raw))
}

fn read_full(raw: &[u8]) -> Option<(MessageMeta, ParsedBody)> {
    let msg = parts_of(raw)?;
    let mut meta = if raw.len() < LARGE {
        meta_from_message(&msg)
    } else {
        meta_from_message(&headers_of(raw)?)
    };
    let html = msg
        .html_body()
        .next()
        .and_then(|p| part_as(&p, true))
        .filter(|h| !h.trim().is_empty());
    let mut text = msg
        .text_body()
        .next()
        .and_then(|p| part_as(&p, false))
        .filter(|t| !t.trim().is_empty());
    // mail-parser synthesizes text from HTML when there is no text part, which is
    // exactly what we want for search and snippets.
    if text.is_none()
        && let Some(h) = &html
    {
        text = Some(html_to_text(h));
    }
    let mut attachments = Vec::new();
    let mut calendar = None;
    for (index, part) in msg.parts().enumerate() {
        if attachments.len() == MAX_LIST {
            break;
        }
        let ct = part.content_type();
        let mime = ct
            .as_ref()
            .map(|c| {
                format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream"))
                    .to_ascii_lowercase()
            })
            .unwrap_or_else(|| "text/plain".into());
        if mime == "text/calendar" || mime == "application/ics" {
            let method = ct
                .as_ref()
                .and_then(|c| c.attribute("method"))
                .map(|m| m.to_ascii_uppercase());
            if let Some(body) = part.text() {
                let method = method
                    .or_else(|| ics_method(&body))
                    .unwrap_or_else(|| "PUBLISH".into());
                calendar = Some((method, body.into_owned()));
            }
            if !part.is_attachment() {
                attachments.push(AttachmentMeta {
                    part_id: format!("mp:{index}"),
                    filename: "invite.ics".into(),
                    mime_type: mime.clone(),
                    size: part.decoded_len() as i64,
                    measured: true,
                    content_id: None,
                    inline: true,
                    encoding: None,
                });
                continue;
            }
        }
        let is_body_part = part.in_html_body() || part.in_text_body();
        if part.is_multipart() || (is_body_part && !part.is_attachment()) {
            continue;
        }
        if matches!(part.kind(), PartKind::Text | PartKind::Html)
            && !part.is_attachment()
            && part.attachment_name().is_none()
        {
            continue;
        }
        let content_id = part.content_id().map(clean_id);
        let inline = part.is_inline() && content_id.is_some();
        let filename = part
            .attachment_name()
            .map(str::to_string)
            .unwrap_or_else(|| default_filename(&mime, index));
        attachments.push(AttachmentMeta {
            part_id: format!("mp:{index}"),
            filename,
            mime_type: mime,
            size: part.decoded_len() as i64,
            measured: true,
            content_id,
            inline,
            encoding: None,
        });
    }
    if let Some((method, _)) = &calendar {
        meta.calendar_method = Some(method.clone());
    }
    meta.has_attachments = attachments.iter().any(|a| !a.inline);
    let snippet = make_snippet(text.as_deref().unwrap_or(""));
    Some((
        meta,
        ParsedBody {
            html,
            text,
            snippet,
            attachments,
            calendar,
        },
    ))
}

/// A body part as HTML or as text, converted from the other as needed (as
/// mail-parser's `body_html` and `body_text` do).
fn part_as(part: &MessagePart<'_>, html: bool) -> Option<String> {
    let content = part.text()?;
    // 8-bit text without a declared charset that isn't UTF-8 (old mail,
    // archives) reads as Windows-1252, as in other mail programs.
    let content = if content.contains('\u{fffd}')
        && part
            .content_type()
            .and_then(|c| c.attribute("charset").map(str::to_string))
            .is_none()
        && std::str::from_utf8(&part.decoded()).is_err()
        && let Some(latin) = Charset::from_label(b"windows-1252")
    {
        latin.decode(&part.decoded()).into_owned()
    } else {
        content.into_owned()
    };
    match (part.kind(), html) {
        (PartKind::Html, true) | (PartKind::Text, false) => Some(content),
        (PartKind::Text, true) => Some(mail_parser::text_to_html(&content)),
        (PartKind::Html, false) => Some(mail_parser::html_to_text(&content)),
        _ => None,
    }
}

/// A full message taken apart once, for getting several of its parts.
pub(crate) struct Parts<'a>(Message<'a>);

impl<'a> Parts<'a> {
    pub fn of(raw: &'a [u8]) -> Option<Parts<'a>> {
        parts_of(raw).map(Parts)
    }

    /// The decoded content of the part addressed by an `mp:<index>` id.
    pub fn get(&self, part_id: &str) -> Option<Vec<u8>> {
        let index: usize = part_id.strip_prefix("mp:")?.parse().ok()?;
        Some(self.0.parts().nth(index)?.decoded().into_owned())
    }
}

/// Extracts the decoded content of the part addressed by an `mp:<index>` id
/// from a full message.
pub fn extract_part(raw: &[u8], part_id: &str) -> Option<Vec<u8>> {
    Parts::of(raw)?.get(part_id)
}

fn ics_method(ics: &str) -> Option<String> {
    ics.lines()
        .find_map(|l| l.trim().strip_prefix("METHOD:"))
        .map(|m| m.trim().to_ascii_uppercase())
}

fn default_filename(mime: &str, index: usize) -> String {
    let ext = mime_guess::get_mime_extensions_str(mime)
        .and_then(|e| e.first())
        .copied()
        .unwrap_or("bin");
    format!("attachment-{index}.{ext}")
}

/// Decodes a single body part fetched by part number.
pub fn decode_text_part(raw: &[u8], part: &BodyPart) -> String {
    let text = decode_text_part_as(raw, part, part.param("charset").unwrap_or("utf-8"));
    // 8-bit text without a declared charset that isn't UTF-8 reads as
    // Windows-1252, as in other mail programs.
    if part.param("charset").is_none() && text.contains('\u{fffd}') {
        return decode_text_part_as(raw, part, "windows-1252");
    }
    text
}

fn decode_text_part_as(raw: &[u8], part: &BodyPart, charset: &str) -> String {
    let mut doc = format!(
        "Content-Type: {}; charset=\"{}\"\r\nContent-Transfer-Encoding: {}\r\n\r\n",
        part.mime_type,
        charset.replace('"', ""),
        if part.encoding.is_empty() {
            "7bit"
        } else {
            &part.encoding
        }
    )
    .into_bytes();
    doc.extend_from_slice(raw);
    let Some(msg) = MessageParser::new().parse(&doc) else {
        return String::from_utf8_lossy(raw).into_owned();
    };
    if part.mime_type == "text/html" {
        msg.body_html(0).map(|s| s.into_owned()).unwrap_or_default()
    } else {
        msg.root_part()
            .text()
            .map(|s| s.into_owned())
            .unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned())
    }
}

/// Decodes a binary part (attachment) according to its transfer encoding.
pub fn decode_binary(raw: &[u8], encoding: &str) -> Vec<u8> {
    let mut doc = format!(
        "Content-Type: application/octet-stream\r\nContent-Transfer-Encoding: {}\r\n\r\n",
        if encoding.is_empty() {
            "7bit"
        } else {
            encoding
        }
    )
    .into_bytes();
    doc.extend_from_slice(raw);
    match MessageParser::new().parse(&doc) {
        Some(msg) => msg.root_part().decoded().into_owned(),
        None => raw.to_vec(),
    }
}

/// Decodes an RFC 2047 encoded-word string (e.g. a filename parameter).
pub fn decode_words(value: &str) -> String {
    if !value.contains("=?") {
        return value.to_string();
    }
    let doc = format!("Subject: {value}\r\n\r\n");
    MessageParser::new()
        .parse(doc.as_bytes())
        .and_then(|m| m.subject().map(str::to_string))
        .unwrap_or_else(|| value.to_string())
}

/// Reads a MIME parameter honoring RFC 2231 (`name*`, `name*0*`, …) and RFC 2047.
pub fn param_value(params: &[(String, String)], name: &str) -> Option<String> {
    if let Some((_, v)) = params.iter().find(|(k, _)| k == name) {
        return Some(decode_words(v));
    }
    let star = format!("{name}*");
    if let Some((_, v)) = params.iter().find(|(k, _)| *k == star) {
        return Some(decode_2231(v, true));
    }
    // Continuations: name*0, name*0*, name*1*, …
    let mut pieces: Vec<(u32, String, bool)> = params
        .iter()
        .filter_map(|(k, v)| {
            let rest = k.strip_prefix(&star)?;
            let (num, encoded) = match rest.strip_suffix('*') {
                Some(n) => (n, true),
                None => (rest, false),
            };
            Some((num.parse().ok()?, v.clone(), encoded))
        })
        .collect();
    if pieces.is_empty() {
        return None;
    }
    pieces.sort_by_key(|p| p.0);
    let first_encoded = pieces[0].2;
    let joined: String = pieces.iter().map(|p| p.1.as_str()).collect();
    Some(if first_encoded {
        decode_2231(&joined, true)
    } else {
        joined
    })
}

fn decode_2231(value: &str, has_charset: bool) -> String {
    let (charset, encoded) = if has_charset {
        let mut parts = value.splitn(3, '\'');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(cs), Some(_lang), Some(rest)) => (cs.to_ascii_lowercase(), rest),
            _ => ("utf-8".to_string(), value),
        }
    } else {
        ("utf-8".to_string(), value)
    };
    let bytes = percent_encoding::percent_decode_str(encoded).collect::<Vec<u8>>();
    if charset.is_empty() || charset == "utf-8" || charset == "us-ascii" {
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    // Let mail-parser handle other charsets via an encoded word.
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    decode_words(&format!("=?{charset}?B?{b64}?="))
}

/// What to download to render a message, decided from its BODYSTRUCTURE.
#[derive(Debug, Clone, Default)]
pub struct BodyPlan<'a> {
    pub html: Option<&'a BodyPart>,
    pub text: Option<&'a BodyPart>,
    pub calendar: Option<&'a BodyPart>,
    pub attachments: Vec<AttachmentMeta>,
}

/// Whether a message structure is encrypted or signed with PGP/MIME or
/// S/MIME (such messages are always downloaded whole: decryption and
/// signature checks need every byte).
pub fn has_protection(root: &BodyPart) -> bool {
    matches!(
        root.mime_type.as_str(),
        "multipart/encrypted"
            | "multipart/signed"
            | "application/pkcs7-mime"
            | "application/x-pkcs7-mime"
    ) || root.children.iter().any(has_protection)
}

/// Whether a complete message is encrypted or signed with PGP/MIME or
/// S/MIME (judged by its top-level `Content-Type`).
pub fn is_protected_mime(raw: &[u8]) -> bool {
    headers_of(raw)
        .and_then(|m| {
            m.content_type().map(|ct| {
                (
                    ct.ctype().to_ascii_lowercase(),
                    ct.subtype().unwrap_or_default().to_ascii_lowercase(),
                )
            })
        })
        .is_some_and(|(ctype, subtype)| match ctype.as_str() {
            "multipart" => subtype == "encrypted" || subtype == "signed",
            "application" => subtype == "pkcs7-mime" || subtype == "x-pkcs7-mime",
            _ => false,
        })
}

/// Picks the parts to display and lists attachments.
pub fn body_plan(root: &BodyPart) -> BodyPlan<'_> {
    let mut plan = BodyPlan::default();
    walk_plan(root, &mut plan, false);
    plan
}

fn part_filename(p: &BodyPart) -> Option<String> {
    param_value(&p.disposition_params, "filename").or_else(|| param_value(&p.params, "name"))
}

fn walk_plan<'a>(p: &'a BodyPart, plan: &mut BodyPlan<'a>, in_attachment: bool) {
    if plan.attachments.len() == MAX_LIST {
        return;
    }
    let is_attachment = p.disposition.as_deref() == Some("attachment");
    // OpenPGP and S/MIME: what an encrypted message contains is known once
    // it is decrypted, and signatures are not attachments.
    if matches!(
        p.mime_type.as_str(),
        "multipart/encrypted" | "application/pgp-signature" | "application/pgp-encrypted"
    ) || envelope_smime::mime::is_smime_type(&p.mime_type)
    {
        return;
    }
    if p.is_multipart() {
        for c in &p.children {
            walk_plan(c, plan, in_attachment);
        }
        return;
    }
    if p.mime_type == "message/rfc822" {
        // Forwarded message: list as attachment, do not render inline.
        plan.attachments.push(AttachmentMeta {
            part_id: p.part_id.clone(),
            filename: part_filename(p).unwrap_or_else(|| "forwarded-message.eml".into()),
            mime_type: p.mime_type.clone(),
            size: p.size as i64,
            measured: false,
            content_id: None,
            inline: false,
            encoding: Some(p.encoding.clone()),
        });
        return;
    }
    let filename = part_filename(p);
    match p.mime_type.as_str() {
        "text/html" if !is_attachment && !in_attachment && plan.html.is_none() => {
            plan.html = Some(p);
            return;
        }
        "text/plain" if !is_attachment && filename.is_none() && plan.text.is_none() => {
            plan.text = Some(p);
            return;
        }
        "text/calendar" | "application/ics" => {
            if plan.calendar.is_none() {
                plan.calendar = Some(p);
            }
            if !is_attachment && filename.is_none() {
                // Keep invitations reachable (hidden from the attachment list).
                plan.attachments.push(AttachmentMeta {
                    part_id: p.part_id.clone(),
                    filename: "invite.ics".into(),
                    mime_type: "text/calendar".into(),
                    size: size_of_sent(p),
                    measured: false,
                    content_id: None,
                    inline: true,
                    encoding: Some(p.encoding.clone()),
                });
                return;
            }
        }
        _ => {}
    }
    let content_id = p.content_id.as_deref().map(clean_id);
    let inline = p.disposition.as_deref() != Some("attachment")
        && content_id.is_some()
        && p.mime_type.starts_with("image/");
    plan.attachments.push(AttachmentMeta {
        part_id: p.part_id.clone(),
        filename: filename
            .unwrap_or_else(|| default_filename(&p.mime_type, plan.attachments.len())),
        mime_type: p.mime_type.clone(),
        size: size_of_sent(p),
        measured: false,
        content_id,
        inline,
        encoding: Some(p.encoding.clone()),
    });
}

/// How large a file is, as far as the server tells: it only says how much of
/// it is sent. In Base64 that is a line of 76 characters and its end for each
/// 57 bytes, from nearly every program. So it is right but for the one or two
/// bytes that the last line may be filled up with, until the file is here
/// ([`measure`], [`crate::db::mail::set_attachment_size`]).
fn size_of_sent(p: &BodyPart) -> i64 {
    let sent = p.size as i64;
    if p.encoding != "base64" {
        return sent;
    }
    // The last line may have an end as well, which is no four characters.
    sent / 78 * 57 + sent % 78 / 4 * 3
}

/// The size of a file that was not measured, by the structure of its message,
/// and whether `kept` is the file's own after all.
///
/// Until 27 December 2026 the line ends counted as a part of the file, and a
/// size that was put right was not marked as such.
pub(crate) fn told_size(root: &BodyPart, part_id: &str, kept: i64) -> (i64, bool) {
    let mut parts = vec![root];
    while let Some(p) = parts.pop() {
        if p.part_id == part_id && !p.is_multipart() {
            let (sent, now) = (p.size as i64, size_of_sent(p));
            let guessed = p.encoding != "base64" || [now, sent, sent * 3 / 4].contains(&kept);
            return if guessed { (now, false) } else { (kept, true) };
        }
        parts.extend(&p.children);
    }
    (kept, false)
}

/// The sizes of the files of a message that is here as a whole, by their part
/// in its structure. One that is not the same for its server and for us is
/// left out.
pub(crate) fn measure(raw: &[u8], structure: &BodyPart) -> Vec<(String, i64)> {
    let files = body_plan(structure).attachments;
    if files.is_empty() {
        return Vec::new();
    }
    let Some(message) = parts_of(raw) else {
        return Vec::new();
    };
    let mut sizes = Vec::new();
    let mut pairs = vec![(message.root_part(), structure)];
    while let Some((ours, theirs)) = pairs.pop() {
        if ours.is_multipart() != theirs.is_multipart() {
            continue;
        }
        if ours.is_multipart() {
            if ours.children().len() == theirs.children.len() {
                pairs.extend(ours.children().zip(&theirs.children));
            }
            continue;
        }
        // Servers do not agree on whose the last line end is.
        let same = ours.raw_body().len().abs_diff(theirs.size as usize) <= 2;
        if same && files.iter().any(|f| f.part_id == theirs.part_id) {
            sizes.push((theirs.part_id.clone(), ours.decoded_len() as i64));
        }
    }
    sizes
}

/// Converts HTML to readable plain text.
pub fn html_to_text(html: &str) -> String {
    mail_parser::html_to_text(html)
}

/// Builds a one-line preview: skips quoted text and signatures.
pub fn make_snippet(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t == "--"
            || t == "-- "
            || t.starts_with("-----Original Message")
            || t.starts_with("________________")
        {
            break;
        }
        if t.starts_with('>') {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        if (lower.starts_with("on ") && lower.ends_with("wrote:"))
            || lower.ends_with("yazdı:")
            || lower.ends_with("schrieb:")
        {
            break;
        }
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
        if out.len() > 400 {
            break;
        }
    }
    let collapsed: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut snippet: String = collapsed.chars().take(200).collect();
    if collapsed.chars().count() > 200 {
        snippet.push('…');
    }
    snippet
}

/// Parses a `List-Unsubscribe` header.
pub fn parse_unsubscribe(header: &str, one_click: bool) -> UnsubscribeInfo {
    let mut url = None;
    let mut mailto = None;
    for item in header.split(',') {
        let item = item
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>')
            .trim();
        let lower = item.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            if url.is_none() {
                url = Some(item.to_string());
            }
        } else if lower.starts_with("mailto:") && mailto.is_none() {
            mailto = Some(item.to_string());
        }
    }
    UnsubscribeInfo {
        one_click: one_click && url.as_deref().is_some_and(|u| u.starts_with("https://")),
        url,
        mailto,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn importance_from_headers() {
        let of = |headers: &str| {
            meta_from_headers(format!("From: a@b.test\r\n{headers}").as_bytes()).importance
        };
        assert_eq!(of("Importance: High\r\n"), 1);
        assert_eq!(of("Importance: low\r\n"), -1);
        assert_eq!(of("X-Priority: 1 (Highest)\r\n"), 1);
        assert_eq!(of("X-Priority: 2\r\n"), 1);
        assert_eq!(of("X-Priority: 3 (Normal)\r\n"), 0);
        assert_eq!(of("X-Priority: 5 (Lowest)\r\n"), -1);
        assert_eq!(of("X-MSMail-Priority: High\r\n"), 1);
        assert_eq!(of("Priority: urgent\r\n"), 1);
        assert_eq!(of("Priority: non-urgent\r\n"), -1);
        // Importance wins when they disagree.
        assert_eq!(of("Importance: normal\r\nX-Priority: 1\r\n"), 0);
        assert_eq!(of("Subject: Hello\r\n"), 0);
    }

    #[test]
    fn headers_to_meta() {
        let raw = b"From: =?UTF-8?Q?Elif_Y=C4=B1lmaz?= <Elif@Example.com>\r\nTo: a@b.test, \"Bob, Jr.\" <bob@c.test>\r\nSubject: =?UTF-8?B?SGFmdGEgc29udSBwbGFuxLE/?=\r\nMessage-ID: <abc@x>\r\nIn-Reply-To: <parent@x>\r\nReferences: <root@x> <parent@x>\r\nDate: Tue, 28 Oct 2026 10:00:00 +0300\r\nList-Unsubscribe: <https://x.test/u>, <mailto:u@x.test>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\r\n";
        let m = meta_from_headers(raw);
        assert_eq!(
            m.from.as_ref().unwrap().name.as_deref(),
            Some("Elif Yılmaz")
        );
        assert_eq!(m.subject, "Hafta sonu planı?");
        assert_eq!(m.to.len(), 2);
        assert_eq!(m.to[1].name.as_deref(), Some("Bob, Jr."));
        assert_eq!(m.message_id.as_deref(), Some("abc@x"));
        assert_eq!(m.in_reply_to.as_deref(), Some("parent@x"));
        assert_eq!(m.references, vec!["root@x", "parent@x"]);
        assert!(m.date > 0);
        assert!(m.unsubscribe_post);
        let u = parse_unsubscribe(m.list_unsubscribe.as_deref().unwrap(), true);
        assert_eq!(u.url.as_deref(), Some("https://x.test/u"));
        assert_eq!(u.mailto.as_deref(), Some("mailto:u@x.test"));
        assert!(u.one_click);
    }

    #[test]
    fn snippet_skips_quotes() {
        let s = make_snippet("Sounds good!\n\nSee you there.\n\nOn Mon, Alex wrote:\n> old text\n");
        assert_eq!(s, "Sounds good! See you there.");
    }

    #[test]
    fn rfc2231_params() {
        let params = vec![
            ("filename*0*".to_string(), "utf-8''%E2%98%95%20".to_string()),
            ("filename*1*".to_string(), "tables.gif".to_string()),
        ];
        assert_eq!(
            param_value(&params, "filename").as_deref(),
            Some("☕ tables.gif")
        );
        let params = vec![("name".to_string(), "=?UTF-8?B?w5Zub20ucGRm?=".to_string())];
        assert_eq!(param_value(&params, "name").as_deref(), Some("Önom.pdf"));
    }

    #[test]
    fn full_parse_with_attachment() {
        let raw = b"From: a@b.test\r\nSubject: hi\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nHello there\r\n--x\r\nContent-Type: application/pdf; name=doc.pdf\r\nContent-Disposition: attachment; filename=doc.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--x--\r\n";
        let (meta, body) = parse_full(raw).unwrap();
        assert!(meta.has_attachments);
        assert_eq!(body.snippet, "Hello there");
        assert_eq!(body.attachments.len(), 1);
        assert_eq!(body.attachments[0].filename, "doc.pdf");
        assert_eq!(
            extract_part(raw, &body.attachments[0].part_id).unwrap(),
            b"%PDF-"
        );
    }

    #[test]
    fn files_are_measured_where_they_are_here() {
        // 76 characters and a line end for 57 bytes, twice, and one byte more.
        let line = "QUJD".repeat(19);
        let file = format!("{line}\r\n{line}\r\nQQ==\r\n");
        let part = |name: &str, encoding: &str, content: &str| {
            format!(
                "--x\r\nContent-Type: application/pdf; name={name}\r\nContent-Disposition: attachment; filename={name}\r\n\
                 Content-Transfer-Encoding: {encoding}\r\n\r\n{content}"
            )
        };
        let raw = [
            "Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nHello\r\n",
            &part("a.pdf", "base64", &file),
            &part("b.pdf", "base64", &file),
            &part("c.pdf", "quoted-printable", "one=3Dtwo\r\n"),
            "--x--\r\n",
        ];
        let raw = raw.concat();
        let told = |id: &str, mime: &str, encoding: &str, size: usize| BodyPart {
            part_id: id.into(),
            mime_type: mime.into(),
            encoding: encoding.into(),
            size: size as _,
            disposition: (mime != "text/plain").then(|| "attachment".into()),
            ..Default::default()
        };
        let structure = BodyPart {
            mime_type: "multipart/mixed".into(),
            children: vec![
                told("1", "text/plain", "7bit", 7),
                told("2", "application/pdf", "base64", file.len() - 2),
                // Another file than the one that is here, by its length.
                told("3", "application/pdf", "base64", file.len() + 40),
                told("4", "application/pdf", "quoted-printable", 11),
            ],
            ..Default::default()
        };
        let mut sizes = measure(raw.as_bytes(), &structure);
        sizes.sort();
        assert_eq!(sizes, [("2".to_string(), 115), ("4".to_string(), 7)]);
        assert!(measure(b"", &structure).is_empty());
        assert!(measure(b"Content-Type: text/plain\r\n\r\nHello", &structure).is_empty());

        // Otherwise it is worked out, and what was stored in another way is put right: the
        // earlier guesses are no sizes of a file.
        let sent = file.len() as i64 - 2;
        assert_eq!(sent, 160);
        for guess in [117, sent, sent * 3 / 4] {
            assert_eq!(told_size(&structure, "2", guess), (117, false), "{guess}");
        }
        assert_eq!(told_size(&structure, "2", 115), (115, true));
        assert_eq!(told_size(&structure, "4", 7), (11, false));
        assert_eq!(told_size(&structure, "9", 7), (7, false));
    }

    #[test]
    fn large_messages_read_like_small_ones() {
        let message = |size: usize| {
            format!(
                "From: Jane <jane@example.com>\r\nTo: a@example.com, B <b@example.com>\r\n\
                 References: <1@x> <2@x>\r\nMessage-ID: <3@x>\r\nSubject: =?UTF-8?Q?=C3=96?=\r\n\
                 Date: Fri, 25 Dec 2026 21:00:00 +0300\r\nMIME-Version: 1.0\r\n\
                 Content-Type: multipart/related; boundary=b\r\n\r\n\
                 --b\r\nContent-Type: text/html\r\n\r\n<p>Hi <img src=\"cid:p@x\"></p>\r\n\
                 --b\r\nContent-Type: image/png\r\nContent-ID: <p@x>\r\n\
                 Content-Disposition: inline; filename=p.png\r\n\
                 Content-Transfer-Encoding: base64\r\n\r\nQUJD\r\n\
                 --b\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; \
                 filename=\"=?UTF-8?Q?=C3=96.txt?=\"\r\n\r\n{}\r\n--b--\r\n",
                "A line of text.\r\n".repeat(size / 17)
            )
        };
        let (small, large) = (message(100), message(3 * LARGE));
        let (meta, body) = parse_full(small.as_bytes()).unwrap();
        let (large_meta, mut large_body) = parse_full(large.as_bytes()).unwrap();
        assert_eq!(format!("{meta:?}"), format!("{large_meta:?}"));
        assert_eq!(meta.to.len(), 2);
        assert_eq!(meta.subject, "Ö");
        let size = large_body.attachments[1].size;
        assert!(size > 5_000_000, "{size}");
        large_body.attachments[1].size = body.attachments[1].size;
        assert_eq!(format!("{body:?}"), format!("{large_body:?}"));
        assert_eq!(body.attachments[0].content_id.as_deref(), Some("p@x"));
        for (index, picture) in [(2, true), (3, false)] {
            let part = extract_part(large.as_bytes(), &format!("mp:{index}")).unwrap();
            assert_eq!(part == b"ABC", picture);
        }
    }

    /// A message inside a message, both nothing but headers.
    #[test]
    fn headers_do_not_fill_the_memory() {
        envelope_net::testing::run_alone("mime::tests::a_message_of_headers", &[]);
    }

    #[test]
    #[ignore = "run by headers_do_not_fill_the_memory, which has the memory for itself"]
    fn a_message_of_headers() {
        let memory = || {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let line = status
                .lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .unwrap();
            line.split_whitespace()
                .next()
                .unwrap()
                .parse::<usize>()
                .unwrap()
                / 1024
        };
        for (inside, most) in [("a:\r\n", 500), ("To: a@b,c@d,e@f,g@h,i@j,k@l\r\n", 500)] {
            let raw = format!(
                "From: a@example.com\r\nMIME-Version: 1.0\r\n\
                 Content-Type: message/rfc822\r\n\r\n{}\r\nHi",
                inside.repeat(50_000_000 / inside.len())
            );
            let before = memory();
            let (meta, _) = parse_full(raw.as_bytes()).unwrap();
            assert_eq!(meta.from.unwrap().email, "a@example.com");
            let more = memory() - before;
            assert!(more < most, "{more} MB for {inside:?}");
        }
    }

    /// A text of the same few letters is packed very small where it is kept.
    #[test]
    fn a_server_keeps_so_much_text() {
        let long = "é\u{1}<b>x</b>\r\n".repeat(1_000_000);
        let (mut html, mut text) = (Some(long.clone()), Some(long));
        shorten_body(&mut html, &mut text);
        let (html, text) = (html.unwrap(), text.unwrap());
        for kept in [&html, &text] {
            assert!((MAX_TEXT - 100..MAX_TEXT + 100).contains(&kept.len()));
            assert!(kept.starts_with("é<b>x</b>\r\né"));
        }
        assert!(html.ends_with(
            "</b><p>This message is too long to be shown in full. Save it to read all of it.</p>"
        ));
        assert!(text.ends_with("Save it to read all of it.\n"));
        let (mut html, mut text) = (Some("<p>Hello\r\n\t</p>".to_string()), None);
        shorten_body(&mut html, &mut text);
        assert_eq!((html.as_deref(), text), (Some("<p>Hello\r\n\t</p>"), None));
    }

    #[test]
    fn lists_have_an_end() {
        let many = 20_000;
        let raw = format!(
            "From: a@example.com\r\nTo: {}c@example.com\r\nReferences: {}<last@example.com>\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n{}--b--\r\n",
            "b@example.com,\r\n ".repeat(many),
            "<c@example.com>\r\n ".repeat(many),
            "--b\r\nContent-Disposition: attachment\r\n\r\n\r\n".repeat(many),
        );
        let (meta, body) = parse_full(raw.as_bytes()).unwrap();
        assert_eq!(meta.to.len(), MAX_LIST);
        assert_eq!(meta.references.len(), MAX_LIST);
        assert_eq!(meta.references.last().unwrap(), "last@example.com");
        assert_eq!(body.attachments.len(), MAX_LIST);
    }

    #[test]
    fn openpgp_parts_are_not_attachments() {
        let leaf = |id: &str, mime: &str| BodyPart {
            part_id: id.into(),
            mime_type: mime.into(),
            ..Default::default()
        };
        let signed = BodyPart {
            mime_type: "multipart/signed".into(),
            children: vec![
                leaf("1", "text/plain"),
                leaf("2", "application/pgp-signature"),
            ],
            ..Default::default()
        };
        let plan = body_plan(&signed);
        assert!(plan.text.is_some());
        assert!(plan.attachments.is_empty());
        assert!(has_protection(&signed));
        let encrypted = BodyPart {
            mime_type: "multipart/encrypted".into(),
            children: vec![
                leaf("1", "application/pgp-encrypted"),
                leaf("2", "application/octet-stream"),
            ],
            ..Default::default()
        };
        assert!(body_plan(&encrypted).attachments.is_empty());
        assert!(!has_protection(&leaf("1", "text/plain")));
        assert!(is_protected_mime(
            b"Content-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\"; boundary=x\r\n\r\n--x--\r\n"
        ));
        assert!(!is_protected_mime(b"Content-Type: text/plain\r\n\r\nhi"));
        // S/MIME: the encrypted message is one part; signatures are no
        // attachments either.
        let smime = leaf("1", "application/pkcs7-mime");
        assert!(has_protection(&smime));
        assert!(body_plan(&smime).attachments.is_empty());
        let signed = BodyPart {
            mime_type: "multipart/signed".into(),
            children: vec![
                leaf("1", "text/plain"),
                leaf("2", "application/pkcs7-signature"),
            ],
            ..Default::default()
        };
        assert!(body_plan(&signed).attachments.is_empty());
        assert!(is_protected_mime(
            b"Content-Type: application/pkcs7-mime; smime-type=enveloped-data\r\n\r\nMIIB\r\n"
        ));
        // The Autocrypt header counts only when there is exactly one.
        let m = meta_from_headers(b"From: a@b.c\r\nAutocrypt: addr=a@b.c; keydata=AAAA\r\n\r\n");
        assert_eq!(m.autocrypt.as_deref(), Some("addr=a@b.c; keydata=AAAA"));
        let m = meta_from_headers(
            b"From: a@b.c\r\nAutocrypt: addr=a@b.c; keydata=AAAA\r\nAutocrypt: addr=a@b.c; keydata=BBBB\r\n\r\n",
        );
        assert!(m.autocrypt.is_none());
    }

    #[test]
    fn a_message_has_so_many_keywords() {
        let mut flags = vec!["x".repeat(10_000)];
        flags.extend((0..50_000).map(|n| format!("k{n}")));
        flags.push("\\Seen".into());
        let (bits, keywords) = flags_from_imap(&flags);
        assert_eq!((bits, keywords.len()), (Flags::SEEN, 100));
        assert_eq!(keywords[0], "k0");
    }

    #[test]
    fn decode_qp_part() {
        let part = BodyPart {
            part_id: "1".into(),
            mime_type: "text/plain".into(),
            params: vec![("charset".into(), "iso-8859-9".into())],
            encoding: "quoted-printable".into(),
            ..Default::default()
        };
        assert_eq!(decode_text_part(b"G=FCnayd=FDn", &part), "Günaydın");
    }

    #[test]
    fn undeclared_8bit_text_reads_as_windows_1252() {
        // Old mail and archives: 8-bit text, no charset.
        let raw = b"From: a@example.com\r\nSubject: Old\r\n\r\nGr\xfc\xdfe aus K\xf6ln \x96 bis bald.\r\n";
        let (_, body) = parse_full(raw).unwrap();
        assert_eq!(
            body.text.as_deref().map(str::trim),
            Some("Grüße aus Köln – bis bald.")
        );
        assert!(body.html.unwrap_or_default().contains("Grüße aus Köln"));
        // UTF-8 without a charset stays UTF-8, and a declared charset is kept.
        let (_, body) = parse_full("From: a@example.com\r\n\r\nGrüße\r\n".as_bytes()).unwrap();
        assert_eq!(body.text.as_deref().map(str::trim), Some("Grüße"));
        let part = BodyPart {
            part_id: "1".into(),
            mime_type: "text/plain".into(),
            encoding: "8bit".into(),
            ..Default::default()
        };
        assert_eq!(decode_text_part(b"Gr\xfc\xdfe", &part), "Grüße");
        assert_eq!(decode_text_part("Grüße".as_bytes(), &part), "Grüße");
    }
}
