//! Room for what other servers answer. One answer has its limit
//! ([`crate::answer_limit`]), but a server of ours holds thousands of
//! connections, and a stranger can put dozens of them on a mail server of
//! their own that sends all it may at once, and then a byte every minute.
//!
//! So what answers hold is counted: together, and for each mailbox. One that
//! finds no room left waits for one of a few places, with which it may grow
//! as far as any; a mailbox gets one of these at a time. And whatever holds
//! room has a few minutes to come to its end.
//!
//! Room is held until what was read is dropped, not only until it is there:
//! what waits to be stored takes up memory as well. So do away with one
//! large answer before waiting for the next.

use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::AbortHandle;
use tokio::time::{Instant, timeout, timeout_at};

use crate::is_limited;

const MIB: usize = 1024 * 1024;

/// Most answers are smaller than this, and not counted.
const FREE: usize = MIB / 16;
/// What the answers for one mailbox hold together without a place, and those
/// for all of them.
const OWN: usize = 16 * MIB;
const ALL: usize = 256 * MIB;
/// The last part of it is for mailboxes that hold no more than this. So a
/// dozen that take all they can do not keep the others from their mail.
const LITTLE: usize = MIB;
const LAST: usize = 64 * MIB;
/// How many answers may grow beyond that at the same time.
const PLACES: usize = 6;
/// How long an answer may hold room on its way, and how long it waits for a
/// place. Whoever keeps what they read loses the place a minute later.
const TIME: Duration = Duration::from_secs(5 * 60);
const KEEP: Duration = Duration::from_secs(6 * 60);
/// Without a place it has longer, as long as this much of it comes in a second.
const STEADY: usize = MIB / 32;
const PATIENCE: Duration = Duration::from_secs(10 * 60);

static HELD: AtomicUsize = AtomicUsize::new(0);
static LARGE: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(PLACES)));

/// Whose connections they are: those of one mailbox.
#[derive(Clone)]
pub struct Owner(Arc<Own>);

struct Own {
    held: AtomicUsize,
    place: Arc<Semaphore>,
}

tokio::task_local! {
    static OWNER: Owner;
}

/// Connections nobody said the owner of. All of them have the room of one
/// mailbox, so that forgetting to say it gains nothing. But then one person
/// can keep others waiting, so it must not happen.
static NOBODY: LazyLock<Owner> = LazyLock::new(Owner::new);

impl Default for Owner {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Owner({} bytes)", self.0.held.load(SeqCst))
    }
}

impl Owner {
    pub fn new() -> Owner {
        Owner(Arc::new(Own {
            held: AtomicUsize::new(0),
            place: Arc::new(Semaphore::new(1)),
        }))
    }

    /// Runs `task` as the owner's: what it reads takes of the owner's room.
    pub fn run<F: Future>(self, task: F) -> impl Future<Output = F::Output> {
        OWNER.scope(self, task)
    }

    fn of_this_task() -> Owner {
        OWNER
            .try_with(Owner::clone)
            .unwrap_or_else(|_| NOBODY.clone())
    }
}

/// Why an answer got no more room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoRoom {
    /// It held room for minutes and did not come to an end.
    Endless,
    /// Others held all of it for as long as one can wait.
    Crowded,
}

impl fmt::Display for NoRoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoRoom::Endless => "a large answer did not come to its end",
            NoRoom::Crowded => "too many large answers at this moment",
        })
    }
}

impl std::error::Error for NoRoom {}

/// What one answer holds, or the answers to one command. It is given back
/// when this is dropped: keep it for as long as what was read.
#[derive(Debug)]
pub struct Room {
    owner: Owner,
    held: usize,
    place: Option<Place>,
    until: Option<Instant>,
}

/// One of the places, for a time.
#[derive(Debug)]
struct Place(AbortHandle);

impl Place {
    fn of(permits: [OwnedSemaphorePermit; 2]) -> Place {
        let keep = tokio::spawn(async move {
            tokio::time::sleep(KEEP).await;
            drop(permits);
        });
        Place(keep.abort_handle())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

impl Room {
    /// None yet, for the owner of this task.
    pub fn new() -> Room {
        Room {
            owner: Owner::of_this_task(),
            held: 0,
            place: None,
            until: None,
        }
    }

    /// Makes room for `bytes` in all. Waits if there is none; call it before
    /// reading more, so that nothing read is lost when nobody waits any longer.
    pub async fn grow(&mut self, bytes: usize) -> Result<(), NoRoom> {
        if bytes <= FREE {
            // Something new, if there was more of it before.
            self.clear();
            return Ok(());
        }
        if self.place.is_some() || !is_limited() {
            return Ok(());
        }
        if self.until.is_none() {
            self.until = Some(Instant::now() + TIME);
            if Arc::ptr_eq(&self.owner.0, &NOBODY.0) {
                tracing::warn!("a large answer nobody said the owner of: see Owner::run");
            }
        }
        // In steps, or every few bytes would be counted for themselves.
        if self.take(bytes.next_multiple_of(FREE)) {
            return Ok(());
        }
        let own = self.owner.0.place.clone();
        let place = timeout(PATIENCE, async {
            // First among the owner's, so that these do not queue for all.
            let own = own.acquire_owned().await.ok()?;
            Some([own, LARGE.clone().acquire_owned().await.ok()?])
        });
        self.place = place.await.ok().flatten().map(Place::of);
        if self.place.is_none() {
            return Err(NoRoom::Crowded);
        }
        self.until = Some(Instant::now() + TIME);
        self.give_back();
        Ok(())
    }

    fn take(&mut self, bytes: usize) -> bool {
        let more = bytes.saturating_sub(self.held);
        let add = |held: &AtomicUsize, most: usize| {
            let fits = |now: usize| now.checked_add(more).filter(|sum| *sum <= most);
            held.try_update(SeqCst, SeqCst, fits)
        };
        let Ok(before) = add(&self.owner.0.held, OWN) else {
            return false;
        };
        let little = before + more <= LITTLE;
        if add(&HELD, if little { ALL } else { ALL - LAST }).is_err() {
            self.owner.0.held.fetch_sub(more, SeqCst);
            return false;
        }
        self.held += more;
        true
    }

    fn give_back(&mut self) {
        self.owner.0.held.fetch_sub(self.held, SeqCst);
        HELD.fetch_sub(self.held, SeqCst);
        self.held = 0;
    }

    /// Waits for more of the answer, for as long as it may hold room.
    pub async fn wait<F: Future>(&self, more: F) -> Result<F::Output, NoRoom> {
        match self.until {
            None => Ok(more.await),
            Some(until) => timeout_at(until, more).await.map_err(|_| NoRoom::Endless),
        }
    }

    /// `bytes` more of the answer came.
    pub fn came(&mut self, bytes: usize) {
        if self.place.is_none()
            && let Some(until) = &mut self.until
        {
            *until += Duration::from_secs(1).mul_f64(bytes as f64 / STEADY as f64);
        }
    }

    /// The answer is no longer there.
    pub fn clear(&mut self) {
        self.give_back();
        self.place = None;
        self.until = None;
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.give_back();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: they would take each other's room.
    #[tokio::test(start_paused = true)]
    async fn nobody_holds_all_the_room() {
        crate::set_reach(crate::Reach::Public);
        let quick = Duration::from_millis(1);

        // Of one mailbox the small answers fit together, and one large one.
        let one = Owner::new();
        let of_one = async || one.clone().run(async { Room::new() }).await;
        let mut small = of_one().await;
        small.grow(10 * MIB).await.unwrap();
        let mut large = of_one().await;
        large.grow(7 * MIB).await.unwrap();
        assert!(large.place.is_some());
        large.grow(60 * MIB).await.unwrap();
        let mut other = of_one().await;
        other.grow(5 * MIB).await.unwrap();
        assert!(timeout(quick, other.grow(7 * MIB)).await.is_err());
        // What needs no more than the others goes on beside it.
        other.grow(6 * MIB).await.unwrap();
        drop(large);
        other.grow(7 * MIB).await.unwrap();
        assert_eq!(one.0.held.load(SeqCst), 10 * MIB);
        drop((small, other));
        assert_eq!(one.0.held.load(SeqCst), 0);

        // A stream that goes on holds only what is not complete yet.
        let mut stream = of_one().await;
        stream.grow(20 * MIB).await.unwrap();
        stream.grow(FREE).await.unwrap();
        assert!(stream.place.is_none() && stream.until.is_none());

        // Many mailboxes: six large ones, and the seventh waits its turn.
        let mut rooms = Vec::new();
        for _ in 0..PLACES {
            let mut room = Owner::new().run(async { Room::new() }).await;
            room.grow(20 * MIB).await.unwrap();
            rooms.push(room);
        }
        let mut seventh = Owner::new().run(async { Room::new() }).await;
        assert!(timeout(quick, seventh.grow(20 * MIB)).await.is_err());
        seventh.grow(10 * MIB).await.unwrap();
        rooms.pop();
        seventh.grow(20 * MIB).await.unwrap();
        rooms.push(seventh);

        // And all the small ones together have an end, too.
        let mut full = 0;
        for _ in 0..40 {
            let mut room = Owner::new().run(async { Room::new() }).await;
            if timeout(quick, room.grow(10 * MIB)).await.is_err() {
                full += 1;
            }
            rooms.push(room);
        }
        assert_eq!(full, 40 - (ALL - LAST) / (10 * MIB));
        let mut tiny = Room::new();
        tiny.grow(FREE).await.unwrap();
        // But not for those who need little, until very many of them do.
        let mut rest = Owner::new().run(async { Room::new() }).await;
        rest.grow((ALL - LAST) % (10 * MIB)).await.unwrap();
        rooms.push(rest);
        for _ in 0..LAST / LITTLE {
            let mut room = Owner::new().run(async { Room::new() }).await;
            room.grow(LITTLE).await.unwrap();
            assert!(timeout(quick, room.grow(2 * LITTLE)).await.is_err());
            rooms.push(room);
        }
        assert_eq!(HELD.load(SeqCst), ALL);

        // Whoever holds room has to come to an end, with a place or without.
        for room in [&rooms[0], &rooms[PLACES]] {
            let never = room.wait(std::future::pending::<()>());
            assert_eq!(never.await, Err(NoRoom::Endless));
        }
        // It takes longer if it comes steadily, but not with a place.
        let start = Instant::now();
        for (room, more) in [(0, 0), (PLACES, 60)] {
            rooms[room].until = Some(start + TIME);
            rooms[room].came(60 * STEADY);
            let left = rooms[room].until.unwrap() - start - TIME;
            assert_eq!(left, Duration::from_secs(more));
        }
        // What was read and is kept keeps its place for a while only.
        let start = Instant::now();
        let mut waiting = Owner::new().run(async { Room::new() }).await;
        waiting.grow(20 * MIB).await.unwrap();
        assert!(start.elapsed() < KEEP + quick);
        rooms.push(waiting);
        rooms.clear();
        assert_eq!(HELD.load(SeqCst), 0);
        tokio::task::yield_now().await;
        assert_eq!(LARGE.available_permits(), PLACES);
    }
}
