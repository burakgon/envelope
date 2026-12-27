//! Whose a message in the outbox is. When the person takes a connection away,
//! what its agent left waiting there must not go out any more, whether it
//! waits for a minute or until next week.

use std::time::Duration;

use envelope_core::db::misc;
use envelope_core::{Engine, Error, Result};
use tokio::task::JoinSet;
use uuid::Uuid;

/// `agent.sending.12` in the engine's small store names the connection that
/// put message 12 into the outbox. Its numbers never come back. envelope-rooms
/// reads these too, in `Room::start`, so change the name in both.
const NOTE: &str = "agent.sending.";
/// How often one that is on its way right now is tried again: if that fails
/// it goes back to waiting.
const TRIES: usize = 5;

/// The key a draft is sent with. The engine stores it together with the
/// message, a moment before there is a note. `Room::start` looks for keys that
/// begin with `mcp:`, too.
pub(crate) fn key(connection: Uuid, draft: i64, version: i64) -> String {
    format!("mcp:{connection}:{draft}:{version}")
}

/// Writes down that a connection put these into the outbox.
pub(crate) fn note(engine: &Engine, connection: Uuid, sendings: &[i64]) -> Result<()> {
    engine.db.write(|tx| {
        // The notes of messages that are gone go at the same time.
        tx.execute(
            "DELETE FROM kv WHERE key GLOB 'agent.sending.*' AND CAST(substr(key, ?) AS INTEGER)
               NOT IN (SELECT id FROM outbox WHERE state != 'sent')",
            [NOTE.len() as i64 + 1],
        )?;
        for id in sendings {
            misc::kv_set(tx, &format!("{NOTE}{id}"), &connection.to_string())?;
        }
        Ok(())
    })
}

/// Stops everything a connection put into the outbox that has not gone out;
/// mail becomes a draft again. Returns how many that were.
///
/// For the moment the person removes the connection. End its grant first: a
/// call that is under way then finds out itself and stops what it queued.
/// After an error some may still go out, or it is not known that they don't:
/// call it again.
pub async fn stop_all_of(engine: &Engine, connection: Uuid) -> Result<usize> {
    let reader = engine.clone();
    let whose = (
        NOTE.len() as i64 + 1,
        serde_json::to_string(&connection.to_string())?,
        format!("mcp:{connection}:*"),
    );
    let noted: Vec<i64> = tokio::task::spawn_blocking(move || {
        reader.db.read(|c| {
            // One that may have gone out already is the person's to look at.
            let mut st = c.prepare(
                "SELECT n.id FROM (SELECT CAST(substr(key, ?1) AS INTEGER) AS id FROM kv
                                   WHERE key GLOB 'agent.sending.*' AND value = ?2
                                   UNION SELECT outbox_id FROM send_keys WHERE key GLOB ?3) n
                 WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.id = n.id AND o.state = 'unsure')",
            )?;
            let rows = st.query_map(whose, |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))??;
    // All at once: each waits until its stop is stored.
    let mut stopping = JoinSet::new();
    for id in noted {
        stopping.spawn(stop(engine.clone(), id));
    }
    let (mut stopped, mut failed) = (0, None);
    while let Some(one) = stopping.join_next().await {
        match one.map_err(|e| Error::Other(e.to_string())).flatten() {
            Ok(was) => stopped += usize::from(was),
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(stopped), Err)
}

async fn stop(engine: Engine, id: i64) -> Result<bool> {
    for _ in 0..TRIES {
        match engine.stop_send(id).await {
            Ok(_) => return Ok(true),
            // Out, or stopped before.
            Err(Error::NotFound(_)) => return Ok(false),
            Err(Error::Invalid(_)) => tokio::time::sleep(Duration::from_secs(1)).await,
            Err(e) => return Err(e),
        }
    }
    // It goes out, or comes back to wait and has to be stopped then.
    Err(Error::Other(
        "A message of a removed agent is on its way.".into(),
    ))
}
