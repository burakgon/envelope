//! Runs the mailboxes of Envelope Cloud: one engine per person, on their own
//! encrypted and replicated database, with the routes that devices use it by.
//!
//! - [`rooms`]: which mailboxes are open; opening, closing and deleting them.
//! - [`runs`]: what the server remembers when it breaks off.
//! - [`memory`], [`limits`]: how much there is, and what one person may take.
//! - [`room`]: one of them.
//! - [`copies`]: what replication has to do.
//! - [`events`], [`push`], [`apple`]: telling devices what happens.
//! - [`http`]: the routes (ROUTES.md).

mod apple;
mod commands;
mod content;
mod copies;
mod disk;
mod events;
mod http;
mod keys;
mod limits;
mod memory;
mod push;
mod repeats;
mod room;
mod rooms;
mod runs;
mod sign_ins;
mod slip;
#[cfg(test)]
mod tests;
mod told;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use envelope_cloud::{Directory, Mailbox, Mailboxes, Result};
use object_store::ObjectStore;
use url::Url;
use uuid::Uuid;

use crate::apple::Apple;
use crate::commands::Api;
use crate::copies::InStore;
use crate::push::Pusher;
use crate::rooms::{Inner, Timing};

#[derive(Clone)]
pub struct Config {
    /// Mailboxes on this machine: `<user id>/{data,cache}`.
    pub data_dir: PathBuf,
    /// Where they are replicated to: `<user id>/…`.
    pub store: Arc<dyn ObjectStore>,
    pub public_url: Url,
    /// Signs web push messages (P-256 private key, base64url); no push without.
    pub vapid_private_key: Option<String>,
    /// Lets Apple's iPhones be sent to (`team:name:key`); without it they look
    /// for mail by themselves, now and then.
    pub apple_push_key: Option<String>,
    pub version: String,
}

/// How the mailboxes are doing, for the server's metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// Mailboxes that are open.
    pub mailboxes: usize,
    /// Devices connected to the events of these.
    pub streams: usize,
    /// The longest a change has waited to be copied to the store.
    pub behind: Duration,
}

/// The mailboxes of this cell. Cheap to clone.
#[derive(Clone)]
pub struct Rooms {
    inner: Arc<Inner>,
}

impl Rooms {
    /// Takes the directory of mailboxes for this process; fails when another
    /// one uses it. Nothing opens yet.
    pub fn new(config: Config, directory: Arc<dyn Directory>) -> Result<Rooms> {
        let pusher = match &config.vapid_private_key {
            Some(key) => Some(Pusher::new(key, &config.public_url)?),
            None => None,
        };
        let pusher = match (pusher, &config.apple_push_key) {
            (Some(pusher), Some(key)) => Some(pusher.with_apple(Apple::new(key)?)),
            (pusher, _) => pusher,
        };
        let copies = Arc::new(InStore {
            store: config.store.clone(),
        });
        let inner = Inner::new(
            config,
            directory,
            copies,
            Arc::new(Api),
            pusher,
            Timing::default(),
        )?;
        Ok(Rooms { inner })
    }

    /// Opens the mailboxes that should be running, a few at a time, and keeps
    /// them running; closes those nobody has used for a month, and tidies up.
    /// Runs until it is dropped.
    pub async fn wake(&self) {
        self.inner.keep().await;
    }

    /// Every route of docs/CLOUD.md about a mailbox: `/api/call`, `/api/ai`,
    /// `/api/events`, `/api/presence`, `/api/files`, `/api/attachments`,
    /// `/api/inline`, `/api/connect`, `/connect/callback`, `/api/push`,
    /// `/api/agents/log`.
    pub fn router(&self) -> axum::Router {
        http::router(self.inner.clone())
    }

    /// Numbers about them. Does not wait for mailboxes that open or close.
    pub fn status(&self) -> Status {
        self.inner.status()
    }

    /// How often somebody could not get into their mailbox since this was asked
    /// last, because no more fit in the memory of this server.
    pub fn refused(&self) -> u64 {
        self.inner.refused.swap(0, Ordering::Relaxed)
    }

    /// Stops every engine and replicates what is left (the server stops).
    /// Event streams end, and what is asked for from here on is refused, to be
    /// tried again.
    pub async fn close(&self) {
        self.inner.close().await;
    }
}

#[async_trait]
impl Mailboxes for Rooms {
    async fn open(&self, user: Uuid) -> Result<Mailbox> {
        let room = self.inner.enter(user).await?;
        Ok(Mailbox::new(room.engine.clone(), room))
    }

    fn touched(&self, user: Uuid) {
        self.inner.touched(user);
    }

    async fn erase(&self, user: Uuid) -> Result<()> {
        self.inner.erase(user).await
    }

    fn has_room(&self) -> bool {
        self.inner.has_room()
    }
}
