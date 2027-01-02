//! Adding a Google or Microsoft account, or a mailbox that is shared with one:
//! `POST /api/connect/{provider}` starts the sign-in, and the provider sends
//! the person back to `GET /connect/callback`. How it stands says
//! `GET /api/connect/{state}`.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use envelope_api::CallError;
use envelope_cloud::{Error, TO_PHONE};
use envelope_core::oauth::Provider;
use envelope_core::shared::SharedMailbox;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::answer::{self, With};
use super::{Asked, Caller, Refused, body};
use crate::content;
use crate::limits::SMALL_BODY;
use crate::rooms::Inner;
use crate::sign_ins::Found;

const CALLBACK: &str = "/connect/callback";

/// How often a page that came twice looks whether the account is there.
const AGAIN: Duration = Duration::from_millis(200);

#[derive(Deserialize)]
pub(super) struct Begin {
    /// The address, when the person said which account it is to be.
    hint: Option<String>,
    /// A mailbox at Microsoft 365 that is shared with that account, to add.
    mailbox: Option<SharedMailbox>,
    /// Envelope asks on a phone, where the page goes back to it.
    #[serde(default)]
    phone: bool,
}

/// `POST /api/connect/{provider}`
pub(super) async fn begin(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    Path(provider): Path<String>,
    body: Body,
) -> Result<Response, Refused> {
    let ask: Begin = body::json(&inner, &caller.person, body, SMALL_BODY).await?;
    let provider = match provider.as_str() {
        "google" => Provider::Google,
        "microsoft" => Provider::Microsoft,
        _ => return Err(Error::NotFound("There is no such provider.".into()).into()),
    };
    let room = inner.enter(caller.who.user).await?;
    let back = inner
        .config
        .public_url
        .join(CALLBACK)
        .map_err(Error::internal)?;
    let hint = ask.hint.as_deref().map(str::trim).filter(|h| !h.is_empty());
    let one_more = {
        let known = hint.filter(|_| ask.mailbox.is_none()).map(str::to_owned);
        let engine = room.engine.clone();
        move || Ok(envelope_api::check_new_account(&engine, known.as_deref()))
    };
    let one_more = caller.person.limits.on_a_thread(one_more).await?;
    one_more.map_err(|e| Error::Invalid(e.message))?;
    let sign_in = inner
        .commands
        .begin_sign_in(&room.engine, provider, back.as_str(), hint, ask.mailbox)
        .map_err(|e| match e {
            // This server has no client of its own with the provider.
            envelope_core::Error::Auth(why) => Error::Invalid(why),
            e => e.into(),
        })?;
    let begun = json!({ "url": sign_in.url, "state": sign_in.state });
    inner.sign_ins.begin(&caller.who, sign_in, ask.phone)?;
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    answer::json(&begun, with)
}

/// `GET /api/connect/{state}`: what the event says, once there is something.
pub(super) async fn stands(
    State(inner): State<Arc<Inner>>,
    caller: Caller,
    Path(state): Path<String>,
) -> Result<Response, Refused> {
    let stands = inner.sign_ins.stands(&state, caller.who.user);
    let stands = stands.ok_or_else(|| Error::NotFound("There is no such sign-in.".into()))?;
    let message = stands.unwrap_or_else(|back| json!({ "state": state, "back": back }));
    let with = With {
        held: caller.request,
        stalls: inner.timing.stalls,
    };
    answer::json(&message, with)
}

/// What the provider sends the person back with.
#[derive(Deserialize)]
pub(super) struct Back {
    #[serde(default)]
    state: String,
    code: Option<String>,
    error: Option<String>,
}

/// `GET /connect/callback`: a page that tells the window that opened it.
pub(super) async fn callback(
    State(inner): State<Arc<Inner>>,
    Asked(back): Asked<Back>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let failed = |e: CallError| page(&json!({ "state": back.state, "err": e }), false);
    let over = || {
        CallError::new(
            "invalid",
            "This sign-in is over. Start it again in Envelope.",
        )
    };
    let who = match inner.directory.who(&headers).await {
        Ok(who) => who,
        Err(e) => {
            tracing::warn!(error = ?e, "cannot tell whose mail sign-in this is");
            return failed(CallError::new("network", e.to_string()));
        }
    };
    let found = inner.sign_ins.take(&back.state, who.as_ref());
    // Found::Yes and Found::Again are for somebody.
    let user = who.map(|who| who.user).unwrap_or_default();
    let (sign_in, phone) = match found {
        Found::Yes(sign_in, phone) => (sign_in, phone),
        Found::Again(phone) => loop {
            match inner.sign_ins.stands(&back.state, user) {
                Some(Ok(message)) => return page(&message, phone),
                Some(Err(_)) => tokio::time::sleep(AGAIN).await,
                None => return failed(over()),
            }
        },
        Found::No => return failed(over()),
        Found::SignInFirst => {
            let here = uri.path_and_query().map_or(CALLBACK, |p| p.as_str());
            return go_to(&format!("/?next={}", content::segment(here)));
        }
    };

    // A task of its own: the person may close the window by now.
    let state = back.state.clone();
    let here = inner.clone();
    let done = tokio::spawn(async move {
        let room = inner.enter(user).await?;
        let result = match (back.code, back.error.as_deref()) {
            (Some(code), None) => {
                let account = inner
                    .commands
                    .finish_sign_in(&room.engine, *sign_in, &code)
                    .await;
                room.urgent();
                account
            }
            (_, Some("access_denied" | "consent_required")) => {
                Err(CallError::new("cancelled", "Cancelled"))
            }
            (_, why) => {
                tracing::info!(why, "a provider refused a mail sign-in");
                Err(CallError::new(
                    "auth",
                    "The provider did not allow the sign-in.",
                ))
            }
        };
        let message = match result {
            Ok(account) => json!({ "state": back.state, "ok": account }),
            Err(e) => json!({ "state": back.state, "err": e }),
        };
        inner.sign_ins.over(&back.state, &message);
        // For an app, and for a browser that keeps the windows apart.
        room.hub.publish("connect", &message);
        Ok::<Value, Error>(message)
    });
    let e = match done.await {
        Ok(Ok(message)) => return page(&message, phone),
        Ok(Err(e)) => CallError::new(e.kind(), e.to_string()),
        Err(_) => CallError::new("error", "Something went wrong."),
    };
    let message = json!({ "state": state, "err": e });
    here.sign_ins.over(&state, &message);
    page(&message, phone)
}

fn go_to(address: &str) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    if let Ok(address) = HeaderValue::from_str(address) {
        response.headers_mut().insert(header::LOCATION, address);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// JSON as it may stand in a script of a page.
fn in_script(value: &Value) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        match c {
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// The page the person comes back to. It has a sign and no words: the window
/// that opened it speaks their language. Then it closes itself, or goes back
/// to the app when that was in this tab or is on this `phone`; where a browser
/// does not let it, the name leads back. On a phone that is a button: Chrome
/// asks the person first when the page is in Envelope's own web app, and
/// nothing else is there once that question has gone.
fn page(message: &Value, phone: bool) -> Response {
    let nonce = Uuid::new_v4().simple();
    let good = message.get("ok").is_some();
    let (color, sign) = if good {
        ("#3e9a4a", "M5 13l5 5L20 7")
    } else {
        ("#d0453b", "M6 6l12 12M18 6L6 18")
    };
    let mut message = message.clone();
    message["type"] = "envelope-connect".into();
    let message = in_script(&message);
    let (home, way) = if phone {
        (TO_PHONE, "button")
    } else {
        ("/", "")
    };
    let html = format!(
        r##"<!doctype html>
<html><head><meta charset="utf-8"><title>Envelope</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style nonce="{nonce}">
:root {{ color-scheme: light dark }}
body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; background: light-dark(#f6f6f6, #181818); font: 500 15px system-ui, sans-serif }}
main {{ display: grid; justify-items: center; gap: 18px }}
svg {{ width: 56px; height: 56px; fill: none; stroke: {color}; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round }}
a {{ color: light-dark(#505050, #ababab); text-decoration: none }}
.button {{ padding: 13px 28px; border-radius: 99px; background: light-dark(#171717, #f2f2f2); color: light-dark(#fff, #111); font-size: 16px; font-weight: 600 }}
</style></head>
<body><main><svg viewBox="0 0 24 24" aria-hidden="true"><path d="{sign}"/></svg><a class="{way}" href="{home}">Envelope</a></main>
<script nonce="{nonce}">
const message = {message};
history.replaceState(null, '', '{CALLBACK}');
try {{ window.opener?.postMessage(message, location.origin); }} catch {{}}
try {{
  const channel = new BroadcastChannel('envelope-connect');
  channel.postMessage(message);
  channel.close();
}} catch {{}}
let here = false;
try {{
  // Without a second window the app left in this very tab: back to it, which finds there how it went.
  here = JSON.parse(sessionStorage.getItem('envelope.connect'))?.state === message.state;
  if (here) sessionStorage.setItem('envelope.connected', JSON.stringify(message));
}} catch {{}}
if (here || {phone}) location.replace(here ? '/' : '{home}');
else setTimeout(() => window.close(), 250);
</script></body></html>"##
    );
    let mut response = Response::new(Body::from(html));
    let headers = response.headers_mut();
    let html = HeaderValue::from_static("text/html; charset=utf-8");
    headers.insert(header::CONTENT_TYPE, html);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let policy = format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    if let Ok(policy) = HeaderValue::from_str(&policy) {
        headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    // With a policy of its own the browser would take the opener away from a
    // page that comes from the provider's.
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("unsafe-none"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_a_message_gets_out_of_the_script() {
        let evil =
            json!({ "err": { "message": "</script><img src=x onerror=alert(1)>&\u{2028}\"'" } });
        let text = in_script(&evil);
        assert!(!text.contains(['<', '>', '&', '\u{2028}']), "{text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), evil);
    }
}
