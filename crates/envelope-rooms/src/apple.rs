//! The way to iPhones and iPads. Only Apple can send something to them (APNs),
//! and it knows nothing of web push. What it carries is the same sealed
//! message (RFC 8291) as anywhere: a part of the app opens it on the device,
//! and Apple cannot.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use envelope_cloud::{Error, Result};
use http::StatusCode;
use parking_lot::Mutex;
use serde_json::{Value, json};
use url::Url;
use web_push_native::jwt_simple::algorithms::{ECDSAP256KeyPairLike, ES256KeyPair};
use web_push_native::jwt_simple::claims::Claims;
use web_push_native::jwt_simple::prelude::Duration as Valid;

/// Whom they are for: Envelope's name at Apple.
const APP: &str = "io.github.burakgon.Envelope";
/// Where devices are reached: those with Envelope from a shop or the like, and
/// those of people who are making it.
const HOSTS: [&str; 2] = ["api.push.apple.com", "api.sandbox.push.apple.com"];
const PATH: &str = "/3/device/";
/// Bytes that Apple takes, with everything around the sealed message.
const MOST: usize = 4096;
/// Apple takes a signature for an hour, and does not want a new one more than
/// every twenty minutes.
const RENEWED: Duration = Duration::from_secs(40 * 60);

pub(crate) struct Apple {
    key: ES256KeyPair,
    /// Whose app it is.
    team: String,
    signed: Mutex<Option<(Instant, String)>>,
    /// Tests have an Apple of their own.
    #[cfg(test)]
    pub at: Option<String>,
}

/// What Apple's answer means.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Took {
    Yes,
    /// Envelope is not on that device any more.
    Gone,
    /// Another signature is wanted.
    Renew,
    Later,
    No(String),
}

impl Apple {
    /// `key` is what `ENVELOPE_APPLE_PUSH_KEY` says: the team, the name of the
    /// key, and what is in its file, with a colon between each.
    pub fn new(key: &str) -> Result<Apple> {
        let wrong = |why: &str| Error::Internal(format!("ENVELOPE_APPLE_PUSH_KEY: {why}"));
        let mut parts = key.trim().splitn(3, ':');
        let (Some(team), Some(name), Some(file)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(wrong("not team:name:key"));
        };
        // Its first and last line say what it is.
        let inner: String = file
            .split("-----")
            .find(|part| !part.contains("PRIVATE KEY") && !part.trim().is_empty())
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let der = BASE64_STANDARD
            .decode(inner)
            .map_err(|_| wrong("not base64"))?;
        let pair = ES256KeyPair::from_der(&der).map_err(|e| wrong(&e.to_string()))?;
        Ok(Apple {
            key: pair.with_key_id(name),
            team: team.to_owned(),
            signed: Mutex::new(None),
            #[cfg(test)]
            at: None,
        })
    }

    /// Whether an endpoint is one of Apple's for devices. The web push of
    /// Safari has another host.
    pub fn is_for(endpoint: &Url) -> bool {
        endpoint.host_str().is_some_and(|h| HOSTS.contains(&h))
    }

    /// Whether it names a device, and nothing besides.
    pub fn names_a_device(endpoint: &Url) -> bool {
        let token = endpoint.path().strip_prefix(PATH).unwrap_or_default();
        (64..=200).contains(&token.len())
            && token.bytes().all(|b| b.is_ascii_hexdigit())
            && endpoint.port().is_none()
            && endpoint.query().is_none()
            && endpoint.fragment().is_none()
    }

    /// Who asks: a signature that is used for a while.
    pub fn bearer(&self) -> std::result::Result<String, String> {
        let mut signed = self.signed.lock();
        if let Some((when, token)) = &*signed
            && when.elapsed() < RENEWED
        {
            return Ok(token.clone());
        }
        // Apple reads who and when, and nothing else.
        let mut claims = Claims::create(Valid::from_hours(1)).with_issuer(&self.team);
        claims.expires_at = None;
        claims.invalid_before = None;
        let token = self.key.sign(claims).map_err(|e| e.to_string())?;
        *signed = Some((Instant::now(), token.clone()));
        Ok(token)
    }

    /// The next one is signed again.
    pub fn renew(&self) {
        *self.signed.lock() = None;
    }

    /// The letter to one device, which `sealed` goes into.
    pub fn letter(
        &self,
        http: &reqwest::Client,
        endpoint: &str,
        to: &Letter<'_>,
    ) -> std::result::Result<reqwest::RequestBuilder, String> {
        let until = envelope_core::db::now_ms() / 1000 + to.lasts.as_secs() as i64;
        #[cfg(test)]
        let elsewhere = self.at.as_ref().map(|at| {
            let token = endpoint.rsplit('/').next().unwrap_or_default();
            format!("{at}{PATH}{token}")
        });
        #[cfg(test)]
        let endpoint = elsewhere.as_deref().unwrap_or(endpoint);
        let request = http
            .post(endpoint)
            .bearer_auth(self.bearer()?)
            .header("apns-topic", APP)
            .header("apns-expiration", until)
            .json(&around(to));
        Ok(match to.shows {
            true => request
                .header("apns-push-type", "alert")
                .header("apns-priority", "10")
                // One about the same takes the place of the one before.
                .header("apns-collapse-id", to.about),
            // iOS wakes Envelope for it when that suits the device.
            false => request
                .header("apns-push-type", "background")
                .header("apns-priority", "5"),
        })
    }

    /// Bytes that a message may have before it is sealed.
    pub fn room() -> usize {
        // Sealed it has a head and an end, and is written in letters.
        (MOST - 512) / 4 * 3 - SEAL
    }
}

/// What sealing adds: a head with a key (86), and an end (17).
pub(crate) const SEAL: usize = 103;

pub(crate) struct Letter<'a> {
    pub sealed: &'a [u8],
    /// What it is about, as the app knows it by. Apple reads this: a number of
    /// ours, which says nothing.
    pub about: &'a str,
    pub silent: bool,
    /// Whether there is anything to see of it.
    pub shows: bool,
    pub lasts: Duration,
}

/// What Apple reads. Its words, which the app has in the person's language,
/// are shown where the message cannot be opened: after a restart, before the
/// device was unlocked for the first time.
fn around(letter: &Letter<'_>) -> Value {
    let sealed = BASE64_URL_SAFE_NO_PAD.encode(letter.sealed);
    if !letter.shows {
        return json!({ "aps": { "content-available": 1 }, "sealed": sealed });
    }
    let mut aps = json!({
        "alert": { "title": "Envelope", "loc-key": "Something new is waiting for you." },
        "mutable-content": 1,
    });
    if !letter.silent {
        aps["sound"] = "default".into();
    }
    json!({
        "aps": aps,
        "about": letter.about,
        "sealed": sealed,
    })
}

pub(crate) async fn took(answer: reqwest::Response) -> Took {
    #[derive(serde::Deserialize)]
    struct Why {
        reason: String,
    }
    let status = answer.status();
    if status.is_success() {
        return Took::Yes;
    }
    let why = envelope_net::read_limited(answer, 4096).await.ok();
    let why = why.and_then(|why| serde_json::from_slice::<Why>(&why).ok());
    let why = why.map_or_else(|| status.to_string(), |why| why.reason);
    match (status, why.as_str()) {
        (StatusCode::GONE, _) | (_, "BadDeviceToken" | "DeviceTokenNotForTopic") => Took::Gone,
        (_, "ExpiredProviderToken") => Took::Renew,
        (s, _) if s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS => Took::Later,
        _ => Took::No(why),
    }
}
