//! The connection to the server, and the tokens it gives.

use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{ClientBuilder, StatusCode};
use serde::Deserialize;
use tokio::sync::watch;

use crate::error::why;
use crate::session::Tokens;
use crate::{Failure, Result, Server};

/// Which of Envelope's own apps this is, for the server.
pub(crate) const CLIENT_ID: &str = if cfg!(any(target_os = "ios", target_os = "android")) {
    "envelope-phone"
} else {
    "envelope-desktop"
};

/// How long things may take. Tests are in more of a hurry.
#[derive(Debug, Clone)]
pub(crate) struct Pace {
    /// Silence on the event stream after which it counts as lost: the server
    /// says something every 20 seconds.
    pub quiet: Duration,
    /// An event stream that held this long was a good one.
    pub held: Duration,
    /// Until an answer begins. The server answers within ten seconds, if only
    /// to say that it is still busy; before that a mailbox may have to open.
    pub answer: Duration,
    /// Between two pieces of an answer; a busy server sends a space every 15
    /// seconds. Dead connections are noticed sooner, by their pings.
    pub pause: Duration,
    /// For a connection to show that it still works.
    pub probe: Duration,
    /// For changes of the network and of the focus, which come several at a
    /// time.
    pub settle: Duration,
    /// Before the first new try, and before the later ones at most.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// How long somebody waits for a request that is tried again.
    pub patience: Duration,
    /// How long the server knows that it made a change; it says ten minutes.
    pub remembered: Duration,
    /// For new tokens, each try.
    pub tokens: Duration,
    /// For a person to sign in in the browser.
    pub sign_in: Duration,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            quiet: Duration::from_secs(45),
            held: Duration::from_secs(10),
            answer: Duration::from_secs(60),
            pause: Duration::from_secs(60),
            probe: Duration::from_secs(4),
            settle: Duration::from_millis(300),
            first_wait: Duration::from_millis(400),
            longest_wait: Duration::from_secs(60),
            patience: Duration::from_secs(10),
            remembered: Duration::from_secs(9 * 60),
            tokens: Duration::from_secs(20),
            sign_in: Duration::from_secs(600),
        }
    }
}

impl Pace {
    /// How long to wait before try number `tries` + 1, some sooner than
    /// others: after a restart of the server not everybody comes at once.
    pub fn wait(&self, tries: u32) -> Duration {
        use rand::RngExt;
        let wait = self
            .first_wait
            .saturating_mul(1 << tries.min(16))
            .min(self.longest_wait);
        wait.mul_f64(0.6 + rand::rng().random::<f64>() * 0.8)
    }
}

/// One HTTP client, so over HTTP/2 one connection for everything. When the
/// network under it changed, or the computer slept, the whole of it is given
/// up for a new one: requests must not wait on a connection that is dead
/// without knowing it.
pub(crate) struct Wire {
    pub server: Server,
    pub pace: Pace,
    make: fn() -> ClientBuilder,
    http: watch::Sender<reqwest::Client>,
}

/// The connection as a request finds it.
#[derive(Clone)]
pub(crate) struct Line {
    pub http: reqwest::Client,
    given_up: watch::Receiver<reqwest::Client>,
}

impl Line {
    /// Returns once this connection was given up.
    pub async fn lost(&mut self) {
        let _ = self.given_up.changed().await;
    }
}

impl Wire {
    pub fn new(server: Server, pace: Pace, make: fn() -> ClientBuilder) -> Result<Wire> {
        let http = connection(&server, make)?;
        Ok(Wire {
            server,
            pace,
            make,
            http: watch::channel(http).0,
        })
    }

    pub fn line(&self) -> Line {
        let mut given_up = self.http.subscribe();
        let http = given_up.borrow_and_update().clone();
        Line { http, given_up }
    }

    /// Gives the connection up; what is under way on it ends.
    pub fn renew(&self) {
        match connection(&self.server, self.make) {
            Ok(http) => {
                self.http.send_replace(http);
            }
            Err(e) => tracing::error!("no new connection: {e}"),
        }
    }

    /// Asks for tokens, for a code or for the refresh token in `form`.
    /// `again`: when the answer is lost, ask once more. The server takes a
    /// refresh token until the pair it gave for it is used, for this case; a
    /// code it takes only once.
    pub async fn tokens(&self, form: &[(&str, &str)], again: bool) -> Result<Tokens, Refusal> {
        let mut tries = 0;
        loop {
            let failure = match self.ask_for_tokens(form, again).await {
                Err(Refusal::Failed(failure)) => failure,
                done => return done,
            };
            tries += 1;
            if !again || failure.unsent || !failure.is_network() || tries == 3 {
                return Err(Refusal::Failed(failure));
            }
            tokio::time::sleep(self.pace.wait(tries)).await;
        }
    }

    async fn ask_for_tokens(&self, form: &[(&str, &str)], again: bool) -> Result<Tokens, Refusal> {
        #[derive(Deserialize)]
        struct Given {
            access_token: String,
            refresh_token: String,
            #[serde(default)]
            expires_in: Option<i64>,
        }
        #[derive(Deserialize)]
        struct Refused {
            error: String,
            #[serde(default)]
            error_description: Option<String>,
        }
        let mut line = self.line();
        let request = line.http.post(self.server.url("/oauth/token")).form(form);
        let answer = async {
            let response = request.send().await?;
            Ok::<_, reqwest::Error>((response.status(), response.bytes().await?))
        };
        let lost = || Refusal::Failed(Failure::unreachable(false));
        let (status, body) = tokio::select! {
            answer = tokio::time::timeout(self.pace.tokens, answer) => match answer {
                Ok(Ok(answer)) => answer,
                Ok(Err(e)) => return Err(Refusal::Failed(e.into())),
                Err(_) => return Err(lost()),
            },
            // What cannot be asked again gets its time.
            () = line.lost(), if again => return Err(lost()),
        };
        if status.is_success() {
            // Anything else than tokens did not come from Envelope's server
            // as it was sent.
            return match serde_json::from_slice::<Given>(&body) {
                Ok(given) => Ok(Tokens::new(
                    &self.server,
                    given.access_token,
                    given.refresh_token,
                    given.expires_in.unwrap_or(3600),
                )),
                Err(e) => {
                    tracing::warn!("the answer has no tokens: {e}");
                    Err(lost())
                }
            };
        }
        match serde_json::from_slice::<Refused>(&body) {
            // The one answer that ends a session.
            Ok(refused)
                if status == StatusCode::BAD_REQUEST && refused.error == "invalid_grant" =>
            {
                Err(Refusal::Refused)
            }
            Ok(refused) if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS => {
                tracing::warn!(error = refused.error, "Envelope's server gives no tokens");
                Err(Refusal::Failed(Failure::new(
                    "auth",
                    refused.error_description.unwrap_or(refused.error),
                )))
            }
            _ => Err(lost()),
        }
    }

    /// Ends the session of a refresh token at the server. False when it could
    /// not be told.
    pub async fn revoke(&self, refresh: &str) -> bool {
        let request = self
            .line()
            .http
            .post(self.server.url("/oauth/revoke"))
            .form(&[
                ("token", refresh),
                ("token_type_hint", "refresh_token"),
                ("client_id", CLIENT_ID),
            ])
            .timeout(Duration::from_secs(5))
            .send();
        match request.await {
            Ok(response) => response.status().is_success(),
            Err(e) => {
                tracing::info!(
                    why = why(&e),
                    "the server could not be told of the sign-out"
                );
                false
            }
        }
    }
}

/// Why there are no tokens.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// The server knows of no such session, or no longer.
    Refused,
    /// It did not come to that.
    Failed(Failure),
}

/// `Envelope/0.7.0 (Linux)`. Not this computer's name: that would be in every
/// log on the way.
fn agent() -> String {
    let system = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Macintosh",
        "windows" => "Windows",
        other => other,
    };
    format!("Envelope/{} ({system})", env!("CARGO_PKG_VERSION"))
}

fn connection(server: &Server, make: fn() -> ClientBuilder) -> Result<reqwest::Client> {
    make()
        .user_agent(agent())
        .https_only(!server.is_here())
        // The token is for this server alone, and it never sends us on.
        .redirect(Policy::none())
        .referer(false)
        .connect_timeout(Duration::from_secs(10))
        // While events are listened to the server says something every 20
        // seconds; a ping goes out only when it does not.
        .http2_keep_alive_interval(Duration::from_secs(25))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .tcp_keepalive(Duration::from_secs(25))
        .build()
        .map_err(|e| Failure::new("error", format!("No connection can be made: {}", why(&e))))
}
