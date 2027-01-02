//! Signing in (RFC 8252): the person's browser shows the server's page, where
//! they sign in to Envelope if they are not and let this app in, and comes
//! back with a code: to a port of this computer, or on a phone to an address
//! that the system hands to the app. Only who began the sign-in can use the
//! code (PKCE), and it is only taken from the server that was asked (`iss`,
//! RFC 9207).

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use url::Url;

use crate::wire::{CLIENT_ID, Refusal};
use crate::{Client, Failure, Result, Server};

const PATH: &str = "/signed-in";

/// What the browser shows at the end, in the person's language.
#[derive(Debug, Clone)]
pub struct Page {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Pages {
    pub done: Page,
    pub failed: Page,
}

impl Default for Pages {
    fn default() -> Pages {
        let page = |title: &str, text: &str| Page {
            title: title.into(),
            text: text.into(),
        };
        Pages {
            done: page(
                "You're signed in",
                "You can close this tab and return to Envelope.",
            ),
            failed: page(
                "Sign-in was not completed",
                "Return to Envelope and try again.",
            ),
        }
    }
}

/// A sign-in that somebody has begun: what the server's page is asked for, and
/// what only this app knows of it. An app that may be ended while its person is
/// at that page keeps this, and goes on with it ([`Client::sign_in_begun`]).
#[derive(Clone, Serialize, Deserialize)]
pub struct Begun {
    url: String,
    redirect: String,
    state: String,
    verifier: String,
}

impl Begun {
    /// Whether the browser came back to `address` from the page of this one.
    pub fn is_answered_by(&self, address: &str) -> bool {
        self.is_of_this(&said(address))
    }

    fn is_of_this(&self, given: &HashMap<String, String>) -> bool {
        given.get("state") == Some(&self.state)
    }
}

/// What an address says that the browser came back to.
fn said(address: &str) -> HashMap<String, String> {
    Url::parse(address)
        .map(|url| url.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

/// The same, with the server that is asked.
struct Asked {
    client: Client,
    begun: Begun,
}

/// A sign-in under way on a computer. Dropping it, or [`SignIn::finish`],
/// cancels it.
pub struct SignIn {
    asked: Asked,
    listener: TcpListener,
}

/// One on a phone, where the system hands over what the browser comes back
/// with.
pub struct AppSignIn {
    asked: Asked,
}

impl Client {
    /// Begins a sign-in: open its [`SignIn::url`] in the person's browser, and
    /// wait for them in [`SignIn::finish`].
    pub async fn sign_in(&self) -> Result<SignIn> {
        let listening = async {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let port = listener.local_addr()?.port();
            Ok::<_, io::Error>((listener, port))
        };
        let (listener, port) = listening.await.map_err(|e| {
            Failure::new(
                "error",
                format!("The browser would have nowhere to come back to: {e}"),
            )
        })?;
        let asked = Asked::new(self, format!("http://127.0.0.1:{port}{PATH}"))?;
        Ok(SignIn { asked, listener })
    }

    /// Begins a sign-in that comes back to `redirect`, an address of this app:
    /// show its [`AppSignIn::url`], and pass on to [`AppSignIn::finish`] what
    /// the system hands over.
    pub fn sign_in_to(&self, redirect: &str) -> Result<AppSignIn> {
        let asked = Asked::new(self, redirect.to_owned())?;
        Ok(AppSignIn { asked })
    }

    /// Goes on with a sign-in that was begun before the app was ended.
    pub fn sign_in_begun(&self, begun: Begun) -> AppSignIn {
        let client = self.clone();
        AppSignIn {
            asked: Asked { client, begun },
        }
    }
}

/// 256 bits nobody can guess.
fn secret() -> String {
    let bytes: [u8; 32] = rand::rng().random();
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Asked {
    fn new(client: &Client, redirect: String) -> Result<Asked> {
        let (state, verifier) = (secret(), secret());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = Url::parse(&client.server().url("/oauth/authorize"))
            .map_err(|e| Failure::new("error", e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", CLIENT_ID)
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", "app")
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(Asked {
            client: client.clone(),
            begun: Begun {
                url: url.into(),
                redirect,
                state,
                verifier,
            },
        })
    }

    async fn signed_in(&self, code: &str) -> Result<()> {
        let device = self.client.device();
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", CLIENT_ID),
            ("code_verifier", self.begun.verifier.as_str()),
            ("redirect_uri", self.begun.redirect.as_str()),
        ];
        // Said this once, for the person's list of devices.
        if let Some(name) = &device {
            form.push(("device_name", name));
        }
        // The person was away in the browser, and a phone stops an app that
        // nobody looks at: who knows what became of the connection.
        self.client.wire().renew();
        match self.client.wire().tokens(&form, false).await {
            Ok(tokens) => {
                self.client.session().begin(tokens).await;
                Ok(())
            }
            Err(Refusal::Refused) => Err(Failure::new(
                "auth",
                "The server did not accept this sign-in. Try again.",
            )),
            Err(Refusal::Failed(failure)) => Err(failure),
        }
    }
}

impl AppSignIn {
    /// The server's page for the person's browser.
    pub fn url(&self) -> &str {
        &self.asked.begun.url
    }

    /// What to keep of it, in case that the app is ended meanwhile.
    pub fn begun(&self) -> Begun {
        self.asked.begun.clone()
    }

    /// Signs in with the address that the browser came back to.
    pub async fn finish(self, address: &str) -> Result<()> {
        let given = said(address);
        // Of an older page that was still open, perhaps.
        if !self.asked.begun.is_of_this(&given) {
            return Err(Failure::new(
                "auth",
                "This answer is of another sign-in. Try again.",
            ));
        }
        let code = code(self.asked.client.server(), &given)?;
        self.asked.signed_in(&code).await
    }
}

impl SignIn {
    /// The server's page for the person's browser.
    pub fn url(&self) -> &str {
        &self.asked.begun.url
    }

    /// Waits until the person is done in the browser, for ten minutes at most,
    /// and signs in. The browser is told how it went once it is certain.
    pub async fn finish(self, pages: &Pages) -> Result<()> {
        let patience = self.asked.client.pace().sign_in;
        let (mut browser, answer) = tokio::time::timeout(patience, self.browser(pages))
            .await
            .map_err(|_| Failure::new("cancelled", "The sign-in took too long. Try again."))??;
        let result = match answer {
            Ok(code) => self.asked.signed_in(&code).await,
            Err(failure) => Err(failure),
        };
        let page = if result.is_ok() {
            &pages.done
        } else {
            &pages.failed
        };
        let page = html(page, result.is_ok());
        let shown = say(&mut browser, "200 OK", &page);
        let _ = tokio::time::timeout(Duration::from_secs(5), shown).await;
        result
    }

    /// Waits for the browser to come back with an answer to this sign-in.
    async fn browser(&self, pages: &Pages) -> Result<(TcpStream, Result<String>)> {
        // Browsers open connections ahead that they then do not use, so no
        // connection may keep the others waiting.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        connections.spawn(asked(stream));
                    }
                    Err(e) => {
                        tracing::debug!("a connection of the browser failed: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                },
                Some(asked) = connections.join_next() => {
                    let Ok(Some((mut stream, given))) = asked else { continue };
                    // Not of this sign-in: an old tab, or somebody who tries
                    // to end it. The person may still be at it.
                    if !self.asked.begun.is_of_this(&given) {
                        let page = html(&pages.failed, false);
                        let _ = say(&mut stream, "400 Bad Request", &page).await;
                        continue;
                    }
                    return Ok((stream, code(self.asked.client.server(), &given)));
                }
            }
        }
    }
}

/// The code in what the browser brought, or why there is none.
fn code(server: &Server, given: &HashMap<String, String>) -> Result<String> {
    // Another server's answer, or one that does not say whose it is, must not
    // be taken for this one's.
    match given.get("iss").map(|iss| iss.trim_end_matches('/')) {
        Some(iss) if iss == server.as_str() => {}
        Some(iss) => {
            tracing::warn!(iss, %server, "a sign-in came back from another server");
            return Err(Failure::new(
                "auth",
                format!("This server goes by another address: {iss}. Sign in there."),
            ));
        }
        None => {
            return Err(Failure::new(
                "auth",
                "The server's answer does not say who it is from.",
            ));
        }
    }
    if let Some(error) = given.get("error") {
        return Err(if error == "access_denied" {
            Failure::new("cancelled", "The sign-in was cancelled.")
        } else {
            let why = given.get("error_description").unwrap_or(error);
            Failure::new("auth", why.as_str())
        });
    }
    given
        .get("code")
        .filter(|code| !code.is_empty())
        .cloned()
        .ok_or_else(|| Failure::new("auth", "The server's answer has no code in it."))
}

/// What a request of the browser brings, if it is for the page we wait for.
async fn asked(mut stream: TcpStream) -> Option<(TcpStream, HashMap<String, String>)> {
    const MOST: usize = 16 * 1024;
    let mut head = Vec::new();
    let read = async {
        while !head.windows(4).any(|end| end == b"\r\n\r\n") {
            if head.len() > MOST || stream.read_buf(&mut head).await.ok()? == 0 {
                return None;
            }
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .ok()??;
    let head = String::from_utf8_lossy(&head);
    let mut line = head.lines().next()?.split_ascii_whitespace();
    let (method, target) = (line.next()?, line.next()?);
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    if method != "GET" || url.path() != PATH {
        // The page's icon, and the like.
        let _ = say(&mut stream, "404 Not Found", "").await;
        return None;
    }
    let given = url.query_pairs().into_owned().collect();
    Some((stream, given))
}

async fn say(stream: &mut TcpStream, status: &str, page: &str) -> io::Result<()> {
    let answer = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    stream.write_all(answer.as_bytes()).await?;
    stream.shutdown().await
}

/// The page the browser ends at.
fn html(page: &Page, done: bool) -> String {
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let check = if done {
        r#"<svg class="check" viewBox="0 0 48 48" aria-hidden="true"><circle cx="24" cy="24" r="21" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M15.5 24.5 21.5 30.5 33 18.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    } else {
        ""
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="light dark"><title>Envelope</title>
<style>body{{margin:0;height:100vh;display:grid;place-items:center;font:16px/1.5 system-ui,sans-serif;background:light-dark(#f4f4f4,#151515);color:light-dark(#1b1b1b,#ededed)}}
.card{{text-align:center;padding:40px 48px;border-radius:10px;background:light-dark(#fff,#1f1f1f);box-shadow:0 0 0 1px light-dark(rgb(0 0 0/.09),rgb(255 255 255/.08))}}
.check{{width:48px;height:48px;margin:0 auto 18px;color:light-dark(#1d7348,#4cc38a)}}
h1{{font-size:20px;font-weight:600;margin:0 0 6px}}p{{margin:0;color:light-dark(#505050,#ababab)}}</style></head>
<body><div class="card">{check}<h1>{}</h1><p>{}</p></div></body></html>"#,
        escape(&page.title),
        escape(&page.text),
    )
}

/// What the person calls this device: as `given`, or as the system says.
pub(crate) fn device(given: Option<&str>) -> Option<String> {
    let name: String = given
        .map(str::to_owned)
        .or_else(its_name)?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    (!name.is_empty() && name != "localhost" && name != "(none)").then_some(name)
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
fn its_name() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/hostname").ok()
}

/// Only the app can ask a phone for it.
#[cfg(any(target_os = "ios", target_os = "android"))]
fn its_name() -> Option<String> {
    None
}

/// As it is written in System Settings: "Ada's MacBook Air".
#[cfg(target_os = "macos")]
fn its_name() -> Option<String> {
    use objc2_system_configuration::SCDynamicStore;
    // SAFETY: both may be left out.
    let name = unsafe { SCDynamicStore::computer_name(None, std::ptr::null_mut()) };
    Some(name?.to_string())
}
