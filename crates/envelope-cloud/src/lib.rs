//! What the crates of Envelope Cloud agree on (docs/CLOUD.md): who a request
//! is from and what it may do ([`Who`]), the people the server knows
//! ([`Directory`]), and how a mailbox is reached ([`Mailboxes`]).

mod error;
pub mod files;
mod scope;

use std::any::Any;
use std::ops::Deref;
use std::sync::Arc;

use async_trait::async_trait;
use envelope_core::Engine;
use http::HeaderMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use error::{Error, Result};
pub use scope::{Scope, Scopes};

/// Who a request is from.
#[derive(Debug, Clone)]
pub struct Who {
    pub user: Uuid,
    pub via: Via,
}

/// Where a page goes back to Envelope on a phone, which has no address on the
/// web: the app is registered there for it.
pub const TO_PHONE: &str = "io.github.burakgon.envelope:/signed-in";

/// What a request came with.
#[derive(Debug, Clone)]
pub enum Via {
    /// A browser's session: the person.
    Browser(Uuid),
    /// Envelope's own desktop or phone app (scope `app`): the person.
    App(Uuid),
    /// An agent, held to its grant.
    Agent(Arc<Grant>),
}

impl Who {
    /// The person, in a browser or an app of Envelope's; not an agent.
    pub fn is_person(&self) -> bool {
        !matches!(self.via, Via::Agent(_))
    }

    /// The session or grant the request came with.
    pub fn id(&self) -> Uuid {
        match &self.via {
            Via::Browser(id) | Via::App(id) => *id,
            Via::Agent(grant) => grant.id,
        }
    }
}

/// What a person let an agent do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub id: Uuid,
    /// The agent's name, as it gave it.
    pub name: String,
    pub scopes: Scopes,
    /// The mail accounts it may use; all of them when unset.
    pub accounts: Option<Vec<i64>>,
    /// Its token was made in the settings and stays as it was made. Others
    /// signed in and can come back to ask the person for more.
    pub by_hand: bool,
}

impl Grant {
    pub fn allows(&self, scope: Scope) -> bool {
        self.scopes.contains(scope)
    }

    pub fn allows_account(&self, account: i64) -> bool {
        self.accounts.as_ref().is_none_or(|a| a.contains(&account))
    }
}

/// Where a browser wants its notifications (the Push API's subscription), or
/// Envelope on a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTarget {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    /// Which app of Envelope's this is, by its grant: it can hear something
    /// and show nothing. The directory says so of those it knows.
    #[serde(default)]
    pub app: Option<Uuid>,
}

/// The people the server knows. `envelope-accounts` keeps them; tests bring
/// their own.
#[async_trait]
pub trait Directory: Send + Sync + 'static {
    /// Who a request is from, by its cookie or bearer token; `None` when it
    /// has none that is good.
    async fn who(&self, headers: &HeaderMap) -> Result<Option<Who>>;

    /// What a person lets an agent do at this moment, by the id of its grant;
    /// `None` when that was taken away.
    async fn grant(&self, _user: Uuid, _id: Uuid) -> Result<Option<Arc<Grant>>> {
        Ok(None)
    }

    /// The key of a person's mailbox, unwrapped. Not kept in this trait's
    /// implementation longer than the call.
    async fn mailbox_key(&self, user: Uuid) -> Result<[u8; 32]>;

    /// People whose mailboxes this cell keeps running: seen within a month.
    async fn mailboxes(&self) -> Result<Vec<Uuid>>;

    /// Browsers of a person that want notifications.
    async fn push_targets(&self, user: Uuid) -> Result<Vec<PushTarget>>;

    async fn add_push_target(&self, who: &Who, target: PushTarget) -> Result<()>;

    /// Forgets a target: turned off, or gone as its push service says.
    async fn remove_push_target(&self, user: Uuid, endpoint: &str) -> Result<()>;

    /// Whether a mailbox of this person was kept in the store before
    /// ([`Directory::mailbox_kept`]). A store that has none then has lost it,
    /// or is the wrong one, and nobody starts over with an empty mailbox.
    async fn had_mailbox(&self, _user: Uuid) -> Result<bool> {
        Ok(false)
    }

    /// The person's mailbox is in the store now, for the first time.
    async fn mailbox_kept(&self, _user: Uuid) -> Result<()> {
        Ok(())
    }

    /// Whether agents of this person have lost their access whose mail is
    /// still to be stopped. That of all agents waits for the answer.
    async fn agents_to_stop(&self, _user: Uuid) -> Result<bool> {
        Ok(false)
    }
}

/// A mailbox in use: its engine stays open while this is held.
pub struct Mailbox {
    engine: Engine,
    _hold: Box<dyn Any + Send + Sync>,
}

impl Mailbox {
    pub fn new(engine: Engine, hold: impl Any + Send + Sync) -> Mailbox {
        Mailbox {
            engine,
            _hold: Box::new(hold),
        }
    }
}

impl Deref for Mailbox {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.engine
    }
}

/// Opens mailboxes. `envelope-rooms` does; tests bring one engine.
#[async_trait]
pub trait Mailboxes: Send + Sync + 'static {
    /// The mailbox of a person: at once when it is open, else restored.
    async fn open(&self, user: Uuid) -> Result<Mailbox>;

    /// Something the person or an agent did is in the database: replicate it
    /// within seconds, not with the next sync.
    fn touched(&self, user: Uuid);

    /// Deletes a mailbox here and in the store, for good.
    async fn erase(&self, user: Uuid) -> Result<()>;

    /// Whether the disk has room for files that people send.
    fn has_room(&self) -> bool {
        true
    }
}
