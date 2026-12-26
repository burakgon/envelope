//! Long work of one person's engine: reading a large file or calendar,
//! unlocking a key, decrypting, pictures. On a server everybody's mailboxes
//! share the processors and the memory, and whoever writes to a person can
//! make such work as long as its limits allow. So it waits for its turn.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;

use futures::FutureExt;
use tokio::sync::{MutexGuard, Semaphore};

use crate::engine::Engine;
use crate::error::{Error, Result};

/// So many pieces of long work run at once in the process: one for each
/// processor, some seconds and some hundred megabytes at the most.
static PLACES: LazyLock<Semaphore> = LazyLock::new(|| {
    let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
    Semaphore::new(processors.max(2))
});

/// From this many bytes on, data is large: reading it takes a noticeable time.
pub(crate) const LARGE: usize = 1 << 20;

/// What a panic of `work` becomes.
fn unreadable() -> Error {
    Error::Other("Envelope could not read this.".into())
}

/// Waits for `work`, which reads what a server sent. A panic in it (data that
/// a parser did not expect) is an error like others. Otherwise it would end
/// the loop it runs in, and nothing would be synchronized until the next
/// start, without a word.
pub(crate) async fn guarded<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    let done = AssertUnwindSafe(work).catch_unwind().await;
    done.unwrap_or_else(|_| Err(unreadable()))
}

/// Does `work` on `len` bytes from outside. When they are many it takes a
/// second or more, and the thread's other tasks go on elsewhere meanwhile.
pub(crate) fn reading<T>(len: usize, work: impl FnOnce() -> T) -> T {
    if len > LARGE {
        crate::uploads::blocking(work)
    } else {
        work()
    }
}

impl Engine {
    /// Does `work`, which computes for long or takes much memory. On a server
    /// it waits until nothing else of this kind is under way for the person,
    /// and there is a place among everybody's. It may use the database, but
    /// must not be waited for by somebody who is using it.
    ///
    /// A panic in it (data from outside that a parser did not expect) is an
    /// error like others.
    pub(crate) async fn heavy<T>(&self, work: impl FnOnce() -> T) -> Result<T> {
        let _turn = match self.hosted {
            // In this order: whoever waits for their own work holds no place.
            true => Some((self.turn.lock().await, PLACES.acquire().await)),
            false => None,
        };
        let work = AssertUnwindSafe(work);
        crate::uploads::blocking(|| catch_unwind(work)).map_err(|_| unreadable())
    }

    /// Waits until the person has no other large file or message in memory,
    /// on a server, and keeps others away while it is held. To be taken before
    /// something is read, and never by [`Engine::heavy`] work.
    pub(crate) async fn large(&self) -> Option<MutexGuard<'_, ()>> {
        match self.hosted {
            true => Some(self.large.lock().await),
            false => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::calendar::tests::engine;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn long_work_waits_for_its_turn() {
        let dir = std::env::temp_dir().join(format!("envelope-heavy-{}", uuid::Uuid::new_v4()));
        let one = engine(&dir.join("one"));
        let counts = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let mut all = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let (engine, counts) = (one.clone(), counts.clone());
            all.spawn(async move {
                let (now, most) = &*counts;
                let work = || {
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    now.fetch_sub(1, Ordering::SeqCst);
                };
                engine.heavy(work).await.unwrap();
            });
        }
        all.join_all().await;
        assert_eq!(counts.1.load(Ordering::SeqCst), 1);
        // Data that a parser did not expect ends that one piece of work.
        assert!(one.heavy(|| panic!("unexpected")).await.is_err());
        assert_eq!(one.heavy(|| 1).await.unwrap(), 1);
        // The same in a loop that synchronizes something.
        let broken = one.clone();
        let round = async move {
            let held = broken.turn.lock().await;
            tokio::task::yield_now().await;
            assert!(
                broken
                    .db
                    .read(|_| -> crate::Result<()> { panic!("unexpected") })
                    .is_err()
            );
            drop(held);
            Ok(())
        };
        assert!(super::guarded(round).await.is_err());
        let write = async {
            one.db
                .write(|_| -> crate::Result<()> { panic!("unexpected") })
        };
        assert!(super::guarded(write).await.is_err());
        // Neither a lock nor a transaction is left behind.
        assert_eq!(
            one.heavy(|| one.calendars().unwrap().len()).await.unwrap(),
            1
        );
        one.db
            .write(|tx| Ok(tx.execute("DELETE FROM events", [])?))
            .unwrap();
        one.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
