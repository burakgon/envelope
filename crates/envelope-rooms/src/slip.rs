//! What lets the buttons of a notification do something. Where one shows,
//! nobody is signed in at that moment: a phone shows it while Envelope does
//! not run. So it brings a slip along, which names the one thing that the
//! notification is about, and which only this server can write.

use std::time::Duration;

use aws_lc_rs::{digest, hmac};
use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use envelope_cloud::PushTarget;
use serde_json::{Value, json};
use uuid::Uuid;

/// A notification that was left alone for weeks still does what it says.
const GOOD_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const PERSON: usize = 16;
const NUMBER: usize = 8;
const TARGET: usize = 16;
const SAID: usize = PERSON + 1 + NUMBER + NUMBER + TARGET;

/// What writes slips and knows its own hand.
pub(crate) struct Pen(hmac::Key);

/// What a notification with buttons is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum About {
    Mail(i64),
    Task(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slip {
    pub user: Uuid,
    pub about: About,
    /// Where it was sent. Once the device has signed out, or wants no
    /// notifications any more, its slips are worth nothing.
    target: [u8; TARGET],
    /// In milliseconds since 1970.
    until: i64,
}

impl Pen {
    /// `secret` signs what is pushed; for slips it makes a key of their own.
    pub fn new(secret: &[u8]) -> Pen {
        let secret = hmac::Key::new(hmac::HMAC_SHA256, secret);
        let own = hmac::sign(&secret, b"envelope: slips of notifications");
        Pen(hmac::Key::new(hmac::HMAC_SHA256, own.as_ref()))
    }

    pub fn write(&self, user: Uuid, about: About, to: &PushTarget, now: i64) -> String {
        let until = now + GOOD_FOR.as_millis() as i64;
        let (kind, id) = match about {
            About::Mail(id) => (0, id),
            About::Task(id) => (1, id),
        };
        let mut slip = Vec::with_capacity(SAID + digest::SHA256_OUTPUT_LEN);
        slip.extend_from_slice(user.as_bytes());
        slip.push(kind);
        slip.extend_from_slice(&id.to_be_bytes());
        slip.extend_from_slice(&until.to_be_bytes());
        slip.extend_from_slice(&short(to));
        let hand = hmac::sign(&self.0, &slip);
        slip.extend_from_slice(hand.as_ref());
        BASE64_URL_SAFE_NO_PAD.encode(slip)
    }

    /// `None` when it is not one of ours, or too old.
    pub fn read(&self, slip: &str, now: i64) -> Option<Slip> {
        let slip = BASE64_URL_SAFE_NO_PAD.decode(slip).ok()?;
        let (said, hand) = slip.split_at_checked(SAID)?;
        hmac::verify(&self.0, said, hand).ok()?;
        let (user, said) = said.split_first_chunk::<PERSON>()?;
        let (kind, said) = said.split_first()?;
        let (id, said) = said.split_first_chunk::<NUMBER>()?;
        let (until, target) = said.split_first_chunk::<NUMBER>()?;
        let id = i64::from_be_bytes(*id);
        let slip = Slip {
            user: Uuid::from_bytes(*user),
            about: match kind {
                0 => About::Mail(id),
                1 => About::Task(id),
                _ => return None,
            },
            target: target.try_into().ok()?,
            until: i64::from_be_bytes(*until),
        };
        (slip.until > now).then_some(slip)
    }
}

impl Slip {
    /// Whether it was sent to one of these.
    pub fn went_to(&self, targets: &[PushTarget]) -> bool {
        targets.iter().any(|t| short(t) == self.target)
    }

    /// The command that a button stands for, with what it is told.
    pub fn command(&self, button: &str) -> Option<(&'static str, Value)> {
        Some(match (self.about, button) {
            (About::Mail(id), "archive") => ("archive_from_inbox", json!({ "threadIds": [id] })),
            (About::Mail(id), "read") => {
                let seen = json!({ "seen": true });
                let read = json!({ "threadIds": [id], "messageIds": [], "change": seen });
                ("set_flags", read)
            }
            (About::Task(id), "complete") => {
                ("task_complete", json!({ "id": id, "completed": true }))
            }
            _ => return None,
        })
    }
}

fn short(target: &PushTarget) -> [u8; TARGET] {
    let whole = digest::digest(&digest::SHA256, target.endpoint.as_bytes());
    let mut short = [0; TARGET];
    short.copy_from_slice(&whole.as_ref()[..TARGET]);
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(endpoint: &str) -> PushTarget {
        PushTarget {
            app: None,
            endpoint: endpoint.into(),
            p256dh: String::new(),
            auth: String::new(),
        }
    }

    #[test]
    fn a_slip_says_what_was_written() {
        let pen = Pen::new(b"secret");
        let user = Uuid::new_v4();
        let slip = pen.write(user, About::Mail(-812), &at("https://push/a"), 1000);
        assert!(slip.len() < 120, "a push has little room: {}", slip.len());
        let read = pen.read(&slip, 1001).unwrap();
        assert_eq!((read.user, read.about), (user, About::Mail(-812)));
        assert!(read.went_to(&[at("https://push/b"), at("https://push/a")]));
        assert!(!read.went_to(&[at("https://push/b")]));
        let (command, args) = read.command("archive").unwrap();
        assert_eq!(command, "archive_from_inbox");
        assert_eq!(args, json!({ "threadIds": [-812] }));
        assert_eq!(read.command("complete"), None);

        let task = pen.write(user, About::Task(7), &at("https://push/a"), 1000);
        let task = pen.read(&task, 1001).unwrap();
        assert_eq!(task.command("complete").unwrap().0, "task_complete");
        assert_eq!(task.command("archive"), None);
    }

    #[test]
    fn only_this_server_writes_them_and_not_for_ever() {
        let pen = Pen::new(b"secret");
        let user = Uuid::new_v4();
        let slip = pen.write(user, About::Mail(1), &at("https://push/a"), 1000);
        let long = GOOD_FOR.as_millis() as i64;
        assert!(pen.read(&slip, 1000 + long - 1).is_some());
        assert!(pen.read(&slip, 1000 + long).is_none());
        assert!(Pen::new(b"another").read(&slip, 1001).is_none());
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(&slip).unwrap();
        for at in 0..bytes.len() {
            let mut other = bytes.clone();
            other[at] ^= 1;
            let other = BASE64_URL_SAFE_NO_PAD.encode(other);
            assert!(pen.read(&other, 1001).is_none(), "byte {at}");
        }
        for cut in [0, 1, SAID, bytes.len() - 1] {
            let cut = BASE64_URL_SAFE_NO_PAD.encode(&bytes[..cut]);
            assert!(pen.read(&cut, 1001).is_none());
        }
        assert!(pen.read("not a slip", 1001).is_none());
    }
}
