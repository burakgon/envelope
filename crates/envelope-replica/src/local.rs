//! What is on this machine's disk, and how far it can be trusted.
//!
//! Beside the database, `<database>-replica` remembers which entry of the
//! history the database file is, so that opening a mailbox where it was last
//! open copies nothing. It is believed only as far as the files bear it out:
//! after a crash anything may be older than it says, and somebody may have
//! opened the database by hand.
//!
//! It is held locked while the database is replicated or restored, which keeps
//! a restore from replacing a database that is open, in another process too.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::entry::{Digest, Header};
use crate::log::{Log, Position, beside, path_of};
use crate::{Error, Result};

/// The newest entry in the store, as somebody saw it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Tail {
    pub header: Header,
    pub digest: Digest,
}

/// Tells whether a file was written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    size: u64,
    seconds: u64,
    nanos: u32,
}

impl Stamp {
    pub fn length(&self) -> u64 {
        self.size
    }

    /// None when there is no such file.
    pub fn of(path: &Path) -> io::Result<Option<Stamp>> {
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let modified = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Ok(Some(Stamp {
            size: meta.len(),
            seconds: modified.as_secs(),
            nanos: modified.subsec_nanos(),
        }))
    }
}

/// The database file without its log is the state after this entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileIs {
    pub seq: u64,
    pub digest: Digest,
    /// The last entry with pages up to it.
    pub changed: u64,
    pub stamp: Stamp,
}

/// A checkpoint that makes the file the state after an entry, from what the
/// log holds up to `log`. Written down before the first page is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Moving {
    pub seq: u64,
    pub digest: Digest,
    pub changed: u64,
    pub log: Position,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct State {
    /// The name of this copy of the database. It gets a new one whenever what
    /// was here gave way to the store, so entries with this name were written
    /// from these files.
    pub copy: Uuid,
    pub file: Option<FileIs>,
    pub moving: Option<Moving>,
    /// Up to here the log went into the file, or at least some of it did.
    #[serde(default)]
    pub used: Option<Position>,
    /// These files have more than the store, but it is not known what. All of
    /// it has to go, for as long as no entry after this number is from here.
    pub unclear: u64,
    /// The files are being replaced, and worth nothing until that is done.
    pub torn: bool,
    /// The newest entry at `seen_at` (unix seconds).
    pub seen: Option<Tail>,
    pub seen_at: u64,
}

impl State {
    pub fn new() -> State {
        State {
            copy: Uuid::now_v7(),
            file: None,
            moving: None,
            used: None,
            unclear: 0,
            torn: false,
            seen: None,
            seen_at: 0,
        }
    }
}

/// How long whoever still uses a database may take to let go of it.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });

/// Written in turn, so that one is good whenever the machine stops.
const SLOT: usize = 4096;
/// Before the text: a hash of what follows, a number that grows, a length.
const SLOT_HEAD: usize = 32 + 8 + 4;

pub(crate) struct StateFile {
    file: File,
    turn: u64,
}

impl StateFile {
    /// Opens the state beside `database`, and waits a moment for whoever still
    /// uses it.
    pub fn open(database: &Path) -> io::Result<(StateFile, Option<State>)> {
        let path = beside(database, "-replica");
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        private(&mut options);
        let file = options.open(&path)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(e)) => return Err(e),
                Err(TryLockError::WouldBlock) if start.elapsed() < PATIENCE => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::ResourceBusy,
                        "the database is still in use on this machine",
                    ));
                }
            }
        }
        let mut bytes = Vec::new();
        (&file).read_to_end(&mut bytes)?;
        let newest = bytes
            .chunks(SLOT)
            .take(2)
            .filter_map(parse)
            .max_by_key(|(turn, _)| *turn);
        let (turn, state) = newest.map_or((0, None), |(turn, state)| (turn, Some(state)));
        if bytes.is_empty() {
            // Its name must be on the disk before what it says matters.
            sync_directory(&path)?;
        }
        Ok((StateFile { file, turn }, state))
    }

    /// Writes the state, for good when it returns.
    pub fn write(&mut self, state: &State) -> io::Result<()> {
        let turn = self.turn + 1;
        let text = serde_json::to_vec(state)?;
        if SLOT_HEAD + text.len() > SLOT {
            return Err(io::Error::other("the state of the replica is too long"));
        }
        let mut slot = vec![0; SLOT];
        slot[32..40].copy_from_slice(&turn.to_be_bytes());
        slot[40..SLOT_HEAD].copy_from_slice(&(text.len() as u32).to_be_bytes());
        slot[SLOT_HEAD..SLOT_HEAD + text.len()].copy_from_slice(&text);
        let hash = Digest::of(&slot[32..]);
        slot[..32].copy_from_slice(&hash.0);
        let mut file = &self.file;
        file.seek(SeekFrom::Start(turn % 2 * SLOT as u64))?;
        file.write_all(&slot)?;
        file.sync_data()?;
        self.turn = turn;
        Ok(())
    }
}

fn parse(slot: &[u8]) -> Option<(u64, State)> {
    if slot.len() != SLOT || Digest::of(&slot[32..]).0 != slot[..32] {
        return None;
    }
    let turn = u64::from_be_bytes(slot[32..40].try_into().ok()?);
    let len = u32::from_be_bytes(slot[40..SLOT_HEAD].try_into().ok()?) as usize;
    let text = slot.get(SLOT_HEAD..SLOT_HEAD.checked_add(len)?)?;
    Some((turn, serde_json::from_slice(text).ok()?))
}

/// Files with somebody's mail are for this user only.
pub(crate) fn private(options: &mut OpenOptions) {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    #[cfg(not(unix))]
    let _ = options;
}

/// Makes a file's name (new, changed or gone) as durable as what is in it.
pub(crate) fn sync_directory(file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let directory = match file.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        File::open(directory)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

/// The copy of a database on this disk.
pub(crate) struct Local {
    pub copy: Uuid,
    /// File and log together are a database, as SQLite left it.
    sound: bool,
    pub torn: bool,
    pub file: Option<FileIs>,
    unclear: u64,
    log: Option<Log>,
}

/// Where the changes begin that the store does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ahead {
    /// After this position in the log.
    Log(Position),
    /// At the start of the log, whichever it is: the file has what is stored.
    File,
    /// There is no telling, so the store needs all of it.
    Unclear,
}

impl Local {
    /// Looks at the files of `database` with what was remembered about them.
    /// None when there is nothing, or nothing known about it.
    pub fn look(database: &Path, state: Option<&State>) -> io::Result<Option<Local>> {
        let (Some(state), Some(stamp)) = (state, Stamp::of(database)?) else {
            return Ok(None);
        };
        let log_path = path_of(database);
        let log = Log::open(&log_path)?;
        let mut sound = !state.torn;
        // Somebody else's checkpoint, or anything else that wrote to the file,
        // shows in its stamp.
        let mut file = state.file.clone().filter(|file| file.stamp == stamp);
        if let Some(moving) = &state.moving {
            let becomes = FileIs {
                seq: moving.seq,
                digest: moving.digest,
                changed: moving.changed,
                stamp,
            };
            let length = Stamp::of(&log_path)?.map(|s| s.size);
            (file, sound) = match (length, &log) {
                // The log is emptied once all of it is in the file, and then
                // the next one has other salts.
                (Some(0), _) => (Some(becomes), sound),
                (_, Some(log)) if log.salt() != moving.log.salt => (Some(becomes), sound),
                // It did not get that far. Together they are complete.
                (_, Some(log)) if log.contains(&moving.log)? => (None, sound),
                // The file may be anything between two states.
                _ => (None, false),
            };
        }
        // SQLite puts the log over the file, so as long as it is this log it
        // has to have all that went in. SQLite makes sure that the disk has it
        // before; but disks lose what they said they have, and people delete
        // files. What is left would hide newer pages behind older ones.
        if let (Some(used), Some(log)) = (&state.used, &log)
            && log.salt() == used.salt
            && !log.contains(used)?
        {
            sound = false;
        }
        Ok(Some(Local {
            copy: state.copy,
            sound,
            torn: state.torn,
            file: file.filter(|_| sound),
            unclear: state.unclear,
            log,
        }))
    }

    /// Fails when the files are not a database. That is no harm as long as the
    /// store has it, but nothing may be made of them.
    pub fn sound(&self) -> Result<()> {
        self.sound.then_some(()).ok_or_else(|| {
            Error::Damaged(
                "the database on this machine is incomplete, and the store has none".into(),
            )
        })
    }

    /// 0 when only the database itself knows.
    pub fn page_size(&self) -> u32 {
        self.log.as_ref().map_or(0, |log| log.page_size as u32)
    }

    /// Whether this copy has everything up to `tail`, and nobody else went on
    /// from there; and then, what it has that the store does not.
    pub fn ahead_of(&self, tail: &Tail) -> io::Result<Option<Ahead>> {
        let stored = &tail.header;
        if !self.sound {
            return Ok(None);
        }
        if stored.copy != self.copy {
            // Somebody else wrote it, but it is exactly what was restored.
            let same = |f: &FileIs| f.seq == stored.seq && f.digest == tail.digest;
            return Ok(self.file.as_ref().is_some_and(same).then_some(Ahead::File));
        }
        // It was written from these files. The log is the best witness: its
        // checksums cover all that is before that place. When it is the same
        // log and does not get there, the power took what the store still has.
        if let (Some(end), Some(log)) = (&stored.log, &self.log)
            && log.salt() == end.salt
        {
            return Ok(log.contains(end)?.then_some(Ahead::Log(*end)));
        }
        if stored.changed == 0 || stored.seq <= self.unclear || self.file_after(tail) {
            return Ok(Some(Ahead::Unclear));
        }
        // The log started over since, with all of the old one in the file. When
        // the file is older than what is stored, that was from the new one, and
        // is gone.
        let same = |f: &FileIs| f.changed == stored.changed;
        Ok(self.file.as_ref().is_some_and(same).then_some(Ahead::File))
    }

    /// Whether the file is already what an entry was to make it that never
    /// got into the store, or not in this version.
    pub fn file_after(&self, tail: &Tail) -> bool {
        self.file.as_ref().is_some_and(|file| {
            file.seq > tail.header.seq || file.seq == tail.header.seq && file.digest != tail.digest
        })
    }
}

/// Makes sure that what is in the log of `database` stays there. Until then
/// only as much of it is certain as is in the store too.
pub(crate) fn sync_log(database: &Path) -> io::Result<()> {
    match OpenOptions::new().write(true).open(path_of(database)) {
        Ok(log) => log.sync_data(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Files that a restore leaves when it is interrupted.
pub(crate) fn unfinished(database: &Path) -> PathBuf {
    beside(database, "-restoring")
}
