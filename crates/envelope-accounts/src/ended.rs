//! Agents that have lost their access, until what they left to be sent later is
//! stopped. That is in the person's mailbox, so the server stops it; here it is
//! kept in mind that it has to, in the database, so that no crash and no new
//! version of the server in between lets it go out.
//!
//! Not those whose time ran out: nobody took their access away, and what they
//! planned while they had it stands in the outbox.

use std::collections::HashMap;
use std::time::Duration;

use envelope_cloud::Result;
use sqlx::postgres::PgConnection;
use tokio::task::{Id, JoinSet};
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use crate::store::{Failed, ask};
use crate::{Accounts, now};

/// How often to look for those that another process has noted.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How soon to try again when it did not work.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 5_000 });
/// So many tries are at most four times as far apart, for an hour. For so long
/// the outbox tries a message again that could not be sent, and one that comes
/// back from that waits only half a minute: this must not miss it.
const SOON: u32 = if cfg!(test) { 5 } else { 180 };

/// How long to wait for the next try after so many that did not work.
fn wait(tries: u32) -> Duration {
    match tries {
        0..SOON => AGAIN * (1 << tries.min(2)),
        _ => EVERY,
    }
}

impl Accounts {
    /// Has `stop` (whose, and the agent's id) stop the mail of every agent that
    /// loses its access: at once, and again until it has worked. Goes on until
    /// it is dropped.
    pub async fn stop_ended<F>(&self, stop: impl Fn(Uuid, Uuid) -> F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        // A task for each, so that a mailbox that takes long to open holds up
        // nobody else's.
        let mut stopping = JoinSet::new();
        let mut under_way: HashMap<Id, Uuid> = HashMap::new();
        // Each waits for itself: one that never works makes nobody else late.
        let mut tried: HashMap<Uuid, u32> = HashMap::new();
        let mut again = AGAIN;
        loop {
            let mut next = Instant::now() + EVERY;
            match self.ended().await {
                Ok(agents) => {
                    again = AGAIN;
                    tried.retain(|agent, _| agents.iter().any(|(_, noted)| noted == agent));
                    for (user, agent) in agents {
                        if under_way.values().any(|&other| other == agent) {
                            continue;
                        }
                        let (accounts, stopped) = (self.clone(), stop(user, agent));
                        let task = stopping.spawn(async move {
                            let done = stopped.await;
                            if done.is_ok() {
                                accounts.stopped(agent).await;
                            }
                            done.is_ok()
                        });
                        under_way.insert(task.id(), agent);
                    }
                }
                Err(error) => {
                    tracing::warn!(?error, "cannot see which agents have ended");
                    next = Instant::now() + again;
                    again = EVERY.min(again * 2);
                }
            }
            loop {
                tokio::select! {
                    Some(done) = stopping.join_next_with_id() => {
                        let (task, worked) = match done {
                            Ok(done) => done,
                            Err(error) => {
                                tracing::error!(?error, "stopping an agent's mail failed");
                                (error.id(), false)
                            }
                        };
                        if let Some(agent) = under_way.remove(&task) && !worked {
                            let tries = tried.entry(agent).or_default();
                            next = next.min(Instant::now() + wait(*tries));
                            *tries += 1;
                        }
                    }
                    () = self.inner.agent_ended.notified() => break,
                    () = sleep_until(next) => break,
                }
            }
        }
    }

    /// The agents of this cell whose mail is to be stopped, the last one first.
    async fn ended(&self) -> Result<Vec<(Uuid, Uuid)>> {
        ask!(self.store, db => sqlx::query_as(
            "SELECT person, id FROM ended_agents WHERE cell = $1 ORDER BY since DESC LIMIT 1000",
        )
        .bind(&self.config.cell)
        .fetch_all(db))
    }

    /// The mail of an agent is stopped, or there was none.
    pub async fn stopped(&self, agent: Uuid) {
        let done = ask!(self.store, db => sqlx::query("DELETE FROM ended_agents WHERE id = $1")
            .bind(agent)
            .execute(db));
        // It is stopped once more then, which does no harm.
        if let Err(error) = done {
            tracing::warn!(%agent, ?error, "could not note that an agent's mail is stopped");
        }
    }

    /// Has [`Accounts::stop_ended`] look at once: there is an agent whose mail
    /// nobody has stopped.
    pub fn stop_soon(&self) {
        self.inner.agent_ended.notify_one();
    }
}

/// Notes that an agent's mail has to be stopped, in one step with its end.
pub async fn note(tx: &mut PgConnection, person: Uuid, agent: Uuid) -> Result<(), Failed> {
    sqlx::query(
        "INSERT INTO ended_agents (id, person, cell, since) \
         SELECT $1, id, cell, $3 FROM people WHERE id = $2",
    )
    .bind(agent)
    .bind(person)
    .bind(now())
    .execute(tx)
    .await?;
    Ok(())
}
