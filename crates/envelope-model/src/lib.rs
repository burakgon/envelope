//! What Envelope's server and its apps say to each other: accounts, mail,
//! events and settings as the interface knows them, and the engine's commands
//! by name. The server has the engine; an app has only this.

mod call;
mod files;
mod model;

pub use call::{CallError, READS, TAKE_TURNS, only_reads, takes_turns};
pub use files::{FileInfo, file_name, mime_of};
pub use model::*;
