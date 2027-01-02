//! Google and Microsoft sign-ins under way: a person is at the provider's
//! page, and comes back to ours with an answer.
//!
//! Whoever starts one could send the provider's address to somebody else, who
//! would then connect their mail to the first one's account. So an answer only
//! counts in the browser that asked, and for an app, which cannot be that
//! browser, only where the same person is signed in.

use std::collections::HashMap;
use std::time::Duration;

use envelope_cloud::{Error, Result, Via, Who};
use envelope_core::oauth::SignIn;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::time::Instant;
use uuid::Uuid;

use crate::limits::SIGN_INS;

const LASTS: Duration = Duration::from_secs(10 * 60);

/// By `state`, which only the provider and the person's browser get to see.
#[derive(Default)]
pub(crate) struct SignIns(Mutex<HashMap<String, Pending>>);

struct Pending {
    user: Uuid,
    /// The browser session it was started in; `None` for an app.
    session: Option<Uuid>,
    /// Envelope waits for it on a phone, and the page goes back there.
    phone: bool,
    stands: Stands,
    until: Instant,
}

/// How far a sign-in has come.
enum Stands {
    /// The person is at the provider's page.
    Away(Box<SignIn>),
    /// They came back, and the account is being added.
    Back,
    /// What came of it. A phone lets no app hear anything that nobody looks at,
    /// so Envelope there asks once it is in front again.
    Over(Value),
}

/// What an answer is worth.
pub(crate) enum Found {
    /// Its sign-in, which can be taken once, and whether it goes back to a phone.
    Yes(Box<SignIn>, bool),
    /// It was here before, and what comes of that is all there is to say; the
    /// same about the phone. Chrome on Android asks for a page, and may then
    /// give it to an app that takes this server's links, which asks once more:
    /// Envelope's own web app on the home screen does.
    Again(bool),
    /// There is one, but nobody is signed in in this browser.
    SignInFirst,
    No,
}

impl SignIns {
    /// `phone`: an app says that it is on one.
    pub fn begin(&self, who: &Who, sign_in: SignIn, phone: bool) -> Result<()> {
        let session = match who.via {
            Via::Browser(session) => Some(session),
            Via::App(_) => None,
            Via::Agent(_) => return Err(Error::Forbidden("Agents cannot add accounts.".into())),
        };
        let now = Instant::now();
        let mut all = self.0.lock();
        all.retain(|_, p| p.until > now);
        // Somebody who starts over and over loses the oldest one.
        let own = || all.iter().filter(|(_, p)| p.user == who.user);
        if own().count() >= SIGN_INS
            && let Some(oldest) = own().min_by_key(|(_, p)| p.until).map(|(s, _)| s.clone())
        {
            all.remove(&oldest);
        }
        all.insert(
            sign_in.state.clone(),
            Pending {
                user: who.user,
                session,
                phone: phone && session.is_none(),
                stands: Stands::Away(Box::new(sign_in)),
                until: now + LASTS,
            },
        );
        Ok(())
    }

    /// The sign-in an answer with `state` is for, when it came to the right
    /// browser. It can be taken once.
    pub fn take(&self, state: &str, who: Option<&Who>) -> Found {
        let mut all = self.0.lock();
        let Some(pending) = all.get_mut(state).filter(|p| p.until > Instant::now()) else {
            return Found::No;
        };
        let Some(who) = who else {
            return Found::SignInFirst;
        };
        let right = match (&who.via, pending.session) {
            (Via::Browser(here), Some(session)) => *here == session,
            (Via::Browser(_), None) => true,
            _ => false,
        };
        if !right || who.user != pending.user {
            tracing::warn!(
                started = %pending.user,
                answered = %who.user,
                "a mail sign-in came back to somebody else's browser"
            );
            return Found::No;
        }
        match std::mem::replace(&mut pending.stands, Stands::Back) {
            Stands::Away(sign_in) => Found::Yes(sign_in, pending.phone),
            earlier => {
                pending.stands = earlier;
                Found::Again(pending.phone)
            }
        }
    }

    /// Keeps what came of one, for whoever asks.
    pub fn over(&self, state: &str, message: &Value) {
        if let Some(pending) = self.0.lock().get_mut(state) {
            pending.stands = Stands::Over(message.clone());
        }
    }

    /// How one of this person's stands: what came of it, or whether they are
    /// back from the provider.
    pub fn stands(&self, state: &str, user: Uuid) -> Option<std::result::Result<Value, bool>> {
        let all = self.0.lock();
        let pending = all
            .get(state)
            .filter(|p| p.user == user && p.until > Instant::now())?;
        Some(match &pending.stands {
            Stands::Away(_) => Err(false),
            Stands::Back => Err(true),
            Stands::Over(message) => Ok(message.clone()),
        })
    }

    pub fn forget(&self, user: Uuid) {
        self.0.lock().retain(|_, p| p.user != user);
    }
}
