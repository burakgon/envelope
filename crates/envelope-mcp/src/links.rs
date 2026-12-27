//! Files between a mailbox and an agent's own computer. What a tool answers is
//! read by a model, and what it is given is written by one: a contract as PDF
//! has no place in either. So tools give out addresses, which the agent's
//! computer fetches from and sends to with any program (docs/AGENTS.md).
//!
//! Such a program has no token, so the address is a key of its own: to one
//! thing, for some minutes, never written down. Whether its connection is
//! still there and what it may do is asked again each time one is used, as is
//! whatever a tool would ask.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use envelope_cloud::files::{self, NotArrived, With};
use envelope_cloud::{Directory, Grant, Mailbox, Mailboxes, Scope};
use envelope_core::agent_log::AgentEntry;
use envelope_core::db::mail as mdb;
use envelope_core::uploads::{self, FILES};
use serde::Serialize;
use tokio_util::io::ReaderStream;
use url::Url;
use uuid::Uuid;

use crate::drafts;
use crate::fail::Fail;
use crate::ids::Kind;
use crate::limits::{Held, Limits};
use crate::server::look;
use crate::text::line;

/// How long an address is good.
const GOOD_FOR: i64 = 15 * 60_000;
/// One that is good for this long still is given out again.
const GIVEN_AGAIN: i64 = 8 * 60_000;
/// Addresses of one connection: the oldest makes room.
const EACH: usize = 100;
/// So many of all, and those that are over are let go.
const TIDY: usize = 1000;
/// For so long nobody takes or sends anything, and it is over.
const STALLS: Duration = Duration::from_secs(30);
/// A file may take this long to come in.
const ARRIVES: Duration = Duration::from_secs(10 * 60);

/// What an address leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Attachment(i64),
    /// A message as it came.
    Message(i64),
    /// Into this draft.
    Draft(i64),
}

struct Link {
    user: Uuid,
    grant: Uuid,
    to: To,
    until: i64,
    /// Files that came in by it, under which name each. One that is sent again
    /// takes the place of the one before: a program that heard no answer does.
    came: HashMap<String, String>,
}

pub struct Links {
    directory: Arc<dyn Directory>,
    mailboxes: Arc<dyn Mailboxes>,
    limits: Arc<Limits>,
    /// `https://envelope.example.com/mcp/files/`
    at: String,
    given: Mutex<HashMap<String, Link>>,
}

/// Why nothing comes or goes, for a program that shows it to its agent.
struct No {
    status: StatusCode,
    why: String,
    /// Seconds after which it can be tried again.
    after: Option<u64>,
}

impl No {
    fn new(status: StatusCode, why: impl Into<String>) -> No {
        No {
            status,
            why: why.into(),
            after: None,
        }
    }

    fn later(status: StatusCode, seconds: u64, why: impl Into<String>) -> No {
        No {
            after: Some(seconds),
            ..No::new(status, why)
        }
    }

    /// In the same words whatever is behind it.
    fn gone() -> No {
        No::new(
            StatusCode::NOT_FOUND,
            "This address is not good, or not any more: they last 15 minutes. The tool that gave it gives another one.",
        )
    }

    /// What a tool would say.
    fn of(fail: Fail, status: StatusCode) -> No {
        match fail {
            Fail::Told(why) => No::new(status, why),
            Fail::Scopes(_) | Fail::Ask(_) => No::gone(),
            Fail::Internal(why) => {
                tracing::error!("a file for an agent: {why}");
                No::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong in Envelope. It is in the server's log.",
                )
            }
        }
    }
}

/// Of what the account's server has to give.
impl From<envelope_core::Error> for No {
    fn from(e: envelope_core::Error) -> No {
        let after = (e.is_transient() || e.is_not_now()).then_some(60);
        let status = match (&e, after) {
            (_, Some(_)) => StatusCode::SERVICE_UNAVAILABLE,
            (envelope_core::Error::NotFound(_), _) => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_GATEWAY,
        };
        No {
            after,
            ..No::of(e.into(), status)
        }
    }
}

impl From<std::io::Error> for No {
    fn from(e: std::io::Error) -> No {
        No::of(Fail::Internal(e.to_string()), StatusCode::BAD_GATEWAY)
    }
}

impl IntoResponse for No {
    fn into_response(self) -> Response {
        let said = axum::Json(serde_json::json!({ "error": self.why }));
        let mut response = (self.status, said).into_response();
        if let Some(seconds) = self.after {
            let headers = response.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

/// The end of an address: only for whoever reads it, and for programs that
/// call a file by it. The file's own name goes with the file.
fn ending(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
            c
        } else {
            '-'
        };
        if c != '-' || !out.ends_with('-') {
            out.push(c);
        }
    }
    let out = out.trim_matches(['-', '.']);
    // What it ends with says what it is.
    let from = out.len().saturating_sub(60);
    let out = out[from..].trim_start_matches(['-', '.']);
    if out.is_empty() { "file" } else { out }.to_string()
}

/// What an address says of a file that came in.
#[derive(Serialize)]
struct Came {
    result: &'static str,
    bytes: u64,
    draft: String,
    /// For `send_draft` and `update_draft`.
    version: String,
    attachments: Vec<String>,
}

/// Whose an address is, with what it may do at this moment.
struct Holder {
    user: Uuid,
    grant: Arc<Grant>,
    held: Arc<Held>,
    now: i64,
}

impl Links {
    pub fn new(
        directory: Arc<dyn Directory>,
        mailboxes: Arc<dyn Mailboxes>,
        limits: Arc<Limits>,
        public_url: &Url,
    ) -> Links {
        let origin = public_url.origin().ascii_serialization();
        Links {
            directory,
            mailboxes,
            limits,
            at: format!("{origin}/mcp/files/"),
            given: Mutex::default(),
        }
    }

    fn given(&self) -> MutexGuard<'_, HashMap<String, Link>> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An address for a connection, and until when it is good. The same one
    /// for as long as it lasts: a long file is read in many pages.
    pub fn give(&self, user: Uuid, grant: Uuid, to: To, name: &str, now: i64) -> (String, i64) {
        let mut given = self.given();
        if given.len() >= TIDY {
            given.retain(|_, link| link.until > now);
        }
        let own = || given.iter().filter(|(_, link)| link.grant == grant);
        let again =
            own().find(|(_, l)| l.user == user && l.to == to && l.until > now + GIVEN_AGAIN);
        let (key, until) = if let Some((key, link)) = again {
            (key.clone(), link.until)
        } else {
            if own().count() >= EACH {
                let oldest = own().min_by_key(|(_, link)| link.until);
                if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                    given.remove(&oldest);
                }
            }
            let (key, until) = (Uuid::new_v4().simple().to_string(), now + GOOD_FOR);
            let link = Link {
                user,
                grant,
                to,
                until,
                came: HashMap::new(),
            };
            given.insert(key.clone(), link);
            (key, until)
        };
        // Where files are sent, the program puts the name of each.
        let name = match to {
            To::Draft(_) => String::new(),
            _ => ending(name),
        };
        (format!("{}{key}/{name}", self.at), until)
    }

    async fn open(&self, key: &str) -> Result<(To, Holder), No> {
        let now = chrono::Utc::now().timestamp_millis();
        let (user, grant, to) = self
            .given()
            .get(key)
            .filter(|link| link.until > now)
            .map(|link| (link.user, link.grant, link.to))
            .ok_or_else(No::gone)?;
        let needs = match to {
            To::Draft(_) => Scope::MailDraft,
            _ => Scope::MailRead,
        };
        let grant = match self.directory.grant(user, grant).await {
            Ok(grant) => grant.filter(|g| g.allows(needs)).ok_or_else(No::gone)?,
            Err(e) => return Err(not_open(&e)),
        };
        let held = self.limits.of(user, grant.id, now);
        if let Err(wait) = held.call(now) {
            return Err(No::later(
                StatusCode::TOO_MANY_REQUESTS,
                wait,
                "Too many calls in a short time. Go on more slowly.",
            ));
        }
        let holder = Holder {
            user,
            grant,
            held,
            now,
        };
        Ok((to, holder))
    }

    async fn enter(&self, user: Uuid) -> Result<Arc<Mailbox>, No> {
        let mailbox = self.mailboxes.open(user).await;
        mailbox.map(Arc::new).map_err(|e| not_open(&e))
    }

    /// Writes down for the person what came or went.
    async fn note(&self, mailbox: Arc<Mailbox>, grant: Uuid, tool: &str, what: &str, ok: bool) {
        let entry = AgentEntry {
            grant: grant.to_string(),
            at: 0,
            tool: tool.into(),
            summary: line(what, 200),
            ok,
        };
        let written = tokio::task::spawn_blocking(move || mailbox.log_agent(&entry)).await;
        if let Ok(Err(e)) = written {
            tracing::error!("writing down a file of an agent: {e}");
        }
    }

    async fn fetch(&self, key: &str) -> Result<Response, No> {
        let (to, holder) = self.open(key).await?;
        // Never closed.
        let turn = holder.held.transfers.clone().acquire_owned().await;
        let mailbox = self.enter(holder.user).await?;
        let (name, path) = mailbox
            .own(found(mailbox.clone(), holder.grant.clone(), to))
            .await?;
        let file = tokio::fs::File::open(&path).await?;
        let size = file.metadata().await?.len();
        let carried = holder.held.carry(size, holder.now);
        let what = format!("{} ↓", line(&name, 150));
        self.note(
            mailbox,
            holder.grant.id,
            "read_attachment",
            &what,
            carried.is_ok(),
        )
        .await;
        carried.map_err(too_much_today)?;
        let named = files::disposition(true, &name);
        let named = HeaderValue::from_str(&named).unwrap_or(HeaderValue::from_static("attachment"));
        let mut headers = HeaderMap::new();
        for (name, value) in [
            (header::CONTENT_DISPOSITION, named),
            (header::CONTENT_LENGTH, HeaderValue::from(size)),
            // The edge would keep it by the end of its address.
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(files::UNKNOWN),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(files::NOTHING_AT_ALL),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                HeaderName::from_static("cross-origin-resource-policy"),
                HeaderValue::from_static("same-origin"),
            ),
        ] {
            headers.insert(name, value);
        }
        let pieces = ReaderStream::with_capacity(file, 64 * 1024);
        let with = With {
            held: turn,
            stalls: STALLS,
        };
        Ok((headers, files::body(pieces, with)).into_response())
    }

    async fn send(
        &self,
        key: &str,
        name: Option<&str>,
        headers: &HeaderMap,
        body: Body,
    ) -> Result<Response, No> {
        let (to, holder) = self.open(key).await?;
        let To::Draft(draft) = to else {
            return Err(No::new(
                StatusCode::METHOD_NOT_ALLOWED,
                "This address gives a file and takes none. `create_draft` and `update_draft` give one for files with `upload_link`.",
            ));
        };
        let how = how(&format!("{}{key}/", self.at));
        let said = |name| headers.get(name).and_then(|v| v.to_str().ok());
        if said(header::CONTENT_TYPE).is_some_and(|kind| kind.starts_with("multipart/")) {
            return Err(No::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                format!("Send the file itself, not a form with it. {how}"),
            ));
        }
        let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
            return Err(No::new(
                StatusCode::BAD_REQUEST,
                format!("The name of the file is missing. {how}"),
            ));
        };
        let name = envelope_core::model::file_name(name);
        // Never closed.
        let _turn = holder.held.transfers.clone().acquire_owned().await;
        if !self.mailboxes.has_room() {
            return Err(No::later(
                StatusCode::INSUFFICIENT_STORAGE,
                600,
                "The server has no room for files right now. Try again later.",
            ));
        }
        let before = self
            .given()
            .get(key)
            .and_then(|link| link.came.get(&name).cloned());
        // The mailbox does not stay open for as long as the file takes.
        let (dir, room, left) = {
            let mailbox = self.enter(holder.user).await?;
            let before = before.clone();
            look(&mailbox, &holder.grant, move |access| {
                let room = drafts::room_in(access, draft, before.as_deref())?;
                let dir = access.engine().files_dir();
                let internal = |e: std::io::Error| Fail::Internal(e.to_string());
                std::fs::create_dir_all(&dir).map_err(internal)?;
                let taken = uploads::taken(&dir).map_err(internal)?;
                Ok((dir, room, FILES.saturating_sub(taken)))
            })
            .await
            .map_err(|e| No::of(e, StatusCode::CONFLICT))?
        };
        let too_large = || {
            if left < room {
                return No::later(
                    StatusCode::INSUFFICIENT_STORAGE,
                    3600,
                    "Too many files are waiting in this mailbox. They are deleted after a day.",
                );
            }
            No::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "The files of a message can have {} MB together, and there is room for {:.1} MB more. The person can send larger ones from Envelope.",
                    drafts::BYTES >> 20,
                    room as f64 / f64::from(1 << 20)
                ),
            )
        };
        let most = room.min(left);
        let size = said(header::CONTENT_LENGTH).and_then(|size| size.parse::<u64>().ok());
        if size.is_some_and(|size| size > most) || most == 0 {
            return Err(too_large());
        }
        let broke_off = || No::new(StatusCode::BAD_REQUEST, "The file did not arrive whole.");
        let arrived = tokio::time::timeout(ARRIVES, files::arrive(body, &dir, most, STALLS))
            .await
            .map_err(|_| broke_off())?
            .map_err(|why| match why {
                NotArrived::BrokeOff => broke_off(),
                NotArrived::TooLarge => too_large(),
                NotArrived::Disk(e) => e.into(),
            })?;
        let bytes = arrived.size;
        if bytes == 0 {
            return Err(No::new(StatusCode::BAD_REQUEST, "The file is empty."));
        }
        let carried = holder.held.carry(bytes, holder.now);
        carried.map_err(too_much_today)?;
        let mailbox = self.enter(holder.user).await?;
        let one = holder.held.sending.lock().await;
        let put = {
            let name = name.clone();
            look(&mailbox, &holder.grant, move |access| {
                drafts::put_in(access, draft, &name, arrived, before.as_deref())
            })
            .await
        };
        drop(one);
        let what = match &put {
            Ok((_, draft)) => format!("{name} → {}", line(&draft.data.subject, 80)),
            Err(_) => name.clone(),
        };
        self.note(mailbox, holder.grant.id, "update_draft", &what, put.is_ok())
            .await;
        self.mailboxes.touched(holder.user);
        let (path, draft) = put.map_err(|e| No::of(e, StatusCode::CONFLICT))?;
        if let Some(link) = self.given().get_mut(key) {
            link.came.insert(name, path);
        }
        Ok(axum::Json(Came {
            result: "Attached to the draft. It is not sent.",
            bytes,
            draft: Kind::Draft.id(draft.id),
            version: draft.updated_at.to_string(),
            attachments: drafts::names(&draft.data),
        })
        .into_response())
    }
}

/// How to send a file to an address, for whoever has a shell.
pub fn how(at: &str) -> String {
    format!(
        "Send each file by itself with PUT, its name at the end of the address, such as: curl --fail-with-body -T report.pdf '{at}'"
    )
}

fn not_open(e: &envelope_cloud::Error) -> No {
    tracing::warn!("a file for an agent: {e}");
    No::later(
        StatusCode::SERVICE_UNAVAILABLE,
        60,
        "The mailbox can't be opened right now. Try again in a minute.",
    )
}

fn too_much_today(minutes: u64) -> No {
    No::later(
        StatusCode::TOO_MANY_REQUESTS,
        minutes * 60,
        format!(
            "This connection has fetched and sent as much as it can in a day. It goes on in {minutes} minutes."
        ),
    )
}

/// The file behind an address, and what it is called.
async fn found(mailbox: Arc<Mailbox>, grant: Arc<Grant>, to: To) -> Result<(String, PathBuf), No> {
    let gone = |e| No::of(e, StatusCode::NOT_FOUND);
    match to {
        To::Attachment(id) => {
            let name = look(&mailbox, &grant, move |access| {
                access.attachment(id)?;
                let row = access.engine().db.read(|c| mdb::get_attachment(c, id))?;
                Ok(row.filename)
            });
            Ok((
                name.await.map_err(gone)?,
                mailbox.attachment_file(id).await?,
            ))
        }
        To::Message(id) => {
            let subject = look(&mailbox, &grant, move |access| {
                access.message(id)?;
                let row = access.engine().db.read(|c| mdb::message_summary(c, id))?;
                Ok(crate::show::subject(&row.subject))
            });
            let name = format!("{}.eml", subject.await.map_err(gone)?);
            Ok((name, mailbox.message_file(id).await?))
        }
        To::Draft(_) => Err(No::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "This address takes files and gives none.",
        )),
    }
}

type At = Path<HashMap<String, String>>;

async fn fetch(State(links): State<Arc<Links>>, Path(at): At) -> Response {
    let key = at.get("key").map(String::as_str).unwrap_or_default();
    let answer = links.fetch(key).await;
    answer.unwrap_or_else(No::into_response)
}

async fn send(
    State(links): State<Arc<Links>>,
    Path(at): At,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let key = at.get("key").cloned().unwrap_or_default();
    // In a task of its own: what came in goes into the draft and is written
    // down, also when the client hangs up.
    let sending = tokio::spawn(async move {
        let name = at.get("name").map(String::as_str);
        let answer = links.send(&key, name, &headers, body).await;
        answer.unwrap_or_else(No::into_response)
    });
    sending.await.unwrap_or_else(|e| {
        No::of(Fail::Internal(e.to_string()), StatusCode::BAD_GATEWAY).into_response()
    })
}

pub fn router(links: Arc<Links>) -> Router {
    let both = || get(fetch).put(send).post(send);
    Router::new()
        .route("/mcp/files/{key}", both())
        .route("/mcp/files/{key}/", both())
        .route("/mcp/files/{key}/{name}", both())
        .with_state(links)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_ends_with_what_can_stand_in_one() {
        for (name, end) in [
            ("report.pdf", "report.pdf"),
            ("Q3 – Übersicht (final).pdf", "Q3-bersicht-final-.pdf"),
            ("../../etc/passwd", "etc-passwd"),
            ("請求書", "file"),
            ("...", "file"),
            ("", "file"),
        ] {
            assert_eq!(ending(name), end, "{name:?}");
        }
        let long = format!("{}.docx", "a".repeat(300));
        assert_eq!(ending(&long).len(), 60);
        assert!(ending(&long).ends_with("a.docx"));
    }
}
