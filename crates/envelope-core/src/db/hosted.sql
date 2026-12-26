-- Secrets of an engine on a server (secrets/sealed.rs): sealed, never plain.
CREATE TABLE IF NOT EXISTS secrets (
    name   TEXT PRIMARY KEY,
    value  BLOB NOT NULL
) WITHOUT ROWID;

-- What agents connected to the mailbox did (agent_log.rs).
CREATE TABLE IF NOT EXISTS agent_log (
    id        INTEGER PRIMARY KEY,
    grant_id  TEXT NOT NULL,
    at        INTEGER NOT NULL,            -- unix ms
    tool      TEXT NOT NULL,
    summary   TEXT NOT NULL DEFAULT '',
    ok        INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS agent_log_grant ON agent_log(grant_id, id);
CREATE INDEX IF NOT EXISTS agent_log_tool ON agent_log(grant_id, tool, id);

-- Files drafts refer to (uploads.rs): on a server only the database moves
-- with a mailbox.
CREATE TABLE IF NOT EXISTS uploads (
    id          TEXT PRIMARY KEY,            -- the <id> of upload:<id>/<name>
    name        TEXT NOT NULL,
    data        BLOB NOT NULL,
    created_at  INTEGER NOT NULL             -- unix ms
);
