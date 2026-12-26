//! The engine's commands by name: what the interface asks with
//! `call("threads", { query })`, wherever the engine runs. The desktop app
//! passes them on from its windows, the server from the network.
//!
//! [`commands`] is the list of them. A command takes the arguments that
//! `src/lib/api/engine.ts` sends, by their names there; the tests hold the
//! two together.

mod args;
mod commands;
mod error;
mod files;
mod hosted;
mod zip;

#[cfg(test)]
mod tests;

use std::pin::Pin;
use std::task::{Context, Poll};

use envelope_core::Engine;
use envelope_core::ai::{AiEvent, AiTask};
use serde::Serialize;

use args::Given;
use commands::{Command, Run};

pub use error::CallError;
pub use files::{FILES, FileInfo, file_name, files_taken, mime_of};
pub use hosted::check_new_account;

/// What a command answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// JSON, as the interface gets it.
    pub json: String,
    /// The file it wrote, `<id>/<name>` in [`Engine::files_dir`], when the
    /// target was `download:<name>` (hosted engines).
    pub download: Option<String>,
}

/// What a command may end with: anything that is JSON, or a reply that comes
/// with a file.
trait Answer {
    fn reply(self) -> Result<Reply, CallError>;
}

impl<T: Serialize> Answer for T {
    fn reply(self) -> Result<Reply, CallError> {
        Ok(Reply {
            json: serde_json::to_string(&self).map_err(envelope_core::Error::from)?,
            download: None,
        })
    }
}

impl Answer for Reply {
    fn reply(self) -> Result<Reply, CallError> {
        Ok(self)
    }
}

/// Runs a command with its arguments, a JSON object with camelCase names.
///
/// Nothing here holds up an async thread: what only asks the mailbox's
/// storage runs on the blocking pool, the rest in [`Steps`]. A command that
/// changes something runs to its end even when this future is dropped (a
/// connection that broke off); one that only reads stops at its next wait.
pub async fn call(engine: &Engine, command: &str, args: &str) -> Result<Reply, CallError> {
    let command = commands::find(command)
        .ok_or_else(|| CallError::new("unknown", format!("There is no command {command:?}.")))?;
    let (engine, args) = (engine.clone(), args.to_owned());
    match command.run {
        Run::Storage(run) => {
            let task = tokio::task::spawn_blocking(move || {
                hosted::check_args(&engine, command.name, &args)?;
                run(&engine, &Given::parse(command.name, &args)?)
            });
            ended(command, task.await)
        }
        Run::Waits(run) => {
            let mailbox = engine.clone();
            let work = Steps::of(Box::pin(async move {
                hosted::check_args(&engine, command.name, &args)?;
                let answer = run(&engine, &Given::parse(command.name, &args)?)?;
                // They can be large: a message with its pictures.
                drop(args);
                answer.await
            }));
            let task = tokio::spawn(mailbox.own(work));
            let _stop = command.reads.then(|| Stop(task.abort_handle()));
            ended(command, task.await)
        }
    }
}

/// Stops a task when dropped.
struct Stop(tokio::task::AbortHandle);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Work that waits, for a server mostly. In between it uses the storage too,
/// some of it for long (the bodies of a conversation, an import): each step
/// tells tokio that it may block, which has another thread do what else is
/// waiting for this one.
struct Steps<T> {
    work: Pin<Box<dyn Future<Output = T> + Send>>,
    /// Not where one thread does everything (tests).
    others: bool,
}

impl<T> Steps<T> {
    fn of(work: Pin<Box<dyn Future<Output = T> + Send>>) -> Steps<T> {
        let flavor = tokio::runtime::Handle::current().runtime_flavor();
        Steps {
            work,
            others: flavor == tokio::runtime::RuntimeFlavor::MultiThread,
        }
    }
}

impl<T> Future for Steps<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        if self.others {
            tokio::task::block_in_place(|| self.work.as_mut().poll(cx))
        } else {
            self.work.as_mut().poll(cx)
        }
    }
}

/// The answer of a command that ran as a task of its own.
fn ended(
    command: &Command,
    task: Result<Result<Reply, CallError>, tokio::task::JoinError>,
) -> Result<Reply, CallError> {
    task.unwrap_or_else(|e| {
        tracing::error!(command = command.name, "a command broke off: {e}");
        Err(CallError::new("error", "Something went wrong."))
    })
}

/// Whether a command only reads (nothing to replicate at once after it).
pub fn only_reads(command: &str) -> bool {
    commands::find(command).is_some_and(|c| c.reads)
}

/// Whether a command only asks the mailbox's storage, and so answers soon: a
/// shell can have those take turns, so that changes are made in the order
/// they were asked for.
pub fn is_quick(command: &str) -> bool {
    commands::find(command).is_some_and(|c| matches!(c.run, Run::Storage(_)))
}

/// Whether a command is over a moment after [`call`]'s future is dropped, and
/// what it wrote is gone. So it is with those that write large files, and
/// whoever keeps count of what runs can let go of them when nobody waits any
/// more. What others that only read have begun may go on for a while.
pub fn ends_when_dropped(command: &str) -> bool {
    matches!(command, "attachments_save_all" | "folder_export")
}

/// Runs an AI task; its words arrive through `on_event` as they are written.
/// Dropping the future cancels it.
pub async fn ai_run(
    engine: &Engine,
    task: AiTask,
    on_event: impl Fn(AiEvent) + Send + Sync + 'static,
) -> Result<String, CallError> {
    // It reads whole conversations, and searches the mailbox. It is no task of
    // its own: it goes on only as far as somebody asks for its words.
    let engine = engine.clone();
    let run = async move {
        hosted::check_ai_in_use(&engine)?;
        Ok(engine.ai_run(task, on_event).await?)
    };
    Steps::of(Box::pin(run)).await
}
