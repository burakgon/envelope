//! Reading a document in a process of its own. What a stranger sent may be
//! made to fill the memory, to never end, or to run into a mistake of the
//! program that reads it. The mailboxes of everybody are in the memory of this
//! one, so that takes place in another: this program again, started with a word
//! ([`WORD`]), without anything from its surroundings, and with only so much
//! memory and time.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{ExitCode, Stdio};
use std::sync::Arc;
use std::time::Duration;

use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};
use tokio::io::AsyncReadExt as _;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::{LARGEST, Piece, Place, Result, Unreadable};

/// What a program that has a [`Reader::apart`] is started with to read. It has
/// to call [`child`] then, before anything else.
pub const WORD: &str = "read-document";
/// Said by the process to itself, once it is held.
const HELD: &str = "held";

/// Memory of the process, with its program (some 100 MB of addresses).
const MEMORY: u64 = 640 << 20;
/// Seconds it may work.
const WORKS: u64 = 12;
/// And how long somebody waits for it, on a machine with other things to do.
const WAITS: Duration = Duration::from_secs(30);
/// Documents read at a time; the others wait.
const AT_ONCE: usize = 2;
/// Bytes of an answer. No piece is as long as that.
const ANSWER: u64 = 16 << 20;

/// Reads documents.
#[derive(Clone)]
pub struct Reader {
    program: Option<PathBuf>,
    works: u64,
    turn: Arc<Semaphore>,
}

impl Reader {
    /// In processes of their own: `program`, started with [`WORD`].
    pub fn apart(program: PathBuf) -> Reader {
        Reader {
            program: Some(program),
            works: WORKS,
            turn: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }

    /// In this process: for tests, and for documents of one's own.
    pub fn here() -> Reader {
        Reader {
            program: None,
            works: WORKS,
            turn: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }

    /// With only so many seconds for a document: for tests.
    pub fn within(self, seconds: u64) -> Reader {
        Reader {
            works: seconds,
            ..self
        }
    }

    /// The text of the document in `file`; see [`crate::read`].
    pub async fn read(&self, file: File, from: Place, room: usize) -> Result<Piece> {
        if file.metadata().map_err(|_| Unreadable::Broken)?.len() > LARGEST {
            return Err(Unreadable::TooMuch);
        }
        // Never closed.
        let _turn = self.turn.acquire().await;
        match &self.program {
            Some(program) => apart(program, self.works, file, from, room).await,
            None => tokio::task::spawn_blocking(move || work(file, from, room))
                .await
                .unwrap_or(Err(Unreadable::Broken)),
        }
    }
}

async fn apart(
    program: &PathBuf,
    works: u64,
    file: File,
    from: Place,
    room: usize,
) -> Result<Piece> {
    let broken = |e: std::io::Error| {
        tracing::error!("no process to read a document: {e}");
        Unreadable::Broken
    };
    let mut process = Command::new(program)
        .arg(WORD)
        .args([from.part, from.at, room, works as usize].map(|n| n.to_string()))
        // It has no business with keys, and nothing to look up.
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::from(file))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(broken)?;
    let mut answer = Vec::new();
    let out = process.stdout.take();
    let done = async {
        if let Some(out) = out {
            out.take(ANSWER).read_to_end(&mut answer).await?;
        }
        process.wait().await
    };
    let status = match tokio::time::timeout(WAITS, done).await {
        Ok(status) => status.map_err(broken)?,
        // It is killed as it is dropped.
        Err(_) => return Err(Unreadable::TooMuch),
    };
    if !status.success() {
        tracing::info!("a document was not read: {status}");
        // Ended from outside: there was no more memory, or no more time.
        return Err(match status.code() {
            Some(_) => Unreadable::Broken,
            None => Unreadable::TooMuch,
        });
    }
    serde_json::from_slice(&answer).unwrap_or(Err(Unreadable::Broken))
}

fn work(file: File, from: Place, room: usize) -> Result<Piece> {
    let mut data = Vec::new();
    file.take(LARGEST + 1)
        .read_to_end(&mut data)
        .map_err(|_| Unreadable::Broken)?;
    if data.len() as u64 > LARGEST {
        return Err(Unreadable::TooMuch);
    }
    crate::read(data, from, room)
}

/// What the program does when [`WORD`] is the first of its `arguments`: reads
/// the document that is its input, writes down the piece, and ends.
pub fn child(arguments: &[String]) -> ExitCode {
    let numbers: Vec<usize> = arguments
        .iter()
        .skip(1)
        .map_while(|a| a.parse().ok())
        .collect();
    let &[part, at, room, works] = &numbers[..] else {
        return ExitCode::from(64); // EX_USAGE
    };
    if arguments.last().is_none_or(|last| last != HELD) {
        // Started once more when that is done: what gives out the memory has
        // taken some already, which the limit would not count.
        return match hold(works as u64) {
            Ok(()) => {
                let again = std::env::current_exe().map(|program| {
                    std::process::Command::new(program)
                        .args(arguments)
                        .arg(HELD)
                        .exec()
                });
                eprintln!("{again:?}");
                ExitCode::from(71) // EX_OSERR
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(71)
            }
        };
    }
    // Should it break down, nobody gets to see its memory with the document in
    // it: the limit on dumps alone leaves that to whoever collects them.
    let _ = set_dumpable_behavior(DumpableBehavior::NotDumpable);
    let Ok(input) = std::os::fd::AsFd::as_fd(&std::io::stdin()).try_clone_to_owned() else {
        return ExitCode::from(74); // EX_IOERR
    };
    let read = work(File::from(input), Place { part, at }, room);
    let written = serde_json::to_vec(&read)
        .map_err(std::io::Error::from)
        .and_then(|json| std::io::stdout().write_all(&json));
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(74),
    }
}

/// Takes from this process what it does not need to read a document.
fn hold(works: u64) -> std::io::Result<()> {
    // When the machine or the service has no memory left, this is what goes,
    // and not the mailboxes. Not everywhere is there such a file.
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    let at_most = |what: Resource, n: u64| {
        let limit = Rlimit {
            current: Some(n),
            maximum: Some(n),
        };
        setrlimit(what, limit).map_err(std::io::Error::from)
    };
    at_most(Resource::As, MEMORY)?;
    at_most(Resource::Cpu, works)?;
    at_most(Resource::Core, 0)?;
    // It writes no file, and opens few.
    at_most(Resource::Fsize, 0)?;
    at_most(Resource::Nofile, 32)
}
