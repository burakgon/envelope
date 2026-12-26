//! What the agents connected to a mailbox (through MCP) did in it, for the
//! person to look over.

use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};

use crate::db::now_ms;
use crate::engine::Engine;
use crate::error::Result;

/// Entries kept of what one agent did with one tool; older ones go. An agent
/// that looks for things all day does not push out of the log what it sent,
/// nor what another agent did.
const KEPT: i64 = 1000;
/// How long they are kept at most.
const KEPT_FOR: i64 = 365 * 86_400_000;

/// One call of an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    /// The grant the agent used (its connection).
    pub grant: String,
    /// Unix milliseconds; filled in when it is logged.
    #[serde(default)]
    pub at: i64,
    pub tool: String,
    /// What it was about, in a few words: a subject, a search, a recipient.
    pub summary: String,
    pub ok: bool,
}

fn add(tx: &Transaction<'_>, entry: &AgentEntry, now: i64) -> Result<()> {
    // It is written down in a full mailbox, too.
    crate::db::use_reserve(tx)?;
    tx.execute(
        "INSERT INTO agent_log (grant_id, at, tool, summary, ok) VALUES (?, ?, ?, ?, ?)",
        params![entry.grant, now, entry.tool, entry.summary, entry.ok],
    )?;
    tx.execute(
        "DELETE FROM agent_log WHERE grant_id = ?1 AND tool = ?2 AND id <= (
             SELECT id FROM agent_log WHERE grant_id = ?1 AND tool = ?2 ORDER BY id DESC LIMIT 1 OFFSET ?3)",
        params![entry.grant, entry.tool, KEPT],
    )?;
    // One comes, one goes: that is enough to get rid of the oldest.
    tx.execute(
        "DELETE FROM agent_log WHERE id = (SELECT min(id) FROM agent_log) AND at < ?",
        [now - KEPT_FOR],
    )?;
    Ok(())
}

impl Engine {
    pub fn log_agent(&self, entry: &AgentEntry) -> Result<()> {
        self.db.write(|tx| add(tx, entry, now_ms()))
    }

    /// The newest entries, of one agent or of all.
    pub fn agent_log(&self, grant: Option<&str>, limit: i64) -> Result<Vec<AgentEntry>> {
        self.db.read(|c| {
            let mut st = c.prepare_cached(
                "SELECT grant_id, at, tool, summary, ok FROM agent_log
                 WHERE ?1 IS NULL OR grant_id = ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            let rows = st.query_map(params![grant, limit.clamp(1, 1000)], |r| {
                Ok(AgentEntry {
                    grant: r.get(0)?,
                    at: r.get(1)?,
                    tool: r.get(2)?,
                    summary: r.get(3)?,
                    ok: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn nobody_pushes_what_was_sent_out_of_the_log() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let entry = |grant: &str, tool: &str| AgentEntry {
            grant: grant.into(),
            at: 0,
            tool: tool.into(),
            summary: String::new(),
            ok: true,
        };
        let count = |grant: &str, tool: &str| -> i64 {
            let sql = "SELECT count(*) FROM agent_log WHERE grant_id = ? AND tool = ?";
            db.read(|c| Ok(c.query_row(sql, [grant, tool], |r| r.get(0))?))
                .unwrap()
        };
        db.write(|tx| {
            add(tx, &entry("one", "send_message"), 1)?;
            add(tx, &entry("two", "send_message"), 2)?;
            for n in 0..KEPT + 500 {
                add(tx, &entry("two", "search_messages"), 3 + n)?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(count("one", "send_message"), 1);
        assert_eq!(count("two", "send_message"), 1);
        assert_eq!(count("two", "search_messages"), KEPT);

        // A year later they go, the oldest first.
        db.write(|tx| add(tx, &entry("two", "search_messages"), KEPT_FOR + 3))
            .unwrap();
        assert_eq!(count("one", "send_message"), 0);
        assert_eq!(count("two", "send_message"), 1);
    }
}
