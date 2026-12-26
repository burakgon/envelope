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
    sign_in: SignIn,
    until: Instant,
}

/// What an answer is worth.
pub(crate) enum Found {
    /// Its sign-in, which is over with this.
    Yes(Box<SignIn>),
    /// There is one, but nobody is signed in in this browser.
    SignInFirst,
    No,
}

impl SignIns {
    pub fn begin(&self, who: &Who, sign_in: SignIn) -> Result<()> {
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
                sign_in,
                until: now + LASTS,
            },
        );
        Ok(())
    }

    /// The sign-in an answer with `state` is for, when it came to the right
    /// browser. It can be taken once.
    pub fn take(&self, state: &str, who: Option<&Who>) -> Found {
        let mut all = self.0.lock();
        let Some(pending) = all.get(state).filter(|p| p.until > Instant::now()) else {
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
        match all.remove(state) {
            Some(pending) => Found::Yes(Box::new(pending.sign_in)),
            None => Found::No,
        }
    }

    pub fn forget(&self, user: Uuid) {
        self.0.lock().retain(|_, p| p.user != user);
    }
}
