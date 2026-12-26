//! What rooms need of replication. `envelope-replica` does it; between the
//! two is a seam, so that tests can have a store that fails at any step, and a
//! database that starts replicating before the engine is there.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use envelope_core::db::Db;
use envelope_replica::{Error, Replica, Result, Source};
use object_store::ObjectStore;
use object_store::path::Path as ObjectPath;
use parking_lot::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

/// The copies of everybody's databases.
#[async_trait]
pub(crate) trait Copies: Send + Sync + 'static {
    /// Brings the database at `to` to its newest state. False only when the
    /// store says that it has none.
    async fn restore(&self, user: Uuid, to: &Path) -> Result<bool>;

    /// Starts replicating; no other machine does any more.
    async fn attach(&self, user: Uuid, writer: Arc<Writer>) -> Result<Arc<dyn Copying>>;

    async fn erase(&self, user: Uuid) -> Result<()>;
}

/// The replication of one open database.
#[async_trait]
pub(crate) trait Copying: Send + Sync + 'static {
    fn changed(&self);
    fn urgent(&self);
    /// `Ok` only when everything committed before is in the store: things are
    /// done on the strength of it that must not be done twice. So it fails once
    /// this is closed, or closing, as nobody can say so any more.
    async fn flush(&self) -> Result<()>;
    /// Copies what is left and stops.
    async fn close(&self) -> Result<()>;
    /// Stops, whatever is not copied: nobody wants it any more. What is being
    /// stored right now gets a moment to end.
    async fn stop(&self);
    /// Resolves when another machine took the database over.
    async fn fenced(&self);
    /// The longest a change has waited to be copied.
    fn behind(&self) -> Duration;
}

/// The connection that writes a database. Replication starts with one of its
/// own, before anything runs in the mailbox, and goes on with the engine's.
pub(crate) struct Writer {
    path: PathBuf,
    db: Mutex<Db>,
}

impl Writer {
    pub fn new(path: PathBuf, db: Db) -> Writer {
        Writer {
            path,
            db: Mutex::new(db),
        }
    }

    /// Not to be kept: it stays open for as long.
    pub fn db(&self) -> Db {
        self.db.lock().clone()
    }

    /// Hands over to the database that `start` opens. Nothing is copied while
    /// it does, so there are never two writers for replication.
    pub fn hand_over<T, E>(
        &self,
        start: impl FnOnce() -> std::result::Result<T, E>,
        db: impl FnOnce(&T) -> Db,
    ) -> std::result::Result<T, E> {
        let mut current = self.db.lock();
        let started = start()?;
        *current = db(&started);
        Ok(started)
    }
}

impl Source for Writer {
    fn path(&self) -> &Path {
        &self.path
    }

    fn with_writer(&self, f: &mut dyn FnMut(&rusqlite::Connection)) {
        self.db.lock().with_writer(|c| f(c));
    }
}

/// Where a person's things are in the store.
pub(crate) fn place(user: Uuid) -> ObjectPath {
    ObjectPath::from(user.to_string())
}

fn replica_place(user: Uuid) -> ObjectPath {
    place(user).join("mailbox")
}

/// `envelope-replica` on an object store.
pub(crate) struct InStore {
    pub store: Arc<dyn ObjectStore>,
}

#[async_trait]
impl Copies for InStore {
    async fn restore(&self, user: Uuid, to: &Path) -> Result<bool> {
        envelope_replica::restore(&*self.store, &replica_place(user), to).await
    }

    async fn attach(&self, user: Uuid, writer: Arc<Writer>) -> Result<Arc<dyn Copying>> {
        let replica = Replica::attach(
            self.store.clone(),
            replica_place(user),
            writer,
            envelope_replica::Config::default(),
        )
        .await?;
        Ok(Arc::new(Running(Mutex::new(State::On(Arc::new(replica))))))
    }

    async fn erase(&self, user: Uuid) -> Result<()> {
        envelope_replica::erase(&*self.store, &replica_place(user)).await
    }
}

/// A replica until it is closed.
struct Running(Mutex<State>);

enum State {
    On(Arc<Replica>),
    /// Closing or closed. Since when a change waits that is not known to have
    /// got to the store, if there is one.
    Ended(Option<Instant>),
}

impl Running {
    fn replica(&self) -> Option<Arc<Replica>> {
        match &*self.0.lock() {
            State::On(replica) => Some(replica.clone()),
            State::Ended(_) => None,
        }
    }

    /// Takes the replica out: from here on nobody else gets it.
    fn end(&self) -> Option<Arc<Replica>> {
        let state = &mut *self.0.lock();
        let State::On(replica) = state else {
            return None;
        };
        let replica = replica.clone();
        let behind = replica.behind();
        *state = State::Ended((!behind.is_zero()).then(|| Instant::now() - behind));
        Some(replica)
    }
}

fn ended() -> Error {
    Error::Io(std::io::Error::other("replication has ended"))
}

#[async_trait]
impl Copying for Running {
    fn changed(&self) {
        if let State::On(replica) = &*self.0.lock() {
            replica.changed();
        }
    }

    fn urgent(&self) {
        if let State::On(replica) = &*self.0.lock() {
            replica.urgent();
        }
    }

    async fn flush(&self) -> Result<()> {
        self.replica().ok_or_else(ended)?.flush().await
    }

    async fn close(&self) -> Result<()> {
        // What takes long is done while others can still use it. When it fails,
        // closing is another try.
        if let Err(e) = self.flush().await {
            tracing::debug!("the last changes are not copied yet: {e}");
        }
        let mut replica = self.end().ok_or_else(ended)?;
        // Whoever flushes or waits for a fence right now lets go in a moment.
        for _ in 0..500 {
            match Arc::try_unwrap(replica) {
                Ok(replica) => {
                    replica.close().await?;
                    *self.0.lock() = State::Ended(None);
                    return Ok(());
                }
                Err(shared) => replica = shared,
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        replica.flush().await?;
        Err(Error::Damaged("the replica is still in use".into()))
    }

    async fn stop(&self) {
        // Closing takes the replica out of here as soon as it is stored, and
        // dropped with this it ends at once.
        let closed = tokio::time::timeout(Duration::from_secs(3), self.close()).await;
        if closed.is_err() {
            drop(self.end());
        }
    }

    async fn fenced(&self) {
        match self.replica() {
            Some(replica) => replica.fenced().await,
            None => std::future::pending().await,
        }
    }

    fn behind(&self) -> Duration {
        match &*self.0.lock() {
            State::On(replica) => replica.behind(),
            State::Ended(since) => since.map_or(Duration::ZERO, |since| since.elapsed()),
        }
    }
}
