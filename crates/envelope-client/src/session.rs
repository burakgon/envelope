//! The session with the server: a token for the next hour, and one that gets
//! the next pair of them and is used up by it.
//!
//! What must never happen is that the server has moved on to a new pair and
//! this computer has lost it. So a renewal runs to its end whoever waits for
//! it, there is only one at a time, and a new pair is kept before it is used.
//! And only the server's word ends a session, never the want of an answer:
//! being offline signs nobody out.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use envelope_core::secrets::Secrets;
use futures::FutureExt;
use futures::future::{BoxFuture, Shared, ready};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::wire::{CLIENT_ID, Refusal, Wire};
use crate::{Failure, Result, Server};

/// Tokens with less time left than this are renewed before they are used.
const SOON: i64 = 30_000;
/// And with less than this meanwhile, so that nobody has to wait for it.
const EARLY: i64 = 5 * 60_000;
/// After an early renewal that failed, the next one waits this long.
const EARLY_AGAIN: Duration = Duration::from_secs(30);

/// Where the session is kept from one start to the next.
#[async_trait]
pub trait Keep: Send + Sync + 'static {
    async fn load(&self) -> Result<Option<String>, String>;
    async fn save(&self, session: &str) -> Result<(), String>;
    async fn clear(&self) -> Result<(), String>;
}

/// The desktop's keyring, beside the passwords of an engine on this computer.
#[async_trait]
impl Keep for Secrets {
    async fn load(&self) -> Result<Option<String>, String> {
        self.get(KEY).await.map_err(|e| e.to_string())
    }

    async fn save(&self, session: &str) -> Result<(), String> {
        self.set(KEY, session).await.map_err(|e| e.to_string())
    }

    async fn clear(&self) -> Result<(), String> {
        self.delete(KEY).await.map_err(|e| e.to_string())
    }
}

const KEY: &str = "cloud:session";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Tokens {
    /// Who gave them, and the only one who gets to see them.
    server: String,
    pub access: String,
    refresh: String,
    /// Unix milliseconds by this computer's clock, whatever that says.
    expires_at: i64,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens({}, {} s left)", self.server, self.left() / 1000)
    }
}

impl Tokens {
    pub fn new(server: &Server, access: String, refresh: String, seconds: i64) -> Tokens {
        Tokens {
            server: server.as_str().to_owned(),
            access,
            refresh,
            expires_at: now() + seconds.clamp(60, 30 * 24 * 3600) * 1000,
        }
    }

    /// Milliseconds they are good for.
    fn left(&self) -> i64 {
        self.expires_at - now()
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

type Renewal = Shared<BoxFuture<'static, Result<Arc<Tokens>>>>;

enum Now {
    /// The keyring was not asked yet, or did not answer.
    Unread,
    SignedOut,
    SignedIn(Arc<Tokens>),
}

struct State {
    now: Now,
    renewal: Option<Renewal>,
    /// No early renewal before this.
    early_after: Option<Instant>,
}

pub(crate) struct Session {
    wire: Arc<Wire>,
    keep: Arc<dyn Keep>,
    state: Mutex<State>,
    /// Held while the keyring is read or written: a sign-out and a renewal
    /// that ends just then must not undo each other.
    keeping: tokio::sync::Mutex<()>,
    signed_in: watch::Sender<bool>,
}

impl Session {
    pub fn new(wire: Arc<Wire>, keep: Arc<dyn Keep>) -> Arc<Session> {
        Arc::new(Session {
            wire,
            keep,
            state: Mutex::new(State {
                now: Now::Unread,
                renewal: None,
                early_after: None,
            }),
            keeping: tokio::sync::Mutex::new(()),
            signed_in: watch::channel(false).0,
        })
    }

    /// Whether somebody is signed in, and when that changes. False until the
    /// keyring was asked.
    pub fn signed_in(&self) -> watch::Receiver<bool> {
        self.signed_in.subscribe()
    }

    fn known(&self) -> Option<Result<Arc<Tokens>>> {
        match &self.state.lock().now {
            Now::Unread => None,
            Now::SignedOut => Some(Err(Failure::signed_out())),
            Now::SignedIn(tokens) => Some(Ok(tokens.clone())),
        }
    }

    fn set(&self, now: Now) {
        let signed_in = matches!(now, Now::SignedIn(_));
        let mut state = self.state.lock();
        state.now = now;
        state.early_after = None;
        self.signed_in.send_if_modified(|was| {
            let changed = *was != signed_in;
            *was = signed_in;
            changed
        });
    }

    /// Whether these are still the ones to go by.
    fn is(&self, tokens: &Tokens) -> bool {
        matches!(&self.state.lock().now, Now::SignedIn(now) if **now == *tokens)
    }

    /// The session as it is, from the keyring the first time.
    pub async fn current(&self) -> Result<Arc<Tokens>> {
        if let Some(known) = self.known() {
            return known;
        }
        let _keeping = self.keeping.lock().await;
        if let Some(known) = self.known() {
            return known;
        }
        let kept = self.keep.load().await.map_err(|e| {
            tracing::warn!("Envelope's session could not be read: {e}");
            Failure {
                unsent: true,
                ..Failure::new(
                    "keyring",
                    "The keyring of this computer does not give Envelope's sign-in. Unlock it and try again.",
                )
            }
        })?;
        let tokens = kept.and_then(|text| match serde_json::from_str::<Tokens>(&text) {
            Ok(tokens) if tokens.server == self.wire.server.as_str() => Some(Arc::new(tokens)),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("Envelope's session in the keyring makes no sense: {e}");
                None
            }
        });
        self.set(tokens.map_or(Now::SignedOut, Now::SignedIn));
        self.known().unwrap_or_else(|| Err(Failure::signed_out()))
    }

    /// Tokens to ask with. `refused`: the ones the server has just not taken.
    pub async fn tokens(self: &Arc<Self>, refused: Option<&Tokens>) -> Result<Arc<Tokens>> {
        let tokens = self.current().await?;
        if refused.is_some_and(|r| r.access == tokens.access) || tokens.left() < SOON {
            return self.renew(&tokens).await;
        }
        if tokens.left() < EARLY {
            let early = {
                let mut state = self.state.lock();
                let early = state.early_after.is_none_or(|at| at <= Instant::now());
                if early {
                    state.early_after = Some(Instant::now() + EARLY_AGAIN);
                }
                early
            };
            if early {
                // It runs by itself; these are good for a while longer.
                drop(self.renew(&tokens));
            }
        }
        Ok(tokens)
    }

    /// Gets the next pair. Everybody who asks meanwhile gets the same one.
    fn renew(self: &Arc<Self>, old: &Arc<Tokens>) -> Renewal {
        let known = |known| ready(known).boxed().shared();
        let mut state = self.state.lock();
        match &state.now {
            Now::SignedIn(now) if now.access != old.access => return known(Ok(now.clone())),
            Now::SignedIn(_) => {}
            Now::SignedOut | Now::Unread => return known(Err(Failure::signed_out())),
        }
        if let Some(renewal) = &state.renewal {
            return renewal.clone();
        }
        // A task of its own: those who wait for it may leave, but the answer
        // must not be lost with them.
        let (session, old) = (self.clone(), old.clone());
        let task = tokio::spawn(async move {
            let _over = Over(&session);
            session.next_pair(old).await
        });
        let renewal = async move {
            task.await.unwrap_or_else(|e| {
                tracing::error!("a renewal of the session broke off: {e}");
                Err(Failure::new("error", "Something went wrong."))
            })
        }
        .boxed()
        .shared();
        state.renewal = Some(renewal.clone());
        renewal
    }

    async fn next_pair(self: &Arc<Self>, old: Arc<Tokens>) -> Result<Arc<Tokens>> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", old.refresh.as_str()),
            ("client_id", CLIENT_ID),
        ];
        let answer = self.wire.tokens(&form, true).await;
        let changed = || self.known().unwrap_or_else(|| Err(Failure::signed_out()));
        match answer {
            Ok(new) => {
                let new = Arc::new(new);
                let keeping = self.keeping.lock().await;
                if !self.is(&old) {
                    // Signed out while the answer was on its way.
                    drop(keeping);
                    self.wire.revoke(&new.refresh).await;
                    return changed();
                }
                self.save(&new).await;
                self.set(Now::SignedIn(new.clone()));
                Ok(new)
            }
            Err(Refusal::Refused) => {
                let _keeping = self.keeping.lock().await;
                if !self.is(&old) {
                    return changed();
                }
                tracing::info!("the server has ended this computer's session");
                self.set(Now::SignedOut);
                if let Err(e) = self.keep.clear().await {
                    tracing::warn!("the ended session is still in the keyring: {e}");
                }
                Err(Failure::signed_out())
            }
            Err(Refusal::Failed(failure)) => Err(failure),
        }
    }

    /// Keeps tokens, with `keeping` held. When the keyring does not take them
    /// there is no way back to the ones before, which the server is done
    /// with: they are used, and kept as soon as it does.
    async fn save(self: &Arc<Self>, tokens: &Arc<Tokens>) {
        let text = match serde_json::to_string(&**tokens) {
            Ok(text) => text,
            Err(e) => return tracing::error!("tokens that cannot be written: {e}"),
        };
        let Err(e) = self.keep.save(&text).await else {
            return;
        };
        tracing::warn!("Envelope's session could not be kept, trying again: {e}");
        let (session, tokens) = (self.clone(), tokens.clone());
        tokio::spawn(async move {
            let mut wait = session.wire.pace.first_wait;
            loop {
                tokio::time::sleep(wait).await;
                wait = (wait * 3).min(Duration::from_secs(600));
                let _keeping = session.keeping.lock().await;
                if !session.is(&tokens) || session.keep.save(&text).await.is_ok() {
                    return;
                }
            }
        });
    }

    /// Somebody signed in.
    pub async fn begin(self: &Arc<Self>, tokens: Tokens) {
        let before = self.current().await.ok();
        let tokens = Arc::new(tokens);
        {
            let _keeping = self.keeping.lock().await;
            self.save(&tokens).await;
            self.set(Now::SignedIn(tokens));
        }
        if let Some(before) = before {
            let session = self.clone();
            tokio::spawn(async move { session.wire.revoke(&before.refresh).await });
        }
    }

    /// Signs out, here in any case. False when the server could not be told:
    /// the session is in its list of devices until it is taken off there.
    pub async fn end(self: &Arc<Self>) -> Result<bool> {
        let tokens = self.current().await.ok();
        let cleared = {
            let _keeping = self.keeping.lock().await;
            self.set(Now::SignedOut);
            self.keep.clear().await
        };
        let told = match tokens {
            Some(tokens) => self.wire.revoke(&tokens.refresh).await,
            None => true,
        };
        match cleared {
            Err(e) if !told => Err(Failure::new(
                "keyring",
                format!("Envelope's sign-in could not be taken out of the keyring: {e}"),
            )),
            Err(e) => {
                tracing::warn!("the ended session is still in the keyring: {e}");
                Ok(told)
            }
            Ok(()) => Ok(told),
        }
    }

    /// Waits for a renewal that is under way: a new pair must not be lost
    /// because Envelope quits at that moment.
    pub async fn settle(&self) {
        let renewal = self.state.lock().renewal.clone();
        if let Some(renewal) = renewal {
            let _ = renewal.await;
        }
    }

    /// A renewal, whatever the time.
    #[cfg(test)]
    pub async fn renewed_for_test(self: &Arc<Self>) -> Result<Arc<Tokens>> {
        let tokens = self.current().await?;
        self.renew(&tokens).await
    }

    /// As if the time of the tokens had run out, all but `left`.
    #[cfg(test)]
    pub fn age(&self, left: Duration) {
        let mut state = self.state.lock();
        if let Now::SignedIn(tokens) = &state.now {
            let mut tokens = (**tokens).clone();
            tokens.expires_at = now() + left.as_millis() as i64;
            state.now = Now::SignedIn(Arc::new(tokens));
        }
    }
}

/// Makes way for the next renewal, also when this one broke off.
struct Over<'a>(&'a Session);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.state.lock().renewal = None;
    }
}
