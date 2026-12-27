//! A person with two mail accounts in a real engine, filled with made-up mail
//! and events, behind the server's router. Nothing here reaches a network:
//! accounts are added after the engine started, which syncs only those it
//! found, and their servers are a closed port of this computer.

#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use chrono_tz::Tz;
use envelope_cloud::{
    Directory, Error, Grant, Mailbox, Mailboxes, PushTarget, Result, Scope, Scopes, Via, Who,
};
use envelope_core::db::mail::{self, FolderUpsert};
use envelope_core::model::{
    AccountConfig, AccountKind, EngineEvent, FolderRole, Security, ServerConfig,
};
use envelope_core::{DbKey, DbOptions, Durable, Engine, EventSink, Options, Paths, SecretsKey};
use url::Url;
use uuid::Uuid;

pub const BERLIN: Tz = chrono_tz::Europe::Berlin;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _: EngineEvent) {}
}

/// Tokens, and what they are good for.
#[derive(Default)]
pub struct Tokens(Mutex<HashMap<String, Who>>, Mutex<HashSet<String>>);

impl Tokens {
    /// The person takes this one's connection away as soon as its next
    /// request has come in.
    pub fn last_time(&self, token: &str) {
        self.1.lock().unwrap().insert(token.into());
    }

    pub fn take_away(&self, token: &str) {
        self.0.lock().unwrap().remove(token);
    }
}

#[async_trait]
impl Directory for Tokens {
    async fn who(&self, headers: &HeaderMap) -> Result<Option<Who>> {
        // A session's cookie would open the app; the gate must not pass it on.
        assert!(!headers.contains_key("cookie"));
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        let mut tokens = self.0.lock().unwrap();
        let who = token.and_then(|t| tokens.get(t).cloned());
        if let Some(token) = token
            && self.1.lock().unwrap().remove(token)
        {
            tokens.remove(token);
        }
        Ok(who)
    }

    async fn grant(&self, user: Uuid, id: Uuid) -> Result<Option<Arc<Grant>>> {
        let tokens = self.0.lock().unwrap();
        let mut theirs = tokens.values().filter(|who| who.user == user);
        Ok(theirs.find_map(|who| match &who.via {
            Via::Agent(grant) if grant.id == id => Some(grant.clone()),
            _ => None,
        }))
    }

    async fn mailbox_key(&self, _: Uuid) -> Result<[u8; 32]> {
        Err(Error::NotFound("That person".into()))
    }

    async fn mailboxes(&self) -> Result<Vec<Uuid>> {
        Ok(Vec::new())
    }

    async fn push_targets(&self, _: Uuid) -> Result<Vec<PushTarget>> {
        Ok(Vec::new())
    }

    async fn add_push_target(&self, _: &Who, _: PushTarget) -> Result<()> {
        Ok(())
    }

    async fn remove_push_target(&self, _: Uuid, _: &str) -> Result<()> {
        Ok(())
    }
}

pub struct One {
    user: Uuid,
    engine: Engine,
    pub touched: AtomicUsize,
    /// The server's disk is full.
    pub full: AtomicBool,
}

#[async_trait]
impl Mailboxes for One {
    async fn open(&self, user: Uuid) -> Result<Mailbox> {
        if user == self.user {
            Ok(Mailbox::new(self.engine.clone(), ()))
        } else {
            Err(Error::NotFound("That person".into()))
        }
    }

    fn touched(&self, _: Uuid) {
        self.touched.fetch_add(1, Ordering::SeqCst);
    }

    fn has_room(&self) -> bool {
        !self.full.load(Ordering::SeqCst)
    }

    async fn erase(&self, _: Uuid) -> Result<()> {
        Ok(())
    }
}

/// One mail account and its places.
#[derive(Debug, Clone, Default)]
pub struct Side {
    pub account: i64,
    pub inbox: i64,
    pub sent: i64,
    pub drafts: i64,
    pub trash: i64,
    pub archive: i64,
    pub projects: i64,
    pub calendar: i64,
}

pub struct World {
    pub engine: Engine,
    pub user: Uuid,
    pub tokens: Arc<Tokens>,
    pub boxes: Arc<One>,
    /// alex@example.com
    pub home: Side,
    /// alex@work.example
    pub work: Side,
    pub router: Router,
    /// Whether the store answers that everything is in it.
    pub stored: Arc<AtomicBool>,
    dir: PathBuf,
    uid: AtomicUsize,
}

impl Drop for World {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn config() -> AccountConfig {
    // Nothing listens on port 1.
    let closed = |port| ServerConfig {
        host: "127.0.0.1".into(),
        port,
        security: Security::None,
        username: String::new(),
    };
    AccountConfig {
        imap: Some(closed(1)),
        smtp: Some(closed(1)),
        ..AccountConfig::default()
    }
}

impl World {
    pub fn new(tz: Tz, public_url: &str) -> World {
        envelope_core::set_reach(envelope_core::Reach::Anywhere);
        let dir = std::env::temp_dir().join(format!("envelope-mcp-{}", Uuid::new_v4().simple()));
        let stored = Arc::new(AtomicBool::new(true));
        let answer = stored.clone();
        let durable = Durable::new(move || {
            let there = answer.load(Ordering::Relaxed);
            async move {
                there
                    .then_some(())
                    .ok_or_else(|| envelope_core::Error::Network("no store".into()))
            }
        });
        let engine = Engine::start_durable(
            Options {
                paths: Paths {
                    data: dir.join("data"),
                    cache: dir.join("cache"),
                },
                db: DbOptions::hosted(DbKey::new([7; 32])),
                secrets: SecretsKey::new([8; 32]),
                hosted: true,
                time_zone: Some(tz),
            },
            durable,
            Quiet,
        )
        .unwrap();
        let side = |email: &str, name: &str| -> Side {
            engine
                .db
                .write(|tx| {
                    let account = mail::insert_account(
                        tx,
                        AccountKind::Imap,
                        "imap",
                        email,
                        name,
                        "#3e72d8",
                        &config(),
                    )?;
                    let folders = [
                        ("INBOX", "Inbox", Some(FolderRole::Inbox)),
                        ("Sent", "Sent", Some(FolderRole::Sent)),
                        ("Drafts", "Drafts", Some(FolderRole::Drafts)),
                        ("Trash", "Trash", Some(FolderRole::Trash)),
                        ("Junk", "Junk", Some(FolderRole::Junk)),
                        ("Archive", "Archive", Some(FolderRole::Archive)),
                        ("Projects", "Projects", None),
                    ];
                    let rows: Vec<FolderUpsert> = folders
                        .iter()
                        .enumerate()
                        .map(|(n, (remote, name, role))| FolderUpsert {
                            remote_id: (*remote).into(),
                            name: (*name).into(),
                            path: (*name).into(),
                            parent_remote_id: None,
                            role: *role,
                            kind: "folder".into(),
                            delimiter: Some("/".into()),
                            selectable: true,
                            sort_order: n as i64,
                            color: None,
                        })
                        .collect();
                    let ids = mail::sync_folders(tx, account, &rows)?;
                    tx.execute(
                        "INSERT INTO calendars (account_id, kind, remote_id, name, color, is_default)
                         VALUES (?, 'local', ?, ?, '#3e72d8', 1)",
                        (account, format!("cal-{account}"), format!("{name}'s calendar")),
                    )?;
                    Ok(Side {
                        account,
                        inbox: ids["INBOX"],
                        sent: ids["Sent"],
                        drafts: ids["Drafts"],
                        trash: ids["Trash"],
                        archive: ids["Archive"],
                        projects: ids["Projects"],
                        calendar: tx.last_insert_rowid(),
                    })
                })
                .unwrap()
        };
        let home = side("alex@example.com", "Alex Home");
        let work = side("alex@work.example", "Alex Work");
        let user = Uuid::new_v4();
        let tokens = Arc::new(Tokens::default());
        let boxes = Arc::new(One {
            user,
            engine: engine.clone(),
            touched: AtomicUsize::new(0),
            full: AtomicBool::new(false),
        });
        let config = envelope_mcp::Config {
            public_url: Url::parse(public_url).unwrap(),
            version: "0.0.0-test".into(),
            reader: envelope_reader::Reader::here(),
        };
        let router = envelope_mcp::router(config, tokens.clone(), boxes.clone());
        World {
            engine,
            user,
            tokens,
            boxes,
            home,
            work,
            router,
            stored,
            dir,
            uid: AtomicUsize::new(1),
        }
    }

    /// Gives an account a calendar on a server that takes everything, and
    /// makes it the one new events go to. Its guests get mail from Envelope.
    pub async fn invites(&self, side: &Side) -> i64 {
        let server = Router::new().fallback(|method: Method| async move {
            match method {
                Method::PUT => (StatusCode::CREATED, [("etag", "\"1\"")]),
                Method::DELETE => (StatusCode::NO_CONTENT, [("etag", "\"1\"")]),
                _ => (StatusCode::NOT_FOUND, [("etag", "\"1\"")]),
            }
        });
        self.calendar_on(server, side).await
    }

    /// As [`World::invites`], on a server that tells guests itself: it takes
    /// no event that says somebody else does. It never lets go of “Stuck”.
    pub async fn invites_by_server(&self, side: &Side) -> i64 {
        let events = Arc::new(Mutex::new(HashMap::<String, String>::new()));
        let server = Router::new().fallback(move |method: Method, uri: Uri, body: String| {
            let events = events.clone();
            async move {
                let mut events = events.lock().unwrap();
                let path = uri.path().to_string();
                let etag = [("etag", "\"1\"")];
                match method.as_str() {
                    "OPTIONS" => ([("dav", "1, calendar-access, calendar-auto-schedule")], "")
                        .into_response(),
                    "PUT" if body.replace("\r\n ", "").contains("SCHEDULE-AGENT") => {
                        StatusCode::FORBIDDEN.into_response()
                    }
                    "PUT" => {
                        // Whom it reached it says in the event.
                        let told = "\r\nATTENDEE;SCHEDULE-STATUS=1.1";
                        let body = body.replace(told, "\r\nATTENDEE");
                        events.insert(path, body.replace("\r\nATTENDEE", told));
                        (StatusCode::CREATED, etag).into_response()
                    }
                    "GET" => match events.get(&path) {
                        Some(event) => (etag, event.clone()).into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    },
                    "DELETE" if events[&path].contains("SUMMARY:Stuck") => {
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    }
                    "DELETE" => {
                        events.remove(&path);
                        StatusCode::NO_CONTENT.into_response()
                    }
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }
        });
        self.calendar_on(server, side).await
    }

    async fn calendar_on(&self, server: Router, side: &Side) -> i64 {
        let port = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", port.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(port, server).await.unwrap() });
        let mut config = config();
        config.caldav_url = Some(url.clone());
        self.engine
            .secrets
            .set(
                &envelope_core::secrets::password_key(side.account),
                "secret",
            )
            .await
            .unwrap();
        self.engine
            .db
            .write(|tx| {
                tx.execute(
                    "UPDATE accounts SET config = ? WHERE id = ?",
                    (serde_json::to_string(&config)?, side.account),
                )?;
                tx.execute(
                    "UPDATE calendars SET is_default = 0 WHERE account_id = ?",
                    [side.account],
                )?;
                tx.execute(
                    "INSERT INTO calendars (account_id, kind, remote_id, name, color, is_default)
                     VALUES (?, 'caldav', ?, 'Shared', '#3e72d8', 1)",
                    (side.account, format!("{url}shared/")),
                )?;
                Ok(tx.last_insert_rowid())
            })
            .unwrap()
    }

    /// A token for a grant with these scopes, for all accounts or some.
    pub fn grant(&self, token: &str, scopes: &str, accounts: Option<Vec<i64>>) -> Uuid {
        self.granted(token, "A test agent", scopes, accounts, false)
    }

    pub fn grant_named(&self, token: &str, name: &str, scopes: &str) -> Uuid {
        self.granted(token, name, scopes, None, false)
    }

    /// One the person made in the settings.
    pub fn grant_by_hand(&self, token: &str, scopes: &str) -> Uuid {
        self.granted(token, "A test script", scopes, None, true)
    }

    fn granted(
        &self,
        token: &str,
        name: &str,
        scopes: &str,
        accounts: Option<Vec<i64>>,
        by_hand: bool,
    ) -> Uuid {
        let scopes: Scopes = scopes
            .split_whitespace()
            .map(|s| s.parse::<Scope>().unwrap())
            .collect();
        let grant = Grant {
            id: Uuid::new_v4(),
            name: name.into(),
            scopes,
            accounts,
            by_hand,
        };
        let id = grant.id;
        self.tokens.0.lock().unwrap().insert(
            token.into(),
            Who {
                user: self.user,
                via: Via::Agent(Arc::new(grant)),
            },
        );
        id
    }

    /// The person's own session or app under a token.
    pub fn person(&self, token: &str, via: Via) {
        self.tokens.0.lock().unwrap().insert(
            token.into(),
            Who {
                user: self.user,
                via,
            },
        );
    }

    /// Files a message as syncing would; returns its id and its conversation's.
    pub fn mail(&self, side: &Side, folder: i64, raw: &str) -> (i64, i64) {
        let uid = self.uid.fetch_add(1, Ordering::SeqCst) as u32;
        let raw = raw.trim_start().replace('\n', "\r\n");
        let (meta, body) = envelope_core::mime::parse_full(raw.as_bytes()).unwrap();
        self.engine
            .db
            .write(|tx| {
                let stored = mail::upsert_message(tx, side.account, folder, Some(uid), &meta)?;
                mail::store_body(
                    tx,
                    stored.message_id,
                    body.html.as_deref(),
                    body.text.as_deref(),
                    &body.snippet,
                    Some(&body.attachments),
                )?;
                let folders = mail::refresh_threads(tx, &BTreeSet::from([stored.thread_id]))?;
                mail::refresh_folder_counts(tx, &folders)?;
                Ok((stored.message_id, stored.thread_id))
            })
            .unwrap()
    }

    /// A plain message to one of the accounts.
    pub fn letter(&self, side: &Side, n: u32, from: &str, subject: &str, text: &str) -> (i64, i64) {
        let to = if side.account == self.home.account {
            "alex@example.com"
        } else {
            "alex@work.example"
        };
        self.mail(
            side,
            side.inbox,
            &format!(
                "From: {from}\nTo: Alex <{to}>\nSubject: {subject}\nMessage-ID: <m{n}.{}@example.com>\n\
                 Date: {}\nContent-Type: text/plain; charset=utf-8\n\n{text}\n",
                side.account,
                date(n),
            ),
        )
    }

    /// Puts the bytes of a message's attachment where the engine keeps those
    /// it downloaded. Returns the attachment's id.
    pub fn attachment(&self, side: &Side, message: i64, name: &str, data: &[u8]) -> i64 {
        let id: i64 = self
            .engine
            .db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT id FROM attachments WHERE message_id = ? AND filename = ?",
                    (message, name),
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        let dir = self
            .dir
            .join("cache")
            .join(format!("account-{}", side.account))
            .join(format!("att-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), data).unwrap();
        id
    }
}

impl World {
    /// Puts a message as it came where the engine keeps those it asked for.
    pub fn original(&self, side: &Side, message: i64, raw: &[u8]) {
        let dir = self
            .dir
            .join("cache")
            .join(format!("account-{}", side.account))
            .join("source");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{message}.eml")), raw).unwrap();
    }
}

/// The time of the `n`th message, an hour after the one before.
pub fn date(n: u32) -> String {
    (chrono::DateTime::from_timestamp(1_796_000_000, 0).unwrap()
        + chrono::TimeDelta::hours(i64::from(n)))
    .to_rfc2822()
}

pub const ALL: &str = "mail.read mail.modify mail.draft mail.send calendar.read calendar.write contacts.read contacts.write tasks.read tasks.write";
