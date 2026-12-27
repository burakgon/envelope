//! Envelope's engine: local storage, synchronization, sending, search and the
//! glue between protocol crates and the user interface.

// Database rows travel as tuples and sync steps take many collaborators; both
// read better inline than wrapped in one-off types.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]

pub mod agent_log;
pub mod ai;
pub mod auto_reply;
pub mod birthdays;
pub mod calendar;
pub mod compose;
pub mod contacts;
pub mod crypto;
pub mod db;
pub mod engine;
pub mod error;
pub mod export;
pub mod files;
pub mod folders;
pub mod free_busy;
mod heavy;
pub mod import;
pub mod mail_api;
pub mod mime;
pub mod oauth;
pub(crate) mod plain;
pub mod providers;
pub(crate) mod quoted;
pub mod rules;
pub mod search;
pub mod secrets;
pub mod shared;
pub mod sieve;
pub mod smtp;
pub mod subscriptions;
pub mod sync;
pub mod tasks;
pub mod uploads;
pub mod vip;

pub use db::{Checkpoint, DbKey, DbOptions};
pub use engine::{AccountPatch, Durable, Engine, EventSink, InStep, Options, Paths};
pub use error::{Error, Result};
pub use mail_api::UndoToken;
pub use secrets::SecretsKey;
pub use sync::set_fetch_ahead;

pub use envelope_ical;
pub use envelope_model as model;
pub use envelope_net::{Reach, set_reach};
