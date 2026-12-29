//! Commands of the engine by name, and what comes of them.

use serde::{Deserialize, Serialize};

/// Those that change nothing: asked twice, they do no harm. The table of
/// commands is `envelope-api`'s, whose tests hold these lists against it.
pub const READS: &[&str] = &[
    "account_verify",
    "accounts",
    "ai_config",
    "ai_models",
    "ai_presets",
    "ai_test",
    "attachment_save",
    "attachments_save_all",
    "auto_reply_get",
    "birthdays",
    "calendars",
    "compose_reply",
    "contact_books",
    "contact_get",
    "contact_groups",
    "contacts_duplicates",
    "contacts_export",
    "contacts_list",
    "crypto_compose_status",
    "crypto_export_file",
    "crypto_export_public",
    "crypto_export_secret",
    "crypto_keys",
    "crypto_lock",
    "crypto_own_keys",
    "crypto_settings_get",
    "crypto_unlock",
    "discover",
    "draft",
    "drafts",
    "event_detail",
    "file_info",
    "file_open",
    "file_part_save",
    "folder_export",
    "folder_export_cancel",
    "folders",
    "free_busy",
    "identities",
    "invite_info",
    "load_bodies",
    "message",
    "message_save",
    "message_source",
    "occurrences",
    "outbox",
    "passages",
    "proposal_info",
    "rule_matches",
    "sender_threads",
    "settings_get",
    "smime_certificates",
    "smime_export",
    "smime_export_file",
    "subscriptions",
    "suggest_contacts",
    "suggest_groups",
    "sync_now",
    "task_get",
    "task_lists",
    "task_subtasks",
    "tasks_due",
    "tasks_query",
    "thread",
    "thread_refs",
    "threads",
    "vips",
];

/// Those that change what is stored, at once: they are carried out in the
/// order in which they were asked for.
pub const TAKE_TURNS: &[&str] = &[
    "accounts_reorder",
    "archive_from_inbox",
    "calendar_set_color",
    "calendar_set_visible",
    "calendar_unsubscribe",
    "crypto_set_own_key",
    "crypto_set_verified",
    "crypto_settings_set",
    "delete_draft",
    "delete_forever",
    "delete_messages_forever",
    "folder_empty",
    "identity_delete",
    "identity_save",
    "label_messages",
    "mark_read",
    "move_messages",
    "move_threads",
    "mute_threads",
    "retry_send",
    "rule_apply",
    "rule_undo",
    "save_draft",
    "set_flags",
    "set_follow_up",
    "set_label",
    "settings_set",
    "snooze",
    "undo",
    "vip_set",
];

/// Whether a command only reads.
pub fn only_reads(command: &str) -> bool {
    READS.binary_search(&command).is_ok()
}

/// Whether a command changes something at once, so that the order counts.
pub fn takes_turns(command: &str) -> bool {
    TAKE_TURNS.binary_search(&command).is_ok()
}

/// Why a command failed, as the interface wants it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CallError {
    pub message: String,
    /// `auth`, `calendarAuth`, `notShared`, `notFound`, `invalid`, `locked`, `badPassword`,
    /// `badPassphrase`, `network`, `cancelled`, `unknown` (no such command)
    /// or `error`.
    pub kind: String,
}

impl CallError {
    pub fn new(kind: &str, message: impl Into<String>) -> CallError {
        CallError {
            message: message.into(),
            kind: kind.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> CallError {
        CallError::new("invalid", message)
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CallError {}

impl From<String> for CallError {
    fn from(message: String) -> CallError {
        CallError::new("error", message)
    }
}
