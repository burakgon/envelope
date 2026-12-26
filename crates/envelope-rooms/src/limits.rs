//! What one person may keep busy at once. Everything here is per person: how
//! much one does never decides how fast the others are answered.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use envelope_cloud::Error;
use parking_lot::Mutex;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::room::blocking;

/// Requests under way, those waiting for their turn included, until somebody
/// has taken their answer.
const REQUESTS: usize = 64;
/// Commands running. What takes longer than [`QUICK`] and waits for a mail
/// server rather than for the processor moves over to the slow ones.
const RUNNING: usize = 4;
const SLOW: usize = 12;
pub(crate) const QUICK: Duration = Duration::from_secs(1);
/// Commands running that answer with whole messages, for one person and for
/// all together. These have up to 64 MB of text in memory, three times over.
/// They may get it from mail servers first, slowly: nobody waits longer than
/// [`A_MOMENT`] for the others, who are waiting themselves then.
const MESSAGES: usize = 2;
pub(crate) const MESSAGES_FOR_ALL: usize = 4;
pub(crate) const A_MOMENT: Duration = Duration::from_secs(3);
/// Answers in memory that nobody has taken yet, in KiB: those of a person, and
/// of all together those over a quarter of a megabyte. A command keeps its
/// place until there is room for what it answered.
const ANSWERS: usize = 64 * 1024;
pub(crate) const ANSWERS_FOR_ALL: usize = 512 * 1024;
const LARGE_ANSWER: usize = 256 * 1024;
/// Requests with more than a megabyte of body, drafts with pictures in them:
/// one at a time for a person, and this many for all together while they are
/// worked on, since that is done in memory. Until then they are on the disk.
const LARGE: usize = 1;
pub(crate) const LARGE_FOR_ALL: usize = 4;
/// A body must be here within this, unless it is a file.
pub(crate) const ARRIVES: Duration = Duration::from_secs(5 * 60);
const UPLOADS: usize = 4;
/// Files and pictures on their way to browsers, and requests for these. A
/// message can have a hundred pictures, and a browser asks for all at once.
const FILES_OUT: usize = 16;
const FILES_ASKED: usize = 512;
const AI_RUNS: usize = 4;
/// Notifications on their way. Browsers say where they go, and a person's own
/// mail server could ask for any number of them.
const NOTIFICATIONS: usize = 16;
/// Sign-ins with Google or Microsoft begun and not ended.
pub(crate) const SIGN_INS: usize = 10;
pub(crate) const STREAMS: usize = 20;
/// Connections of these, with those that nobody reads any more.
const LISTENING: usize = 3 * STREAMS;
/// Browsers that get notifications.
pub(crate) const PUSH_TARGETS: usize = 30;
/// Within ten minutes: passwords tried at mail servers, and addresses looked
/// up. All of that comes from our address. One that is used to guess other
/// people's passwords gets blocked, and then nobody's mail comes in.
const TRIES: usize = 20;
const LOOKUPS: usize = 60;
const TRIED: Duration = Duration::from_secs(10 * 60);

/// Sizes of request bodies.
pub(crate) const BODY: usize = 1024 * 1024;
pub(crate) const LARGE_BODY: usize = 40 * 1024 * 1024;
/// Of the small requests: where to send notifications, what is in front.
pub(crate) const SMALL_BODY: usize = 16 * 1024;
pub(crate) const FILE: u64 = 50 * 1024 * 1024;

pub(crate) struct Limits {
    requests: Arc<Semaphore>,
    running: Arc<Semaphore>,
    slow: Arc<Semaphore>,
    messages: Arc<Semaphore>,
    answers: Arc<Semaphore>,
    large: Arc<Semaphore>,
    uploads: Arc<Semaphore>,
    files_out: Arc<Semaphore>,
    files_asked: Arc<Semaphore>,
    listening: Arc<Semaphore>,
    ai: Arc<Semaphore>,
    notifications: Arc<Semaphore>,
    pub tries: Often,
    pub lookups: Often,
}

/// Held while something counts against a limit.
pub(crate) type Permit = OwnedSemaphorePermit;
/// The same against one of the person's, and maybe some more.
pub(crate) type Kept = (Permit, Option<Permit>);
/// What a command keeps until there is room for its answer: its place, and
/// what else it needed.
pub(crate) type Places = (Permit, Vec<Permit>);

impl Default for Limits {
    fn default() -> Limits {
        let of = |n| Arc::new(Semaphore::new(n));
        Limits {
            requests: of(REQUESTS),
            running: of(RUNNING),
            slow: of(SLOW),
            messages: of(MESSAGES),
            answers: of(ANSWERS),
            large: of(LARGE),
            uploads: of(UPLOADS),
            files_out: of(FILES_OUT),
            files_asked: of(FILES_ASKED),
            listening: of(LISTENING),
            ai: of(AI_RUNS),
            notifications: of(NOTIFICATIONS),
            tries: Often::new(TRIES),
            lookups: Often::new(LOOKUPS),
        }
    }
}

fn now(of: &Arc<Semaphore>) -> Result<Permit, Error> {
    of.clone().try_acquire_owned().map_err(|_| Error::TooMany)
}

/// Waits for a place.
pub(crate) async fn turn(of: &Arc<Semaphore>) -> Permit {
    turns(of, 1).await
}

/// Waits for a place, but only for [`A_MOMENT`].
pub(crate) async fn soon(of: &Arc<Semaphore>) -> Option<Permit> {
    tokio::time::timeout(A_MOMENT, turn(of)).await.ok()
}

async fn turns(of: &Arc<Semaphore>, n: u32) -> Permit {
    match of.clone().acquire_many_owned(n).await {
        Ok(permit) => permit,
        // Never closed.
        Err(_) => std::future::pending().await,
    }
}

impl Limits {
    pub fn request(&self) -> Result<Permit, Error> {
        now(&self.requests)
    }

    pub fn upload(&self) -> Result<Permit, Error> {
        now(&self.uploads)
    }

    pub fn ai(&self) -> Result<Permit, Error> {
        now(&self.ai)
    }

    pub fn listening(&self) -> Result<Permit, Error> {
        now(&self.listening)
    }

    pub fn notification(&self) -> Result<Permit, Error> {
        now(&self.notifications)
    }

    /// Waits for its turn to give a file out, unless too many wait already.
    pub async fn file_out(&self) -> Result<(Permit, Permit), Error> {
        let asked = now(&self.files_asked)?;
        Ok((turn(&self.files_out).await, asked))
    }

    /// Waits for room for a large body.
    pub async fn large(&self) -> Permit {
        turn(&self.large).await
    }

    /// Waits for a place to run a command that answers with whole messages; the
    /// one among all people's comes last, with [`soon`].
    pub async fn message(&self) -> Permit {
        turn(&self.messages).await
    }

    /// Waits for room in memory for an answer of so many bytes, also in that of
    /// all people when it is a large one. One larger than all the room there is
    /// takes all of it.
    pub async fn answer(&self, bytes: usize, of_all: &Arc<Semaphore>) -> Kept {
        let room = |most: usize| bytes.div_ceil(1024).clamp(1, most) as u32;
        let own = turns(&self.answers, room(ANSWERS)).await;
        let of_all = match bytes > LARGE_ANSWER {
            true => Some(turns(of_all, room(ANSWERS_FOR_ALL)).await),
            false => None,
        };
        (own, of_all)
    }

    /// Waits for a place to run a command.
    pub async fn place(&self) -> Permit {
        turn(&self.running).await
    }

    /// Does something for this person on a thread. It has its place until it is
    /// done, also when whoever asked has gone: somebody who comes and goes would
    /// have all the threads of the server else.
    pub async fn on_a_thread<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let place = self.place().await;
        blocking(move || {
            let _place = place;
            work()
        })
        .await
    }

    /// Runs a command at its place, and gives the place back with what came of
    /// it. One that `waits` for others leaves it to the next after a while,
    /// when there is another. What works on a thread of its own does not: with
    /// some more of those the threads of the whole server would be this
    /// person's.
    pub async fn run<T>(
        &self,
        place: Permit,
        waits: bool,
        command: impl Future<Output = T>,
    ) -> (T, Permit) {
        tokio::pin!(command);
        if waits {
            if let Ok(done) = tokio::time::timeout(QUICK, &mut command).await {
                return (done, place);
            }
            // Many slow ones already? Then this one keeps its place.
            if let Ok(slow) = now(&self.slow) {
                drop(place);
                return (command.await, slow);
            }
        }
        (command.await, place)
    }
}

/// Counts how often something was done lately.
pub(crate) struct Often {
    most: usize,
    lately: Mutex<VecDeque<Instant>>,
}

impl Often {
    fn new(most: usize) -> Often {
        Often {
            most,
            lately: Mutex::default(),
        }
    }

    /// Once more; false when that is too often.
    pub fn again(&self) -> bool {
        let now = Instant::now();
        let mut lately = self.lately.lock();
        while lately.front().is_some_and(|at| now - *at >= TRIED) {
            lately.pop_front();
        }
        let fine = lately.len() < self.most;
        if fine {
            lately.push_back(now);
        }
        fine
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn whoever_goes_away_leaves_no_thread_behind() {
        let limits = Arc::new(Limits::default());
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for _ in 0..RUNNING {
            let wait = wait.clone();
            let work = limits.on_a_thread(move || {
                let _ = wait.lock().recv();
                Ok(())
            });
            // Dropped once it runs.
            assert!(
                tokio::time::timeout(Duration::from_millis(50), work)
                    .await
                    .is_err()
            );
        }
        let next = tokio::time::timeout(Duration::from_millis(50), limits.place());
        assert!(next.await.is_err(), "all are at work still");
        drop(go);
        drop(limits.place().await);
    }

    #[tokio::test(start_paused = true)]
    async fn slow_commands_make_room_for_quick_ones_but_not_for_ever() {
        for (waits, soon, later) in [
            (true, 2 * RUNNING, RUNNING + SLOW),
            // Each of these has a thread of the server's.
            (false, RUNNING, RUNNING),
        ] {
            let limits = Arc::new(Limits::default());
            let running = Arc::new(AtomicUsize::new(0));
            for _ in 0..40 {
                let (limits, running) = (limits.clone(), running.clone());
                tokio::spawn(async move {
                    let place = limits.place().await;
                    let work = async {
                        running.fetch_add(1, Ordering::SeqCst);
                        std::future::pending::<()>().await
                    };
                    limits.run(place, waits, work).await
                });
            }
            tokio::time::sleep(QUICK / 2).await;
            assert_eq!(running.load(Ordering::SeqCst), RUNNING);
            tokio::time::sleep(QUICK).await;
            assert_eq!(running.load(Ordering::SeqCst), soon);
            tokio::time::sleep(QUICK * 10).await;
            assert_eq!(running.load(Ordering::SeqCst), later);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_waits_for_room_and_the_largest_gets_all_there_is() {
        let (limits, other) = (Limits::default(), Limits::default());
        let of_all = Arc::new(Semaphore::new(ANSWERS_FOR_ALL));
        let small = limits.answer(1, &of_all).await;
        let huge = limits.answer(ANSWERS_FOR_ALL * 1024 * 10, &of_all);
        tokio::pin!(huge);
        let wait = Duration::from_secs(60);
        assert!(tokio::time::timeout(wait, &mut huge).await.is_err());
        drop(small);
        let huge = huge.await;
        let waits = tokio::time::timeout(wait, limits.answer(1, &of_all));
        assert!(waits.await.is_err());
        // Others wait for that one as well, but not with what is small.
        let waits = tokio::time::timeout(wait, other.answer(LARGE_ANSWER + 1, &of_all));
        assert!(waits.await.is_err());
        drop(other.answer(LARGE_ANSWER, &of_all).await);
        drop(huge);
        drop(limits.answer(1, &of_all).await);
        drop(other.answer(LARGE_ANSWER + 1, &of_all).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_password_can_be_tried_so_often_and_later_again() {
        let limits = Limits::default();
        for _ in 0..TRIES {
            assert!(limits.tries.again());
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        assert!(!limits.tries.again());
        assert!(limits.lookups.again(), "they count apart");
        tokio::time::advance(TRIED - Duration::from_secs(TRIES as u64)).await;
        assert!(limits.tries.again(), "the first one is ten minutes ago");
        assert!(!limits.tries.again(), "but the second is not");
    }
}
