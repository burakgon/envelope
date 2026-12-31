//! What the app holds while it runs. All that the shell wants of the mailbox
//! goes through here: the commands of the interface, AI runs, what
//! notifications do, and the settings the shell goes by itself.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use envelope_client::Failure;
use parking_lot::{Mutex, RwLock};
use serde_json::Value;
use serde_json::value::RawValue;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{oneshot, watch};

use crate::cloud::Cloud;
use crate::here::{Computer, Paths};
use crate::{badge, system, windows};

pub struct AppState {
    app: AppHandle,
    pub paths: Paths,
    /// What this device is called, if the app has to say it.
    pub device: Option<String>,
    /// Settings of this computer.
    pub computer: Arc<Computer>,
    /// The mailbox, on the server of an Envelope account.
    cloud: RwLock<Cloud>,
    turns: Turns,
    /// AI tasks under way, by the id their window gave them.
    pub ai_runs: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    /// Gives up what waits for somebody to do something in the browser.
    browser: Mutex<Option<oneshot::Sender<()>>>,
}

/// How long changes under way may take as Envelope quits.
const LAST_CHANGES: Duration = Duration::from_secs(5);

impl AppState {
    /// Goes on with the account used last. `device`: what this one is called,
    /// where only the app can know. In the runtime.
    pub fn start(app: AppHandle, device: Option<String>) -> Result<AppState, String> {
        let paths = Paths::standard();
        let computer = Arc::new(Computer::load(&paths));
        let cloud = Cloud::open(
            &app,
            computer.server(),
            &paths,
            computer.clone(),
            device.clone(),
        )
        .map_err(|e| e.to_string())?;
        cloud.listen();
        system::signals::watch(&app);
        Ok(AppState {
            app,
            paths,
            device,
            computer,
            cloud: RwLock::new(cloud),
            turns: Turns::default(),
            ai_runs: Mutex::default(),
            browser: Mutex::default(),
        })
    }

    pub fn cloud(&self) -> Cloud {
        self.cloud.read().clone()
    }

    /// Waits for `work`, which somebody does in the browser, until that is
    /// given up. Another try takes the place of the one before.
    pub async fn in_browser<T>(
        &self,
        work: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let (give_up, given_up) = oneshot::channel();
        *self.browser.lock() = Some(give_up);
        tokio::select! {
            done = work => done,
            _ = given_up => Err(Failure::new("cancelled", "Cancelled")),
        }
    }

    /// Nobody waits for the browser any more.
    pub fn leave_browser(&self) {
        self.browser.lock().take();
    }

    /// The mailbox is on another server from now on.
    pub async fn switch(&self, next: Cloud) {
        // They show something of the one before, and save what is written.
        windows::close_others(&self.app).await;
        let last = self.turns.next(false);
        if tokio::time::timeout(LAST_CHANGES, last.come())
            .await
            .is_err()
        {
            tracing::warn!("leaving a mailbox with changes under way");
        }
        for (_, run) in self.ai_runs.lock().drain() {
            run.abort();
        }
        let before = std::mem::replace(&mut *self.cloud.write(), next.clone());
        leave(&before).await;
        // Both keep who is signed in, in the same place.
        next.keep();
        badge::refresh(&self.app);
    }

    /// Runs a command of the engine; `args` is JSON, and so is the answer. It
    /// takes its turn now, however late the future is begun.
    pub fn call(
        &self,
        command: String,
        args: String,
        key: Option<String>,
    ) -> impl Future<Output = Result<String, Failure>> + Send + use<> {
        let (app, cloud) = (self.app.clone(), self.cloud());
        // Only the next change waits for one: over what is read, the interface
        // lays the changes it made (src/lib/api/cache.ts). And what may take
        // long, nothing waits for.
        let turn = envelope_model::takes_turns(&command).then(|| self.turns.next(true));
        async move {
            let _done = match turn {
                Some(turn) => turn.come().await,
                None => None,
            };
            let answer = cloud.call(&command, &args, key.as_deref()).await?;
            if command == "settings_set" {
                // Every window follows, each to the last value. The arguments
                // are `{ key, value }`, which is what they hear.
                let _ = app.emit_str("setting", args);
            }
            Ok(answer)
        }
    }

    /// Runs an AI task (`AiTask`), on the mailbox as the changes before left
    /// it; `on_event` hears how it goes (`AiEvent`). Dropping the future
    /// cancels it.
    pub fn ai_run<F: Fn(Box<RawValue>) + Send + 'static>(
        &self,
        task: Value,
        on_event: F,
    ) -> impl Future<Output = Result<String, Failure>> + Send + use<F> {
        let cloud = self.cloud();
        let turn = self.turns.next(false);
        async move {
            turn.come().await;
            cloud.ai_run(&task.to_string(), on_event).await
        }
    }

    /// Ends the work, once the changes asked for are made.
    pub fn close(&self) {
        let last = self.turns.next(false);
        let cloud = self.cloud();
        tauri::async_runtime::block_on(async {
            let made = tokio::time::timeout(LAST_CHANGES, last.come()).await;
            if made.is_err() {
                tracing::warn!("quitting with changes under way");
            }
            leave(&cloud).await;
        });
    }
}

async fn leave(cloud: &Cloud) {
    let left = tokio::time::timeout(LAST_CHANGES, cloud.close()).await;
    if left.is_err() {
        tracing::warn!("leaving before the server has answered");
    }
}

/// Runs a command that no window waits for: that it failed is logged.
pub fn run(app: &AppHandle, command: &'static str, args: Value) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let answer = state.call(command.to_string(), args.to_string(), None);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = answer.await {
            tracing::warn!("{command} failed: {e}");
        }
    });
}

/// A setting of the interface that the shell follows too.
pub fn setting(app: &AppHandle, key: &str) -> Option<Value> {
    app.try_state::<AppState>()
        .and_then(|state| state.cloud().setting(key))
}

/// Quick changes are made one after the other, in the order the windows asked
/// for them. Commands run on threads of their own, so without this a message
/// starred and at once unstarred could stay starred. All else runs side by
/// side; what has to see the changes before it takes a turn as well.
#[derive(Default)]
struct Turns(Mutex<Option<watch::Receiver<()>>>);

struct Turn {
    /// The change asked for before this.
    before: Option<watch::Receiver<()>>,
    /// Dropped as this one, a change, is made.
    done: Option<watch::Sender<()>>,
}

impl Turns {
    fn next(&self, changes: bool) -> Turn {
        let mut last = self.0.lock();
        let before = last.clone();
        let done = changes.then(|| {
            let (done, made) = watch::channel(());
            *last = Some(made);
            done
        });
        Turn { before, done }
    }
}

impl Turn {
    /// Waits until it is this one's turn, which lasts until what this returns
    /// is dropped.
    async fn come(mut self) -> Option<watch::Sender<()>> {
        if let Some(before) = &mut self.before {
            // Nothing is ever sent: it answers once the sender is dropped.
            let _ = before.changed().await;
        }
        self.done
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    type Notes = Arc<Mutex<Vec<&'static str>>>;

    /// Does `what` in its turn, for a while.
    async fn act(turn: Turn, what: &'static str, millis: u64, notes: Notes) {
        let _done = turn.come().await;
        tokio::time::sleep(Duration::from_millis(millis)).await;
        notes.lock().push(what);
    }

    #[tokio::test]
    async fn changes_are_made_in_the_order_asked_for() {
        let turns = Turns::default();
        let notes = Notes::default();
        let star = act(turns.next(true), "star", 30, notes.clone());
        let unstar = act(turns.next(true), "unstar", 0, notes.clone());
        // Reads: the first is done only once the second one is.
        let (counted, is_counted) = tokio::sync::oneshot::channel();
        let (list, count) = (turns.next(false), turns.next(false));
        let list = async {
            list.come().await;
            is_counted.await.unwrap();
            notes.lock().push("list");
        };
        let count = async {
            count.come().await;
            notes.lock().push("count");
            counted.send(()).unwrap();
        };
        // Begun in any other order than that in which they took their turns.
        let all = async { tokio::join!(list, count, unstar, star) };
        tokio::time::timeout(Duration::from_secs(10), all)
            .await
            .expect("none waits for one after it");
        assert_eq!(*notes.lock(), ["star", "unstar", "count", "list"]);
    }

    #[tokio::test]
    async fn a_change_given_up_does_not_hold_up_the_next() {
        let turns = Turns::default();
        let notes = Notes::default();
        drop(turns.next(true));
        let given_up = act(turns.next(true), "never", 60_000, notes.clone());
        assert!(
            tokio::time::timeout(Duration::from_millis(5), given_up)
                .await
                .is_err()
        );
        act(turns.next(true), "next", 0, notes.clone()).await;
        assert_eq!(*notes.lock(), ["next"]);
    }
}
