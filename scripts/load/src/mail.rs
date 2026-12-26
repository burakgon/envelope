//! A mail server for thousands of people who do not exist: IMAP as the engine
//! uses it (CONDSTORE, QRESYNC, IDLE, MOVE…) and SMTP, both with TLS.
//!
//! `p7.5000@load.test` is person 7 with 5000 messages, and any password will
//! do. Only what changed is kept: new mail, flags, moves.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;

use crate::letters::{ANSWERED, DELETED, DRAFT, FLAGGED, INBOX, Letter, Name, SEEN, date};
use crate::{micros, now};

const DOMAIN: &str = "@load.test";
const CAPABILITY: &str = "IMAP4rev1 LITERAL+ SASL-IR AUTH=PLAIN ID ENABLE IDLE NAMESPACE UIDPLUS MOVE \
    UNSELECT LIST-EXTENDED SPECIAL-USE LIST-STATUS CONDSTORE QRESYNC UTF8=ACCEPT";
const VALIDITY: u32 = 1_700_000_000;

/// Folders everybody has, what they are for, and their share of the mail.
const FOLDERS: [(&str, &str, f64); 8] = [
    ("INBOX", "", 0.55),
    ("Sent", "\\Sent", 0.12),
    ("Drafts", "\\Drafts", 0.0),
    ("Archive", "\\Archive", 0.2),
    ("Junk", "\\Junk", 0.01),
    ("Trash", "\\Trash", 0.02),
    ("Receipts", "", 0.04),
    ("Newsletters", "", 0.06),
];

/// A message that was not there at the start.
#[derive(Clone)]
enum New {
    /// Made up, with a subject given to it and the time it came.
    Made(Name, i64, Option<Arc<str>>),
    /// Written by somebody: a draft, a sent copy, mail sent to us.
    Raw(Arc<[u8]>, i64),
}

struct Folder {
    name: String,
    special: &'static str,
    /// Messages 1 to this one are made up from their numbers.
    base: u32,
    added: BTreeMap<u32, New>,
    next: u32,
    gone: Vec<u32>,
    flags: HashMap<u32, u8>,
    modseq: u64,
    /// What changed, in order: the message, and whether it went away.
    changes: Vec<(u64, u32, bool)>,
}

impl Folder {
    fn exists(&self) -> u32 {
        self.next - 1 - self.gone.len() as u32
    }

    fn is_gone(&self, uid: u32) -> bool {
        self.gone.binary_search(&uid).is_ok()
    }

    fn sequence(&self, uid: u32) -> u32 {
        uid - self.gone.partition_point(|g| *g < uid) as u32
    }

    fn changed(&mut self, uid: u32, gone: bool) {
        self.modseq += 1;
        self.changes.push((self.modseq, uid, gone));
    }

    fn add(&mut self, new: New, flags: Option<u8>) -> u32 {
        let uid = self.next;
        self.next += 1;
        self.added.insert(uid, new);
        self.flags.insert(uid, flags.unwrap_or(0));
        self.changed(uid, false);
        uid
    }

    fn remove(&mut self, uid: u32) {
        if let Err(at) = self.gone.binary_search(&uid) {
            self.gone.insert(at, uid);
            self.added.remove(&uid);
            self.flags.remove(&uid);
            self.changed(uid, true);
        }
    }
}

struct Account {
    person: u64,
    address: String,
    /// How long ago the oldest mail came, in seconds.
    span: f64,
    folders: Mutex<Vec<Folder>>,
    /// Counts up with every change, for those who IDLE.
    news: watch::Sender<u64>,
    idling: AtomicU64,
}

impl Account {
    /// `p7.5000@load.test`
    fn new(address: &str) -> Option<Account> {
        let (person, size) = address
            .strip_suffix(DOMAIN)?
            .strip_prefix('p')?
            .split_once('.')?;
        let (person, size): (u64, u32) = (person.parse().ok()?, size.parse().ok()?);
        let folders = FOLDERS
            .iter()
            .map(|(name, special, share)| {
                let base = (size as f64 * share) as u32;
                Folder {
                    name: (*name).into(),
                    special,
                    base,
                    added: BTreeMap::new(),
                    next: base + 1,
                    gone: Vec::new(),
                    flags: HashMap::new(),
                    modseq: 1,
                    changes: Vec::new(),
                }
            })
            .collect();
        Some(Account {
            person,
            address: address.into(),
            // Whoever has more mail gets more of it: 4 to 60 a day.
            span: size as f64 / (size as f64 / 250.0).clamp(4.0, 60.0) * 86_400.0,
            folders: Mutex::new(folders),
            news: watch::Sender::new(0),
            idling: AtomicU64::new(0),
        })
    }

    fn tell(&self) {
        self.news.send_modify(|n| *n += 1);
    }

    fn letter(&self, folder: usize, f: &Folder, uid: u32, start: i64) -> Result<Letter, Arc<[u8]>> {
        let (name, at, subject) = match f.added.get(&uid) {
            Some(New::Raw(raw, _)) => return Err(raw.clone()),
            Some(New::Made(name, at, subject)) => (*name, *at, subject.clone()),
            None => {
                let name = Name {
                    person: self.person,
                    folder: folder as u8,
                    uid,
                };
                (name, self.came(f, uid, start), None)
            }
        };
        Ok(name.letter(&self.address, at, subject.as_deref()))
    }

    /// When a message came: every folder reaches back equally far.
    fn came(&self, f: &Folder, uid: u32, start: i64) -> i64 {
        let every = self.span / f.base.max(1) as f64;
        start - ((f.base - uid) as f64 * every) as i64 - 60
    }

    fn flags(&self, folder: usize, f: &Folder, uid: u32) -> u8 {
        match f.flags.get(&uid) {
            Some(flags) => *flags,
            None => {
                let name = Name {
                    person: self.person,
                    folder: folder as u8,
                    uid,
                };
                name.letter(&self.address, 0, None).flags
            }
        }
    }
}

/// Mail somebody sent, for the crash test to count.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub from: String,
    pub to: Vec<String>,
    pub subject: String,
    pub message_id: String,
    pub at: i64,
}

#[derive(Default)]
pub struct Counts {
    pub connections: AtomicU64,
    pub commands: AtomicU64,
    pub bytes: AtomicU64,
    pub delivered: AtomicU64,
}

pub struct Mail {
    accounts: Mutex<HashMap<String, Arc<Account>>>,
    pub sent: Mutex<Vec<Sent>>,
    pub counts: Counts,
    start: i64,
    /// How far away the server is: every answer waits this long.
    rtt: Duration,
    /// How long SMTP thinks about a message it has taken, in milliseconds.
    pub smtp_ms: AtomicU64,
    config: Arc<ServerConfig>,
}

impl Mail {
    pub fn new(rtt: Duration) -> Arc<Mail> {
        crate::letters::prepare();
        let made =
            rcgen::generate_simple_self_signed(vec!["localhost".into()]).expect("a certificate");
        let key = tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(
            made.signing_key.serialize_der().into(),
        );
        let provider = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider();
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key)
            .expect("a TLS configuration");
        Arc::new(Mail {
            accounts: Mutex::default(),
            sent: Mutex::default(),
            counts: Counts::default(),
            start: now(),
            rtt,
            smtp_ms: AtomicU64::new(0),
            config: Arc::new(config),
        })
    }

    /// Serves IMAP and SMTP until the process ends.
    pub async fn serve(self: &Arc<Mail>, imap: u16, smtp: u16) -> std::io::Result<()> {
        for (port, is_imap) in [(imap, true), (smtp, false)] {
            let listener = TcpListener::bind(("127.0.0.1", port)).await?;
            let mail = self.clone();
            tokio::spawn(async move {
                let tls = TlsAcceptor::from(mail.config.clone());
                loop {
                    let Ok((tcp, _)) = listener.accept().await else {
                        continue;
                    };
                    let _ = tcp.set_nodelay(true);
                    let (mail, tls) = (mail.clone(), tls.clone());
                    tokio::spawn(async move {
                        let Ok(tls) = tls.accept(tcp).await else {
                            return;
                        };
                        mail.counts.connections.fetch_add(1, Relaxed);
                        // How it ended is the client's business.
                        let _ = if is_imap {
                            Session::new(mail, tls).run().await
                        } else {
                            submission(mail, tls).await
                        };
                    });
                }
            });
        }
        Ok(())
    }

    fn account(&self, address: &str) -> Option<Arc<Account>> {
        let mut accounts = self.accounts.lock().unwrap();
        if let Some(account) = accounts.get(address) {
            return Some(account.clone());
        }
        let account = Arc::new(Account::new(address)?);
        accounts.insert(address.into(), account.clone());
        Some(account)
    }

    /// New mail for somebody. Its subject says when it came, so whoever hears
    /// of it knows how long that took.
    pub fn deliver(&self, address: &str, subject: Option<&str>) -> bool {
        let Some(account) = self.account(address) else {
            return false;
        };
        {
            let mut folders = account.folders.lock().unwrap();
            let inbox = &mut folders[INBOX as usize];
            let name = Name {
                person: account.person,
                folder: INBOX,
                uid: inbox.next,
            };
            let subject: Arc<str> = match subject {
                Some(subject) => subject.into(),
                None => format!("Load {}", micros()).into(),
            };
            inbox.add(New::Made(name, now(), Some(subject)), None);
        }
        self.counts.delivered.fetch_add(1, Relaxed);
        account.tell();
        true
    }

    /// Everybody whose server waits for news.
    pub fn listening(&self) -> Vec<String> {
        let accounts = self.accounts.lock().unwrap();
        let idle = accounts.values().filter(|a| a.idling.load(Relaxed) > 0);
        idle.map(|a| a.address.clone()).collect()
    }

    /// Delivers so much mail a minute, to those who are there in turn.
    pub fn keep_delivering(self: &Arc<Mail>, mut per_minute: watch::Receiver<f64>) {
        let mail = self.clone();
        tokio::spawn(async move {
            let mut dice = crate::letters::Dice::new(&[now() as u64]);
            loop {
                let rate = *per_minute.borrow_and_update();
                if rate <= 0.0 {
                    if per_minute.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                // Mail comes when it comes, not in step.
                let wait = -(1.0 - dice.unit()).ln() * 60.0 / rate;
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                let there = mail.listening();
                if !there.is_empty() {
                    mail.deliver(&there[dice.below(there.len())], None);
                }
            }
        });
    }

    /// Message-IDs or subjects in a folder, to compare with what a device did.
    pub fn subjects(&self, address: &str, folder: &str) -> Vec<String> {
        let Some(account) = self.account(address) else {
            return Vec::new();
        };
        let folders = account.folders.lock().unwrap();
        let Some(f) = folders.iter().find(|f| f.name == folder) else {
            return Vec::new();
        };
        f.added
            .values()
            .filter_map(|new| match new {
                New::Raw(raw, _) => field(raw, "subject"),
                New::Made(_, _, subject) => subject.as_deref().map(str::to_owned),
            })
            .collect()
    }
}

/// A field of a message's header.
fn field(raw: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(&raw[..raw.len().min(16_000)]);
    let mut out: Option<String> = None;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        match &mut out {
            Some(value) if line.starts_with([' ', '\t']) => value.push_str(line.trim_end()),
            Some(_) => break,
            None => {
                if let Some((key, value)) = line.split_once(':')
                    && key.eq_ignore_ascii_case(name)
                {
                    out = Some(value.trim().into());
                }
            }
        }
    }
    out
}

// ----- IMAP ---------------------------------------------------------------------

struct Session<S> {
    mail: Arc<Mail>,
    reader: BufReader<tokio::io::ReadHalf<S>>,
    writer: tokio::io::WriteHalf<S>,
    out: String,
    account: Option<Arc<Account>>,
    selected: Option<usize>,
    qresync: bool,
    condstore: bool,
    /// What the client knows of the selected folder.
    known: (u32, u64),
}

/// Words of a command: atoms, "quoted" ones, literals, and (lists) whole.
struct Words<'a>(&'a str, &'a [Vec<u8>]);

impl Words<'_> {
    fn word(&mut self) -> String {
        let text = self.0.trim_start();
        let bytes = text.as_bytes();
        let mut out = String::new();
        let mut i = 0;
        match bytes.first() {
            Some(b'"') => {
                i = 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    out.push(*bytes.get(i).unwrap_or(&b' ') as char);
                    i += 1;
                }
                i += 1;
            }
            // Where a literal was, its number is.
            Some(0) => {
                let n = bytes[1] as usize - 1;
                out = String::from_utf8_lossy(&self.1[n]).into_owned();
                i = 2;
            }
            _ => {
                let mut deep = 0;
                while i < bytes.len() && (deep > 0 || bytes[i] != b' ') {
                    match bytes[i] {
                        b'(' | b'[' => deep += 1,
                        b')' | b']' => deep -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                out.push_str(&text[..i]);
            }
        }
        self.0 = text.get(i..).unwrap_or("");
        out
    }
}

/// The messages of `1:5,8,10:*` that are there.
fn uids(set: &str, f: &Folder) -> Vec<u32> {
    let last = f.next - 1;
    let number = |s: &str| {
        if s == "*" {
            last
        } else {
            s.parse().unwrap_or(0)
        }
    };
    let mut out = Vec::new();
    for range in set.split(',') {
        let (a, b) = range.split_once(':').unwrap_or((range, range));
        let (a, b) = (number(a), number(b));
        let (a, b) = (a.min(b).max(1), a.max(b).min(last));
        out.extend((a..=b).filter(|uid| !f.is_gone(*uid)));
    }
    out
}

fn flag_names(flags: u8) -> String {
    [
        (SEEN, "\\Seen"),
        (ANSWERED, "\\Answered"),
        (FLAGGED, "\\Flagged"),
        (DELETED, "\\Deleted"),
        (DRAFT, "\\Draft"),
    ]
    .iter()
    .filter(|(bit, _)| flags & bit != 0)
    .map(|(_, name)| *name)
    .collect::<Vec<_>>()
    .join(" ")
}

fn flag_bits(names: &str) -> u8 {
    names
        .trim_matches(['(', ')'])
        .split(' ')
        .map(|name| match name.to_ascii_lowercase().as_str() {
            "\\seen" => SEEN,
            "\\answered" => ANSWERED,
            "\\flagged" => FLAGGED,
            "\\deleted" => DELETED,
            "\\draft" => DRAFT,
            _ => 0,
        })
        .fold(0, |all, bit| all | bit)
}

/// `1:3,7` for 1, 2, 3, 7.
fn set_of(uids: &[u32]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < uids.len() {
        let from = i;
        while i + 1 < uids.len() && uids[i + 1] == uids[i] + 1 {
            i += 1;
        }
        if !out.is_empty() {
            out.push(',');
        }
        let _ = match uids[from] == uids[i] {
            true => write!(out, "{}", uids[i]),
            false => write!(out, "{}:{}", uids[from], uids[i]),
        };
        i += 1;
    }
    out
}

type Done = Result<String, String>;

impl<S: AsyncRead + AsyncWrite + Unpin> Session<S> {
    fn new(mail: Arc<Mail>, stream: S) -> Session<S> {
        let (reader, writer) = tokio::io::split(stream);
        Session {
            mail,
            reader: BufReader::new(reader),
            writer,
            out: String::new(),
            account: None,
            selected: None,
            qresync: false,
            condstore: false,
            known: (0, 0),
        }
    }

    async fn flush(&mut self) -> std::io::Result<()> {
        self.mail
            .counts
            .bytes
            .fetch_add(self.out.len() as u64, Relaxed);
        self.writer.write_all(self.out.as_bytes()).await?;
        self.writer.flush().await?;
        self.out.clear();
        Ok(())
    }

    /// A command with its literals; `None` when the client went away.
    async fn command(&mut self) -> std::io::Result<Option<(String, Vec<Vec<u8>>)>> {
        let (mut text, mut literals) = (String::new(), Vec::new());
        loop {
            let mut line = Vec::new();
            if self.reader.read_until(b'\n', &mut line).await? == 0 {
                return Ok(None);
            }
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end();
            let literal = line.strip_suffix('}').and_then(|l| l.rsplit_once('{'));
            let size = literal.and_then(|(before, n)| {
                let size = n.trim_end_matches('+').parse::<usize>().ok()?;
                Some((before.to_owned(), size, n.ends_with('+')))
            });
            let Some((before, size, at_once)) = size else {
                text.push_str(line);
                return Ok(Some((text, literals)));
            };
            if !at_once {
                self.out.push_str("+ go on\r\n");
                self.flush().await?;
            }
            let mut data = vec![0; size];
            self.reader.read_exact(&mut data).await?;
            literals.push(data);
            text.push_str(&before);
            text.push('\0');
            text.push(literals.len() as u8 as char);
        }
    }

    async fn run(mut self) -> std::io::Result<()> {
        let _ = write!(self.out, "* OK [CAPABILITY {CAPABILITY}] ready\r\n");
        self.flush().await?;
        while let Some((line, literals)) = self.command().await? {
            self.mail.counts.commands.fetch_add(1, Relaxed);
            let mut words = Words(&line, &literals);
            let tag = words.word();
            let mut name = words.word().to_ascii_uppercase();
            if name == "UID" {
                name = format!("UID {}", words.word().to_ascii_uppercase());
            }
            if !self.mail.rtt.is_zero() {
                tokio::time::sleep(self.mail.rtt).await;
            }
            let done = match name.as_str() {
                "IDLE" => {
                    self.out.push_str("+ idling\r\n");
                    self.flush().await?;
                    if !self.idle().await? {
                        return Ok(());
                    }
                    Ok("IDLE done".into())
                }
                "AUTHENTICATE" => {
                    words.word();
                    let mut answer = words.word();
                    if answer.is_empty() {
                        self.out.push_str("+ \r\n");
                        self.flush().await?;
                        let Some((line, _)) = self.command().await? else {
                            return Ok(());
                        };
                        answer = line;
                    }
                    let plain = B64.decode(answer.trim()).unwrap_or_default();
                    let plain = String::from_utf8_lossy(&plain).into_owned();
                    self.sign_in(plain.split('\0').nth(1).unwrap_or_default())
                }
                "LOGOUT" => {
                    let _ = write!(self.out, "* BYE\r\n{tag} OK bye\r\n");
                    return self.flush().await;
                }
                _ => self.answer(&name, &mut words, &literals),
            };
            if self.selected.is_some() {
                self.seen_all();
            }
            let _ = match done {
                Ok(text) => write!(self.out, "{tag} OK {text}\r\n"),
                Err(text) => write!(self.out, "{tag} NO {text}\r\n"),
            };
            self.flush().await?;
        }
        Ok(())
    }

    fn sign_in(&mut self, address: &str) -> Done {
        match self.mail.account(address) {
            Some(account) => {
                self.account = Some(account);
                Ok(format!("[CAPABILITY {CAPABILITY}] signed in"))
            }
            None => Err("[AUTHENTICATIONFAILED] nobody of that name".into()),
        }
    }

    /// What this session did itself is no news to it.
    fn seen_all(&mut self) {
        let (Some(account), Some(at)) = (&self.account, self.selected) else {
            return;
        };
        let folders = account.folders.lock().unwrap();
        if let Some(f) = folders.get(at) {
            if f.next > self.known.0 {
                let _ = write!(self.out, "* {} EXISTS\r\n", f.exists());
            }
            self.known = (f.next, f.modseq);
        }
    }

    /// Says what happens until the client is done with it; false when it went
    /// away.
    async fn idle(&mut self) -> std::io::Result<bool> {
        let Some(account) = self.account.clone() else {
            return Ok(false);
        };
        let mut news = account.news.subscribe();
        account.idling.fetch_add(1, Relaxed);
        struct Leaves<'a>(&'a AtomicU64);
        impl Drop for Leaves<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Relaxed);
            }
        }
        let _leaves = Leaves(&account.idling);
        let mut line = Vec::new();
        loop {
            if let Some(at) = self.selected {
                let folders = account.folders.lock().unwrap();
                let f = &folders[at];
                let (next, modseq) = self.known;
                let from = f.changes.partition_point(|(m, ..)| *m <= modseq);
                for (_, uid, gone) in &f.changes[from..] {
                    if *gone && *uid < next {
                        let _ = write!(self.out, "* VANISHED {uid}\r\n");
                    } else if *uid < next && !f.is_gone(*uid) {
                        let _ = write!(
                            self.out,
                            "* {} FETCH (UID {uid} FLAGS ({}))\r\n",
                            f.sequence(*uid),
                            flag_names(account.flags(at, f, *uid))
                        );
                    }
                }
                if f.next > next {
                    let _ = write!(self.out, "* {} EXISTS\r\n", f.exists());
                }
                self.known = (f.next, f.modseq);
            }
            if !self.out.is_empty() {
                self.flush().await?;
            }
            tokio::select! {
                read = self.reader.read_until(b'\n', &mut line) => return Ok(read? > 0),
                _ = news.changed() => {}
            }
        }
    }

    fn answer(&mut self, name: &str, words: &mut Words<'_>, literals: &[Vec<u8>]) -> Done {
        match name {
            "CAPABILITY" => {
                let _ = write!(self.out, "* CAPABILITY {CAPABILITY}\r\n");
                return Ok("done".into());
            }
            "NOOP" => return Ok("done".into()),
            "ID" => {
                self.out.push_str("* ID (\"name\" \"load\")\r\n");
                return Ok("done".into());
            }
            "LOGIN" => {
                let address = words.word();
                return self.sign_in(&address);
            }
            "ENABLE" => {
                let what = words.0.to_ascii_uppercase();
                self.qresync |= what.contains("QRESYNC");
                self.condstore |= what.contains("CONDSTORE") || self.qresync;
                let _ = write!(self.out, "* ENABLED{what}\r\n");
                return Ok("done".into());
            }
            _ => {}
        }
        let account = self.account.clone().ok_or("sign in first")?;
        let mut folders = account.folders.lock().unwrap();
        let out = &mut self.out;
        let find = |folders: &[Folder], name: &str| {
            folders
                .iter()
                .position(|f| {
                    f.name == name || f.name.eq_ignore_ascii_case(name) && name.len() == 5
                })
                .ok_or(format!("[NONEXISTENT] no folder {name}"))
        };
        match name {
            "LIST" => {
                let status = words.0.contains("STATUS");
                for f in folders.iter() {
                    let _ = write!(out, "* LIST ({}) \"/\" \"{}\"\r\n", f.special, f.name);
                    if status {
                        let _ = write!(
                            out,
                            "* STATUS \"{}\" (MESSAGES {} UNSEEN 0 UIDNEXT {} UIDVALIDITY {VALIDITY} HIGHESTMODSEQ {})\r\n",
                            f.name,
                            f.exists(),
                            f.next,
                            f.modseq
                        );
                    }
                }
                Ok("done".into())
            }
            "STATUS" => {
                let f = &folders[find(&folders, &words.word())?];
                let _ = write!(
                    out,
                    "* STATUS \"{}\" (MESSAGES {} UNSEEN 0 UIDNEXT {} UIDVALIDITY {VALIDITY} HIGHESTMODSEQ {})\r\n",
                    f.name,
                    f.exists(),
                    f.next,
                    f.modseq
                );
                Ok("done".into())
            }
            "SUBSCRIBE" | "UNSUBSCRIBE" => Ok("done".into()),
            "CREATE" => {
                folders.push(Folder {
                    name: words.word(),
                    special: "",
                    base: 0,
                    added: BTreeMap::new(),
                    next: 1,
                    gone: Vec::new(),
                    flags: HashMap::new(),
                    modseq: 1,
                    changes: Vec::new(),
                });
                Ok("done".into())
            }
            "UNSELECT" | "CLOSE" => {
                self.selected = None;
                Ok("done".into())
            }
            "SELECT" | "EXAMINE" => {
                let at = find(&folders, &words.word())?;
                let f = &folders[at];
                self.selected = Some(at);
                self.known = (f.next, f.modseq);
                let _ = write!(
                    out,
                    "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n\
                     * OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] flags\r\n\
                     * {} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {VALIDITY}] valid\r\n\
                     * OK [UIDNEXT {}] next\r\n* OK [HIGHESTMODSEQ {}] highest\r\n",
                    f.exists(),
                    f.next,
                    f.modseq
                );
                // `(QRESYNC (<validity> <modseq>))`: what the client missed.
                let more = words.word();
                if let Some(rest) = more.to_ascii_uppercase().strip_prefix("(QRESYNC (") {
                    let since = rest
                        .split([' ', ')'])
                        .nth(1)
                        .and_then(|m| m.parse().ok())
                        .unwrap_or(0);
                    changed(out, &account, at, f, since);
                }
                Ok("[READ-WRITE] selected".into())
            }
            "APPEND" => {
                let at = find(&folders, &words.word())?;
                let mut flags = 0;
                while !words.0.trim_start().starts_with('\0') && !words.0.trim().is_empty() {
                    flags |= flag_bits(&words.word());
                }
                let raw = literals.last().ok_or("no message")?;
                let uid = folders[at].add(New::Raw(raw.as_slice().into(), now()), Some(flags));
                drop(folders);
                account.tell();
                Ok(format!("[APPENDUID {VALIDITY} {uid}] kept"))
            }
            _ => {
                let at = self.selected.ok_or("select a folder first")?;
                match name {
                    "UID FETCH" => {
                        let set = words.word();
                        let items = words.word();
                        let changes = words.word().to_ascii_uppercase();
                        let f = &folders[at];
                        if let Some(rest) = changes.strip_prefix("(CHANGEDSINCE ") {
                            let since = rest.split([' ', ')']).next().and_then(|m| m.parse().ok());
                            changed(out, &account, at, f, since.unwrap_or(0));
                        } else {
                            fetch(
                                out,
                                &account,
                                at,
                                f,
                                &uids(&set, f),
                                &items,
                                self.mail.start,
                            );
                        }
                        Ok("done".into())
                    }
                    "UID SEARCH" => {
                        let f = &folders[at];
                        let what = words.0.trim();
                        let found: Vec<u32> = if what.eq_ignore_ascii_case("ALL") {
                            (1..f.next).filter(|uid| !f.is_gone(*uid)).collect()
                        } else if let Some(rest) = what.strip_prefix("HEADER Message-ID ") {
                            let id = rest.trim_matches('"');
                            let has = |new: &New| match new {
                                New::Raw(raw, _) => field(raw, "message-id").as_deref() == Some(id),
                                New::Made(..) => false,
                            };
                            f.added
                                .iter()
                                .filter(|(_, new)| has(new))
                                .map(|(uid, _)| *uid)
                                .collect()
                        } else {
                            return Err(format!("cannot search for {what}"));
                        };
                        out.push_str("* SEARCH");
                        for uid in found {
                            let _ = write!(out, " {uid}");
                        }
                        out.push_str("\r\n");
                        Ok("done".into())
                    }
                    "UID STORE" => {
                        let set = words.word();
                        let how = words.word();
                        let bits = flag_bits(&words.word());
                        for uid in uids(&set, &folders[at]) {
                            let old = account.flags(at, &folders[at], uid);
                            let new = match how.as_bytes().first() {
                                Some(b'+') => old | bits,
                                Some(b'-') => old & !bits,
                                _ => bits,
                            };
                            if new != old {
                                folders[at].flags.insert(uid, new);
                                folders[at].changed(uid, false);
                            }
                        }
                        drop(folders);
                        account.tell();
                        Ok("done".into())
                    }
                    "UID MOVE" | "UID COPY" => {
                        let set = words.word();
                        let to = find(&folders, &words.word())?;
                        let from = uids(&set, &folders[at]);
                        let mut made = Vec::new();
                        for uid in &from {
                            let f = &folders[at];
                            let flags = account.flags(at, f, *uid);
                            let new = match f.added.get(uid) {
                                Some(new) => new.clone(),
                                None => {
                                    let name = Name {
                                        person: account.person,
                                        folder: at as u8,
                                        uid: *uid,
                                    };
                                    New::Made(name, account.came(f, *uid, self.mail.start), None)
                                }
                            };
                            made.push(folders[to].add(new, Some(flags)));
                            if name == "UID MOVE" {
                                folders[at].remove(*uid);
                            }
                        }
                        let code =
                            format!("COPYUID {VALIDITY} {} {}", set_of(&from), set_of(&made));
                        if from.is_empty() {
                            return Ok("nothing there".into());
                        }
                        drop(folders);
                        account.tell();
                        if name == "UID COPY" {
                            return Ok(format!("[{code}] copied"));
                        }
                        let _ = write!(
                            out,
                            "* OK [{code}] moved\r\n* VANISHED {}\r\n",
                            set_of(&from)
                        );
                        Ok("done".into())
                    }
                    "UID EXPUNGE" | "EXPUNGE" => {
                        let set = if name == "EXPUNGE" {
                            "1:*".into()
                        } else {
                            words.word()
                        };
                        let all = uids(&set, &folders[at]);
                        let gone: Vec<u32> = all
                            .into_iter()
                            .filter(|uid| account.flags(at, &folders[at], *uid) & DELETED != 0)
                            .collect();
                        for uid in &gone {
                            folders[at].remove(*uid);
                        }
                        if !gone.is_empty() {
                            let _ = write!(out, "* VANISHED {}\r\n", set_of(&gone));
                        }
                        drop(folders);
                        account.tell();
                        Ok("done".into())
                    }
                    _ => Err(format!("what is {name}?")),
                }
            }
        }
    }
}

/// What changed in a folder after `since`: messages gone, and flags.
fn changed(out: &mut String, account: &Account, at: usize, f: &Folder, since: u64) {
    let from = f.changes.partition_point(|(m, ..)| *m <= since);
    let mut last: BTreeMap<u32, (u64, bool)> = BTreeMap::new();
    for (modseq, uid, gone) in &f.changes[from..] {
        last.insert(*uid, (*modseq, *gone));
    }
    let gone: Vec<u32> = last
        .iter()
        .filter(|(_, c)| c.1)
        .map(|(uid, _)| *uid)
        .collect();
    if !gone.is_empty() {
        let _ = write!(out, "* VANISHED (EARLIER) {}\r\n", set_of(&gone));
    }
    for (uid, (modseq, _)) in last.iter().filter(|(_, c)| !c.1) {
        let _ = write!(
            out,
            "* {} FETCH (UID {uid} FLAGS ({}) MODSEQ ({modseq}))\r\n",
            f.sequence(*uid),
            flag_names(account.flags(at, f, *uid))
        );
    }
}

fn fetch(
    out: &mut String,
    account: &Account,
    at: usize,
    f: &Folder,
    uids: &[u32],
    items: &str,
    start: i64,
) {
    let upper = items.to_ascii_uppercase();
    let has = |what: &str| upper.contains(what);
    let (size, structure, day) = (
        has("RFC822.SIZE"),
        has("BODYSTRUCTURE"),
        has("INTERNALDATE"),
    );
    // `BODY.PEEK[…]`: which parts, as they were asked for.
    let sections: Vec<&str> = upper
        .match_indices("BODY.PEEK[")
        .filter_map(|(i, start)| items[i + start.len()..].split(']').next())
        .collect();
    for uid in uids {
        let flags = account.flags(at, f, *uid);
        let _ = write!(
            out,
            "* {} FETCH (UID {uid} FLAGS ({})",
            f.sequence(*uid),
            flag_names(flags)
        );
        if size || structure || day || !sections.is_empty() {
            let letter = account.letter(at, f, *uid, start);
            if day {
                let date = match (&letter, f.added.get(uid)) {
                    (Ok(letter), _) => letter.at,
                    (_, Some(New::Raw(_, at))) => *at,
                    _ => start,
                };
                let _ = write!(out, " INTERNALDATE \"{}\"", self::date(date, false));
            }
            if size {
                let size = match &letter {
                    Ok(letter) => letter.size(),
                    Err(raw) => raw.len(),
                };
                let _ = write!(out, " RFC822.SIZE {size}");
            }
            if structure {
                let structure = match &letter {
                    Ok(letter) => letter.structure(),
                    // The engine reads the whole message then.
                    Err(raw) => format!(
                        "(\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" {} 1 NIL NIL NIL NIL)",
                        raw.len()
                    ),
                };
                let _ = write!(out, " BODYSTRUCTURE {structure}");
            }
            for section in &sections {
                let data = match &letter {
                    Ok(letter) if section.is_empty() => letter.whole(),
                    Ok(letter) if section.to_ascii_uppercase().starts_with("HEADER") => {
                        format!("{}\r\n", letter.header)
                    }
                    Ok(letter) => letter.part(section).unwrap_or_default(),
                    Err(raw) => {
                        let raw = String::from_utf8_lossy(raw).into_owned();
                        match (section.is_empty(), raw.split_once("\r\n\r\n")) {
                            (false, Some((header, _))) => format!("{header}\r\n\r\n"),
                            _ => raw,
                        }
                    }
                };
                let _ = write!(out, " BODY[{section}] {{{}}}\r\n", data.len());
                out.push_str(&data);
            }
        }
        out.push_str(")\r\n");
    }
}

// ----- SMTP ---------------------------------------------------------------------

async fn submission<S: AsyncRead + AsyncWrite + Unpin>(
    mail: Arc<Mail>,
    stream: S,
) -> std::io::Result<()> {
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    writer.write_all(b"220 load.test ESMTP\r\n").await?;
    let (mut from, mut to) = (String::new(), Vec::new());
    let address = |line: &str| {
        let inside = line
            .split_once('<')
            .and_then(|(_, rest)| rest.split_once('>'));
        inside
            .map(|(address, _)| address.to_owned())
            .unwrap_or_default()
    };
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        mail.counts.commands.fetch_add(1, Relaxed);
        if !mail.rtt.is_zero() {
            tokio::time::sleep(mail.rtt).await;
        }
        let command = line.trim_end().to_ascii_uppercase();
        let verb = command.split([' ', ':']).next().unwrap_or_default();
        let answer = match verb {
            "EHLO" => {
                "250-load.test\r\n250-AUTH PLAIN LOGIN\r\n250-8BITMIME\r\n250-SMTPUTF8\r\n250 SIZE 50000000\r\n"
            }
            "AUTH" if command.ends_with("LOGIN") => {
                for ask in ["334 VXNlcm5hbWU6\r\n", "334 UGFzc3dvcmQ6\r\n"] {
                    writer.write_all(ask.as_bytes()).await?;
                    writer.flush().await?;
                    line.clear();
                    reader.read_line(&mut line).await?;
                }
                "235 signed in\r\n"
            }
            "AUTH" => "235 signed in\r\n",
            "MAIL" => {
                from = address(&line);
                to.clear();
                "250 ok\r\n"
            }
            "RCPT" => {
                to.push(address(&line));
                "250 ok\r\n"
            }
            "DATA" => {
                writer.write_all(b"354 go on\r\n").await?;
                writer.flush().await?;
                let mut data = Vec::new();
                loop {
                    let from = data.len();
                    if reader.read_until(b'\n', &mut data).await? == 0 {
                        return Ok(());
                    }
                    if &data[from..] == b".\r\n" {
                        data.truncate(from);
                        break;
                    }
                    if data[from..].starts_with(b"..") {
                        data.remove(from);
                    }
                }
                // It is taken now, also when nobody hears the answer.
                take(&mail, &from, &to, data);
                tokio::time::sleep(Duration::from_millis(mail.smtp_ms.load(Relaxed))).await;
                "250 taken\r\n"
            }
            "RSET" | "NOOP" => "250 ok\r\n",
            "QUIT" => {
                writer.write_all(b"221 bye\r\n").await?;
                return writer.flush().await;
            }
            _ => "250 load.test\r\n",
        };
        writer.write_all(answer.as_bytes()).await?;
        writer.flush().await?;
    }
}

/// Mail was sent: remembers it, and delivers it to those who are here.
fn take(mail: &Mail, from: &str, to: &[String], data: Vec<u8>) {
    mail.sent.lock().unwrap().push(Sent {
        from: from.into(),
        to: to.into(),
        subject: field(&data, "subject").unwrap_or_default(),
        message_id: field(&data, "message-id").unwrap_or_default(),
        at: micros() / 1000,
    });
    let raw: Arc<[u8]> = data.into();
    for address in to {
        if let Some(account) = mail.account(address) {
            account.folders.lock().unwrap()[INBOX as usize].add(New::Raw(raw.clone(), now()), None);
            account.tell();
        }
    }
}
