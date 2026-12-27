-- The highest id that a deleted row had. New rows go on from there (db::new_id), so an id never
-- comes back: what was meant for the old one (an agent limited to an account or about to delete a
-- message, an undo, a draft still open on another device) must not reach a new one.
CREATE TABLE IF NOT EXISTS used_ids (
    name  TEXT PRIMARY KEY,
    id    INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
INSERT OR IGNORE INTO used_ids (name) VALUES
    ('accounts'), ('identities'), ('folders'), ('threads'), ('messages'), ('attachments'), ('drafts'),
    ('outbox'), ('calendars'), ('events'), ('task_lists'), ('tasks'), ('address_books'), ('contacts');

CREATE TRIGGER IF NOT EXISTS accounts_used AFTER DELETE ON accounts BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'accounts';
END;
CREATE TRIGGER IF NOT EXISTS identities_used AFTER DELETE ON identities BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'identities';
END;
CREATE TRIGGER IF NOT EXISTS folders_used AFTER DELETE ON folders BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'folders';
END;
CREATE TRIGGER IF NOT EXISTS threads_used AFTER DELETE ON threads BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'threads';
END;
CREATE TRIGGER IF NOT EXISTS messages_used AFTER DELETE ON messages BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'messages';
END;
CREATE TRIGGER IF NOT EXISTS attachments_used AFTER DELETE ON attachments BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'attachments';
END;
CREATE TRIGGER IF NOT EXISTS drafts_used AFTER DELETE ON drafts BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'drafts';
END;
CREATE TRIGGER IF NOT EXISTS outbox_used AFTER DELETE ON outbox BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'outbox';
END;
CREATE TRIGGER IF NOT EXISTS calendars_used AFTER DELETE ON calendars BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'calendars';
END;
CREATE TRIGGER IF NOT EXISTS events_used AFTER DELETE ON events BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'events';
END;
CREATE TRIGGER IF NOT EXISTS task_lists_used AFTER DELETE ON task_lists BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'task_lists';
END;
CREATE TRIGGER IF NOT EXISTS tasks_used AFTER DELETE ON tasks BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'tasks';
END;
CREATE TRIGGER IF NOT EXISTS address_books_used AFTER DELETE ON address_books BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'address_books';
END;
CREATE TRIGGER IF NOT EXISTS contacts_used AFTER DELETE ON contacts BEGIN
    UPDATE used_ids SET id = max(id, OLD.id) WHERE name = 'contacts';
END;

-- Drafts that were sent, for a week. When the answer to a send gets lost on its way to the
-- interface, the person presses Send again: that must not send the message a second time.
CREATE TABLE IF NOT EXISTS sent_drafts (
    id  INTEGER PRIMARY KEY,
    at  INTEGER NOT NULL                     -- unix ms
);

-- The message that a call with this key put into the outbox, for a day: asked again with the same
-- key (a browser does that by itself when a connection ends before the answer), nothing is sent
-- a second time.
CREATE TABLE IF NOT EXISTS send_keys (
    key        TEXT PRIMARY KEY,
    outbox_id  INTEGER NOT NULL,
    at         INTEGER NOT NULL              -- unix ms
) WITHOUT ROWID;
