//! The IMAP client: connection management, command execution and the
//! high-level commands a mail client needs.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use envelope_net::Room;
use imap_proto::Response;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use crate::error::{Error, Result};
use crate::stream::{self, Security, Stream};
use crate::types::{
    Changes, Code, FetchItem, FlagSet, ListEntry, MailboxStatus, PER_COMMAND, Resp, Status,
    Untagged, convert, sets_of,
};
use crate::utf7;

/// Connection settings.
#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub accept_invalid_certs: bool,
    /// Timeout for connecting and for each individual read/write.
    pub timeout: Duration,
}

impl Config {
    pub fn new(host: impl Into<String>, port: u16, security: Security) -> Self {
        Config {
            host: host.into(),
            port,
            security,
            accept_invalid_certs: false,
            timeout: Duration::from_secs(60),
        }
    }
}

/// Credentials used to log in.
#[derive(Clone)]
pub enum Auth {
    /// `LOGIN` / `AUTHENTICATE PLAIN` with a password.
    Password { user: String, password: String },
    /// `AUTHENTICATE XOAUTH2` (Gmail, Outlook) with an OAuth2 access token.
    XOAuth2 { user: String, token: String },
    /// `AUTHENTICATE OAUTHBEARER` (RFC 7628).
    OAuthBearer { user: String, token: String },
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Auth::Password { user, .. } => write!(f, "Password({user})"),
            Auth::XOAuth2 { user, .. } => write!(f, "XOAuth2({user})"),
            Auth::OAuthBearer { user, .. } => write!(f, "OAuthBearer({user})"),
        }
    }
}

/// Result of a completed command.
#[derive(Debug, Default)]
pub struct Done {
    pub untagged: Vec<Untagged>,
    pub code: Option<Code>,
    pub text: String,
}

/// State reported by `SELECT` / `EXAMINE`.
#[derive(Debug, Clone, Default)]
pub struct Selected {
    pub mailbox: String,
    pub exists: u32,
    pub recent: u32,
    pub uid_validity: Option<u32>,
    pub uid_next: Option<u32>,
    pub highest_modseq: Option<u64>,
    /// The server explicitly reported `NOMODSEQ` (no CONDSTORE for this mailbox).
    pub no_modseq: bool,
    pub flags: Vec<String>,
    pub permanent_flags: Vec<String>,
    pub read_only: bool,
    /// What changed and vanished, reported through QRESYNC.
    pub changes: Changes,
}

/// Parameters for a QRESYNC-enabled `SELECT`.
#[derive(Debug, Clone)]
pub struct QresyncParams {
    pub uid_validity: u32,
    pub modseq: u64,
    /// Optional set of known UIDs (`1:500`) to narrow the VANISHED reply.
    pub known_uids: Option<String>,
}

/// Why an `IDLE` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleEnd {
    /// The server pushed mailbox changes.
    Changed,
    /// The maximum idle time elapsed without changes.
    Timeout,
    /// The caller asked to stop idling.
    Interrupted,
}

/// Room made at once for a literal the server announces. Larger ones grow
/// as they arrive: a server can announce more than there is memory.
const MAX_RESERVE: usize = 32 * 1024 * 1024;

/// Room a connection keeps between responses.
const MAX_KEPT: usize = 1024 * 1024;

/// How deep a response may be nested. `imap-proto` goes down by calling
/// itself: a few hundred levels overflow the stack, which ends the process.
/// Servers do not look deeper into a message than this either.
const MAX_NESTING: usize = 128;

/// What a parsed response takes up beside its text, and each word in it,
/// about: a flag of one letter becomes a string of its own.
const PER_RESPONSE: usize = 400;
const PER_WORD: usize = 32;

/// The most words about one message, beside its text: it would have thousands
/// of parts or recipients. To `imap-proto` each two of them can be an
/// attribute, which takes twenty times the room of other words.
const MAX_WORDS: usize = 100_000;

/// The most of an answer that is neither messages nor lists of them, and of
/// one that is a few lines: before signing in, and while waiting for changes.
const MAX_OTHER: usize = 32 * 1024 * 1024;
const MAX_LINES: usize = 1024 * 1024;

/// The limit of such an answer. On a computer there is none.
fn at_most(most: usize) -> usize {
    match envelope_net::answer_limit() {
        usize::MAX => usize::MAX,
        limit => limit.min(most),
    }
}

/// What one that is taken in as it comes leaves behind ([`Gathering`]), and
/// the part of its text that counts: it has to come to an end, too.
const PER_CHANGE: usize = 16;
const PASSED: usize = 8;
/// How long a server may take to say that it is still there.
const ANSWERS: Duration = Duration::from_secs(5);
/// How long is waited for what a server says after its goodbye.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// One part of a command; literals are sent with proper synchronization.
pub enum Part<'a> {
    Text(&'a str),
    Owned(String),
    Literal(&'a [u8]),
    OwnedLiteral(Vec<u8>),
}

/// An authenticated or not-yet-authenticated IMAP connection.
pub struct Client {
    stream: Stream,
    rbuf: Vec<u8>,
    rstart: usize,
    scan: usize,
    /// How far the line at `scan` was searched for its end, so that one that
    /// comes in many pieces is not searched from its start for each.
    searched: usize,
    next_tag: u32,
    io_timeout: Duration,
    caps: Vec<String>,
    enabled: Vec<String>,
    selected: Option<String>,
    unsolicited: Vec<Untagged>,
    bye: Option<String>,
    host: String,
    /// What the running command's responses take up so far, and how much
    /// they may: a server could go on answering for ever.
    taken: usize,
    limit: usize,
    /// Length of the latest response, and of the one on its way as far as it
    /// is known.
    length: usize,
    coming: usize,
    /// What the answers to the latest command take of the room all have.
    room: Room,
    broken: bool,
    /// A command is under way: its answer has not been read to its end.
    open: bool,
    /// When it was last asked something.
    used: Instant,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("host", &self.host)
            .field("selected", &self.selected)
            .finish()
    }
}

/// Quotes a string as an IMAP `astring`, or returns `None` if it needs a literal.
pub fn quote(s: &str) -> Option<String> {
    if s.bytes()
        .any(|b| b == b'\r' || b == b'\n' || b == 0 || b >= 0x80)
    {
        return None;
    }
    Some(in_quotes(s))
}

fn in_quotes(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn literal_len(line: &[u8]) -> Option<usize> {
    let line = line.strip_suffix(b"}")?;
    // No length has more digits, and the line may be long.
    let line = &line[line.len().saturating_sub(14)..];
    let open = line.iter().rposition(|&b| b == b'{')?;
    let inner = &line[open + 1..];
    let digits = inner.strip_suffix(b"+").unwrap_or(inner);
    if digits.is_empty() || digits.len() > 12 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// Whether the literal announced at the end of `line` is the text of a
/// message, as in `BODY[] {123}` and `BODY[1]<0> {123}`.
fn announces_text(line: &[u8]) -> bool {
    let open = line.iter().rposition(|&b| b == b'{').unwrap_or(0);
    let name = &line[..open];
    !line.ends_with(b"+}") && (name.ends_with(b"] ") || name.ends_with(b"> "))
}

/// How deep the parentheses of a response go and how many words it has (the
/// numbers in a set of UIDs are some too), in whichever way `imap-proto`
/// takes it apart.
///
/// What it cannot read of an attribute it skips up to the next `)` or space,
/// even one in quotes or in a literal, and what comes behind that is an
/// attribute to it again. So a server could hide there what this finds. Only
/// a `BODYSTRUCTURE` goes deep: each counts, wherever it stands. And words
/// count everywhere but in the text of a message.
fn survey(frame: &[u8]) -> (usize, usize) {
    // The depth of the deepest way to read that is outside of quotes here,
    // and of the deepest one inside.
    let (mut outside, mut quoted) = (Some(0usize), None);
    // Those that go on behind a literal, by its end.
    let mut behind: BTreeMap<usize, usize> = BTreeMap::new();
    // Whether there is only one way to read this up to here.
    let mut sure = true;
    let mut escaped = false;
    let (mut deepest, mut words) = (0, 0);
    let mut at = 0;
    while let Some(&byte) = frame.get(at) {
        if let Some(literal) = behind.first_entry()
            && *literal.key() == at
        {
            outside = outside.max(Some(literal.remove()));
        }
        at += 1;
        words += usize::from(matches!(byte, b' ' | b',' | b'('));
        sure &= quoted.is_none() || !matches!(byte, b')' | b'\\' | 0);
        match byte {
            b'"' if escaped => quoted = quoted.max(outside.take()),
            b'"' => std::mem::swap(&mut outside, &mut quoted),
            b'(' => {
                let name = &frame[at.saturating_sub(15)..at - 1];
                if name.eq_ignore_ascii_case(b"BODYSTRUCTURE ") {
                    outside = outside.max(Some(1));
                }
                outside = outside.map(|depth| depth + 1);
                deepest = deepest.max(outside.unwrap_or(0));
            }
            b')' => outside = outside.map(|depth| depth.saturating_sub(1)),
            b'\n' => {
                quoted = None;
                let line = frame[..at - 1].strip_suffix(b"\r").unwrap_or_default();
                if let Some(depth) = outside
                    && let Some(len) = literal_len(line)
                {
                    let end = at.saturating_add(len);
                    if sure && depth == 1 && announces_text(line) {
                        at = end;
                    } else {
                        sure = false;
                        outside = None;
                        let most = behind.entry(end).or_default();
                        *most = depth.max(*most);
                    }
                }
            }
            _ => {}
        }
        escaped = byte == b'\\' && !escaped;
    }
    (deepest, words)
}

/// Whether a response is about one message: `* 12 FETCH (…)`.
fn is_fetch(frame: &[u8]) -> bool {
    let word = frame.split(|&b| b == b' ').nth(2);
    word.is_some_and(|word| word.eq_ignore_ascii_case(b"FETCH"))
}

/// Reads a complete response. `imap-proto` panics on some (a code with text
/// right behind it that begins with "é", a comment on a folder that is no
/// UTF-8), and a panic here would end the account's synchronization.
fn parse(frame: &[u8]) -> Resp {
    let read = || Response::parse(frame).ok().map(|(_, r)| convert(r));
    let read = std::panic::catch_unwind(read).ok().flatten();
    read.unwrap_or_else(|| fallback_parse(frame))
}

/// Best-effort interpretation of a frame `imap-proto` could not parse, so a
/// single odd server response never desynchronizes the connection.
fn fallback_parse(frame: &[u8]) -> Resp {
    let line_end = frame
        .iter()
        .position(|&b| b == b'\r' || b == b'\n')
        .unwrap_or(frame.len());
    let line = String::from_utf8_lossy(&frame[..line_end]).to_string();
    if let Some(rest) = line.strip_prefix('+') {
        return Resp::Continue {
            text: rest.trim().to_string(),
        };
    }
    let mut words = line.splitn(3, ' ');
    let first = words.next().unwrap_or_default().to_string();
    let second = words.next().unwrap_or_default().to_ascii_uppercase();
    let rest = words.next().unwrap_or_default().to_string();
    let status = match second.as_str() {
        "OK" => Some(Status::Ok),
        "NO" => Some(Status::No),
        "BAD" => Some(Status::Bad),
        "BYE" => Some(Status::Bye),
        "PREAUTH" => Some(Status::PreAuth),
        _ => None,
    };
    if first == "*" {
        tracing::debug!(response = %line.chars().take(200).collect::<String>(), "unparsed untagged response");
        return match status {
            Some(status) => Resp::Untagged(Untagged::Status {
                status,
                code: None,
                text: rest,
            }),
            None => Resp::Untagged(Untagged::Other),
        };
    }
    Resp::Tagged {
        tag: first,
        status: status.unwrap_or(Status::Bad),
        code: None,
        text: rest,
    }
}

/// Takes in what a server tells of flags, response by response, so that they
/// are never all there as they came.
#[derive(Default)]
struct Gathering {
    messages: Vec<(u32, u32)>,
    sets: HashMap<FlagSet, u32>,
    vanished: Vec<RangeInclusive<u32>>,
    /// The latest message, and what its flags take up. A server may tell of
    /// one message in several responses.
    open: Option<(FetchItem, usize)>,
}

impl Gathering {
    /// For [`Client::run_each`].
    fn take(&mut self, untagged: Untagged, size: &mut usize) -> Option<Untagged> {
        match untagged {
            Untagged::Fetch(item) => {
                let closed = match &mut self.open {
                    Some((open, held)) if open.seq == item.seq => {
                        open.uid = item.uid.or(open.uid);
                        if item.flags.is_some() {
                            open.flags = item.flags;
                        }
                        if item.gm_labels.is_some() {
                            open.gm_labels = item.gm_labels;
                        }
                        *held += *size;
                        0
                    }
                    _ => {
                        let closed = self.close();
                        let only = FetchItem {
                            seq: item.seq,
                            uid: item.uid,
                            flags: item.flags,
                            gm_labels: item.gm_labels,
                            ..FetchItem::default()
                        };
                        self.open = Some((only, *size));
                        closed
                    }
                };
                *size = PER_CHANGE + closed;
                None
            }
            Untagged::Vanished { uids, .. } => {
                self.vanished.extend(uids);
                None
            }
            other => Some(other),
        }
    }

    /// Nothing more comes about the latest message. Returns what it added.
    fn close(&mut self) -> usize {
        let Some((
            FetchItem {
                uid: Some(uid),
                flags: Some(flags),
                gm_labels: labels,
                ..
            },
            held,
        )) = self.open.take()
        else {
            return 0;
        };
        let new = self.sets.len() as u32;
        let place = *self.sets.entry(FlagSet { flags, labels }).or_insert(new);
        self.messages.push((uid, place));
        if place == new { held } else { 0 }
    }

    fn done(mut self) -> Changes {
        self.close();
        let mut sets = vec![FlagSet::default(); self.sets.len()];
        for (set, place) in self.sets {
            sets[place as usize] = set;
        }
        // Of a message told of twice, what came later counts.
        let mut messages = self.messages;
        messages.reverse();
        messages.sort_by_key(|(uid, _)| *uid);
        messages.dedup_by_key(|(uid, _)| *uid);
        Changes {
            messages,
            sets,
            vanished: self.vanished,
        }
    }
}

/// Servers may answer one FETCH with several responses for the same message
/// (for example Dovecot adds `$HasAttachment` keywords while parsing and
/// reports the flag change separately). Merge them per sequence number.
fn merge_fetches(items: impl IntoIterator<Item = FetchItem>) -> Vec<FetchItem> {
    let mut out: Vec<FetchItem> = Vec::new();
    let mut index: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for item in items {
        match index.get(&item.seq) {
            Some(&i) => {
                let target = &mut out[i];
                macro_rules! take {
                    ($($field:ident),*) => { $( if item.$field.is_some() { target.$field = item.$field; } )* };
                }
                take!(
                    uid,
                    flags,
                    modseq,
                    internal_date,
                    size,
                    header,
                    body,
                    bodystructure,
                    gm_msgid,
                    gm_thrid,
                    gm_labels,
                    email_id,
                    thread_id
                );
                target.sections.extend(item.sections);
            }
            None => {
                index.insert(item.seq, out.len());
                out.push(item);
            }
        }
    }
    out
}

impl Client {
    /// Connects, performs TLS (implicit or STARTTLS) and reads the greeting.
    pub async fn connect(config: &Config) -> Result<Client> {
        let tcp = timeout(
            config.timeout,
            stream::tcp_connect(&config.host, config.port),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        let stream = match config.security {
            Security::Tls => timeout(
                config.timeout,
                stream::tls_wrap(tcp, &config.host, config.accept_invalid_certs),
            )
            .await
            .map_err(|_| Error::Timeout)??,
            _ => Stream::Plain(tcp),
        };
        let mut client = Client {
            stream,
            rbuf: Vec::with_capacity(64 * 1024),
            rstart: 0,
            scan: 0,
            searched: 0,
            next_tag: 0,
            io_timeout: config.timeout,
            caps: Vec::new(),
            enabled: Vec::new(),
            selected: None,
            unsolicited: Vec::new(),
            bye: None,
            host: config.host.clone(),
            taken: 0,
            limit: at_most(MAX_LINES),
            length: 0,
            coming: 0,
            room: Room::new(),
            broken: false,
            open: false,
            used: Instant::now(),
        };
        client.read_greeting().await?;

        if config.security == Security::StartTls {
            if client.caps.is_empty() {
                client.capability().await?;
            }
            if !client.has_cap("STARTTLS") {
                return Err(Error::Unsupported("STARTTLS"));
            }
            client.run("STARTTLS", &[Part::Text("STARTTLS")]).await?;
            client.caps.clear();
            let Stream::Plain(tcp) = std::mem::replace(&mut client.stream, Stream::Detached) else {
                return Err(Error::Protocol("STARTTLS on an encrypted stream".into()));
            };
            client.stream = timeout(
                config.timeout,
                stream::tls_wrap(tcp, &config.host, config.accept_invalid_certs),
            )
            .await
            .map_err(|_| Error::Timeout)??;
            client.rbuf.clear();
            client.rstart = 0;
            client.scan = 0;
            client.searched = 0;
        }
        if client.caps.is_empty() {
            client.capability().await?;
        }
        Ok(client)
    }

    async fn read_greeting(&mut self) -> Result<()> {
        match self.read_resp().await? {
            Resp::Untagged(Untagged::Status { status, code, text }) => match status {
                Status::Ok | Status::PreAuth => {
                    if let Some(Code::Capabilities(c)) = code {
                        self.caps = c;
                    }
                    Ok(())
                }
                Status::Bye => Err(Error::Bye(text)),
                _ => Err(Error::Protocol(format!("unexpected greeting: {text}"))),
            },
            other => Err(Error::Protocol(format!("unexpected greeting: {other:?}"))),
        }
    }

    /// Server capabilities (upper-cased).
    pub fn capabilities(&self) -> &[String] {
        &self.caps
    }

    /// Whether the server advertises a capability (case-insensitive).
    pub fn has_cap(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c.eq_ignore_ascii_case(cap))
    }

    /// Whether an extension was turned on with `ENABLE`.
    pub fn is_enabled(&self, cap: &str) -> bool {
        self.enabled.iter().any(|c| c.eq_ignore_ascii_case(cap))
    }

    /// Whether the server can be asked what changed since a modification
    /// sequence. Yahoo says how far it is without offering that, and refuses.
    pub fn tells_changes(&self) -> bool {
        self.has_cap("CONDSTORE") || self.has_cap("QRESYNC")
    }

    /// How many messages the server deals with in one command, if it says so
    /// (`MESSAGELIMIT=1000`, RFC 9738). It leaves out the oldest of more.
    pub fn message_limit(&self) -> Option<usize> {
        let limit = |c: &String| c.strip_prefix("MESSAGELIMIT=")?.parse().ok();
        self.caps.iter().find_map(limit).filter(|n| *n > 0)
    }

    /// UIDs as sets for one command each, however many there are.
    pub fn sets(&self, uids: &[u32]) -> Vec<String> {
        sets_of(uids, self.message_limit().unwrap_or(PER_COMMAND))
    }

    /// Whether this is a Gmail server (X-GM-EXT-1).
    pub fn is_gmail(&self) -> bool {
        self.has_cap("X-GM-EXT-1")
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Takes untagged responses that arrived unsolicited during the last command
    /// (new mail `EXISTS`, `EXPUNGE`, flag changes from other clients, …).
    pub fn take_unsolicited(&mut self) -> Vec<Untagged> {
        std::mem::take(&mut self.unsolicited)
    }

    fn mailbox_parts(&self, name: &str) -> Vec<Part<'static>> {
        let encoded = if self.is_enabled("UTF8=ACCEPT") {
            name.to_string()
        } else {
            utf7::encode(name)
        };
        match quote(&encoded) {
            Some(q) => vec![Part::Owned(q)],
            None => vec![Part::OwnedLiteral(encoded.into_bytes())],
        }
    }

    // ----- low level I/O -------------------------------------------------

    fn frame_end(&mut self) -> Result<Option<usize>> {
        let mut pos = self.scan.max(self.rstart);
        loop {
            let line_start = pos;
            let from = pos.max(self.searched);
            let Some(off) = self.rbuf[from..].iter().position(|&b| b == b'\n') else {
                self.scan = line_start;
                self.searched = self.rbuf.len();
                self.coming = self.rbuf.len() - self.rstart;
                self.check_size(self.coming)?;
                return Ok(None);
            };
            let nl = from + off;
            let mut le = nl;
            if le > line_start && self.rbuf[le - 1] == b'\r' {
                le -= 1;
            }
            if let Some(n) = literal_len(&self.rbuf[line_start..le]) {
                let lit_end = nl + 1 + n;
                if lit_end > self.rbuf.len() {
                    self.scan = line_start;
                    self.searched = nl;
                    self.coming = lit_end - self.rstart;
                    self.check_size(self.coming)?;
                    // Make sure the buffer can take the whole literal in one
                    // go, unless it is so large that only seeing is believing.
                    self.rbuf
                        .reserve((lit_end - self.rbuf.len()).min(MAX_RESERVE));
                    return Ok(None);
                }
                pos = lit_end;
                continue;
            }
            self.scan = nl + 1;
            return Ok(Some(nl + 1 - self.rstart));
        }
    }

    /// Whether a response of `len` bytes still fits what the command may take.
    fn check_size(&self, len: usize) -> Result<()> {
        if self.taken.saturating_add(len) > self.limit {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    /// Reads one complete response from the server.
    pub async fn read_resp(&mut self) -> Result<Resp> {
        let resp = self.next_resp().await;
        match &resp {
            Ok(Resp::Tagged { tag, .. }) if *tag == self.latest_tag() => self.open = false,
            Ok(_) => {}
            // Nothing more can be made of it.
            Err(_) => self.hang_up(),
        }
        resp
    }

    async fn next_resp(&mut self) -> Result<Resp> {
        // A long answer that is here already must not keep other tasks waiting.
        tokio::task::coop::consume_budget().await;
        loop {
            if let Some(len) = self.frame_end()? {
                let frame = &self.rbuf[self.rstart..self.rstart + len];
                let (nesting, words) = survey(frame);
                let pass_over = nesting > MAX_NESTING || (words > MAX_WORDS && is_fetch(frame));
                // Of one that is passed over nothing is left.
                let words = if pass_over { 0 } else { words };
                let size = len + PER_RESPONSE + words * PER_WORD;
                self.check_size(size)?;
                self.taken = self.taken.saturating_add(size);
                self.length = len;
                let resp = if pass_over {
                    fallback_parse(frame)
                } else {
                    parse(frame)
                };
                self.rstart += len;
                if self.rstart >= self.rbuf.len() {
                    self.rbuf.clear();
                    // A connection stays open for hours: not with the room
                    // one large message took.
                    self.rbuf.shrink_to(MAX_KEPT);
                    self.rstart = 0;
                    self.scan = 0;
                    self.searched = 0;
                }
                return Ok(resp);
            }
            if self.rstart > 0 && self.rstart >= self.rbuf.len() / 2 {
                self.rbuf.drain(..self.rstart);
                self.scan -= self.rstart;
                self.searched = self.searched.saturating_sub(self.rstart);
                self.rstart = 0;
            }
            // Before it is read, not after.
            self.room
                .grow(self.taken.saturating_add(self.coming))
                .await?;
            // The start of an answer mostly is all of it.
            let room = if self.rbuf.is_empty() { 4 } else { 64 } * 1024;
            if self.rbuf.capacity() - self.rbuf.len() < room / 4 {
                self.rbuf.reserve(room);
            }
            let more = timeout(self.io_timeout, self.stream.read_buf(&mut self.rbuf));
            let n = self.room.wait(more).await?.map_err(|_| Error::Timeout)??;
            self.room.came(n);
            if n == 0 {
                return Err(match self.bye.take() {
                    Some(text) => Error::Bye(text),
                    None => Error::Closed,
                });
            }
        }
    }

    /// Gives back the room that the answers to the latest command took: they
    /// are done with. The next command does it by itself; this is for when
    /// none comes soon.
    pub fn rest(&mut self) {
        self.taken = 0;
        self.room.clear();
        if self.rbuf.is_empty() {
            self.rbuf = Vec::new();
        }
    }

    /// Whether the connection ended in the middle of an answer, by an error or
    /// because nobody waited for the rest. Or the server said goodbye.
    pub fn is_broken(&self) -> bool {
        self.broken || self.open || self.bye.is_some()
    }

    /// Whether the server can be asked something, after a pause of this length
    /// or more: they close connections that nobody uses, and say so only then.
    pub async fn answers(&mut self, pause: Duration) -> bool {
        if self.is_broken() || self.used.elapsed() < pause {
            return !self.is_broken();
        }
        matches!(timeout(ANSWERS, self.noop()).await, Ok(Ok(_)))
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        timeout(self.io_timeout, async {
            self.stream.write_all(data).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| Error::Timeout)??;
        Ok(())
    }

    /// Begins a command. One before it that was given up halfway has left the
    /// rest of its answer, which this one would take for its own.
    fn begin(&mut self) -> Result<String> {
        if self.is_broken() {
            self.hang_up();
            return Err(Error::Closed);
        }
        self.open = true;
        self.used = Instant::now();
        self.next_tag += 1;
        Ok(self.latest_tag())
    }

    fn latest_tag(&self) -> String {
        format!("E{}", self.next_tag)
    }

    /// The server is told at once: it may still be sending, and count this
    /// connection when the next comes.
    fn hang_up(&mut self) {
        self.broken = true;
        self.stream = Stream::Detached;
        self.rbuf = Vec::new();
        self.room.clear();
    }

    /// Runs a command made of text and literal parts and waits for completion.
    pub async fn run(&mut self, name: &str, parts: &[Part<'_>]) -> Result<Done> {
        self.run_each(name, parts, |untagged, _| Some(untagged))
            .await
    }

    /// Runs a command whose untagged responses `each` sees as they come. It
    /// gives back those to keep for the end; of the others it says how much
    /// of the memory they were counted for stays in use.
    async fn run_each(
        &mut self,
        name: &str,
        parts: &[Part<'_>],
        each: impl FnMut(Untagged, &mut usize) -> Option<Untagged>,
    ) -> Result<Done> {
        self.taken = 0;
        self.room.clear();
        self.limit = match name {
            "UID" | "FETCH" | "SEARCH" | "SELECT" | "EXAMINE" => envelope_net::answer_limit(),
            "STARTTLS" | "CAPABILITY" | "LOGIN" | "ID" | "ENABLE" => at_most(MAX_LINES),
            _ => at_most(MAX_OTHER),
        };
        self.unsolicited.clear();
        let tag = self.begin()?;
        let mut untagged = Vec::new();
        let mut out: Vec<u8> = Vec::with_capacity(256);
        out.extend_from_slice(tag.as_bytes());
        out.push(b' ');
        for part in parts {
            match part {
                Part::Text(t) => out.extend_from_slice(t.as_bytes()),
                Part::Owned(t) => out.extend_from_slice(t.as_bytes()),
                Part::Literal(_) | Part::OwnedLiteral(_) => {
                    let data: &[u8] = match part {
                        Part::Literal(d) => d,
                        Part::OwnedLiteral(d) => d,
                        _ => &[],
                    };
                    let non_sync = self.has_cap("LITERAL+")
                        || (self.has_cap("LITERAL-") && data.len() <= 4096);
                    if non_sync {
                        out.extend_from_slice(format!("{{{}+}}\r\n", data.len()).as_bytes());
                        out.extend_from_slice(data);
                    } else {
                        out.extend_from_slice(format!("{{{}}}\r\n", data.len()).as_bytes());
                        self.write(&out).await?;
                        out.clear();
                        loop {
                            match self.read_resp().await? {
                                Resp::Continue { .. } => break,
                                Resp::Untagged(u) => untagged.push(u),
                                Resp::Tagged {
                                    tag: t,
                                    status,
                                    text,
                                    ..
                                } if t == tag => {
                                    return Err(Self::status_error(name, status, text));
                                }
                                Resp::Tagged { .. } => {}
                            }
                        }
                        self.write(data).await?;
                    }
                }
            }
        }
        out.extend_from_slice(b"\r\n");
        self.write(&out).await?;
        self.finish(&tag, name, untagged, each).await
    }

    /// Convenience for commands without literals.
    pub async fn run_text(&mut self, command: &str) -> Result<Done> {
        let name = command.split(' ').next().unwrap_or(command).to_string();
        self.run(&name, &[Part::Text(command)]).await
    }

    fn status_error(name: &str, status: Status, text: String) -> Error {
        match status {
            Status::No => Error::no(name, text),
            Status::Bad => Error::Bad {
                command: name.to_string(),
                text,
            },
            Status::Bye => Error::Bye(text),
            _ => Error::Protocol(format!("{name}: unexpected status {status:?}")),
        }
    }

    async fn finish(
        &mut self,
        tag: &str,
        name: &str,
        mut untagged: Vec<Untagged>,
        mut each: impl FnMut(Untagged, &mut usize) -> Option<Untagged>,
    ) -> Result<Done> {
        loop {
            let before = self.taken;
            match self.read_resp().await? {
                Resp::Tagged {
                    tag: t,
                    status,
                    code,
                    text,
                } if t == tag => {
                    return match status {
                        Status::Ok => Ok(Done {
                            untagged,
                            code,
                            text,
                        }),
                        other => Err(Self::status_error(name, other, text)),
                    };
                }
                Resp::Tagged { .. } => {}
                Resp::Untagged(Untagged::Status {
                    status: Status::Bye,
                    text,
                    ..
                }) => {
                    self.bye = Some(text);
                }
                Resp::Untagged(Untagged::Capabilities(c))
                    if !name.eq_ignore_ascii_case("ENABLE") =>
                {
                    self.caps = c;
                }
                Resp::Untagged(u) => {
                    let mut size = self.taken - before;
                    untagged.extend(each(u, &mut size));
                    // What was read counts in any case: an answer has to end.
                    self.taken = before.saturating_add(size.max(self.length / PASSED));
                }
                Resp::Continue { .. } => {}
            }
        }
    }

    /// Splits off untagged responses a command did not ask for so the sync
    /// layer can react to them later.
    fn stash<F: Fn(&Untagged) -> bool>(
        &mut self,
        untagged: Vec<Untagged>,
        keep: F,
    ) -> Vec<Untagged> {
        let mut kept = Vec::new();
        for u in untagged {
            if keep(&u) {
                kept.push(u);
            } else if matches!(
                u,
                Untagged::Exists(_)
                    | Untagged::Expunge(_)
                    | Untagged::Vanished { .. }
                    | Untagged::Fetch(_)
                    | Untagged::Recent(_)
            ) {
                self.unsolicited.push(u);
            }
        }
        kept
    }

    // ----- session commands ----------------------------------------------

    /// Refreshes the capability list.
    pub async fn capability(&mut self) -> Result<&[String]> {
        let done = self.run_text("CAPABILITY").await?;
        for u in done.untagged {
            if let Untagged::Capabilities(c) = u {
                self.caps = c;
            }
        }
        Ok(&self.caps)
    }

    /// Authenticates with the best mechanism for the given credentials.
    pub async fn authenticate(&mut self, auth: &Auth) -> Result<()> {
        let result = match auth {
            Auth::Password { user, password } => {
                if self.has_cap("AUTH=PLAIN") && !self.has_cap("LOGINDISABLED") {
                    let payload = format!("\0{user}\0{password}");
                    self.sasl("PLAIN", payload.as_bytes()).await
                } else {
                    self.login(user, password).await
                }
            }
            Auth::XOAuth2 { user, token } => {
                let payload = format!("user={user}\x01auth=Bearer {token}\x01\x01");
                self.sasl("XOAUTH2", payload.as_bytes()).await
            }
            Auth::OAuthBearer { user, token } => {
                let payload = format!(
                    "n,a={},\x01host={}\x01auth=Bearer {token}\x01\x01",
                    user.replace(',', "=2C").replace('=', "=3D"),
                    self.host
                );
                self.sasl("OAUTHBEARER", payload.as_bytes()).await
            }
        };
        match result {
            Ok(done) => {
                if let Some(Code::Capabilities(c)) = done.code {
                    self.caps = c;
                } else {
                    self.capability().await?;
                }
                Ok(())
            }
            Err(Error::No { command, text } | Error::Bad { command, text }) => {
                Err(Error::no_entry(&command, text))
            }
            Err(e) => Err(e),
        }
    }

    async fn login(&mut self, user: &str, password: &str) -> Result<Done> {
        let mut parts = vec![Part::Text("LOGIN ")];
        let (u, p);
        match quote(user) {
            Some(q) => {
                u = q;
                parts.push(Part::Owned(u.clone()));
            }
            None => parts.push(Part::Literal(user.as_bytes())),
        }
        parts.push(Part::Text(" "));
        match quote(password) {
            Some(q) => {
                p = q;
                parts.push(Part::Owned(p.clone()));
            }
            None => parts.push(Part::Literal(password.as_bytes())),
        }
        self.run("LOGIN", &parts).await
    }

    async fn sasl(&mut self, mechanism: &str, payload: &[u8]) -> Result<Done> {
        let tag = self.begin()?;
        let encoded = B64.encode(payload);
        let ir = self.has_cap("SASL-IR");
        let cmd = if ir {
            format!("{tag} AUTHENTICATE {mechanism} {encoded}\r\n")
        } else {
            format!("{tag} AUTHENTICATE {mechanism}\r\n")
        };
        self.write(cmd.as_bytes()).await?;
        let mut sent_payload = ir;
        let mut untagged = Vec::new();
        loop {
            match self.read_resp().await? {
                Resp::Continue { .. } => {
                    if sent_payload {
                        // Server sent an error challenge (XOAUTH2); answer with an
                        // empty response so it can finish with a tagged NO.
                        self.write(b"\r\n").await?;
                    } else {
                        self.write(format!("{encoded}\r\n").as_bytes()).await?;
                        sent_payload = true;
                    }
                }
                Resp::Tagged {
                    tag: t,
                    status,
                    code,
                    text,
                } if t == tag => {
                    return match status {
                        Status::Ok => Ok(Done {
                            untagged,
                            code,
                            text,
                        }),
                        other => Err(Self::status_error("AUTHENTICATE", other, text)),
                    };
                }
                Resp::Tagged { .. } => {}
                Resp::Untagged(Untagged::Capabilities(c)) => self.caps = c,
                Resp::Untagged(u) => untagged.push(u),
            }
        }
    }

    /// Sends the `ID` command (some providers, e.g. NetEase, require it).
    pub async fn id(&mut self, name: &str, version: &str) -> Result<()> {
        if !self.has_cap("ID") {
            return Ok(());
        }
        let cmd = format!(
            "ID (\"name\" {} \"version\" {} \"vendor\" \"Envelope\")",
            quote(name).unwrap_or_else(|| "\"Envelope\"".into()),
            quote(version).unwrap_or_else(|| "\"0\"".into())
        );
        self.run_text(&cmd).await.map(|_| ())
    }

    /// Turns on extensions (`ENABLE QRESYNC UTF8=ACCEPT`), returning those enabled.
    pub async fn enable(&mut self, caps: &[&str]) -> Result<Vec<String>> {
        if !self.has_cap("ENABLE") {
            return Ok(Vec::new());
        }
        let wanted: Vec<&str> = caps.iter().copied().filter(|c| self.has_cap(c)).collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let done = self
            .run_text(&format!("ENABLE {}", wanted.join(" ")))
            .await?;
        for u in done.untagged {
            if let Untagged::Capabilities(c) = u {
                for cap in c {
                    if !self.is_enabled(&cap) {
                        self.enabled.push(cap);
                    }
                }
            }
        }
        // CONDSTORE is implied by QRESYNC.
        if self.is_enabled("QRESYNC") && !self.is_enabled("CONDSTORE") {
            self.enabled.push("CONDSTORE".into());
        }
        Ok(self.enabled.clone())
    }

    pub async fn noop(&mut self) -> Result<Vec<Untagged>> {
        let done = self.run_text("NOOP").await?;
        Ok(done.untagged)
    }

    pub async fn logout(&mut self) -> Result<()> {
        let _ = self.run_text("LOGOUT").await;
        let _ = self.stream.shutdown().await;
        Ok(())
    }

    // ----- mailbox commands ----------------------------------------------

    /// Lists all mailboxes. Uses `RETURN (SPECIAL-USE)` when available and,
    /// with LIST-STATUS, returns per-mailbox status in the same round trip.
    pub async fn list(
        &mut self,
        with_status: bool,
    ) -> Result<(Vec<ListEntry>, Vec<MailboxStatus>)> {
        let extended = self.has_cap("LIST-EXTENDED");
        let mut ret: Vec<String> = Vec::new();
        if extended && self.has_cap("SPECIAL-USE") {
            ret.push("SPECIAL-USE".into());
        }
        if with_status && self.has_cap("LIST-STATUS") {
            let mut items = vec!["MESSAGES", "UNSEEN", "UIDNEXT", "UIDVALIDITY"];
            if self.has_cap("CONDSTORE") || self.has_cap("QRESYNC") {
                items.push("HIGHESTMODSEQ");
            }
            ret.push(format!("STATUS ({})", items.join(" ")));
        }
        let cmd = if ret.is_empty() {
            "LIST \"\" \"*\"".to_string()
        } else {
            format!("LIST \"\" \"*\" RETURN ({})", ret.join(" "))
        };
        let done = match self.run_text(&cmd).await {
            Ok(d) => d,
            Err(Error::Bad { .. }) if !ret.is_empty() => self.run_text("LIST \"\" \"*\"").await?,
            Err(e) => return Err(e),
        };
        let mut entries = Vec::new();
        let mut statuses = Vec::new();
        for u in done.untagged {
            match u {
                Untagged::List(l) => entries.push(l),
                Untagged::MailboxStatus(s) => statuses.push(s),
                _ => {}
            }
        }
        Ok((entries, statuses))
    }

    /// `STATUS` for one mailbox.
    pub async fn status(&mut self, mailbox: &str) -> Result<MailboxStatus> {
        let mut items = vec!["MESSAGES", "UNSEEN", "UIDNEXT", "UIDVALIDITY"];
        if self.has_cap("CONDSTORE") || self.has_cap("QRESYNC") {
            items.push("HIGHESTMODSEQ");
        }
        let mut parts = vec![Part::Text("STATUS ")];
        parts.extend(self.mailbox_parts(mailbox));
        let tail = format!(" ({})", items.join(" "));
        parts.push(Part::Owned(tail));
        let done = self.run("STATUS", &parts).await?;
        for u in done.untagged {
            if let Untagged::MailboxStatus(mut s) = u {
                s.mailbox = mailbox.to_string();
                return Ok(s);
            }
        }
        Err(Error::Protocol("STATUS returned no data".into()))
    }

    /// Selects a mailbox read-write, using QRESYNC/CONDSTORE when possible.
    pub async fn select(
        &mut self,
        mailbox: &str,
        qresync: Option<&QresyncParams>,
    ) -> Result<Selected> {
        self.select_impl("SELECT", mailbox, qresync).await
    }

    /// Selects a mailbox read-only.
    pub async fn examine(&mut self, mailbox: &str) -> Result<Selected> {
        self.select_impl("EXAMINE", mailbox, None).await
    }

    async fn select_impl(
        &mut self,
        verb: &str,
        mailbox: &str,
        qresync: Option<&QresyncParams>,
    ) -> Result<Selected> {
        let mut parts = vec![Part::Owned(format!("{verb} "))];
        parts.extend(self.mailbox_parts(mailbox));
        if let (Some(q), true) = (qresync, self.is_enabled("QRESYNC")) {
            let known = q
                .known_uids
                .as_ref()
                .map(|k| format!(" {k}"))
                .unwrap_or_default();
            parts.push(Part::Owned(format!(
                " (QRESYNC ({} {}{known}))",
                q.uid_validity, q.modseq
            )));
        } else if self.has_cap("CONDSTORE") && !self.is_enabled("CONDSTORE") {
            parts.push(Part::Text(" (CONDSTORE)"));
        }
        self.selected = None;
        let mut told = Gathering::default();
        let done = self
            .run_each(verb, &parts, |untagged, size| told.take(untagged, size))
            .await?;
        let mut sel = Selected {
            mailbox: mailbox.to_string(),
            read_only: matches!(done.code, Some(Code::ReadOnly)),
            changes: told.done(),
            ..Default::default()
        };
        for u in done.untagged {
            match u {
                Untagged::Exists(n) => sel.exists = n,
                Untagged::Recent(n) => sel.recent = n,
                Untagged::Flags(f) => sel.flags = f,
                Untagged::Status { code, text, .. } => match code {
                    Some(Code::UidValidity(v)) => sel.uid_validity = Some(v),
                    Some(Code::UidNext(v)) => sel.uid_next = Some(v),
                    Some(Code::HighestModSeq(v)) => sel.highest_modseq = Some(v),
                    Some(Code::PermanentFlags(f)) => sel.permanent_flags = f,
                    _ => {
                        if text.to_ascii_uppercase().starts_with("[NOMODSEQ]") {
                            sel.no_modseq = true;
                        }
                    }
                },
                _ => {}
            }
        }
        self.selected = Some(mailbox.to_string());
        Ok(sel)
    }

    /// Closes the selected mailbox without expunging (`UNSELECT`, or `CLOSE` fallback
    /// is avoided since it expunges).
    pub async fn unselect(&mut self) -> Result<()> {
        if self.selected.is_none() {
            return Ok(());
        }
        if self.has_cap("UNSELECT") {
            self.run_text("UNSELECT").await?;
        }
        self.selected = None;
        Ok(())
    }

    pub async fn create(&mut self, mailbox: &str) -> Result<()> {
        let mut parts = vec![Part::Text("CREATE ")];
        parts.extend(self.mailbox_parts(mailbox));
        self.run("CREATE", &parts).await.map(|_| ())
    }

    pub async fn delete(&mut self, mailbox: &str) -> Result<()> {
        let mut parts = vec![Part::Text("DELETE ")];
        parts.extend(self.mailbox_parts(mailbox));
        self.run("DELETE", &parts).await.map(|_| ())
    }

    pub async fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let mut parts = vec![Part::Text("RENAME ")];
        parts.extend(self.mailbox_parts(from));
        parts.push(Part::Text(" "));
        parts.extend(self.mailbox_parts(to));
        self.run("RENAME", &parts).await.map(|_| ())
    }

    pub async fn subscribe(&mut self, mailbox: &str) -> Result<()> {
        let mut parts = vec![Part::Text("SUBSCRIBE ")];
        parts.extend(self.mailbox_parts(mailbox));
        self.run("SUBSCRIBE", &parts).await.map(|_| ())
    }

    // ----- message commands ----------------------------------------------

    /// `UID FETCH <set> (<items>)`.
    pub async fn uid_fetch(&mut self, set: &str, items: &str) -> Result<Vec<FetchItem>> {
        let done = self.run_text(&format!("UID FETCH {set} ({items})")).await?;
        Ok(self.collect_fetch(done.untagged))
    }

    /// Flags, and what else `items` names of UID, FLAGS and X-GM-LABELS:
    /// `UID FETCH <set> (<items>)`. With `since` only of messages changed after
    /// that modification sequence, and with QRESYNC also which are gone:
    /// `(CHANGEDSINCE <since> [VANISHED])`.
    pub async fn uid_fetch_flags(
        &mut self,
        set: &str,
        items: &str,
        since: Option<u64>,
    ) -> Result<Changes> {
        let mut command = format!("UID FETCH {set} ({items})");
        if let Some(modseq) = since {
            let vanished = if self.is_enabled("QRESYNC") {
                " VANISHED"
            } else {
                ""
            };
            command.push_str(&format!(" (CHANGEDSINCE {modseq}{vanished})"));
        }
        let mut told = Gathering::default();
        let done = self
            .run_each("UID", &[Part::Text(&command)], |untagged, size| {
                told.take(untagged, size)
            })
            .await?;
        let _ = self.stash(done.untagged, |_| false);
        Ok(told.done())
    }

    fn collect_fetch(&mut self, untagged: Vec<Untagged>) -> Vec<FetchItem> {
        let kept = self.stash(untagged, |u| matches!(u, Untagged::Fetch(_)));
        merge_fetches(kept.into_iter().filter_map(|u| match u {
            Untagged::Fetch(f) => Some(*f),
            _ => None,
        }))
    }

    /// `UID SEARCH <criteria>`.
    pub async fn uid_search(&mut self, criteria: &str) -> Result<Vec<u32>> {
        let charset = if criteria.is_ascii() {
            ""
        } else {
            "CHARSET UTF-8 "
        };
        let done = self
            .run_text(&format!("UID SEARCH {charset}{criteria}"))
            .await?;
        Ok(self.found(done))
    }

    /// The UIDs of all messages in the selected folder, in no order. A server
    /// with a limit per command names the newest: then those before them are
    /// asked for.
    pub async fn uid_search_all(&mut self) -> Result<Vec<u32>> {
        let mut all = self.uid_search("ALL").await?;
        let Some(limit) = self.message_limit() else {
            return Ok(all);
        };
        let mut last = all.len();
        let mut lowest = all.iter().copied().min().unwrap_or(1);
        while last >= limit && lowest > 1 {
            let mut older = self.uid_search(&format!("UID 1:{}", lowest - 1)).await?;
            older.retain(|uid| *uid < lowest);
            last = older.len();
            lowest = older.iter().copied().min().unwrap_or(1);
            all.extend(older);
        }
        Ok(all)
    }

    fn found(&mut self, done: Done) -> Vec<u32> {
        let mut out = Vec::new();
        for u in self.stash(done.untagged, |u| matches!(u, Untagged::Search(_))) {
            match u {
                // Mostly the only one, and it can name every message.
                Untagged::Search(uids) if out.is_empty() => out = uids,
                Untagged::Search(uids) => out.extend(uids),
                _ => {}
            }
        }
        out
    }

    /// Gmail's server-side search (`X-GM-RAW`), using Gmail search syntax.
    pub async fn gmail_search(&mut self, query: &str) -> Result<Vec<u32>> {
        let mut parts = vec![Part::Text("UID SEARCH ")];
        if !query.is_ascii() {
            parts.push(Part::Text("CHARSET UTF-8 "));
        }
        parts.push(Part::Text("X-GM-RAW "));
        let quoted = quote(query);
        match &quoted {
            Some(q) => parts.push(Part::Text(q)),
            None => parts.push(Part::Literal(query.as_bytes())),
        }
        let done = self.run("SEARCH", &parts).await?;
        Ok(self.found(done))
    }

    /// `UID STORE <set> <op> (<flags>)`, e.g. op = `+FLAGS.SILENT`.
    pub async fn uid_store(&mut self, uids: &[u32], op: &str, flags: &[&str]) -> Result<()> {
        let change = format!("{op} ({})", flags.join(" "));
        self.store(uids, &change).await
    }

    async fn store(&mut self, uids: &[u32], change: &str) -> Result<()> {
        for set in self.sets(uids) {
            let command = format!("UID STORE {set} {change}");
            let done = self
                .run_each("UID", &[Part::Text(&command)], |untagged, _| {
                    // With CONDSTORE servers tell of every message, `.SILENT`
                    // or not. What was stored is known here.
                    Some(untagged).filter(|u| !matches!(u, Untagged::Fetch(_)))
                })
                .await?;
            let _ = self.stash(done.untagged, |_| false);
        }
        Ok(())
    }

    /// Adds or removes Gmail labels (`X-GM-LABELS`).
    pub async fn gmail_store_labels(
        &mut self,
        uids: &[u32],
        add: bool,
        labels: &[&str],
    ) -> Result<()> {
        if labels.is_empty() {
            return Ok(());
        }
        let list: Vec<String> = labels
            .iter()
            .filter_map(|l| {
                if l.starts_with('\\') {
                    Some(l.to_string())
                } else if self.is_enabled("UTF8=ACCEPT") {
                    // Only a literal can hold these, and there is no room for one in this list.
                    (!l.contains(['\r', '\n', '\0'])).then(|| in_quotes(l))
                } else {
                    quote(&utf7::encode(l))
                }
            })
            .collect();
        if list.is_empty() {
            return Ok(());
        }
        let op = if add {
            "+X-GM-LABELS.SILENT"
        } else {
            "-X-GM-LABELS.SILENT"
        };
        self.store(uids, &format!("{op} ({})", list.join(" ")))
            .await
    }

    /// Copies messages; returns `(source, dest)` UID pairs when the server reports COPYUID.
    pub async fn uid_copy(&mut self, uids: &[u32], dest: &str) -> Result<Vec<(u32, u32)>> {
        self.copy_or_move("COPY", uids, dest).await
    }

    async fn copy_or_move(
        &mut self,
        verb: &str,
        uids: &[u32],
        dest: &str,
    ) -> Result<Vec<(u32, u32)>> {
        let mut pairs = Vec::new();
        for set in self.sets(uids) {
            let mut parts = vec![Part::Owned(format!("UID {verb} {set} "))];
            parts.extend(self.mailbox_parts(dest));
            let done = self.run(verb, &parts).await?;
            pairs.extend(Self::copyuid_pairs(&done, uids.len().min(PER_COMMAND)));
            let _ = self.stash(done.untagged, |_| false);
        }
        Ok(pairs)
    }

    /// The pairs the server reports for the `copied` messages.
    fn copyuid_pairs(done: &Done, copied: usize) -> Vec<(u32, u32)> {
        let count = |set: &[RangeInclusive<u32>]| -> u64 {
            let len = |r: &RangeInclusive<u32>| {
                (u64::from(*r.end()) + 1).saturating_sub(u64::from(*r.start()))
            };
            set.iter().map(len).sum()
        };
        let mut codes: Vec<&Code> = done.code.iter().collect();
        for u in &done.untagged {
            if let Untagged::Status { code: Some(c), .. } = u {
                codes.push(c);
            }
        }
        for c in codes {
            if let Code::CopyUid { source, dest, .. } = c
                && count(source) == count(dest)
            {
                let source = source.iter().cloned().flatten();
                let dest = dest.iter().cloned().flatten();
                return source.zip(dest).take(copied).collect();
            }
        }
        Vec::new()
    }

    /// Moves messages (`UID MOVE`, or COPY + delete + expunge fallback).
    pub async fn uid_move(&mut self, uids: &[u32], dest: &str) -> Result<Vec<(u32, u32)>> {
        if self.has_cap("MOVE") {
            return self.copy_or_move("MOVE", uids, dest).await;
        }
        let mut pairs = Vec::new();
        for some in uids.chunks(PER_COMMAND) {
            pairs.extend(self.uid_copy(some, dest).await?);
            self.uid_delete(some).await?;
        }
        Ok(pairs)
    }

    /// Deletes messages for good: marks them `\Deleted` and expunges them.
    pub async fn uid_delete(&mut self, uids: &[u32]) -> Result<()> {
        for some in uids.chunks(PER_COMMAND) {
            self.uid_store(some, "+FLAGS.SILENT", &["\\Deleted"])
                .await?;
            self.uid_expunge(some).await?;
        }
        Ok(())
    }

    /// Permanently removes messages marked `\Deleted` (only the given UIDs when
    /// UIDPLUS is available, else all of them).
    pub async fn uid_expunge(&mut self, uids: &[u32]) -> Result<()> {
        let commands = if self.has_cap("UIDPLUS") {
            let named = |set| format!("UID EXPUNGE {set}");
            self.sets(uids).into_iter().map(named).collect()
        } else {
            vec!["EXPUNGE".to_string()]
        };
        for command in commands {
            let done = self.run_text(&command).await?;
            let _ = self.stash(done.untagged, |_| false);
        }
        Ok(())
    }

    /// Appends a message; returns `(uid_validity, uid)` when APPENDUID is reported.
    pub async fn append(
        &mut self,
        mailbox: &str,
        flags: &[&str],
        date: Option<chrono::DateTime<chrono::FixedOffset>>,
        message: &[u8],
    ) -> Result<Option<(u32, u32)>> {
        let mut parts = vec![Part::Text("APPEND ")];
        parts.extend(self.mailbox_parts(mailbox));
        let mut meta = String::new();
        if !flags.is_empty() {
            meta.push_str(&format!(" ({})", flags.join(" ")));
        }
        if let Some(d) = date {
            meta.push_str(&format!(" \"{}\"", d.format("%d-%b-%Y %H:%M:%S %z")));
        }
        meta.push(' ');
        parts.push(Part::Owned(meta));
        parts.push(Part::Literal(message));
        let done = self.run("APPEND", &parts).await?;
        if let Some(Code::AppendUid { uid_validity, uids }) = &done.code
            && let Some(uids) = uids.first()
        {
            return Ok(Some((*uid_validity, *uids.start())));
        }
        Ok(None)
    }

    /// Waits for server push notifications with `IDLE`.
    ///
    /// Returns when the server reports changes, when `max` elapses (servers drop
    /// idle connections after ~30 minutes, so keep this below that), or when
    /// `interrupt` completes.
    pub async fn idle<F: Future<Output = ()>>(
        &mut self,
        max: Duration,
        interrupt: F,
    ) -> Result<(IdleEnd, Vec<Untagged>)> {
        if !self.has_cap("IDLE") {
            return Err(Error::Unsupported("IDLE"));
        }
        // It waits like this for most of its life.
        self.rest();
        self.limit = at_most(MAX_LINES);
        let tag = self.begin()?;
        self.write(format!("{tag} IDLE\r\n").as_bytes()).await?;
        let mut untagged = Vec::new();
        loop {
            match self.read_resp().await? {
                Resp::Continue { .. } => break,
                Resp::Tagged {
                    tag: t,
                    status,
                    text,
                    ..
                } if t == tag => return Err(Self::status_error("IDLE", status, text)),
                Resp::Untagged(u) => untagged.push(u),
                Resp::Tagged { .. } => {}
            }
        }

        let saved_timeout = self.io_timeout;
        // While idling, reads may legitimately block for a long time.
        self.io_timeout = max + Duration::from_secs(60);
        tokio::pin!(interrupt);
        let deadline = tokio::time::sleep(max);
        tokio::pin!(deadline);
        let end = loop {
            tokio::select! {
                resp = self.read_resp() => {
                    match resp {
                        // Why may come after it, as in the answer to a command.
                        Ok(Resp::Untagged(Untagged::Status { status: Status::Bye, text, .. })) => {
                            self.bye = Some(text);
                            deadline.as_mut().reset(tokio::time::Instant::now() + LAST_WORDS);
                        }
                        Ok(Resp::Tagged { tag: t, status: status @ (Status::No | Status::Bad), text, .. })
                            if t == tag =>
                        {
                            self.io_timeout = saved_timeout;
                            return Err(Self::status_error("IDLE", status, text));
                        }
                        Ok(Resp::Untagged(u)) => {
                            let interesting = matches!(
                                u,
                                Untagged::Exists(_)
                                    | Untagged::Expunge(_)
                                    | Untagged::Vanished { .. }
                                    | Untagged::Fetch(_)
                            );
                            untagged.push(u);
                            if interesting {
                                break IdleEnd::Changed;
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            self.io_timeout = saved_timeout;
                            return Err(e);
                        }
                    }
                }
                _ = &mut deadline => match self.bye.take() {
                    Some(text) => {
                        self.io_timeout = saved_timeout;
                        return Err(Error::Bye(text));
                    }
                    None => break IdleEnd::Timeout,
                },
                _ = &mut interrupt => break IdleEnd::Interrupted,
            }
        };
        self.io_timeout = saved_timeout;
        self.write(b"DONE\r\n").await?;
        let done = self
            .finish(&tag, "IDLE", Vec::new(), |untagged, _| Some(untagged))
            .await?;
        untagged.extend(done.untagged);
        Ok((end, untagged))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_detection() {
        assert_eq!(literal_len(b"* 1 FETCH (BODY[] {123}"), Some(123));
        assert_eq!(literal_len(b"A1 APPEND x {5+}"), Some(5));
        assert_eq!(literal_len(b"* OK done"), None);
        assert_eq!(literal_len(b"* 1 FETCH (X {})"), None);
        assert_eq!(literal_len(b"{abc}"), None);
    }

    #[test]
    fn answers_the_parser_panics_on() {
        let odd = parse("* OK [UIDVALIDITY 1]é\r\n".as_bytes());
        assert!(matches!(
            odd,
            Resp::Untagged(Untagged::Status {
                status: Status::Ok,
                ..
            })
        ));
        let odd = parse(b"* METADATA \"\" (/shared/comment \"\xff\")\r\n");
        assert!(matches!(odd, Resp::Untagged(Untagged::Other)));
        let good = parse(b"* 3 EXISTS\r\n");
        assert!(matches!(good, Resp::Untagged(Untagged::Exists(3))));
    }

    #[test]
    fn nesting_leaves_out_quotes_and_literals() {
        assert_eq!(survey(b"* 1 EXISTS\r\n"), (0, 2));
        assert_eq!(survey(b"* 1 FETCH (FLAGS (a b) X ((c) (d)))\r\n"), (3, 13));
        assert_eq!(survey(b"* VANISHED (EARLIER) 1,3:4,5\r\n"), (1, 6));
        let depth = |frame: &[u8]| survey(frame).0;
        assert_eq!(depth(b"* 1 FETCH (X \"( (((\" Y \"\\\"( (\")\r\n"), 1);
        assert_eq!(depth(b"* 1 FETCH (X \"\\\\\" Y ((a)))\r\n"), 3);
        // Closed in a quote is not closed.
        assert_eq!(depth(b"* 1 FETCH (\")\" (\")\" (\")\"\r\n"), 3);
        assert_eq!(depth(b"* 1 FETCH (X {5}\r\n((((( Y (Z))\r\n"), 2);
        assert_eq!(depth(b"* 1 FETCH (X {99999}\r\n((((("), 1);
    }

    #[test]
    fn a_message_is_told_from_other_answers() {
        assert!(is_fetch(b"* 1 FETCH (UID 1)\r\n"));
        assert!(is_fetch(b"* 1 fetch (UID 1)\r\n"));
        assert!(!is_fetch(b"* SEARCH 1 2 3\r\n"));
        assert!(!is_fetch(b"* OK\r\n"));
    }

    #[test]
    fn the_text_of_a_message_is_no_words() {
        let text = "a (b, c) :( \"";
        for before in [
            "UID 5 BODY[]",
            "INTERNALDATE \"25-Dec-2026 21:00:00 +0300\" BODY[1.2]<0>",
            "BODY[HEADER.FIELDS (FROM TO)] {3}\r\n) ( BODY[TEXT]",
        ] {
            let empty = format!("* 1 FETCH ({before} {{0}}\r\n FLAGS (a))\r\n");
            let full = format!(
                "* 1 FETCH ({before} {{{}}}\r\n{text} FLAGS (a))\r\n",
                text.len()
            );
            assert_eq!(
                survey(full.as_bytes()),
                survey(empty.as_bytes()),
                "{before}"
            );
        }
    }

    /// `imap-proto` finds an attribute where others see a text.
    #[test]
    fn nothing_hides_from_the_survey() {
        let deep = format!("BODYSTRUCTURE {}", "(".repeat(1_000));
        let wide = format!("FLAGS ({})", "a ".repeat(1_000));
        for hidden in [&deep, &wide] {
            let len = hidden.len();
            for frame in [
                format!("X (\"a\\\") {hidden}\")"),
                format!("X \"\\a {hidden}\""),
                format!("X \"\0 {hidden}\""),
                format!("X ({{{}}}\r\n) {hidden})", len + 2),
                format!("X (BODY[] {{{}}}\r\n) {hidden})", len + 2),
                format!("X a{{{}}}\r\nb {hidden}", len + 2),
                format!("X ]{{{}}}\r\nb {hidden}", len + 2),
                format!("BODY[] {{{}+}}\r\nb {hidden}", len + 2),
                format!("X (\")\" BODY[] {{{}}}\r\nb {hidden}", len + 2),
                format!("X {{9}}\r\nX {{9999}}\r\nb {hidden}"),
            ] {
                let (nesting, words) = survey(format!("* 1 FETCH ({frame})\r\n").as_bytes());
                assert!(nesting > 1_000 || words > 1_000, "{:?}", &frame[..30]);
            }
        }
        // As deep as the structure is, not deeper.
        let frame = "* 1 FETCH (X (\"a)\") BODYSTRUCTURE ((\"TEXT\") \"MIXED\"))\r\n";
        assert_eq!(survey(frame.as_bytes()).0, 3);
    }

    fn told(responses: &[&str]) -> Changes {
        let mut told = Gathering::default();
        for response in responses {
            let line = format!("* {response}\r\n");
            let (_, parsed) = Response::parse(line.as_bytes()).unwrap();
            let Resp::Untagged(untagged) = convert(parsed) else {
                panic!("{response}")
            };
            assert!(told.take(untagged, &mut 0).is_none(), "{response}");
        }
        told.done()
    }

    #[test]
    fn a_set_of_flags_is_held_once() {
        let changes = told(&[
            r"3 FETCH (UID 30 FLAGS (\Seen))",
            r"1 FETCH (UID 10 FLAGS () MODSEQ (7))",
            r"VANISHED (EARLIER) 1:9,4000000000:4294967295",
            r"2 FETCH (UID 20 FLAGS (\Seen))",
            // One message in two responses, and one told of again.
            r"4 FETCH (FLAGS (\Flagged))",
            r"4 FETCH (UID 40)",
            r"3 FETCH (UID 30 FLAGS (\Flagged))",
            // Nobody knows which.
            r"5 FETCH (FLAGS (\Seen))",
            r"6 FETCH (UID 60 MODSEQ (8))",
        ]);
        let flags: Vec<(u32, String)> = changes
            .messages
            .iter()
            .map(|(uid, set)| (*uid, changes.sets[*set as usize].flags.join(" ")))
            .collect();
        let expected = [
            (10, ""),
            (20, "\\Seen"),
            (30, "\\Flagged"),
            (40, "\\Flagged"),
        ];
        assert_eq!(flags, expected.map(|(uid, f)| (uid, f.to_string())));
        assert_eq!(changes.sets.len(), 3);
        assert_eq!(changes.vanished, [1..=9, 4_000_000_000..=u32::MAX]);

        let changes = told(&[
            r#"1 FETCH (UID 1 FLAGS () X-GM-LABELS (\Inbox "a b"))"#,
            r#"2 FETCH (UID 2 FLAGS () X-GM-LABELS (\Inbox "a b"))"#,
            r"3 FETCH (UID 3 FLAGS () X-GM-LABELS ())",
        ]);
        assert_eq!(changes.messages, [(1, 0), (2, 0), (3, 1)]);
        let labels = |n: usize| changes.sets[n].labels.clone().unwrap();
        assert_eq!(labels(0), ["\\Inbox", "a b"]);
        assert!(labels(1).is_empty());
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("INBOX").as_deref(), Some("\"INBOX\""));
        assert_eq!(quote("a\"b\\c").as_deref(), Some("\"a\\\"b\\\\c\""));
        assert_eq!(quote("Öğe"), None);
        assert_eq!(quote("a\r\nb"), None);
    }

    #[test]
    fn fallback() {
        match fallback_parse(b"E7 NO [WEIRD stuff] nope\r\n") {
            Resp::Tagged { tag, status, .. } => {
                assert_eq!(tag, "E7");
                assert_eq!(status, Status::No);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            fallback_parse(b"+ idling\r\n"),
            Resp::Continue { .. }
        ));
    }
}
