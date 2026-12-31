//! The sync against an IMAP server that keeps its messages as numbers and
//! breaks off when it is told to.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use parking_lot::Mutex;

use super::*;
use crate::engine::{EventSink, Paths};

const PLAIN: &str = "IMAP4rev1 LITERAL+ UIDPLUS MOVE";
const CONDSTORE: &str = "IMAP4rev1 LITERAL+ UIDPLUS MOVE CONDSTORE";
const QRESYNC: &str = "IMAP4rev1 LITERAL+ UIDPLUS MOVE ENABLE CONDSTORE QRESYNC";
const IDLE: &str = "IMAP4rev1 LITERAL+ UIDPLUS MOVE IDLE";
/// Yahoo says how far a folder is, but not what changed, and deals with a
/// thousand messages per command.
const YAHOO: &str = "IMAP4rev1 LITERAL+ UIDPLUS MOVE IDLE ENABLE UIDONLY PARTIAL MESSAGELIMIT=1000";
/// What matters of Gmail, which has every message once, in All Mail.
const GMAIL: &str =
    "IMAP4rev1 UNSELECT IDLE ID X-GM-EXT-1 UIDPLUS ENABLE MOVE CONDSTORE UTF8=ACCEPT SPECIAL-USE";
/// A label of its owner, as Gmail writes it.
const PAYMENTS: &str = r#""&ANY-demeler \"2026\"""#;

/// The folders of a Turkish Gmail account, as Gmail names them.
const GMAIL_FOLDERS: &str = r#"* LIST (\HasNoChildren) "/" "INBOX"
* LIST (\HasChildren \Noselect) "/" "[Gmail]"
* LIST (\HasNoChildren \Junk) "/" "[Gmail]/Spam"
* LIST (\Drafts \HasNoChildren) "/" "[Gmail]/Taslaklar"
* LIST (\All \HasNoChildren) "/" "[Gmail]/T&APw-m Postalar"
* LIST (\Flagged \HasNoChildren) "/" "[Gmail]/Y&ATE-ld&ATE-zl&ATE-"
* LIST (\HasNoChildren \Trash) "/" "[Gmail]/&AMcA9g-p kutusu"
* LIST (\HasNoChildren \Important) "/" "[Gmail]/&ANY-nemli"
* LIST (\HasNoChildren \Sent) "/" "[Gmail]/G&APY-nderilmi&AV8- Postalar"
* LIST (\HasNoChildren) "/" "&ANY-demeler \"2026\""
"#;

#[test]
fn localized_roles() {
    assert_eq!(role_by_name("INBOX"), Some(FolderRole::Inbox));
    assert_eq!(role_by_name("Gönderilmiş Öğeler"), Some(FolderRole::Sent));
    assert_eq!(role_by_name("INBOX.Sent Items"), Some(FolderRole::Sent));
    assert_eq!(role_by_name("Papierkorb"), Some(FolderRole::Trash));
    assert_eq!(role_by_name("Projects"), None);
}

/// A message as the server has it: each is a conversation of its own.
struct Mail {
    uid: u32,
    flags: &'static str,
    modseq: u64,
}

/// The server's inbox.
#[derive(Default)]
struct Mailbox {
    mail: Vec<Mail>,
    last_uid: u32,
    modseq: u64,
    /// Removed messages, and when.
    gone: Vec<(u32, u64)>,
    /// How many more requests for headers are answered before the connection
    /// breaks.
    patience: Option<usize>,
    /// Messages whose text is far larger than the server says.
    monsters: Vec<u32>,
    /// Messages with this much more in their headers, in megabytes.
    heavy: BTreeMap<u32, usize>,
    /// Messages that answer another.
    replies: BTreeMap<u32, u32>,
    /// Messages that are only just arriving: it names them, and tells nothing
    /// of them when it is asked for so many more times.
    arriving: BTreeMap<u32, usize>,
    /// The message that comes with a file.
    file: Option<u32>,
    /// Gmail: the labels of messages, as it writes them. The others are in the
    /// inbox.
    labels: BTreeMap<u32, Vec<String>>,
    /// Gmail: its owner hides All Mail from other apps.
    hidden: bool,
    /// By so much the numbers in this folder differ from Gmail's own.
    shift: u32,
    /// Folders made by other apps.
    created: Vec<String>,
    /// A folder that nobody may open.
    locked: Option<&'static str>,
    /// Every message somebody puts there is too large for it.
    small: bool,
    /// It does not say what changed, whatever it offers.
    silent: bool,
    /// How many more sign-ins it takes before it wants a break.
    lets_in: Option<usize>,
    /// How many of the next requests for messages are too much for it.
    hurried: usize,
    /// Connections up to this one were closed meanwhile.
    closed: usize,
    /// It says goodbye to who says nothing for this long.
    listens: Option<Duration>,
    /// It says goodbye to everybody after this long, once they have nothing
    /// more to ask.
    lets_stay: Option<Duration>,
    /// Why it does, to who waits for mail.
    because: Option<&'static str>,
    connections: usize,
    /// When each connection was made.
    came: Vec<Instant>,
    /// Every command, without its tag.
    asked: Vec<String>,
}

impl Mailbox {
    /// What Gmail adds to the flags of a message.
    fn labels(&self, caps: &str, uid: u32) -> String {
        if caps != GMAIL {
            return String::new();
        }
        let id = uid - self.shift;
        let labels = self.labels_of(id).join(" ");
        format!(" X-GM-LABELS ({labels}) X-GM-MSGID {id} X-GM-THRID {id}")
    }

    /// What it says when it does not do what it is asked for.
    fn refuses(&mut self, command: &str, caps: &str) -> Option<&'static str> {
        let signs_in = command.starts_with("LOGIN");
        if signs_in && let Some(left) = &mut self.lets_in {
            match left.checked_sub(1) {
                Some(fewer) => *left = fewer,
                None => return Some("[LIMIT] AUTHENTICATE Rate limit hit."),
            }
        }
        if command.starts_with("UID FETCH") && self.hurried > 0 {
            self.hurried -= 1;
            return Some("[LIMIT] UID FETCH Rate limit hit.");
        }
        if command.starts_with("APPEND") && self.small {
            return Some("[TOOBIG] Message size exceeds allowed limit");
        }
        let changes = command.contains("CHANGEDSINCE");
        (changes && (self.silent || caps == YAHOO))
            .then_some("[CANNOT] UID FETCH Command is not supported on this IMAP server")
    }

    fn labels_of(&self, id: u32) -> Vec<String> {
        let inbox = || vec![r#""\\Inbox""#.to_string()];
        self.labels.get(&id).cloned().unwrap_or_else(inbox)
    }

    /// Changes the labels of a message at Gmail.
    fn relabel(&mut self, id: u32, remove: &str, add: &str) {
        let mut labels = self.labels_of(id);
        labels.retain(|l| l != remove);
        if !add.is_empty() {
            labels.push(add.to_string());
        }
        self.labels.insert(id, labels);
        self.modseq += 1;
        let modseq = self.modseq;
        for m in self.mail.iter_mut().filter(|m| m.uid == id) {
            m.modseq = modseq;
        }
    }

    /// A folder of a Gmail account that hides All Mail: the messages with that
    /// label, by numbers of its own.
    fn folder(&self, name: &str) -> Mailbox {
        let (label, shift) = as_label(name);
        let mail = self.mail.iter().filter(|m| {
            let labels = self.labels_of(m.uid);
            labels.contains(&label)
        });
        Mailbox {
            mail: mail
                .map(|m| Mail {
                    uid: m.uid + shift,
                    ..*m
                })
                .collect(),
            last_uid: self.last_uid + shift,
            modseq: self.modseq,
            labels: self.labels.clone(),
            shift,
            ..Mailbox::default()
        }
    }
}

/// How Gmail writes the label that a folder is, and where its numbers begin.
fn as_label(folder: &str) -> (String, u32) {
    match folder {
        r#""INBOX""# => (r#""\\Inbox""#.into(), 1000),
        PAYMENTS => (PAYMENTS.into(), 2000),
        name if name.contains("nderilmi") => (r#""\\Sent""#.into(), 3000),
        name => (name.into(), 4000),
    }
}

struct Server {
    port: u16,
    caps: &'static str,
    inbox: Arc<Mutex<Mailbox>>,
}

impl Server {
    fn start(caps: &'static str) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let inbox = Arc::new(Mutex::new(Mailbox {
            modseq: 1,
            ..Mailbox::default()
        }));
        let shared = inbox.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (stream, inbox) = (stream.unwrap(), shared.clone());
                std::thread::spawn(move || serve(stream, caps, &inbox));
            }
        });
        Server { port, caps, inbox }
    }

    /// New mail arrives.
    fn receive(&self, count: u32, flags: &'static str) {
        let mut inbox = self.inbox.lock();
        inbox.modseq += 1;
        for _ in 0..count {
            inbox.last_uid += 1;
            let (uid, modseq) = (inbox.last_uid, inbox.modseq);
            inbox.mail.push(Mail { uid, flags, modseq });
        }
    }

    /// Another app changes the flags of a message.
    fn mark(&self, uid: u32, flags: &'static str) {
        let mut inbox = self.inbox.lock();
        inbox.modseq += 1;
        let modseq = inbox.modseq;
        let at = inbox.mail.binary_search_by_key(&uid, |m| m.uid).unwrap();
        inbox.mail[at] = Mail { uid, flags, modseq };
    }

    /// Another app deletes a message.
    fn remove(&self, uid: u32) {
        self.remove_all(uid..=uid);
    }

    fn remove_all(&self, uids: RangeInclusive<u32>) {
        let mut inbox = self.inbox.lock();
        inbox.modseq += 1;
        let modseq = inbox.modseq;
        inbox.mail.retain(|m| !uids.contains(&m.uid));
        inbox.gone.extend(uids.map(|uid| (uid, modseq)));
    }

    /// The labels of messages at Gmail.
    fn labels<const N: usize>(&self, labels: [(u32, Vec<&str>); N]) {
        let labels = labels.map(|(id, labels)| {
            let labels = labels.into_iter().map(str::to_string).collect();
            (id, labels)
        });
        self.inbox.lock().labels = labels.into();
    }

    /// How many commands started like this since the last time.
    fn asked(&self, what: &str) -> usize {
        let asked = std::mem::take(&mut self.inbox.lock().asked);
        asked.iter().filter(|c| c.starts_with(what)).count()
    }

    fn breaks_after(&self, headers: usize) {
        self.inbox.lock().patience = Some(headers);
    }
}

/// Answers one connection until it ends, or until patience does.
fn serve(stream: TcpStream, caps: &str, inbox: &Mutex<Mailbox>) -> std::io::Result<()> {
    let mut out = BufWriter::new(stream.try_clone()?);
    let (began, patience) = (Instant::now(), stream.try_clone()?);
    let this = {
        let mut inbox = inbox.lock();
        inbox.connections += 1;
        inbox.came.push(began);
        inbox.connections
    };
    write!(out, "* OK [CAPABILITY {caps}] ready\r\n")?;
    out.flush()?;
    let mut idles = None;
    // The last message it knows: none that came after it opened the inbox.
    let mut knows = 0;
    // Gmail: another folder than All Mail is open.
    let mut elsewhere = None;
    let mut lines = BufReader::new(stream).lines();
    loop {
        {
            let inbox = inbox.lock();
            let left = |stay: Duration| stay.saturating_sub(began.elapsed());
            let left = inbox
                .lets_stay
                .filter(|_| idles.is_some())
                .map(|stay| left(stay).max(Duration::from_millis(1)));
            patience.set_read_timeout(inbox.listens.into_iter().chain(left).min())?;
        }
        let Some(line) = lines.next() else { break };
        let line = match line {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                write!(out, "* BYE IMAP4rev1 Server logging out\r\n")?;
                if let (Some(tag), Some(why)) = (&idles, inbox.lock().because) {
                    write!(out, "{tag} NO {why}\r\n")?;
                }
                return out.flush();
            }
            line => line?,
        };
        if let Some(tag) = idles.take() {
            assert_eq!(line, "DONE");
            write!(out, "{tag} OK done\r\n")?;
            out.flush()?;
            continue;
        }
        let (tag, command) = line.split_once(' ').unwrap();
        if this <= inbox.lock().closed {
            return Ok(());
        }
        inbox.lock().asked.push(command.to_string());
        // A message comes along with the command. Nobody reads it.
        if let Some((_, size)) = command.strip_suffix('}').and_then(|c| c.rsplit_once('{')) {
            if !size.ends_with('+') {
                write!(out, "+ go on\r\n")?;
                out.flush()?;
            }
            let mut left: usize = size.trim_end_matches('+').parse().unwrap();
            for text in lines.by_ref() {
                let len = text?.len() + 2;
                if len > left {
                    break;
                }
                left -= len;
            }
        }
        if command == "IDLE" {
            write!(out, "+ idling\r\n")?;
            out.flush()?;
            idles = Some(tag.to_string());
            continue;
        }
        let mut inbox = inbox.lock();
        if let Some(name) = command.strip_prefix("SELECT ") {
            knows = inbox.last_uid;
            let another = caps == GMAIL && !name.contains("m Postalar");
            elsewhere = another.then(|| name.split(" (").next().unwrap().to_string());
            if inbox.locked.is_some_and(|locked| name.contains(locked)) {
                write!(out, "{tag} NO not this one\r\n")?;
                out.flush()?;
                continue;
            }
        }
        if let Some(why) = inbox.refuses(command, caps) {
            write!(out, "{tag} NO {why}\r\n")?;
            out.flush()?;
            continue;
        }
        let mut other = match &elsewhere {
            Some(name) if inbox.hidden => inbox.folder(name),
            _ => Mailbox::default(),
        };
        if caps == GMAIL {
            relabeled(command, elsewhere.as_deref(), &other, &mut inbox);
        }
        let open = if elsewhere.is_some() {
            other.hidden = inbox.hidden;
            other.created = inbox.created.clone();
            &mut other
        } else {
            &mut *inbox
        };
        if !answer(&mut out, command, caps, open, knows)? {
            return Ok(());
        }
        drop(inbox);
        write!(out, "{tag} OK done\r\n")?;
        out.flush()?;
    }
    Ok(())
}

/// What a command changes in the labels of a Gmail account, given while
/// `folder` was open.
fn relabeled(command: &str, folder: Option<&str>, open: &Mailbox, all: &mut Mailbox) {
    let ids = |rest: &str, mail: &Mailbox| -> Vec<u32> {
        let named = named(rest, mail);
        let uids = mail.mail.iter().map(|m| m.uid).filter(|uid| named(*uid));
        uids.map(|uid| uid - mail.shift).collect()
    };
    if let Some(name) = command.strip_prefix("CREATE ") {
        all.created.push(name.to_string());
    } else if let Some(rest) = command.strip_prefix("UID EXPUNGE ")
        && folder.is_some()
    {
        let gone = ids(rest, open);
        all.mail.retain(|m| !gone.contains(&m.uid));
    } else if let (Some(rest), Some(folder)) = (command.strip_prefix("UID MOVE "), folder) {
        let (_, dest) = rest.split_once(' ').unwrap();
        for id in ids(rest, open) {
            all.relabel(id, &as_label(folder).0, &as_label(dest).0);
        }
    } else if let Some(rest) = command.strip_prefix("UID STORE ")
        && let Some((_, label)) = rest.split_once("X-GM-LABELS.SILENT (")
    {
        let label = match label.strip_suffix(')').unwrap() {
            own if own.starts_with('\\') => format!("\"\\{own}\""),
            label => label.to_string(),
        };
        let removes = rest.contains(" -X-GM-LABELS");
        let from = if folder.is_some() { open } else { &*all };
        for id in ids(rest, from) {
            let (remove, add) = if removes {
                (label.as_str(), "")
            } else {
                ("", label.as_str())
            };
            all.relabel(id, remove, add);
        }
    }
}

/// The number after `name` in a command.
fn number(command: &str, name: &str) -> Option<u64> {
    let digits = command.split_once(name)?.1;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse().ok()
}

/// Which messages a command is about: it starts with their numbers.
fn named(command: &str, inbox: &Mailbox) -> impl Fn(u32) -> bool + use<> {
    let last = inbox.mail.last().map_or(0, |m| m.uid);
    let at = |n: &str| n.parse().unwrap_or(last);
    let ranges: Vec<(u32, u32)> = command
        .split(' ')
        .next()
        .unwrap()
        .split(',')
        .map(|r| {
            let (a, b) = r.split_once(':').unwrap_or((r, r));
            (at(a).min(at(b)), at(a).max(at(b)))
        })
        .collect();
    move |uid| ranges.iter().any(|(a, b)| (*a..=*b).contains(&uid))
}

fn answer(
    out: &mut impl Write,
    command: &str,
    caps: &str,
    inbox: &mut Mailbox,
    knows: u32,
) -> std::io::Result<bool> {
    // The newest, if it does not deal with all of them at once.
    let limit = number(caps, "MESSAGELIMIT=").map_or(usize::MAX, |n| n as usize);
    let first = |inbox: &Mailbox, uids: &dyn Fn(u32) -> bool| {
        let named = inbox.mail.iter().rev().filter(|m| uids(m.uid));
        named.take(limit).last().map_or(0, |m| m.uid)
    };
    let flags = |out: &mut dyn Write, inbox: &Mailbox, since: u64, uids: &dyn Fn(u32) -> bool| {
        let first = first(inbox, uids);
        for (i, m) in inbox.mail.iter().enumerate() {
            if m.modseq > since && m.uid >= first && uids(m.uid) {
                let (uid, flags, labels) = (m.uid, m.flags, inbox.labels(caps, m.uid));
                write!(
                    out,
                    "* {} FETCH (UID {uid} FLAGS ({flags}){labels})\r\n",
                    i + 1
                )?;
            }
        }
        std::io::Result::Ok(())
    };
    if command.starts_with("CAPABILITY") {
        write!(out, "* CAPABILITY {caps}\r\n")?;
    } else if command.starts_with("ENABLE") {
        write!(out, "* ENABLED QRESYNC\r\n")?;
    } else if command.starts_with("LIST") && caps == GMAIL {
        let hidden = |folder: &&str| inbox.hidden && folder.contains(r"(\All ");
        for folder in GMAIL_FOLDERS.lines().filter(|f| !hidden(f)) {
            write!(out, "{folder}\r\n")?;
        }
        for name in &inbox.created {
            write!(out, "* LIST (\\HasNoChildren) \"/\" {name}\r\n")?;
        }
    } else if command.starts_with("STATUS") {
        let (name, count) = (command.split(' ').nth(1).unwrap(), inbox.mail.len());
        write!(out, "* STATUS {name} (MESSAGES {count})\r\n")?;
    } else if command.starts_with("LIST") {
        write!(
            out,
            "* LIST () \"/\" INBOX\r\n* LIST (\\Archive) \"/\" Archive\r\n"
        )?;
    } else if command.starts_with("SELECT") {
        let (exists, next) = (inbox.mail.len(), inbox.last_uid + 1);
        write!(
            out,
            "* {exists} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT {next}] ok\r\n"
        )?;
        if caps.contains("CONDSTORE") || caps == YAHOO {
            write!(out, "* OK [HIGHESTMODSEQ {}] ok\r\n", inbox.modseq)?;
        }
        if let Some(since) = number(command, "QRESYNC (7 ") {
            let gone = inbox.gone.iter().filter(|(_, at)| *at > since);
            let gone: Vec<u32> = gone.map(|(uid, _)| *uid).collect();
            if !gone.is_empty() {
                let gone = envelope_imap::uid_set_string(&gone);
                write!(out, "* VANISHED (EARLIER) {gone}\r\n")?;
            }
            flags(out, inbox, since, &|_| true)?;
        }
    } else if let Some(which) = command.strip_prefix("UID SEARCH ") {
        let id = number(which, "X-GM-MSGID ").map(|id| id as u32 + inbox.shift);
        let id = id.or_else(|| {
            let (_, id) = which.split_once("HEADER Message-ID \"<")?;
            id.split('@').next()?.parse().ok()
        });
        let all = named(which.strip_prefix("UID ").unwrap_or("1:*"), inbox);
        let named = |uid| id.map_or_else(|| all(uid), |id| uid == id);
        write!(out, "* SEARCH")?;
        let first = first(inbox, &named);
        for m in inbox.mail.iter().filter(|m| m.uid >= first && named(m.uid)) {
            write!(out, " {}", m.uid)?;
        }
        write!(out, "\r\n")?;
    } else if let Some(rest) = command
        .strip_prefix("UID EXPUNGE ")
        .or(command.strip_prefix("UID MOVE "))
    {
        let named = named(rest, inbox);
        inbox.modseq += 1;
        let (gone, left) = std::mem::take(&mut inbox.mail)
            .into_iter()
            .partition(|m| named(m.uid));
        inbox.mail = left;
        let gone: Vec<Mail> = gone;
        let at = inbox.modseq;
        inbox.gone.extend(gone.iter().map(|m| (m.uid, at)));
    } else if let Some(rest) = command.strip_prefix("UID FETCH ") {
        let named = named(rest, inbox);
        if rest.contains("BODY.PEEK[]") {
            let named = |m: &Mail| m.uid <= knows && named(m.uid);
            for (i, m) in inbox.mail.iter().enumerate().filter(|(_, m)| named(m)) {
                let (n, uid) = (i + 1, m.uid);
                if inbox.monsters.contains(&uid) {
                    write!(out, "* {n} FETCH (UID {uid} BODY[] {{70000000}}\r\n")?;
                    out.flush()?;
                    return Ok(false);
                }
                let id = uid - inbox.shift;
                let mut text = format!("Subject: Letter {id}\r\n\r\nDear reader {id}\r\n");
                if inbox.file == Some(id) {
                    text = format!(
                        "Subject: Letter {id}\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n\
                         --x\r\nContent-Type: text/plain\r\n\r\nDear reader {id}\r\n\
                         --x\r\nContent-Type: application/pdf; name=plan.pdf\r\n\
                         Content-Transfer-Encoding: base64\r\n\
                         Content-Disposition: attachment; filename=plan.pdf\r\n\r\n{}--x--\r\n",
                        sent_file()
                    );
                }
                let len = text.len();
                write!(
                    out,
                    "* {n} FETCH (UID {uid} BODY[] {{{len}}}\r\n{text})\r\n"
                )?;
            }
            return Ok(true);
        }
        if !rest.contains("HEADER.FIELDS") {
            flags(
                out,
                inbox,
                number(rest, "CHANGEDSINCE ").unwrap_or(0),
                &named,
            )?;
            return Ok(true);
        }
        match &mut inbox.patience {
            Some(0) => return Ok(false),
            Some(n) => *n -= 1,
            None => {}
        }
        let arriving = inbox.arriving.iter_mut().filter(|(uid, _)| named(**uid));
        let not_yet: Vec<u32> = arriving
            .filter_map(|(uid, times)| {
                *times = times.checked_sub(1)?;
                Some(*uid)
            })
            .collect();
        let told = |m: &Mail| named(m.uid) && !not_yet.contains(&m.uid);
        for (i, m) in inbox.mail.iter().enumerate().filter(|(_, m)| told(m)) {
            let (uid, flags, labels) = (m.uid, m.flags, inbox.labels(caps, m.uid));
            let much = "x".repeat(inbox.heavy.get(&uid).map_or(0, |mb| mb << 20));
            let id = uid - inbox.shift;
            let mut structure =
                r#"("TEXT" "PLAIN" ("CHARSET" "UTF-8") NIL NIL "7BIT" 500 9 NIL NIL NIL NIL)"#
                    .to_string();
            if inbox.file == Some(id) {
                structure = format!(
                    r#"({structure}("APPLICATION" "PDF" ("NAME" "plan.pdf") NIL NIL "BASE64" {} NIL ("ATTACHMENT" ("FILENAME" "plan.pdf")) NIL NIL) "MIXED" ("BOUNDARY" "x") NIL NIL NIL)"#,
                    sent_file().len()
                );
            }
            let (re, to) = match inbox.replies.get(&id) {
                Some(to) => ("Re: ", *to),
                None => ("", id),
            };
            let header = format!(
                "From: Sender {id} <{id}@example.org>\r\nTo: me@example.com\r\nSubject: {re}Letter {to}\r\n\
                 Date: Tue, 01 Dec 2026 10:00:00 +0000\r\nMessage-ID: <{id}@example.org>\r\n\
                 In-Reply-To: <{to}@example.org>\r\nList-Unsubscribe: {much}\r\n\r\n"
            );
            write!(
                out,
                "* {} FETCH (UID {uid} FLAGS ({flags}){labels} INTERNALDATE \"01-Dec-2026 10:00:00 +0000\" RFC822.SIZE 900 \
                 BODYSTRUCTURE {structure} \
                 BODY[HEADER.FIELDS (FROM)] {{{}}}\r\n{header})\r\n",
                i + 1,
                header.len()
            )?;
        }
    }
    Ok(true)
}

/// A file of 115 bytes, as it is sent: 76 characters and a line end for 57 of
/// them, twice, and one more.
fn sent_file() -> String {
    let line = "QUJD".repeat(19);
    format!("{line}\r\n{line}\r\nQQ==\r\n")
}

/// Keeps what the interface is told.
#[derive(Clone, Default)]
struct Told(Arc<Mutex<Vec<EngineEvent>>>);

impl EventSink for Told {
    fn emit(&self, event: EngineEvent) {
        self.0.lock().push(event);
    }
}

impl Told {
    /// The conversations told of since the last time.
    fn threads(&self) -> BTreeSet<i64> {
        let events = std::mem::take(&mut *self.0.lock());
        let threads = events.into_iter().filter_map(|e| match e {
            EngineEvent::MailChanged { thread_ids, .. } => Some(thread_ids),
            _ => None,
        });
        threads.flatten().collect()
    }

    /// The new mail told of since the last time: its subjects, and how it
    /// begins.
    fn new_mail(&self) -> Vec<(String, String)> {
        let events = std::mem::take(&mut *self.0.lock());
        let threads = events.into_iter().filter_map(|e| match e {
            EngineEvent::NewMail { threads, .. } => Some(threads),
            _ => None,
        });
        threads.flatten().map(|t| (t.subject, t.snippet)).collect()
    }
}

struct Person {
    engine: Engine,
    told: Told,
    dir: PathBuf,
    account: i64,
}

impl Drop for Person {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Person {
    fn new() -> Person {
        Person::with_room(None)
    }

    /// Somebody whose mailbox may only get so large.
    fn with_room(max_size: Option<u64>) -> Person {
        let dir = std::env::temp_dir().join(format!("envelope-imap-{}", uuid::Uuid::new_v4()));
        let told = Told::default();
        let mut options = Person::options(&dir);
        options.db.max_size = max_size;
        let engine = Engine::start_with(options, told.clone()).unwrap();
        let account = engine
            .db
            .write(|tx| {
                let id = mail::insert_account(
                    tx,
                    AccountKind::Imap,
                    "generic",
                    "me@example.com",
                    "Me",
                    "#000",
                    &AccountConfig::default(),
                )?;
                // Only the test connects.
                tx.execute("UPDATE accounts SET enabled = 0", [])?;
                Ok(id)
            })
            .unwrap();
        let key = crate::secrets::password_key(account);
        engine.secrets.preload(&key, "made up");
        Person {
            engine,
            told,
            dir,
            account,
        }
    }

    fn options(dir: &std::path::Path) -> crate::Options {
        let mut options = crate::Options::local(Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        });
        options.secrets = crate::SecretsKey::new([7; 32]);
        options
    }

    /// Starts Envelope again, and waits until it has compared the
    /// conversations with their messages.
    async fn restart(&mut self) {
        // One that is still busy would get in the way of the next.
        self.engine.close().await;
        let options = Person::options(&self.dir);
        self.engine = Engine::start_with(options, self.told.clone()).unwrap();
        self.compared().await;
    }

    async fn compared(&self) {
        let compared = |c: &rusqlite::Connection| misc::kv_get(c, crate::sync::COMPARED_KEY);
        while self.engine.db.read(compared).unwrap() != Some(true) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Lets Envelope connect by itself from now on.
    async fn goes_online(&self, server: &Server) {
        let at = ServerConfig {
            host: "127.0.0.1".into(),
            port: server.port,
            security: Security::None,
            username: "me".into(),
        };
        let config = AccountConfig {
            imap: Some(at),
            ..AccountConfig::default()
        };
        self.engine
            .secrets
            .set(&crate::secrets::password_key(self.account), "made up")
            .await
            .unwrap();
        self.engine
            .db
            .write(|tx| {
                tx.execute(
                    "UPDATE accounts SET enabled = 1, config = ? WHERE id = ?",
                    rusqlite::params![serde_json::to_string(&config)?, self.account],
                )?;
                Ok(())
            })
            .unwrap();
        self.engine.start_worker(self.account);
    }

    /// How often it was said that the mailbox is full.
    fn told_full(&self) -> usize {
        let full = Error::Full.to_string();
        let events = self.told.0.lock();
        let said = events.iter().filter(|e| {
            matches!(e, EngineEvent::SyncStatus { sync: SyncState::Error { message, .. }, .. } if *message == full)
        });
        said.count()
    }

    async fn session(&self, server: &Server) -> Result<Session> {
        let at = ServerConfig {
            host: "127.0.0.1".into(),
            port: server.port,
            security: Security::None,
            username: "me".into(),
        };
        let mut account = self.engine.account_row(self.account)?;
        account.config.imap = Some(at);
        let client = connect(&self.engine, &account).await?;
        let account = recognized(&self.engine, account, &client)?;
        let mut session = Session::new(self.engine.clone(), account, client);
        session.sync_folder_list().await?;
        Ok(session)
    }

    /// Connects, and looks at every folder until nothing is missing.
    async fn everything(&self, server: &Server) -> Session {
        let mut session = self.session(server).await.unwrap();
        while session.sync_all().await.unwrap() {}
        session.settle().await.unwrap();
        session.coming.over(self.account);
        session
    }

    /// Where each message is, by its subject: the names of its folders, with
    /// the number it has there.
    fn places(&self) -> BTreeMap<String, Vec<String>> {
        let rows: Vec<(String, String, Option<u32>)> = self
            .engine
            .db
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT m.subject, f.name, mf.uid FROM message_folders mf
                     JOIN messages m ON m.id = mf.message_id JOIN folders f ON f.id = mf.folder_id ORDER BY f.name",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap();
        let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (subject, folder, uid) in rows {
            let uid = uid.map_or(String::new(), |uid| format!(" {uid}"));
            let letter = subject.replace("Letter ", "");
            places.entry(letter).or_default().push(folder + &uid);
        }
        places
    }

    /// The conversation of a message, and its own number here.
    fn letter(&self, uid: u32) -> (i64, i64) {
        let subject = format!("Letter {uid}");
        let sql = "SELECT thread_id, id FROM messages WHERE subject = ?";
        let row = |c: &Connection| Ok(c.query_row(sql, [subject], |r| Ok((r.get(0)?, r.get(1)?)))?);
        self.engine.db.read(row).unwrap()
    }

    fn folder(&self, name: &str) -> i64 {
        let sql = "SELECT id FROM folders WHERE name = ?";
        let row = |c: &Connection| Ok(c.query_row(sql, [name], |r| r.get(0))?);
        self.engine.db.read(row).unwrap()
    }

    /// What was changed here goes to the server now, with no time to undo it.
    async fn send_changes(&self, session: &mut Session) {
        let due = "UPDATE pending_ops SET not_before = 0";
        self.engine.db.write(|tx| Ok(tx.execute(due, [])?)).unwrap();
        session.process_ops().await.unwrap();
    }

    /// What was said of the account since the last time.
    fn states(&self) -> Vec<SyncState> {
        let events = std::mem::take(&mut *self.told.0.lock());
        let states = events.into_iter().filter_map(|e| match e {
            EngineEvent::SyncStatus { sync, .. } => Some(sync),
            _ => None,
        });
        states.collect()
    }

    /// Connects and brings the inbox up to date.
    async fn sync(&self, server: &Server) -> Result<()> {
        self.connect(server).await.map(drop)
    }

    /// The same, and stays connected.
    async fn connect(&self, server: &Server) -> Result<Session> {
        let mut session = self.session(server).await?;
        let inbox = session.role_folder(FolderRole::Inbox).unwrap().clone();
        while session.sync_folder(&inbox, BACKFILL_PER_CYCLE).await? {}
        Ok(session)
    }

    /// The conversations in the inbox's list: subject and unread messages.
    fn list(&self) -> Vec<(String, i64)> {
        self.engine
            .db
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT t.subject, tf.unread FROM thread_folders tf JOIN threads t ON t.id = tf.thread_id
                     JOIN folders f ON f.id = tf.folder_id WHERE f.remote_id = 'INBOX' ORDER BY t.id",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    }

    /// What the inbox says beside its name: conversations, and unread ones.
    fn numbers(&self) -> (usize, usize) {
        self.engine
            .db
            .read(|c| {
                let sql = "SELECT total_count, unread_count FROM folders WHERE remote_id = 'INBOX'";
                Ok(c.query_row(sql, [], |r| {
                    Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize))
                })?)
            })
            .unwrap()
    }

    /// The list and its numbers are the server's.
    fn agrees(&self, server: &Server) {
        let inbox = server.inbox.lock();
        let mut there: Vec<(String, i64)> = inbox
            .mail
            .iter()
            .map(|m| (format!("Letter {}", m.uid), i64::from(m.flags.is_empty())))
            .collect();
        let unread = there.iter().filter(|(_, unread)| *unread > 0).count();
        let mut here = self.list();
        here.sort_unstable();
        there.sort_unstable();
        assert_eq!(here.len(), there.len(), "{}", server.caps);
        assert_eq!(here, there, "{}", server.caps);
        assert_eq!(self.numbers(), (there.len(), unread), "{}", server.caps);
    }
}

/// The connection can break at any moment, and a server closes its engines
/// all the time. What was stored by then is known afterwards and never comes
/// again: it has to be in the lists already.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_broken_sync_stored_is_shown() {
    for caps in [PLAIN, CONDSTORE, QRESYNC] {
        let server = Server::start(caps);
        server.receive(600, "\\Seen");
        let me = Person::new();
        // The history breaks off after its first portion.
        server.breaks_after(1);
        me.sync(&server).await.unwrap_err();
        assert_eq!(me.list().len(), HEADER_CHUNK, "{caps}");
        assert_eq!(me.numbers(), (HEADER_CHUNK, 0), "{caps}");
        assert_eq!(me.told.threads().len(), HEADER_CHUNK, "{caps}");
        // What others change before it goes on is not missed.
        server.mark(590, "");
        server.breaks_after(usize::MAX);
        me.sync(&server).await.unwrap();
        me.agrees(&server);

        // So does the next sync, after it has seen what others changed.
        server.mark(600, "");
        server.mark(599, "\\Seen \\Flagged");
        server.remove(598);
        server.receive(1, "");
        me.told.threads();
        server.breaks_after(0);
        me.sync(&server).await.unwrap_err();
        let known = me.told.threads().len();
        assert_eq!(known, if caps == QRESYNC { 3 } else { 2 }, "{caps}");
        server.breaks_after(usize::MAX);
        me.sync(&server).await.unwrap();
        me.agrees(&server);
    }
}

/// Gmail tells by labels what is in the inbox. It writes its own in quotes and
/// with an escape, so for a while nothing seemed to be there.
#[tokio::test(flavor = "multi_thread")]
async fn gmails_labels_say_where_mail_is() {
    let server = Server::start(GMAIL);
    server.receive(5, "\\Seen");
    let labels = [
        (1, vec![r#""\\Important""#, r#""\\Inbox""#]),
        (2, vec![r#""\\Sent""#, r#""\\Starred""#]),
        (3, vec![PAYMENTS]),
        (4, vec![r#""\\Draft""#]),
    ];
    server.labels(labels);
    let me = Person::new();
    let everything = async || -> Session {
        let mut session = me.session(&server).await.unwrap();
        assert!(!session.sync_all().await.unwrap());
        session
    };
    // The messages that are in the folder of this role, or in the one label.
    let of = |role: Option<FolderRole>| -> Vec<String> {
        let role = role.map_or("label".into(), |r| {
            serde_json::to_value(r)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        });
        me.engine
            .db
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT t.subject FROM folders f JOIN thread_folders tf ON tf.folder_id = f.id
                     JOIN threads t ON t.id = tf.thread_id
                     WHERE coalesce(f.role, f.kind) = ? ORDER BY t.subject",
                )?;
                let subjects = st.query_map([role], |r| r.get(0))?;
                Ok(subjects.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    };
    let right = || {
        assert_eq!(of(Some(FolderRole::Inbox)), ["Letter 1", "Letter 5"]);
        assert_eq!(of(Some(FolderRole::Important)), ["Letter 1"]);
        assert_eq!(of(Some(FolderRole::Sent)), ["Letter 2"]);
        assert_eq!(of(Some(FolderRole::Starred)), ["Letter 2"]);
        assert_eq!(of(Some(FolderRole::Drafts)), ["Letter 4"]);
        assert_eq!(of(None), ["Letter 3"]);
        assert_eq!(of(Some(FolderRole::All)).len(), 5);
        assert_eq!(me.numbers().0, 2);
    };
    everything().await;
    right();

    // What was stored without its labels gets them, once.
    me.engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "DELETE FROM message_folders WHERE uid IS NULL;
                 UPDATE folders SET sync_state = json_remove(sync_state, '$.labels_read');",
            )?;
            let threads = tx
                .prepare("SELECT id FROM threads")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let folders = mail::refresh_threads(tx, &threads)?;
            mail::refresh_folder_counts(tx, &folders)
        })
        .unwrap();
    assert!(me.list().is_empty());
    me.told.threads();
    server.asked("");
    everything().await;
    right();
    assert_eq!(me.told.threads().len(), 5);
    assert_eq!(server.asked("UID FETCH"), 1);
    everything().await;
    assert_eq!(server.asked("UID FETCH"), 0);
}

/// An account was added for any server, with a password. Once it is connected
/// it is known to be Gmail's, and what is done here reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn gmail_is_recognized() {
    const INBOX: &str = r#""\\Inbox""#;
    let server = Server::start(GMAIL);
    server.receive(3, "\\Seen");
    let me = Person::new();
    me.everything(&server).await;
    let account = me.engine.account(me.account).unwrap();
    assert_eq!(account.kind, AccountKind::Gmail);
    assert_eq!(account.provider, "gmail");
    // An app password opens mail and nothing else.
    assert!(!account.has_calendar && !account.has_contacts);
    let told = std::mem::take(&mut *me.told.0.lock());
    let changed = |e: &EngineEvent| matches!(e, EngineEvent::AccountsChanged);
    assert!(told.iter().any(changed));

    // While it was taken for any other, archiving did nothing at Gmail.
    me.engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "UPDATE accounts SET kind = 'imap', provider = 'generic';
                 DELETE FROM message_folders WHERE uid IS NULL AND message_id IN
                   (SELECT id FROM messages WHERE subject = 'Letter 1');",
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(me.places()["1"], ["Tüm Postalar 1"]);
    let mut session = me.everything(&server).await;
    assert_eq!(me.places()["1"], ["Inbox", "Tüm Postalar 1"]);

    let (thread, _) = me.letter(2);
    me.engine.archive_from_inbox(&[thread]).unwrap();
    me.send_changes(&mut session).await;
    assert!(server.inbox.lock().labels_of(2).is_empty());
    // A name that is not plain English goes there in quotes.
    let (thread, _) = me.letter(3);
    let label = me.folder("Ödemeler \"2026\"");
    me.engine.set_label(&[thread], label, true).unwrap();
    me.send_changes(&mut session).await;
    assert_eq!(server.inbox.lock().labels_of(3), [INBOX, PAYMENTS]);
    me.everything(&server).await;
    assert_eq!(me.places()["2"], ["Tüm Postalar 2"]);
    let three = ["Inbox", "Tüm Postalar 3", "Ödemeler \"2026\""];
    assert_eq!(me.places()["3"], three);
}

/// The person's rules are for mail that comes into the inbox: at Gmail it comes
/// into All Mail, and a label says the rest.
#[tokio::test(flavor = "multi_thread")]
async fn rules_look_at_mail_from_gmail() {
    let server = Server::start(GMAIL);
    server.receive(1, "\\Seen");
    let me = Person::new();
    let rules = serde_json::json!([{
        "name": "Letters",
        "conditions": [{ "field": "subject", "op": "contains", "value": "letter" }],
        "actions": [{ "kind": "star" }],
    }]);
    me.engine.set_setting("rules", &rules).unwrap();
    let mut session = me.everything(&server).await;
    server.receive(2, "");
    server.inbox.lock().labels.insert(3, vec![PAYMENTS.into()]);
    session.sync_all().await.unwrap();
    let starred = |uid| {
        let (_, id) = me.letter(uid);
        let sql = "SELECT flags & 2 FROM messages WHERE id = ?";
        let flag = |c: &Connection| Ok(c.query_row(sql, [id], |r| r.get::<_, i64>(0))?);
        me.engine.db.read(flag).unwrap() != 0
    };
    // Neither what was there before, nor what went past the inbox.
    assert_eq!([1, 2, 3].map(starred), [false, true, false]);
}

/// Gmail has an own folder for everything, which its owner can hide from other
/// apps. Its labels are folders then, and mail is in as many as it has labels.
#[tokio::test(flavor = "multi_thread")]
async fn gmail_without_all_mail() {
    const INBOX: &str = r#""\\Inbox""#;
    let server = Server::start(GMAIL);
    server.receive(4, "\\Seen");
    server.labels([(2, vec![INBOX, PAYMENTS]), (3, vec![]), (4, vec![PAYMENTS])]);
    server.inbox.lock().hidden = true;
    let me = Person::new();
    let mut session = me.everything(&server).await;
    let payments = |uid| format!("Ödemeler \"2026\" {uid}");
    let places = me.places();
    assert_eq!(places["1"], ["Inbox 1001"]);
    assert_eq!(places["2"], ["Inbox 1002".to_string(), payments(2002)]);
    assert_eq!(places["4"], [payments(2004)]);
    // Nothing says that the third is there.
    assert_eq!(places.len(), 3);
    assert_eq!(session.idle_folder().unwrap().remote_id, "INBOX");
    let account = me.engine.account(me.account).unwrap();
    assert_eq!(account.kind, AccountKind::Gmail);

    // Archiving needs a place, as on any other server.
    assert_eq!(server.inbox.lock().created, [r#""Archive""#]);
    let (thread, _) = me.letter(1);
    me.engine.archive_from_inbox(&[thread]).unwrap();
    me.send_changes(&mut session).await;
    assert_eq!(server.inbox.lock().labels_of(1), [r#""Archive""#]);
    let label = me.folder("Ödemeler \"2026\"");
    me.engine
        .move_threads(&[thread], None, &MoveTarget::Folder { id: label })
        .unwrap();
    let mut session = me.everything(&server).await;
    me.send_changes(&mut session).await;
    assert_eq!(server.inbox.lock().labels_of(1), [PAYMENTS]);
    let mut session = me.everything(&server).await;
    assert_eq!(me.places()["1"], [payments(2001)]);

    // Deleted for good, before the server said where in Trash it is.
    let trash = MoveTarget::Trash;
    me.engine.move_threads(&[thread], None, &trash).unwrap();
    me.send_changes(&mut session).await;
    assert_eq!(me.places()["1"], ["Çöp kutusu"]);
    me.engine.delete_forever(&[thread]).unwrap();
    me.send_changes(&mut session).await;
    let left = |uid| server.inbox.lock().mail.iter().any(|m| m.uid == uid);
    assert_eq!([1, 2, 3, 4].map(left), [false, true, true, true]);
    me.everything(&server).await;
    assert!(!me.places().contains_key("1"));
}

/// All Mail is hidden, and shown again. Mail that both ways know stays the
/// same, with all that hangs on it here.
#[tokio::test(flavor = "multi_thread")]
async fn all_mail_goes_and_comes_back() {
    const INBOX: &str = r#""\\Inbox""#;
    let server = Server::start(GMAIL);
    server.receive(6, "\\Seen");
    server.labels([(2, vec![INBOX, PAYMENTS]), (3, vec![]), (4, vec![PAYMENTS])]);
    let me = Person::new();
    me.everything(&server).await;
    let payments = "Ödemeler \"2026\"";
    let all = |uid| format!("Tüm Postalar {uid}");
    let places = me.places();
    assert_eq!(places["1"], ["Inbox".into(), all(1)]);
    assert_eq!(places["2"], ["Inbox".into(), all(2), payments.into()]);
    assert_eq!(places["3"], [all(3)]);
    let kept: Vec<_> = [1, 2, 4, 6].map(|uid| me.letter(uid)).into();

    // Another app archives the fifth meanwhile.
    server.inbox.lock().hidden = true;
    server.inbox.lock().relabel(5, INBOX, "");
    let mut session = me.session(&server).await.unwrap();
    // Before anything is fetched, what is known to be somewhere is there.
    assert_eq!(me.places()["1"], ["Inbox"]);
    // And the person archives the sixth, which is not said to the server yet.
    let (thread, _) = me.letter(6);
    me.engine.archive_from_inbox(&[thread]).unwrap();
    while session.sync_all().await.unwrap() {}
    session.settle().await.unwrap();
    let places = me.places();
    assert_eq!(places["1"], ["Inbox 1001"]);
    let two = ["Inbox 1002".to_string(), format!("{payments} 2002")];
    assert_eq!(places["2"], two);
    assert_eq!(places["4"], [format!("{payments} 2004")]);
    assert_eq!(places["6"], ["Archive"]);
    assert_eq!(places.len(), 4);
    let still: Vec<_> = [1, 2, 4, 6].map(|uid| me.letter(uid)).into();
    assert_eq!(still, kept);
    me.send_changes(&mut session).await;
    assert_eq!(server.inbox.lock().labels_of(6), [r#""Archive""#]);

    // Now the first is archived elsewhere, and the fourth deleted.
    server.inbox.lock().hidden = false;
    server.inbox.lock().relabel(1, INBOX, "");
    server.remove(4);
    me.everything(&server).await;
    let places = me.places();
    assert_eq!(places["1"], [all(1)]);
    assert_eq!(places["2"], ["Inbox".into(), all(2), payments.into()]);
    assert_eq!(places["3"], [all(3)]);
    assert_eq!(places["5"], [all(5)]);
    assert_eq!(places["6"], ["Archive".into(), all(6)]);
    assert_eq!(places.len(), 5);
    assert_eq!(
        [1, 2, 6].map(|uid| me.letter(uid)),
        [kept[0], kept[1], kept[3]]
    );
    assert_eq!(me.list(), [("Letter 2".to_string(), 0)]);
    assert_eq!(me.numbers(), (1, 0));
}

/// Whoever waits for years of mail sees them come. That all is well is said
/// once every message is in the lists.
#[tokio::test(flavor = "multi_thread")]
async fn it_says_how_much_is_here() {
    let server = Server::start(IDLE);
    let count = BACKFILL_PER_CYCLE as u64 + 500;
    server.receive(count as u32, "\\Seen");
    let me = Person::new();
    me.states();
    me.goes_online(&server).await;
    let idle = || me.engine.sync_state(me.account) == SyncState::Idle;
    until("all of it", || idle() && me.list().len() as u64 == count).await;
    let mut states = me.states();
    assert_eq!(states.pop(), Some(SyncState::Idle));
    // Nothing is said to be well before. The archive has as many.
    assert!(!states.contains(&SyncState::Idle), "{states:?}");
    let numbers = states.iter().filter_map(|state| match state {
        SyncState::Syncing {
            fetched: Some(fetched),
            total: Some(total),
            ..
        } => Some((*fetched, *total)),
        _ => None,
    });
    let numbers: Vec<(u64, u64)> = numbers.collect();
    assert_eq!(numbers.first(), Some(&(0, 2 * count)));
    assert!(numbers.is_sorted(), "{numbers:?}");
    assert!(
        numbers
            .iter()
            .all(|(fetched, total)| fetched <= total && *total == 2 * count)
    );

    // One more is no reason to count.
    server.receive(1, "");
    me.engine.wake(me.account);
    until("the new one", || me.list().len() as u64 == count + 1).await;
    let counted = |s: &SyncState| matches!(s, SyncState::Syncing { total: Some(_), .. });
    assert!(!me.states().iter().any(counted));
}

/// A folder that nobody may open does not keep the others from being complete.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_cannot_be_opened() {
    let server = Server::start(PLAIN);
    server.receive(5, "\\Seen");
    server.inbox.lock().locked = Some("Archive");
    let me = Person::new();
    let mut session = me.everything(&server).await;
    me.agrees(&server);
    assert_eq!(session.refused.len(), 1);
    assert!(!session.sync_all().await.unwrap());
    assert!(session.coming.is_over());

    // Once it can be, it is read.
    server.inbox.lock().locked = None;
    while session.sync_all().await.unwrap() {}
    assert!(session.refused.is_empty());
    assert_eq!(me.places()["1"], ["Archive 1", "Inbox 1"]);
}

/// A draft that is to go to the server at once.
async fn drafts(server: &Server, me: &Person) -> i64 {
    server.receive(1, "\\Seen");
    me.everything(server).await;
    let draft = DraftInput {
        account_id: me.account,
        to: vec![Address::new(None::<String>, "you@example.com")],
        subject: "Not sent yet".into(),
        html: "<p>Hello</p>".into(),
        ..DraftInput::default()
    };
    let id = me.engine.save_draft(None, &draft, true).unwrap();
    let due = "UPDATE pending_ops SET not_before = 0";
    me.engine.db.write(|tx| Ok(tx.execute(due, [])?)).unwrap();
    server.asked("");
    id
}

/// What waits from before the connection was there goes where it belongs, though
/// the server has not named its folders yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_that_waited_for_the_connection() {
    let server = Server::start(GMAIL);
    let me = Person::new();
    drafts(&server, &me).await;
    me.goes_online(&server).await;
    until("the draft", || {
        let inbox = server.inbox.lock();
        let append = |c: &String| c.starts_with(r#"APPEND "[Gmail]/Taslaklar" "#);
        inbox.asked.iter().any(append)
    })
    .await;
}

/// With large files a draft can be more than the server takes. It would be no
/// less the next time.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_too_large_for_the_server_stays_here() {
    let server = Server::start(GMAIL);
    let me = Person::new();
    let id = drafts(&server, &me).await;
    server.inbox.lock().small = true;
    me.goes_online(&server).await;
    let waits = || {
        let count = "SELECT count(*) FROM pending_ops";
        let waits = me
            .engine
            .db
            .read(|c| Ok(c.query_row(count, [], |r| r.get(0))?));
        let waits: i64 = waits.unwrap();
        waits
    };
    until("nothing waits", || waits() == 0).await;
    assert_eq!(server.asked("APPEND"), 1);
    assert_eq!(me.engine.draft(id).unwrap().data.subject, "Not sent yet");
}

/// Thousands of messages at a time, whatever happens to them.
#[tokio::test(flavor = "multi_thread")]
async fn large_folders_plain() {
    large_folders(PLAIN).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn large_folders_condstore() {
    large_folders(CONDSTORE).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn large_folders_qresync() {
    large_folders(QRESYNC).await;
}

async fn large_folders(caps: &'static str) {
    let server = Server::start(caps);
    let me = Person::new();
    server.receive(5_000, "\\Seen");
    me.sync(&server).await.unwrap();
    me.agrees(&server);
    // The list of what is missing is asked for once, not for every portion.
    assert_eq!(server.asked("UID SEARCH"), 1, "{caps}");

    // Nothing is new, so nothing is written.
    let written = || {
        let count = "SELECT total_changes()";
        let write = me
            .engine
            .db
            .write(|tx| Ok(tx.query_row(count, [], |r| r.get(0))?));
        let rows: i64 = write.unwrap();
        rows
    };
    me.sync(&server).await.unwrap();
    let before = written();
    me.sync(&server).await.unwrap();
    assert_eq!(written(), before, "{caps}");

    // More of them are new than are asked for at once, others go.
    server.receive(1_200, "");
    me.sync(&server).await.unwrap();
    me.agrees(&server);
    server.remove_all(1_000..=3_499);
    server.mark(5_500, "\\Seen");
    me.sync(&server).await.unwrap();
    me.agrees(&server);
    server.receive(700, "");
    server.remove_all(1..=6_000);
    me.sync(&server).await.unwrap();
    me.agrees(&server);

    // And all of them are thrown away at once.
    let mut session = me.session(&server).await.unwrap();
    let empty = PendingOp::EmptyFolder {
        folder: "INBOX".into(),
        max_uid: Some(server.inbox.lock().last_uid),
        subfolders: Vec::new(),
    };
    session.apply_op(&empty).await.unwrap();
    assert!(server.inbox.lock().mail.is_empty(), "{caps}");
    me.sync(&server).await.unwrap();
    me.agrees(&server);
}

/// "Mark all as read" can name more messages than SQLite takes variables.
#[tokio::test(flavor = "multi_thread")]
async fn many_messages_are_found_at_once() {
    let server = Server::start(PLAIN);
    server.receive(3, "");
    let me = Person::new();
    me.sync(&server).await.unwrap();
    let ids: Vec<i64> = (1..=100_000).collect();
    let found = me.engine.db.read(|c| {
        let locations = mail::locations(c, &ids)?.len();
        Ok((locations, mail::remote_ids(c, &ids)?.len()))
    });
    assert_eq!(found.unwrap(), (3, 0));
}

/// Mail that syncs of earlier versions left like that is found at the next
/// start, and looked for only once.
#[tokio::test(flavor = "multi_thread")]
async fn mail_left_behind_earlier_is_found() {
    let server = Server::start(PLAIN);
    server.receive(6, "");
    let mut me = Person::new();
    me.sync(&server).await.unwrap();
    me.compared().await;
    me.agrees(&server);

    // One message was stored, one read and one deleted, and there it broke
    // off: their conversations know nothing of it.
    me.engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "DELETE FROM thread_folders WHERE thread_id = (SELECT id FROM threads WHERE subject = 'Letter 6');
                 UPDATE threads SET message_count = 0, unread_count = 0 WHERE subject = 'Letter 6';
                 UPDATE messages SET flags = 1 WHERE subject = 'Letter 5';
                 DELETE FROM messages WHERE subject = 'Letter 4';",
            )?;
            tx.execute("DELETE FROM kv WHERE key = ?", [crate::sync::COMPARED_KEY])?;
            Ok(())
        })
        .unwrap();
    server.mark(5, "\\Seen");
    server.remove(4);
    me.sync(&server).await.unwrap();
    let shown: Vec<String> = me.list().into_iter().map(|(subject, _)| subject).collect();
    assert!(shown.contains(&"Letter 4".into()) && !shown.contains(&"Letter 6".into()));
    me.told.threads();

    me.restart().await;
    me.agrees(&server);
    assert_eq!(me.told.threads().len(), 3);

    // Whoever stores messages keeps the conversations in step from now on.
    let stale = "UPDATE threads SET message_count = 9";
    me.engine.db.write(|tx| Ok(tx.execute(stale, [])?)).unwrap();
    me.restart().await;
    assert!(me.told.threads().is_empty());
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what} did not happen");
}

/// More mail than there is room for. Trying again and again would only cost
/// both servers, so it is said once, and Envelope waits. What the person
/// changes still goes out: what they delete makes the room.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_mailbox_waits_until_there_is_room() {
    let server = Server::start(QRESYNC);
    server.receive(3_000, "\\Seen");
    let me = Person::with_room(Some(8 << 20));
    // Most of it is taken already.
    me.engine
        .db
        .write(|tx| misc::kv_set(tx, "else", &"x".repeat(6 << 20)))
        .unwrap();
    me.goes_online(&server).await;
    until("being full", || me.told_full() == 1).await;
    let here = me.list().len();
    assert!(here > 700 && here < 3_000, "{here}");
    let connections = server.inbox.lock().connections;
    // Before, it connected again after two seconds, and then after four.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(server.inbox.lock().connections, connections);

    // Something is moved to the Archive, and may be undone for some seconds.
    // Then it goes out, although nothing else happens.
    let some: Vec<i64> = me
        .engine
        .db
        .read(|c| {
            let mut st = c.prepare("SELECT id FROM messages ORDER BY id LIMIT 600")?;
            let ids = st.query_map([], |r| r.get(0))?;
            Ok(ids.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    me.engine
        .move_messages(&some[..1], None, &MoveTarget::Archive)
        .unwrap();
    let asked = |what: &str| {
        let inbox = server.inbox.lock();
        inbox.asked.iter().any(|c| c.starts_with(what))
    };
    until("the move", || asked("UID MOVE")).await;
    assert_eq!(me.told_full(), 1);
    assert_eq!(me.engine.sync_state(me.account), full_state());

    // The person deletes some, and new mail comes until it is full again,
    // which is no news.
    me.engine.delete_messages_forever(&some[1..]).unwrap();
    until("deleting on the server", || asked("UID EXPUNGE")).await;
    until("new mail", || me.list().len() >= here - 600 + HEADER_CHUNK).await;
    assert_eq!(me.engine.sync_state(me.account), full_state());

    // With room for all of it, it says that it is well.
    me.engine
        .db
        .write(|tx| misc::kv_set(tx, "else", &""))
        .unwrap();
    me.engine.wake(me.account);
    until("the rest", || me.list().len() == 2_400).await;
    until("being well", || {
        me.engine.sync_state(me.account) == SyncState::Idle
    })
    .await;
    assert_eq!(me.told_full(), 1);
}

fn full_state() -> SyncState {
    SyncState::Error {
        message: Error::Full.to_string(),
        failures: 1,
    }
}

/// A message that is more than a server of ours takes in at once stays shut.
/// The others come, and the mailbox goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_too_large_stops_nobody() {
    envelope_net::testing::limit_answers();
    let server = Server::start(QRESYNC);
    server.receive(30, "\\Seen");
    server.inbox.lock().monsters = vec![7, 21];
    let me = Person::new();
    me.sync(&server).await.unwrap();
    let mut session = me.session(&server).await.unwrap();
    while session.prefetch_bodies(100).await.unwrap() {}
    let states = "SELECT m.body_state, group_concat(mf.uid) FROM messages m
                  JOIN message_folders mf ON mf.message_id = m.id GROUP BY 1 ORDER BY 1";
    let states: Vec<(i64, String)> = me
        .engine
        .db
        .read(|c| {
            let mut st = c.prepare(states)?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(states.len(), 2, "{states:?}");
    assert_eq!(states[0].0, 1);
    assert_eq!(states[0].1.split(',').count(), 28);
    let mut shut: Vec<&str> = states[1].1.split(',').collect();
    shut.sort_unstable();
    assert_eq!((states[1].0, shut), (mail::TOO_LARGE, vec!["21", "7"]));

    // Nobody asks for them again.
    server.inbox.lock().asked.clear();
    assert!(!session.prefetch_bodies(100).await.unwrap());
    assert!(server.inbox.lock().asked.is_empty());
}

/// A server of ours reads as much of a very long text as it keeps, a computer
/// all of it.
#[test]
fn the_end_of_a_very_long_text_is_not_read() {
    let part = BodyPart {
        part_id: "1".into(),
        mime_type: "text/plain".into(),
        ..BodyPart::default()
    };
    let plan = mime::body_plan(&part);
    let sent = |blanks: usize| FetchItem {
        sections: vec![(
            "1".into(),
            format!("Hi{}all", " ".repeat(blanks)).into_bytes(),
        )],
        ..FetchItem::default()
    };
    let end = |blanks: usize, hosted: bool| {
        let (_, text, snippet) = texts_of_large(&plan, &sent(blanks), hosted);
        assert!(snippet.starts_with("Hi"));
        let text = text.unwrap();
        (text.ends_with("all"), text.len())
    };
    assert_eq!(end(1000, true), (true, 1005));
    assert_eq!(end(mime::MAX_SENT, false), (true, mime::MAX_SENT + 5));
    let (whole, kept) = end(mime::MAX_SENT, true);
    assert!(!whole && kept < mime::MAX_SENT / 3);
}

/// How large a file is follows from how much of it is sent, to a byte or two.
/// Once the message is here, it is known.
#[tokio::test(flavor = "multi_thread")]
async fn files_of_a_message_that_is_here_are_measured() {
    let server = Server::start(QRESYNC);
    server.receive(1, "");
    server.inbox.lock().file = Some(1);
    let me = Person::new();
    me.sync(&server).await.unwrap();
    let mut opens = me.session(&server).await.unwrap();
    let id = "SELECT id FROM messages";
    let id = me
        .engine
        .db
        .read(|c| Ok(c.query_row(id, [], |r| r.get(0))?));
    let id: i64 = id.unwrap();
    let file = || {
        let files = me.engine.db.read(|c| mail::attachments_of(c, id)).unwrap();
        assert_eq!(files.len(), 1);
        (files[0].id, files[0].size, files[0].exact)
    };
    let (number, size, exact) = file();
    assert_eq!((size, exact), (117, false));
    let (engine, account) = (&me.engine, &opens.account);
    let fetched = fetch_bodies(engine, account, &mut opens.client, &[id]).await;
    assert_eq!(fetched.unwrap(), 1);
    // The same file as before for everybody who saw it.
    assert_eq!(file(), (number, 115, true));
    let body = engine.db.read(|c| mail::get_message(c, id)).unwrap().body;
    assert_eq!(body.unwrap().text.unwrap().trim(), "Dear reader 1");
}

/// A connection does not know the mail that came since it opened a folder. Who
/// opens such a message at once reads it all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_opened_as_it_comes_has_its_text() {
    let server = Server::start(QRESYNC);
    server.receive(1, "");
    let me = Person::new();
    me.sync(&server).await.unwrap();
    let mut opens = me.session(&server).await.unwrap();
    let has_text = async |client: &mut Client, uid: u32| {
        let id = format!("SELECT message_id FROM message_folders WHERE uid = {uid}");
        let (engine, account) = (&me.engine, &opens.account);
        let id = engine.db.read(|c| Ok(c.query_row(&id, [], |r| r.get(0))?));
        let id: i64 = id.unwrap();
        let fetched = fetch_bodies(engine, account, client, &[id]).await.unwrap();
        let body = engine.db.read(|c| mail::get_message(c, id)).unwrap().body;
        let text = body.and_then(|b| b.text).unwrap_or_default();
        fetched == 1 && text.trim() == format!("Dear reader {uid}")
    };
    assert!(has_text(&mut opens.client, 1).await);

    server.receive(2, "");
    me.sync(&server).await.unwrap();
    assert!(has_text(&mut opens.client, 2).await);
    // Nor is it opened again for each message.
    server.asked("");
    assert!(has_text(&mut opens.client, 3).await);
    assert_eq!(server.asked("SELECT"), 0);

    // The same for what is fetched of it later.
    server.receive(1, "");
    let raw = fetch_raw(&mut opens.client, "INBOX", 4).await.unwrap();
    assert!(raw.ends_with(b"Dear reader 4\r\n"));
    assert!(fetch_raw(&mut opens.client, "INBOX", 5).await.is_err());
}

/// A text the server did not give is asked for again on the next days, not all
/// the time and not for ever.
#[tokio::test(flavor = "multi_thread")]
async fn a_text_that_did_not_come_gets_more_chances() {
    let server = Server::start(QRESYNC);
    server.receive(3, "");
    let me = Person::new();
    let mut session = me.connect(&server).await.unwrap();
    let write = |sql: &str| {
        let done = me.engine.db.write(|tx| Ok(tx.execute(sql, [])?));
        assert!(done.unwrap() > 0, "{sql}");
    };
    let states = || {
        let sql = "SELECT group_concat(state) FROM (SELECT m.body_state AS state FROM messages m
                   JOIN message_folders f ON f.message_id = m.id ORDER BY f.uid)";
        let states = me
            .engine
            .db
            .read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?));
        let states: String = states.unwrap();
        states
    };
    let now = now_ms();
    write(&format!("UPDATE messages SET body_state = 2, date = {now}"));
    write(&format!(
        "UPDATE messages SET date = {now} - 4 * {DAY_MS}
         WHERE id = (SELECT message_id FROM message_folders WHERE uid = 1)"
    ));
    server.remove(2);
    session.prefetch_bodies(100).await.unwrap();
    assert_eq!(states(), "2,2,1");

    server.asked("");
    session.prefetch_bodies(100).await.unwrap();
    assert_eq!(server.asked("UID FETCH"), 0);
    write(&format!(
        "UPDATE kv SET value = value - {DAY_MS} WHERE key LIKE 'bodies.askedAgain:%'"
    ));
    session.prefetch_bodies(100).await.unwrap();
    assert!(server.asked("UID FETCH") > 0);
    assert_eq!(states(), "2,2,1");
}

/// Headers can be large as well: too large together, or one of them alone.
#[tokio::test(flavor = "multi_thread")]
async fn headers_too_large_stop_nobody() {
    envelope_net::testing::limit_answers();
    let server = Server::start(PLAIN);
    server.receive(40, "\\Seen");
    server.inbox.lock().heavy = (11..=20).map(|uid| (uid, 7)).chain([(30, 80)]).collect();
    let me = Person::new();
    let mut session = me.session(&server).await.unwrap();
    let inbox = session.role_folder(FolderRole::Inbox).unwrap().clone();
    let sync = async |session: &mut Session| {
        while session.sync_folder(&inbox, 1000).await.unwrap() {}
        let folder = inbox.id;
        me.engine.db.read(|c| mail::count_uids(c, folder)).unwrap()
    };
    assert_eq!(sync(&mut session).await, 39);

    // What cannot be read is not asked for every time, and new mail comes.
    server.inbox.lock().asked.clear();
    server.receive(5, "");
    server.inbox.lock().heavy.insert(43, 80);
    assert_eq!(sync(&mut session).await, 43);
    server.inbox.lock().asked.clear();
    assert_eq!(sync(&mut session).await, 43);
    let asked = std::mem::take(&mut server.inbox.lock().asked);
    assert!(
        !asked
            .iter()
            .any(|a| a.contains("SEARCH") || a.contains("HEADER")),
        "{asked:?}"
    );

    // One of them goes, and another message: both are noticed.
    server
        .inbox
        .lock()
        .mail
        .retain(|m| m.uid != 30 && m.uid != 31);
    assert_eq!(sync(&mut session).await, 42);
    let left_out: Vec<_> = session.left_out[&inbox.id].keys().copied().collect();
    assert_eq!(left_out, [43]);
}

/// Who is told of new mail reads how it begins, though that comes after the
/// headers, and never how the message before it in the conversation began.
#[tokio::test(flavor = "multi_thread")]
async fn new_mail_is_told_of_with_its_first_line() {
    let server = Server::start(PLAIN);
    server.receive(3, "");
    server.inbox.lock().replies = [(5, 4), (6, 4)].into();
    let person = Person::new();
    let mut session = person.connect(&server).await.unwrap();
    assert!(person.told.new_mail().is_empty());
    let inbox = session.role_folder(FolderRole::Inbox).unwrap().clone();
    let mut comes = async |count| {
        server.receive(count, "");
        session.sync_folder(&inbox, 1000).await.unwrap();
        person.told.new_mail()
    };
    let told = |subject: &str, text: &str| (subject.to_owned(), text.to_owned());
    assert_eq!(comes(1).await, [told("Letter 4", "Dear reader 4")]);
    assert_eq!(comes(1).await, [told("Letter 4", "Dear reader 5")]);
    // Of several, one is told how many there are. Their texts can wait.
    server.asked("");
    let several = [told("Letter 4", ""), told("Letter 7", "")];
    assert_eq!(BTreeSet::from_iter(comes(2).await), several.into());
    let asked = std::mem::take(&mut server.inbox.lock().asked);
    assert!(
        !asked.iter().any(|a| a.contains("BODY.PEEK[]")),
        "{asked:?}"
    );
}

/// Some servers name a message that is only just arriving before it can be read.
/// It comes a moment later, though the server does not speak of it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_is_only_just_arriving_is_asked_for_again() {
    let server = Server::start(IDLE);
    server.receive(4, "");
    // With the first look at the inbox, and with a later one.
    server.inbox.lock().arriving = [(4, 1), (5, 2)].into();
    let person = Person::new();
    let (wake, stop) = (Notify::new(), CancellationToken::new());
    let mut session = person.connect(&server).await.unwrap();
    assert_eq!(person.list().len(), 3);
    let turns = async {
        loop {
            session.turn(&wake, &stop).await.unwrap();
        }
    };
    // The numbers are the last to be written.
    let comes = async {
        until("the one that was arriving", || person.numbers().0 == 4).await;
        server.receive(1, "");
        // This server does not say so to who waits already.
        wake.notify_one();
        until("one that arrives later", || person.numbers().0 == 5).await;
    };
    tokio::select! {
        () = turns => {}
        () = comes => {}
    }
    person.agrees(&server);
    let inbox = session.role_folder(FolderRole::Inbox).unwrap();
    let left_out = session.left_out.get(&inbox.id);
    assert!(left_out.is_none_or(HashMap::is_empty));
}

/// One that the server never tells of is asked for a few times, and less and
/// less often. Then it has peace until the next connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_never_can_be_read_is_not_asked_for_for_ever() {
    let server = Server::start(IDLE);
    server.receive(4, "");
    server.inbox.lock().arriving.insert(4, usize::MAX);
    let person = Person::new();
    let (wake, stop) = (Notify::new(), CancellationToken::new());
    let mut session = person.connect(&server).await.unwrap();
    server.asked("");
    let turns = async {
        loop {
            session.turn(&wake, &stop).await.unwrap();
        }
    };
    let times = || {
        let asked = &server.inbox.lock().asked;
        let of_it = |a: &&String| a.starts_with("UID FETCH 4 (UID FLAGS INTERNALDATE");
        asked.iter().filter(of_it).count()
    };
    let gives_up = async {
        until("the last time", || times() == AGAIN.len()).await;
        tokio::time::sleep(AGAIN[AGAIN.len() - 1] * 2).await;
    };
    tokio::select! {
        () = turns => {}
        () = gives_up => {}
    }
    assert_eq!(times(), AGAIN.len());
    assert_eq!(person.list().len(), 3);
}

/// A server says once that there is mail. What it said while the other folders
/// were looked at is not left for the next round, five minutes later.
#[tokio::test(flavor = "multi_thread")]
async fn mail_that_comes_just_before_the_wait_is_not_missed() {
    let server = Server::start(IDLE);
    server.receive(3, "");
    let person = Person::new();
    let (wake, stop) = (Notify::new(), CancellationToken::new());
    let waits = async |session: &mut Session| {
        let changes = session.wait_for_changes(&wake, &stop);
        match tokio::time::timeout(SETTLES * 4, changes).await {
            Ok(done) => done.map(|()| false).unwrap(),
            Err(_) => true,
        }
    };
    let mut session = person.connect(&server).await.unwrap();
    for _ in 0..3 {
        server.receive(1, "");
        assert!(!waits(&mut session).await, "it looks again first");
    }
    // Not for ever when the numbers do not agree.
    assert!(waits(&mut session).await);

    let mut session = person.connect(&server).await.unwrap();
    person.agrees(&server);
    assert!(waits(&mut session).await, "nothing is new now");
}

/// How long a folder of half a million messages takes, and how much memory at
/// most, without the pages of the database's file:
/// `cargo test --release half_a_million -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, with the limits of a server"]
async fn half_a_million_messages() {
    static MOST: AtomicUsize = AtomicUsize::new(0);
    fn memory() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("RssAnon:")).unwrap();
        let kb: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
        kb / 1024
    }
    std::thread::spawn(|| {
        loop {
            MOST.fetch_max(memory(), SeqCst);
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    envelope_net::testing::limit_answers();
    for caps in [PLAIN, QRESYNC] {
        let server = Server::start(caps);
        let me = Person::new();
        server.receive(500_000, "\\Seen");
        let mut session = me.session(&server).await.unwrap();
        let inbox = session.role_folder(FolderRole::Inbox).unwrap().clone();
        let mut run = async |what: &str| {
            let (before, start) = (memory(), Instant::now());
            MOST.store(before, SeqCst);
            let mut cycles = 1;
            while session
                .sync_folder(&inbox, BACKFILL_PER_CYCLE)
                .await
                .unwrap()
            {
                cycles += 1;
            }
            let (most, time) = (MOST.load(SeqCst), start.elapsed());
            println!("{what}: {time:.1?}, {cycles} cycles, {before} MB before, {most} at most");
        };
        println!("{caps}");
        run("the first time").await;
        run("nothing new").await;
        server.receive(100_000, "");
        run("100,000 new ones").await;
        {
            let mut inbox = server.inbox.lock();
            inbox.modseq += 1;
            let modseq = inbox.modseq;
            for m in &mut inbox.mail {
                (m.flags, m.modseq) = ("\\Seen \\Flagged", modseq);
            }
        }
        run("other flags for all").await;
        server.remove_all(1..=590_000);
        run("590,000 gone").await;
        // Without CONDSTORE only the newest 2,000 are asked for their flags.
        let unread = if caps == PLAIN { 8_000 } else { 0 };
        assert_eq!(me.numbers(), (10_000, unread), "{caps}");
    }
}

/// Yahoo says how far a folder is and refuses to say what changed. That ended
/// the sync of the inbox after its first portion.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_like_yahoos_is_synced() {
    let server = Server::start(YAHOO);
    server.receive(3300, "\\Seen");
    let me = Person::new();
    let mut session = me.everything(&server).await;
    me.agrees(&server);
    assert!(session.refused.is_empty());

    // While nothing changes, the newest are left alone. Of the old ones some
    // are looked at in each folder: what changed there is not seen at once.
    server.asked("");
    assert!(!session.sync_all().await.unwrap());
    assert_eq!(server.asked("UID FETCH"), session.synced_folders().len());

    // Another app changes new and old messages, takes some away, and new ones come.
    server.mark(3290, "");
    server.mark(1500, "\\Seen \\Flagged");
    server.mark(700, "");
    server.mark(12, "");
    server.remove_all(2990..=3000);
    server.remove(3);
    server.receive(2, "");
    for _ in 0..3 {
        assert!(!session.sync_all().await.unwrap());
    }
    me.agrees(&server);
    // It was not even asked what it does not offer.
    assert_eq!(server.asked("UID FETCH 1:*"), 0);

    // What the person does to many messages goes in portions it deals with.
    let many: Vec<i64> = (1000..2600).map(|uid| me.letter(uid).1).collect();
    let unread = FlagChange {
        seen: Some(false),
        ..FlagChange::default()
    };
    me.engine.set_flags(&[], &many, &unread).unwrap();
    server.asked("");
    me.send_changes(&mut session).await;
    assert_eq!(server.asked("UID STORE"), 2);
}

/// Some offer to say what changed, and refuse as well.
#[tokio::test(flavor = "multi_thread")]
async fn an_offer_that_is_not_kept_is_not_taken_twice() {
    let server = Server::start(CONDSTORE);
    server.inbox.lock().silent = true;
    server.receive(300, "\\Seen");
    let me = Person::new();
    let mut session = me.everything(&server).await;
    for uid in [299, 298] {
        server.mark(uid, "");
        session.sync_all().await.unwrap();
        me.agrees(&server);
    }
    assert_eq!(server.asked("UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE"), 1);
}

/// A list that is cut says nothing about the messages it leaves out.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_server_does_not_show_is_not_gone() {
    let server = Server::start(YAHOO);
    server.receive(OPENS, "\\Seen");
    let me = Person::new();
    let mut session = me.everything(&server).await;
    // Of a full folder it shows the newest only: these went out of sight, and
    // one was deleted.
    let hidden: Vec<Mail> = {
        let mut inbox = server.inbox.lock();
        inbox.mail.drain(..5).collect()
    };
    server.receive(6, "");
    server.remove(5000);
    assert_eq!(server.inbox.lock().mail.len(), OPENS as usize);
    session.sync_all().await.unwrap();
    assert_eq!(me.numbers().0, OPENS as usize + hidden.len());
    let gone = |c: &Connection| {
        let sql = "SELECT count(*) FROM messages WHERE subject = 'Letter 5000'";
        Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)
    };
    assert_eq!(me.engine.db.read(gone).unwrap(), 0);
}

/// Too many sign-ins, and a server lets nobody in for a while. It has not
/// looked at the password then, and trying on makes it longer.
#[tokio::test(flavor = "multi_thread")]
async fn a_break_is_kept() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    server.inbox.lock().lets_in = Some(0);
    let me = Person::new();
    me.goes_online(&server).await;
    let mut said = Vec::new();
    while !said.iter().any(|s| matches!(s, SyncState::Offline { .. })) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        said.extend(me.states());
    }
    let waits = "The mail server wants a break, which can take an hour or more. Envelope goes on by itself after it.";
    assert!(matches!(said.last(), Some(SyncState::Offline { message, .. }) if message == waits));
    // Neither what the person asks for nor a message that is opened signs in.
    assert_eq!(server.asked("LOGIN"), 1);
    for _ in 0..5 {
        me.engine.sync_now(Some(me.account));
        let asked = me
            .engine
            .with_imap(me.account, async |_, c| Ok(c.noop().await?));
        assert!(asked.await.unwrap_err().is_not_now());
    }
    assert_eq!(server.asked("LOGIN"), 0);
    // It lets us in again: everything comes by itself.
    server.inbox.lock().lets_in = None;
    while me.list().len() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(me.engine.breaks.left(me.account).is_none());
}

/// Some servers end a connection on which nothing is said for a few minutes.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_wait_long_hears_from_us() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    server.inbox.lock().listens = Some(Duration::from_secs(1));
    let me = Person::new();
    me.goes_online(&server).await;
    // It has to do that once before we know.
    while server.inbox.lock().connections < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(server.inbox.lock().connections, 2);
    server.receive(1, "");
    while me.list().len() < 4 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Nobody has heard of it.
    let said = me.states();
    let connecting = said.iter().filter(|s| **s == SyncState::Connecting);
    assert_eq!(connecting.count(), 1, "{said:?}");
    let trouble = |s: &SyncState| matches!(s, SyncState::Offline { .. } | SyncState::Error { .. });
    assert!(!said.iter().any(trouble), "{said:?}");
}

/// Yahoo ends every connection after five minutes, whatever is said meanwhile.
/// Each new one is a sign-in, and who comes too often is not let in at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_lets_nobody_stay_is_visited() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    server.inbox.lock().lets_stay = Some(Duration::from_millis(400));
    let me = Person::new();
    me.goes_online(&server).await;
    let visits = async |count: usize| {
        while server.inbox.lock().connections < count {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let came = server.inbox.lock().came.clone();
        came[count - 1] - came[count - 2]
    };
    // The first time it could be for the silence.
    assert!(visits(2).await < VISITS);
    server.receive(1, "");
    let nearly = Duration::from_millis(20);
    assert!(visits(3).await + nearly > VISITS);
    while me.list().len() < 4 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(visits(4).await + nearly > VISITS);

    // There is something to do.
    tokio::time::sleep(Duration::from_millis(500)).await;
    // From the end of one visit to the next.
    let again = me.engine.in_step(me.account).unwrap().again.unwrap();
    assert!(again > Duration::ZERO && again < VISITS, "{again:?}");
    let star = FlagChange {
        flagged: Some(true),
        ..FlagChange::default()
    };
    me.engine.set_flags(&[], &[me.letter(2).1], &star).unwrap();
    assert!(visits(5).await < VISITS);

    // Somebody looks.
    tokio::time::sleep(Duration::from_millis(500)).await;
    me.engine.seen();
    let apart = [visits(6).await, visits(7).await];
    assert!(
        apart
            .iter()
            .all(|a| *a + nearly > WHILE_SEEN && *a < VISITS),
        "{apart:?}"
    );

    // Nobody has heard of it.
    let said = me.states();
    let connecting = said.iter().filter(|s| **s == SyncState::Connecting);
    assert_eq!(connecting.count(), 1, "{said:?}");
    let trouble = |s: &SyncState| matches!(s, SyncState::Offline { .. } | SyncState::Error { .. });
    assert!(!said.iter().any(trouble), "{said:?}");
}

/// A goodbye can be for too many sign-ins, too: another one would be wrong. A
/// short break goes unnoticed, for all is here.
#[tokio::test(flavor = "multi_thread")]
async fn a_goodbye_says_why() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    {
        let mut inbox = server.inbox.lock();
        inbox.listens = Some(Duration::from_millis(500));
        inbox.because = Some("[LIMIT] IDLE Rate limit hit.");
        inbox.lets_in = Some(1);
    }
    let me = Person::new();
    me.goes_online(&server).await;
    let mut said = Vec::new();
    while !said.iter().any(|s| matches!(s, SyncState::Offline { .. })) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        said.extend(me.states());
    }
    let waits = "The mail server wants a break, which can take an hour or more. Envelope goes on by itself after it.";
    assert!(matches!(said.last(), Some(SyncState::Offline { message, .. }) if message == waits));
    let connecting = said.iter().filter(|s| **s == SyncState::Connecting);
    assert_eq!(connecting.count(), 1, "{said:?}");
    // One before the break, and one after it.
    assert_eq!(server.inbox.lock().connections, 2);
}

/// Envelope may start again meanwhile, for an update.
#[tokio::test(flavor = "multi_thread")]
async fn a_break_outlives_a_restart() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    let mut me = Person::new();
    me.goes_online(&server).await;
    while me.list().len() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The fourth in a row takes an hour.
    for _ in 0..4 {
        me.engine.begin_break(me.account, "[LIMIT] Rate limit hit.");
    }
    server.receive(1, "");
    let connections = server.inbox.lock().connections;
    me.states();
    me.restart().await;
    let mut said = Vec::new();
    while !said.iter().any(|s| matches!(s, SyncState::Offline { .. })) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        said.extend(me.states());
    }
    let left = me.engine.breaks.left(me.account).unwrap();
    assert!(left > Duration::from_secs(3500), "{left:?}");
    assert_eq!(server.inbox.lock().connections, connections);
    // Once the server answers, the next start knows of nothing.
    me.engine.end_break(me.account);
    me.restart().await;
    while me.list().len() < 4 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// It can also be asked for too many messages. Who is signed in stays so.
#[tokio::test(flavor = "multi_thread")]
async fn a_break_in_between_does_not_sign_in_again() {
    let server = Server::start(YAHOO);
    server.receive(600, "\\Seen");
    server.inbox.lock().hurried = 2;
    let me = Person::new();
    me.goes_online(&server).await;
    while me.list().len() < 600 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(server.asked("LOGIN"), 1);
    assert_eq!(server.inbox.lock().connections, 1);
}

/// An inbox that cannot be read is no account in good order, and signing in
/// again and again does not open it.
#[tokio::test(flavor = "multi_thread")]
async fn an_inbox_that_is_refused_is_told_of() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    server.inbox.lock().locked = Some("INBOX");
    let me = Person::new();
    me.goes_online(&server).await;
    let refused = |s: &SyncState| matches!(s, SyncState::Error { message, .. } if message.contains("not this one"));
    let mut said = Vec::new();
    while !said.iter().any(refused) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        said.extend(me.states());
    }
    assert!(!said.contains(&SyncState::Idle), "{said:?}");
    me.engine.sync_now(Some(me.account));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.asked("LOGIN"), 1);
    // It opens: all is well.
    server.inbox.lock().locked = None;
    me.engine.sync_now(Some(me.account));
    while me.list().len() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Servers close connections that nobody uses for a while. Who opens a message
/// after that must not be told about it.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_opens_after_a_long_pause() {
    let server = Server::start(YAHOO);
    server.receive(3, "");
    let me = Person::new();
    me.goes_online(&server).await;
    while me.list().len() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for _ in 0..2 {
        let asked = me
            .engine
            .with_imap(me.account, async |_, c| Ok(c.noop().await?));
        asked.await.unwrap();
        let mut inbox = server.inbox.lock();
        inbox.closed = inbox.connections;
    }
}

/// An agent can tell “nothing new” from “it did not look”.
#[tokio::test(flavor = "multi_thread")]
async fn it_knows_when_it_had_all_mail() {
    let server = Server::start(IDLE);
    server.receive(3, "");
    let me = Person::new();
    let step = || me.engine.in_step(me.account);
    assert!(step().is_none());
    let before = now_ms();
    me.goes_online(&server).await;
    // The server is waited for, and says when that changes.
    until("all of it", || step().is_some_and(|s| s.told)).await;
    assert_eq!(me.list().len(), 3);
    let first = step().unwrap().at;
    assert!((before..=now_ms()).contains(&first));
    until("the next look", || {
        step().is_some_and(|s| s.again == Some(ROUNDS))
    })
    .await;
    // This one says nothing by itself, so it is looked at again.
    server.receive(1, "");
    me.engine.sync_now(Some(me.account));
    until("one more", || {
        me.list().len() == 4 && step().is_some_and(|s| s.told && s.at > first)
    })
    .await;

    // A message as it came is asked for once.
    let any = "SELECT max(id) FROM messages";
    let id = me
        .engine
        .db
        .read(|c| Ok(c.query_row(any, [], |r| r.get(0))?));
    let id = id.unwrap();
    server.asked("");
    let path = me.engine.message_file(id).await.unwrap();
    let raw = std::fs::read(&path).unwrap();
    assert!(
        raw.windows(9)
            .any(|w| w == b"\r\nSubject" || w == b"Subject: ")
    );
    assert_eq!(path.extension().unwrap(), "eml");
    assert!(server.asked("UID FETCH") > 0);
    assert_eq!(me.engine.message_file(id).await.unwrap(), path);
    assert_eq!(server.asked("UID FETCH"), 0);

    me.engine.stop_worker(me.account);
    assert!(step().is_none());
}
