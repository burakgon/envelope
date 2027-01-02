//! The apps' side of Envelope Cloud (docs/CLOUD.md). It signs in to an
//! Envelope account through the browser, and then asks the engine there, by
//! the names of its commands. It hears what happens in the mailbox over one connection, and
//! fetches and sends files.
//!
//! Nothing here runs at intervals. The server speaks when there is something
//! to say; when it cannot be reached, a try is made now and then, and at once
//! when the network comes back ([`Client::network_changed`],
//! [`Client::woke`]).

mod cache;
mod call;
mod commands;
mod error;
mod events;
mod files;
#[cfg(not(target_os = "android"))]
mod keyring;
mod origin;
mod server;
mod session;
mod sign_in;
mod wire;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use parking_lot::Mutex;
use reqwest::ClientBuilder;
use tokio::sync::watch;
use tokio::task::AbortHandle;

pub use cache::Cached;
pub use call::Reply;
pub use commands::Progress;
pub use error::{Failure, Result};
pub use events::{Event, Hello};
pub use files::{LARGEST_FILE, Uploaded};
#[cfg(not(target_os = "android"))]
pub use keyring::Keyring;
pub use server::Server;
pub use session::Keep;
pub use sign_in::{AppSignIn, Begun, Page, Pages, SignIn};

use cache::Cache;
use session::Session;
use wire::{Pace, Wire};

/// What a client needs to know.
pub struct Setup {
    pub server: Server,
    /// Where the session is kept: the `Keyring`, where there is one.
    pub keep: Arc<dyn Keep>,
    /// A folder of its own for attachments and pictures that were looked at,
    /// and how many bytes of them it keeps.
    pub files: PathBuf,
    pub files_limit: u64,
    /// What the person calls this device, where the system does not say it to
    /// everybody.
    pub device: Option<String>,
}

/// A connection to an Envelope server. Cheap to clone; there is one for the
/// whole app.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    wire: Arc<Wire>,
    session: Arc<Session>,
    cache: Cache,
    /// Files of this computer that the interface chose, by what the server
    /// calls them.
    sent: Mutex<HashMap<String, PathBuf>>,
    /// Whether the server answers.
    reach: watch::Sender<Reach>,
    /// Something happened that makes another try worth while.
    news: watch::Sender<u64>,
    /// Whether the person looks at a window of ours.
    in_front: watch::Sender<bool>,
    /// The event stream there is, by the name the server gave it.
    stream: watch::Sender<Option<String>>,
    clock: Mutex<Clock>,
    listening: Mutex<Option<AbortHandle>>,
    device: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Reach {
    online: bool,
    since: Instant,
}

/// Two clocks, of which only one goes on while the computer sleeps.
struct Clock {
    wall: SystemTime,
    awake: Instant,
}

impl Clock {
    fn now() -> Clock {
        Clock {
            wall: SystemTime::now(),
            awake: Instant::now(),
        }
    }

    /// How long the computer slept since this was read.
    fn slept(&self, now: &Clock) -> Duration {
        now.wall
            .duration_since(self.wall)
            .unwrap_or_default()
            .saturating_sub(now.awake - self.awake)
    }
}

/// Connections do not outlive a sleep longer than this.
const NAP: Duration = Duration::from_secs(20);
/// Out of reach for this long, nobody waits for a second try.
const AWAY: Duration = Duration::from_secs(15);

impl Client {
    pub fn new(setup: Setup) -> Result<Client> {
        Client::with(setup, Pace::default(), envelope_net::http)
    }

    fn with(setup: Setup, pace: Pace, http: fn() -> ClientBuilder) -> Result<Client> {
        let wire = Arc::new(Wire::new(setup.server, pace, http)?);
        Ok(Client {
            inner: Arc::new(Inner {
                session: Session::new(wire.clone(), setup.keep),
                wire,
                cache: Cache::new(setup.files, setup.files_limit),
                sent: Mutex::default(),
                reach: watch::channel(Reach {
                    online: true,
                    since: Instant::now(),
                })
                .0,
                news: watch::channel(0).0,
                in_front: watch::channel(false).0,
                stream: watch::channel(None).0,
                clock: Mutex::new(Clock::now()),
                listening: Mutex::new(None),
                device: setup.device,
            }),
        })
    }

    pub fn server(&self) -> &Server {
        &self.inner.wire.server
    }

    fn wire(&self) -> &Wire {
        &self.inner.wire
    }

    fn session(&self) -> &Arc<Session> {
        &self.inner.session
    }

    fn pace(&self) -> &Pace {
        &self.inner.wire.pace
    }

    /// What this device is called in the person's list of them.
    fn device(&self) -> Option<String> {
        sign_in::device(self.inner.device.as_deref())
    }

    /// Whether somebody is signed in on this computer, by what the keyring
    /// says; the server is not asked. An error when the keyring does not say.
    pub async fn is_signed_in(&self) -> Result<bool> {
        match self.session().current().await {
            Ok(_) => Ok(true),
            Err(e) if e.is_signed_out() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Signs out, and forgets what was kept of the mailbox here. This works
    /// offline too; false when the server could not be told, so that this
    /// computer stays in its list of devices.
    pub async fn sign_out(&self) -> Result<bool> {
        self.stop_listening();
        let ended = self.session().end().await;
        self.forget_files().await;
        ended
    }

    /// Forgets the attachments and pictures kept here.
    pub async fn forget_files(&self) {
        self.inner.sent.lock().clear();
        self.inner.cache.clear().await;
    }

    /// Before the app quits: lets a renewal of the session that is under way
    /// come to its end.
    pub async fn close(&self) {
        self.stop_listening();
        self.session().settle().await;
    }

    /// Whether the server answers.
    pub fn is_online(&self) -> bool {
        self.inner.reach.borrow().online
    }

    /// The network of this computer changed. If the connection does not work
    /// any more, that is found out now, and a new one made.
    pub fn network_changed(&self) {
        self.inner.news.send_modify(|n| *n += 1);
    }

    /// The computer woke up: connections from before are gone.
    pub fn woke(&self) {
        *self.inner.clock.lock() = Clock::now();
        self.wire().renew();
        self.network_changed();
    }

    /// Whether the person looks at a window of ours. While they do, their
    /// phone stays quiet.
    pub fn in_front(&self, in_front: bool) {
        self.inner.in_front.send_if_modified(|was| {
            let changed = *was != in_front;
            *was = in_front;
            changed
        });
    }

    /// Notices that the computer slept, where nobody says so.
    fn mind_sleep(&self) {
        let now = Clock::now();
        let slept = {
            let mut clock = self.inner.clock.lock();
            let slept = clock.slept(&now);
            *clock = now;
            slept
        };
        if slept > NAP {
            tracing::debug!(?slept, "the computer slept");
            self.woke();
        }
    }

    /// The server answered.
    fn reached(&self) {
        let back = self.set_reach(true);
        if back {
            self.network_changed();
        }
    }

    /// The server did not answer, and what was asked of it failed for that.
    fn not_reached(&self) {
        // The event stream may think that it is still connected: look.
        if self.inner.stream.borrow().is_some() {
            self.network_changed();
        }
        self.set_reach(false);
    }

    fn set_reach(&self, online: bool) -> bool {
        self.inner.reach.send_if_modified(|reach| {
            let changed = reach.online != online;
            if changed {
                *reach = Reach {
                    online,
                    since: Instant::now(),
                };
            }
            changed
        })
    }

    /// Nobody has to wait for a second try when the server has been out of
    /// reach for a while.
    fn away_for_long(&self) -> bool {
        let reach = *self.inner.reach.borrow();
        !reach.online && reach.since.elapsed() > AWAY
    }

    /// Waits before another try; less when there is news of the network.
    async fn rest(&self, wait: Duration) {
        let mut news = self.inner.news.subscribe();
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = news.changed() => tokio::time::sleep(wait.min(self.pace().settle)).await,
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn sleep_is_what_only_one_clock_counts() {
        let before = Clock::now();
        let hour = Duration::from_secs(3600);
        // Awake for an hour, and an hour of which the computer slept most.
        let awake = Clock {
            wall: before.wall + hour,
            awake: before.awake + hour,
        };
        assert_eq!(before.slept(&awake), Duration::ZERO);
        let slept = Clock {
            wall: before.wall + hour,
            awake: before.awake + Duration::from_secs(60),
        };
        assert_eq!(before.slept(&slept), hour - Duration::from_secs(60));
        // A clock that is set back says nothing.
        let set_back = Clock {
            wall: before.wall - hour,
            awake: before.awake + Duration::from_secs(1),
        };
        assert_eq!(before.slept(&set_back), Duration::ZERO);
    }
}
