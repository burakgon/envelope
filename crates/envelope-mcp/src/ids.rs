//! Ids as agents see them. The kind is part of the id, so that one of a
//! message given for a conversation is a mistake that says so, not another
//! conversation.

use crate::fail::{Fail, Result, told};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Account,
    Folder,
    Conversation,
    Message,
    Attachment,
    Draft,
    Sending,
    Calendar,
    Event,
    Book,
    Contact,
    TaskList,
    Task,
}

const KINDS: &[(Kind, &str, &str)] = &[
    (Kind::Account, "acct", "account"),
    (Kind::Folder, "folder", "mailbox"),
    (Kind::Conversation, "conv", "conversation"),
    (Kind::Message, "msg", "message"),
    (Kind::Attachment, "att", "attachment"),
    (Kind::Draft, "draft", "draft"),
    (Kind::Sending, "send", "message waiting to be sent"),
    (Kind::Calendar, "cal", "calendar"),
    (Kind::Event, "evt", "event"),
    (Kind::Book, "book", "address book"),
    (Kind::Contact, "contact", "contact"),
    (Kind::TaskList, "list", "task list"),
    (Kind::Task, "task", "task"),
];

fn a(noun: &str) -> String {
    let an = noun.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {noun}", if an { "an" } else { "a" })
}

impl Kind {
    fn prefix(self) -> &'static str {
        KINDS.iter().find(|k| k.0 == self).map_or("", |k| k.1)
    }

    pub fn noun(self) -> &'static str {
        KINDS.iter().find(|k| k.0 == self).map_or("", |k| k.2)
    }

    pub fn id(self, n: i64) -> String {
        format!("{}_{n}", self.prefix())
    }

    /// What an id names, whatever its kind.
    pub fn of(text: &str) -> Option<(Kind, i64)> {
        let (prefix, n) = text.trim().rsplit_once('_')?;
        let kind = KINDS.iter().find(|k| k.1 == prefix)?.0;
        // Ids of the database are positive; anything else was made up.
        let n = n.parse().ok().filter(|n| *n > 0)?;
        Some((kind, n))
    }

    pub fn parse(self, text: &str) -> Result<i64> {
        match Kind::of(text) {
            Some((kind, n)) if kind == self => Ok(n),
            Some((kind, _)) => told(format!(
                "{} is the id of {}; this needs one of {}, such as {}.",
                crate::text::quoted(text, 60),
                a(kind.noun()),
                a(self.noun()),
                self.id(12)
            )),
            None => told(format!(
                "{} is not the id of {}. Those look like {}.",
                crate::text::quoted(text, 60),
                a(self.noun()),
                self.id(12)
            )),
        }
    }

    /// What is said of something that does not exist, and in the same words
    /// of something the grant does not reach.
    pub fn gone(self, n: i64) -> Fail {
        Fail::Told(format!("There is no {} {}.", self.noun(), self.id(n)))
    }
}
