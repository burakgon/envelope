use std::collections::BTreeMap;
use std::sync::OnceLock;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{Method, StatusCode};
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, Request, ResponseTemplate};

use super::{Answer, Browser, World, query, world};
use crate::{SignUps, secret};

const TENANT: &str = "11111111-2222-3333-4444-555555555555";
const OTHER_TENANT: &str = "99999999-2222-3333-4444-555555555555";

/// The key the providers sign with, and one that is not theirs.
fn keys() -> &'static [KeyPair; 2] {
    static KEYS: OnceLock<[KeyPair; 2]> = OnceLock::new();
    KEYS.get_or_init(|| [(); 2].map(|()| KeyPair::generate(KeySize::Rsa2048).unwrap()))
}

fn encoded(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn signed(header: &Value, claims: &Value, key: &KeyPair) -> String {
    let what = format!(
        "{}.{}",
        encoded(header.to_string()),
        encoded(claims.to_string())
    );
    let mut signature = vec![0; key.public_modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        what.as_bytes(),
        &mut signature,
    )
    .unwrap();
    format!("{what}.{}", encoded(signature))
}

fn header() -> Value {
    json!({"alg": "RS256", "typ": "JWT", "kid": "one"})
}

/// Both providers' keys. Microsoft's says whose tokens it signs, and has one
/// for a single other tenant.
async fn publish_keys(world: &World) {
    for provider in ["google", "microsoft"] {
        let public = keys()[0].public_key();
        let one = json!({
            "kty": "RSA", "use": "sig", "kid": "one",
            "n": encoded(public.modulus().big_endian_without_leading_zero()),
            "e": encoded(public.exponent().big_endian_without_leading_zero()),
        });
        let mut keys = vec![
            json!({"kty": "EC", "kid": "ec", "crv": "P-256"}),
            one.clone(),
        ];
        if provider == "microsoft" {
            keys[1]["issuer"] = "https://login.microsoftonline.com/{tenantid}/v2.0".into();
            let mut single = one;
            single["kid"] = "single".into();
            single["issuer"] =
                format!("https://login.microsoftonline.com/{OTHER_TENANT}/v2.0").into();
            keys.push(single);
        }
        Mock::given(method("GET"))
            .and(path(format!("/{provider}/keys")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": keys})))
            .mount(&world.outside)
            .await;
    }
}

/// A browser on its way back from a provider.
struct Visit {
    provider: &'static str,
    asked: BTreeMap<String, String>,
    code: String,
}

impl Visit {
    async fn start(browser: &Browser<'_>, provider: &'static str, with: &str) -> Visit {
        let answer = browser.get(&format!("/auth/{provider}/start?{with}")).await;
        let to = answer.location();
        assert_eq!(to.host_str(), Some(format!("{provider}.example").as_str()));
        let asked = query(&to);
        assert_eq!(asked["client_id"], format!("{provider}-client"));
        assert_eq!(asked["response_type"], "code");
        assert_eq!(asked["code_challenge_method"], "S256");
        assert_eq!(
            asked["redirect_uri"],
            format!("https://envelope.example/auth/{provider}/callback")
        );
        Visit {
            provider,
            asked,
            code: secret::token("code"),
        }
    }

    fn claims(&self, subject: &str) -> Value {
        let now = crate::now() / 1000;
        let mut claims = json!({
            "iss": "https://accounts.google.com", "sub": subject,
            "aud": format!("{}-client", self.provider), "iat": now, "exp": now + 3600,
            "nonce": self.asked["nonce"], "name": "Ada Lovelace", "email": "ada@example.com",
        });
        if self.provider == "microsoft" {
            claims["iss"] = format!("https://login.microsoftonline.com/{TENANT}/v2.0").into();
            claims["tid"] = TENANT.into();
        }
        claims
    }

    /// The provider gives this token for the code, when all of the exchange
    /// is as it should be.
    async fn answered_with(&self, world: &World, token: String) {
        let expected = [
            ("grant_type", "authorization_code".to_owned()),
            ("code", self.code.clone()),
            ("client_id", format!("{}-client", self.provider)),
            ("client_secret", format!("{}-secret", self.provider)),
            ("redirect_uri", self.asked["redirect_uri"].clone()),
        ];
        let challenge = self.asked["code_challenge"].clone();
        let is_right = move |request: &Request| {
            let form: BTreeMap<String, String> = url::form_urlencoded::parse(&request.body)
                .into_owned()
                .collect();
            expected
                .iter()
                .all(|(name, value)| form.get(*name) == Some(value))
                && form
                    .get("code_verifier")
                    .is_some_and(|v| secret::hash(v) == challenge)
        };
        Mock::given(method("POST"))
            .and(path(format!("/{}/token", self.provider)))
            .and(is_right)
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id_token": token, "access_token": "x"})),
            )
            .mount(&world.outside)
            .await;
    }

    async fn back(&self, browser: &Browser<'_>) -> Answer {
        let path = format!(
            "/auth/{}/callback?state={}&code={}",
            self.provider, self.asked["state"], self.code
        );
        browser
            .request(
                Method::GET,
                &path,
                &[("sec-fetch-site", "cross-site")],
                None,
            )
            .await
    }

    /// The whole way for somebody with this subject.
    async fn sign_in(self, browser: &Browser<'_>, subject: &str) -> Answer {
        let token = signed(&header(), &self.claims(subject), &keys()[0]);
        self.answered_with(browser.world, token).await;
        self.back(browser).await
    }
}

#[track_caller]
fn why_not(answer: &Answer) -> String {
    let to = answer.location();
    assert_eq!(to.path(), "/");
    query(&to).remove("signInError").unwrap_or_default()
}

#[tokio::test]
async fn somebody_at_a_provider_is_one_person_whatever_their_address() {
    let world = world!();
    publish_keys(&world).await;
    let browser = world.browser();
    let visit = Visit::start(&browser, "google", "next=/oauth/authorize?a=1%26b=2").await;
    let answer = visit.sign_in(&browser, "1").await;
    assert_eq!(
        answer.location().as_str(),
        "https://envelope.example/oauth/authorize?a=1&b=2"
    );
    let ada = browser.get("/api/session").await.ok();
    assert_eq!(ada["user"]["name"], "Ada Lovelace");
    assert_eq!(ada["user"]["email"], "ada@example.com");
    assert_eq!(ada["recoverable"], true);

    // Again, from another browser: the same.
    let other = world.browser();
    let answer = Visit::start(&other, "google", "")
        .await
        .sign_in(&other, "1")
        .await;
    assert_eq!(answer.location().path(), "/");
    assert_eq!(other.get("/api/session").await.ok()["user"], ada["user"]);

    // The same address somewhere else, or in another tenant, is somebody else.
    let microsoft = world.browser();
    Visit::start(&microsoft, "microsoft", "")
        .await
        .sign_in(&microsoft, "1")
        .await;
    let there = microsoft.get("/api/session").await.ok();
    assert_eq!(there["user"]["email"], "ada@example.com");
    assert_ne!(there["user"]["id"], ada["user"]["id"]);
    let google = world.browser();
    Visit::start(&google, "google", "")
        .await
        .sign_in(&google, "2")
        .await;
    assert_ne!(google.id().await, browser.id().await);
    assert_eq!(world.count("people").await, 3);
    assert_eq!(
        world
            .count(&format!("identities WHERE subject = '{TENANT}/1'"))
            .await,
        1
    );
}

#[tokio::test]
async fn a_visit_belongs_to_one_browser_and_ends_once() {
    let world = world!();
    publish_keys(&world).await;
    let mallory = world.browser();
    let visit = Visit::start(&mallory, "google", "").await;
    let token = signed(&header(), &visit.claims("1"), &keys()[0]);
    visit.answered_with(&world, token).await;
    // Mallory's visit in Ada's browser would sign her in as Mallory, who then
    // reads what she adds.
    let ada = world.browser();
    assert_eq!(why_not(&visit.back(&ada).await), "expired");
    Visit::start(&ada, "google", "").await;
    assert_eq!(why_not(&visit.back(&ada).await), "expired");
    assert!(ada.who().await.is_none());
    // It has ended with that, for Mallory too.
    assert_eq!(why_not(&visit.back(&mallory).await), "expired");

    let visit = Visit::start(&ada, "google", "").await;
    let token = signed(&header(), &visit.claims("1"), &keys()[0]);
    visit.answered_with(&world, token).await;
    let before = ada.cookie();
    assert_eq!(why_not_or_in(&visit.back(&ada).await), "");
    ada.set_cookies(&before);
    world.accounts.visits.invalidate_all();
    assert_eq!(why_not(&visit.back(&ada).await), "expired");

    // Two tabs at once are fine.
    let (one, two) = (
        Visit::start(&ada, "google", "").await,
        Visit::start(&ada, "microsoft", "").await,
    );
    assert_eq!(why_not_or_in(&one.sign_in(&ada, "1").await), "");
    assert_eq!(why_not_or_in(&two.sign_in(&ada, "1").await), "");
    // Late.
    let visit = Visit::start(&ada, "google", "").await;
    world.sql("UPDATE pending SET expires_at = 1000").await;
    assert_eq!(why_not(&visit.sign_in(&ada, "1").await), "expired");
    for nonsense in ["", "?state=", "?state=x&code=y", "?error=access_denied"] {
        let answer = ada.get(&format!("/auth/google/callback{nonsense}")).await;
        assert_eq!(why_not(&answer), "expired");
    }
}

#[tokio::test]
async fn a_browser_that_asks_twice_hears_the_same() {
    let world = world!();
    publish_keys(&world).await;
    let tab = world.browser();
    let visit = Visit::start(&tab, "google", "next=/oauth/authorize?a=1").await;
    let token = signed(&header(), &visit.claims("1"), &keys()[0]);
    visit.answered_with(&world, token).await;
    // The web app on the home screen, which got the page from the tab while
    // that was still asking, and a browser with a visit of its own.
    let [app, late, other] = [(); 3].map(|()| world.browser());
    app.set_cookies(&tab.cookie());
    late.set_cookies(&tab.cookie());
    Visit::start(&other, "google", "").await;
    let (one, two) = tokio::join!(visit.back(&tab), visit.back(&app));
    for answer in [one, two] {
        assert_eq!(answer.location().path(), "/oauth/authorize");
    }
    assert_eq!(tab.cookie(), app.cookie());
    assert_eq!(app.id().await, tab.id().await);
    assert_eq!(world.count("sessions").await, 1);
    // Nobody else hears it, and nobody later.
    assert_eq!(why_not(&visit.back(&other).await), "expired");
    world.accounts.visits.invalidate_all();
    assert_eq!(why_not(&visit.back(&late).await), "expired");
    assert!(other.who().await.is_none() && late.who().await.is_none());

    // The same when nothing came of it.
    let visit = Visit::start(&late, "google", "next=/settings").await;
    let no = format!(
        "/auth/google/callback?state={}&error=access_denied",
        visit.asked["state"]
    );
    for answer in [late.get(&no).await, late.get(&no).await] {
        assert_eq!(why_not(&answer), "cancelled");
        assert_eq!(query(&answer.location())["next"], "/settings");
    }
}

#[track_caller]
fn why_not_or_in(answer: &Answer) -> String {
    query(&answer.location())
        .remove("signInError")
        .unwrap_or_default()
}

#[tokio::test]
async fn an_answer_is_from_the_provider_that_was_asked() {
    let world = world!();
    publish_keys(&world).await;
    let browser = world.browser();
    // Google's answer at Microsoft's door.
    let mut visit = Visit::start(&browser, "google", "").await;
    visit.provider = "microsoft";
    assert_eq!(why_not(&visit.sign_in(&browser, "1").await), "failed");
    let back = async |iss: &str| {
        let visit = Visit::start(&browser, "google", "").await;
        let token = signed(&header(), &visit.claims("1"), &keys()[0]);
        visit.answered_with(&world, token).await;
        let state = &visit.asked["state"];
        let code = &visit.code;
        let answer = browser
            .get(&format!(
                "/auth/google/callback?state={state}&code={code}&iss={iss}"
            ))
            .await;
        why_not_or_in(&answer)
    };
    assert_eq!(back("https://evil.example").await, "failed");
    assert_eq!(back("https://accounts.google.com").await, "");
    // Said no there.
    let visit = Visit::start(&browser, "google", "next=/settings").await;
    let state = &visit.asked["state"];
    let answer = browser
        .get(&format!(
            "/auth/google/callback?state={state}&error=access_denied"
        ))
        .await;
    assert_eq!(why_not(&answer), "cancelled");
    assert_eq!(query(&answer.location())["next"], "/settings");
    assert_eq!(query(&answer.location())["provider"], "google");
    let unknown = browser.get("/auth/github/start").await;
    assert!(unknown.status.is_client_error());
}

#[tokio::test]
async fn an_id_token_is_checked_to_the_last_letter() {
    let world = world!();
    publish_keys(&world).await;
    type Change<'a> = &'a dyn Fn(&mut Value, &mut Value);
    let attempt = async |provider: &'static str, change: Change<'_>, key: usize| {
        // Each from an address of its own: one alone cannot try this often.
        let browser = world.browser();
        let visit = Visit::start(&browser, provider, "").await;
        let (mut header, mut claims) = (header(), visit.claims("1"));
        change(&mut header, &mut claims);
        let token = signed(&header, &claims, &keys()[key]);
        visit.answered_with(&world, token).await;
        why_not_or_in(&visit.back(&browser).await)
    };
    assert_eq!(attempt("google", &|_, _| {}, 0).await, "");
    assert_eq!(attempt("google", &|_, _| {}, 1).await, "failed");
    let now = crate::now() / 1000;
    let google: [(&str, Change<'_>); 15] = [
        ("its algorithm is none", &|h, _| h["alg"] = "none".into()),
        ("its algorithm is another", &|h, _| {
            h["alg"] = "HS256".into()
        }),
        ("its key is unknown", &|h, _| h["kid"] = "two".into()),
        ("its key is of another kind", &|h, _| h["kid"] = "ec".into()),
        ("it asks for more", &|h, _| h["crit"] = json!(["b64"])),
        ("it names no key", &|h, _| h["kid"] = Value::Null),
        ("its issuer", &|_, c| {
            c["iss"] = "https://accounts.google.com.evil.example".into()
        }),
        ("its audience", &|_, c| c["aud"] = "other-client".into()),
        ("its audiences", &|_, c| {
            c["aud"] = json!(["google-client", "other-client"])
        }),
        ("its authorized party", &|_, c| {
            c["azp"] = "other-client".into()
        }),
        ("it has expired", &|_, c| c["exp"] = (now - 300).into()),
        ("it is for later", &|_, c| c["nbf"] = (now + 300).into()),
        ("its nonce", &|_, c| c["nonce"] = "x".into()),
        ("it has no nonce", &|_, c| c["nonce"] = Value::Null),
        ("its subject", &|_, c| c["sub"] = "".into()),
    ];
    for (why, change) in google {
        assert_eq!(attempt("google", change, 0).await, "failed", "{why}");
    }
    let fine: [(&str, Change<'_>); 3] = [
        ("Google's other issuer", &|_, c| {
            c["iss"] = "accounts.google.com".into()
        }),
        ("clocks differ a little", &|_, c| {
            c["exp"] = (now - 60).into()
        }),
        ("one audience in a list", &|_, c| {
            c["aud"] = json!(["google-client"])
        }),
    ];
    for (why, change) in fine {
        assert_eq!(attempt("google", change, 0).await, "", "{why}");
    }

    // Microsoft: every tenant is an issuer, and signs in its own people only.
    let issuer = |tenant: &str| format!("https://login.microsoftonline.com/{tenant}/v2.0");
    assert_eq!(attempt("microsoft", &|_, _| {}, 0).await, "");
    let microsoft: [(&str, Change<'_>); 7] = [
        ("another tenant's issuer", &|_, c| {
            c["iss"] = issuer(OTHER_TENANT).into()
        }),
        ("another tenant", &|_, c| c["tid"] = OTHER_TENANT.into()),
        ("no tenant", &|_, c| c["tid"] = Value::Null),
        ("a tenant that is none", &|_, c| {
            c["tid"] = "evil.example/x".into();
            c["iss"] = issuer("evil.example/x").into();
        }),
        ("the placeholder", &|_, c| {
            c["tid"] = "{tenantid}".into();
            c["iss"] = issuer("{tenantid}").into();
        }),
        ("a key of another tenant", &|h, _| {
            h["kid"] = "single".into()
        }),
        ("Google's issuer", &|_, c| {
            c["iss"] = "https://accounts.google.com".into()
        }),
    ];
    for (why, change) in microsoft {
        assert_eq!(attempt("microsoft", change, 0).await, "failed", "{why}");
    }
    // That key, for its tenant.
    let its_own: Change<'_> = &|h, c| {
        h["kid"] = "single".into();
        c["tid"] = OTHER_TENANT.into();
        c["iss"] = issuer(OTHER_TENANT).into();
    };
    assert_eq!(attempt("microsoft", its_own, 0).await, "");

    // Not a token, or none.
    let browser = world.browser();
    for token in ["", "x", "a.b", "a.b.c", "a.b.c.d"] {
        let visit = Visit::start(&browser, "google", "").await;
        visit.answered_with(&world, token.into()).await;
        assert_eq!(why_not(&visit.back(&browser).await), "failed", "{token}");
    }
    // The keys were fetched once per provider, and once a minute at most for
    // those that nobody has.
    let asked = world.outside.received_requests().await.unwrap();
    let asked = asked
        .iter()
        .filter(|r| r.url.path().ends_with("/keys"))
        .count();
    assert_eq!(asked, 2);
}

#[tokio::test]
async fn somebody_new_needs_an_invitation_and_somebody_known_does_not() {
    let world = world!(SignUps::Invite(vec!["welcome".into()]));
    publish_keys(&world).await;
    let browser = world.browser();
    for with in ["", "invite=wrong"] {
        let answer = Visit::start(&browser, "google", with)
            .await
            .sign_in(&browser, "1")
            .await;
        assert_eq!(why_not(&answer), "invite");
        assert!(browser.who().await.is_none());
    }
    assert_eq!(world.count("people").await, 0);
    let answer = Visit::start(&browser, "google", "invite=welcome").await;
    assert_eq!(why_not_or_in(&answer.sign_in(&browser, "1").await), "");
    let answer = Visit::start(&browser, "google", "")
        .await
        .sign_in(&browser, "1")
        .await;
    assert_eq!(why_not_or_in(&answer), "");

    // What strangers have us keep is short.
    let kept = world.count("pending").await;
    let long = format!("/auth/google/start?invite={}", "x".repeat(201));
    assert_eq!(why_not(&browser.get(&long).await), "failed");
    assert_eq!(world.count("pending").await, kept);

    // One at a time: they may share a database.
    drop(world);
    let world = world!(SignUps::Closed);
    publish_keys(&world).await;
    let browser = world.browser();
    let answer = Visit::start(&browser, "google", "invite=welcome").await;
    assert_eq!(why_not(&answer.sign_in(&browser, "1").await), "closed");
}

#[tokio::test]
async fn an_invitation_lets_somebody_in_through_a_provider_once() {
    let world = world!(SignUps::Invite(Vec::new()));
    publish_keys(&world).await;
    let owner = world.person("Grace").await;
    let id = owner.id().await;
    world.accounts.let_invite(id, true).await.unwrap();
    let made = owner.post("/api/invites", json!({})).await.ok();
    let link: url::Url = made["link"].as_str().unwrap().parse().unwrap();
    let with = link.query().unwrap();

    let ada = world.browser();
    let visit = Visit::start(&ada, "google", with).await;
    // Somebody else is on their way with the same link.
    let eve = world.browser();
    let late = Visit::start(&eve, "google", with).await;
    assert_eq!(why_not_or_in(&visit.sign_in(&ada, "1").await), "");
    assert_eq!(why_not(&late.sign_in(&eve, "2").await), "invite");
    assert_eq!(world.count("people").await, 2);
    let joined = owner.get("/api/invites").await.ok();
    assert_eq!(joined[0]["joined"]["name"], "Ada Lovelace");
    // Ada comes back by the same link, and is known.
    let again = Visit::start(&ada, "google", with).await;
    assert_eq!(why_not_or_in(&again.sign_in(&ada, "1").await), "");
    assert_eq!(world.count("people").await, 2);
}

#[tokio::test]
async fn who_is_signed_in_can_add_another_way() {
    let world = world!();
    publish_keys(&world).await;
    let ada = world.person("Ada").await;
    let id = ada.id().await;
    // Only from a link of ours: else another site takes Ada's browser through
    // this while Mallory's Google account is signed in there.
    for from in ["cross-site", "same-site", "none"] {
        let headers = [("sec-fetch-site", from)];
        let answer = ada
            .request(Method::GET, "/auth/google/start?add=1", &headers, None)
            .await;
        assert_eq!(answer.error(), (403, "forbidden".into()));
    }
    let nobody = world.browser().get("/auth/google/start?add=1").await;
    assert_eq!(nobody.error(), (401, "signedOut".into()));

    // Nor long after signing in: Ada may have left the browser open.
    ada.signed_in_long_ago().await;
    let answer = ada.get("/auth/google/start?add=1&next=/settings").await;
    assert_eq!(why_not(&answer), "again");
    assert_eq!(query(&answer.location())["next"], "/settings");
    assert_eq!(world.count("pending").await, 0);
    let ada = world.sign_in(id).await;

    let session = ada.cookie();
    let answer = Visit::start(&ada, "google", "add=1&next=/settings").await;
    let answer = answer.sign_in(&ada, "1").await;
    assert_eq!(
        answer.location().as_str(),
        "https://envelope.example/settings"
    );
    assert!(ada.cookie().contains(&session), "the session stays");
    let identities = ada.get("/api/identities").await.ok();
    assert_eq!(identities[0]["provider"], "google");
    assert_eq!(identities[0]["email"], "ada@example.com");
    assert_eq!(
        ada.get("/api/session").await.ok()["user"]["email"],
        "ada@example.com"
    );
    let elsewhere = world.browser();
    Visit::start(&elsewhere, "google", "")
        .await
        .sign_in(&elsewhere, "1")
        .await;
    assert_eq!(elsewhere.id().await, id);
    // Twice is fine; the only way left cannot go.
    let again = Visit::start(&ada, "google", "add=1")
        .await
        .sign_in(&ada, "1")
        .await;
    assert_eq!(why_not_or_in(&again), "");
    let only = format!("/api/identities/{}", identities[0]["id"].as_str().unwrap());
    assert_eq!(ada.delete(&only).await.error(), (400, "invalid".into()));

    // Ben cannot take it over, and his account does not become hers.
    let ben = world.person("Ben").await;
    let taken = Visit::start(&ben, "google", "add=1")
        .await
        .sign_in(&ben, "1")
        .await;
    assert_eq!(why_not(&taken), "taken");
    assert_eq!(ben.get("/api/identities").await.ok(), json!([]));
    // Somebody else signed in to the browser on the way.
    let visit = Visit::start(&ben, "google", "add=1").await;
    let as_ada = world.sign_in(id).await;
    ben.set_cookies(&format!(
        "{}; {}",
        ben.cookie()
            .split("; ")
            .find(|c| c.starts_with("__Host-envelope-auth="))
            .unwrap(),
        as_ada.cookie()
    ));
    assert_eq!(why_not(&visit.sign_in(&ben, "3").await), "expired");
    assert_eq!(world.count("identities").await, 1);
}

#[tokio::test]
async fn after_signing_in_people_stay_here() {
    let world = world!();
    publish_keys(&world).await;
    let browser = world.browser();
    for (next, path) in [
        ("/calendar?day=1#x", "/calendar?day=1#x"),
        ("https://evil.example/", "/"),
        ("//evil.example/", "/"),
        ("/\\evil.example/", "/"),
        ("/%09/evil.example/", "/%09/evil.example/"),
        ("/\t/evil.example/", "/"),
        ("/..//evil.example/", "/"),
        ("javascript:alert(1)", "/"),
        ("evil.example", "/"),
        ("", "/"),
    ] {
        let with: String = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("next", next)
            .finish();
        let answer = Visit::start(&browser, "google", &with)
            .await
            .sign_in(&browser, "1")
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER);
        let expected: Url = format!("https://envelope.example{path}").parse().unwrap();
        assert_eq!(answer.location(), expected, "{next}");
    }
}

#[tokio::test]
async fn at_a_strangers_computer_nothing_stays() {
    let world = world!();
    publish_keys(&world).await;
    let browser = world.browser();
    let answer = Visit::start(&browser, "google", "remember=0")
        .await
        .sign_in(&browser, "1")
        .await;
    let cookie = answer.headers[http::header::SET_COOKIE].to_str().unwrap();
    assert!(
        cookie.starts_with("__Host-envelope=") && !cookie.contains("Max-Age"),
        "{cookie}"
    );
}
