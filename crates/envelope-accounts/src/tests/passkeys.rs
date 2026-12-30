use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use super::{Answer, Browser, ORIGIN, world};
use crate::{SignUps, secret};

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const HAS_CREDENTIAL: u8 = 0x40;

/// A phone or a computer that keeps passkeys, as far as a server sees it.
pub struct Authenticator {
    id: Vec<u8>,
    key: EcdsaKeyPair,
    /// Whose passkey it is, as the server said when it was made.
    user: Vec<u8>,
    counter: u32,
    flags: u8,
    origin: &'static str,
    site: &'static str,
}

fn encoded(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decoded(text: &Value) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(text.as_str().unwrap()).unwrap()
}

impl Authenticator {
    pub fn new() -> Authenticator {
        let algorithm = &ECDSA_P256_SHA256_ASN1_SIGNING;
        let key = EcdsaKeyPair::generate_pkcs8(algorithm, &SystemRandom::new()).unwrap();
        Authenticator {
            id: secret::random::<32>().to_vec(),
            key: EcdsaKeyPair::from_pkcs8(algorithm, key.as_ref()).unwrap(),
            user: Vec::new(),
            counter: 0,
            flags: USER_PRESENT | USER_VERIFIED,
            origin: ORIGIN,
            site: "envelope.example",
        }
    }

    fn client_data(&self, kind: &str, options: &Value) -> Vec<u8> {
        json!({
            "type": kind,
            "challenge": options["publicKey"]["challenge"],
            "origin": self.origin,
            "crossOrigin": false,
        })
        .to_string()
        .into_bytes()
    }

    fn data(&mut self, flags: u8) -> Vec<u8> {
        self.counter += 1;
        let mut data = secret::digest(self.site.as_bytes()).to_vec();
        data.push(flags);
        data.extend(self.counter.to_be_bytes());
        data
    }

    /// `navigator.credentials.create`.
    pub fn create(&mut self, options: &Value) -> Value {
        let options = &options["options"];
        let public = &options["publicKey"];
        assert_eq!(public["rp"]["id"], "envelope.example");
        assert_eq!(public["authenticatorSelection"]["residentKey"], "required");
        assert_eq!(
            public["authenticatorSelection"]["userVerification"],
            "required"
        );
        self.user = decoded(&public["user"]["id"]);
        let mut data = self.data(self.flags | HAS_CREDENTIAL);
        data.extend([0; 16]);
        data.extend((self.id.len() as u16).to_be_bytes());
        data.extend(&self.id);
        // The key as COSE has it: {1: 2, 3: -7, -1: 1, -2: x, -3: y}.
        let point = self.key.public_key().as_ref();
        data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
        data.extend(&point[1..33]);
        data.extend([0x22, 0x58, 0x20]);
        data.extend(&point[33..65]);
        // {"fmt": "none", "attStmt": {}, "authData": data}
        let mut attestation = vec![0xa3, 0x63];
        attestation.extend(b"fmt");
        attestation.push(0x64);
        attestation.extend(b"none");
        attestation.push(0x67);
        attestation.extend(b"attStmt");
        attestation.extend([0xa0, 0x68]);
        attestation.extend(b"authData");
        attestation.extend([0x58, u8::try_from(data.len()).unwrap()]);
        attestation.extend(data);
        json!({
            "id": encoded(&self.id),
            "rawId": encoded(&self.id),
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
            "response": {
                "attestationObject": encoded(attestation),
                "clientDataJSON": encoded(self.client_data("webauthn.create", options)),
                "transports": ["internal"],
            },
        })
    }

    /// `navigator.credentials.get`.
    fn get(&mut self, options: &Value) -> Value {
        let options = &options["options"];
        assert!(options.get("mediation").is_none_or(Value::is_null));
        let public = &options["publicKey"];
        assert_eq!(public["userVerification"], "required");
        assert!(
            public["allowCredentials"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
        let data = self.data(self.flags);
        let client_data = self.client_data("webauthn.get", options);
        let mut signed = data.clone();
        signed.extend(secret::digest(&client_data));
        let signature = self.key.sign(&SystemRandom::new(), &signed).unwrap();
        json!({
            "id": encoded(&self.id),
            "rawId": encoded(&self.id),
            "type": "public-key",
            "clientExtensionResults": {},
            "response": {
                "authenticatorData": encoded(data),
                "clientDataJSON": encoded(client_data),
                "signature": encoded(signature),
                "userHandle": encoded(&self.user),
            },
        })
    }
}

pub async fn finish(browser: &Browser<'_>, what: &str, id: &Value, credential: Value) -> Answer {
    let body = json!({"id": id, "credential": credential});
    browser
        .post(&format!("/api/passkeys/{what}/finish"), body)
        .await
}

pub async fn sign_up(browser: &Browser<'_>, name: &str) -> (Authenticator, Value) {
    let mut key = Authenticator::new();
    let started = browser
        .post("/api/passkeys/sign-up/start", json!({"name": name}))
        .await
        .ok();
    let credential = key.create(&started);
    let session = finish(browser, "sign-up", &started["id"], credential)
        .await
        .ok();
    (key, session)
}

pub async fn sign_in(browser: &Browser<'_>, key: &mut Authenticator) -> Answer {
    let started = browser
        .post("/api/passkeys/sign-in/start", json!({}))
        .await
        .ok();
    let credential = key.get(&started);
    finish(browser, "sign-in", &started["id"], credential).await
}

#[tokio::test]
async fn a_passkey_makes_an_account_and_signs_in_without_a_name() {
    let world = world!();
    let ada = world.browser();
    let (mut key, session) = sign_up(&ada, " Ada ").await;
    assert_eq!(session["user"]["name"], "Ada");
    assert_eq!(session["recoverable"], false);
    assert_eq!(ada.get("/api/session").await.ok(), session);
    let passkeys = ada.get("/api/passkeys").await.ok();
    assert_eq!(passkeys[0]["name"], "Firefox on Linux");
    assert!(passkeys[0]["lastUsedAt"].is_null());

    let elsewhere = world.browser();
    let there = sign_in(&elsewhere, &mut key).await.ok();
    assert_eq!(there["user"], session["user"]);
    assert_ne!(there["device"], session["device"]);
    assert!(ada.get("/api/passkeys").await.ok()[0]["lastUsedAt"].is_i64());
    // Everybody has a mailbox key from the start.
    let id = ada.id().await;
    envelope_cloud::Directory::mailbox_key(&world.accounts, id)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_answer_of_a_passkey_works_once() {
    let world = world!();
    let browser = world.browser();
    let mut key = Authenticator::new();
    let started = browser
        .post("/api/passkeys/sign-up/start", json!({"name": "Ada"}))
        .await
        .ok();
    let credential = key.create(&started);
    finish(&browser, "sign-up", &started["id"], credential.clone())
        .await
        .ok();
    let again = finish(&browser, "sign-up", &started["id"], credential).await;
    assert_eq!(again.error(), (400, "invalid".into()));

    let started = browser
        .post("/api/passkeys/sign-in/start", json!({}))
        .await
        .ok();
    let credential = key.get(&started);
    finish(&browser, "sign-in", &started["id"], credential.clone())
        .await
        .ok();
    let thief = world.browser();
    let again = finish(&thief, "sign-in", &started["id"], credential.clone()).await;
    assert_eq!(again.error(), (400, "invalid".into()));
    // Nor in a ceremony of its own, which has another challenge.
    let started = thief
        .post("/api/passkeys/sign-in/start", json!({}))
        .await
        .ok();
    let again = finish(&thief, "sign-in", &started["id"], credential).await;
    assert_eq!(again.error(), (403, "forbidden".into()));

    // Nor late, nor as the end of another kind of ceremony.
    let started = thief
        .post("/api/passkeys/sign-in/start", json!({}))
        .await
        .ok();
    world.sql("UPDATE pending SET expires_at = 1000").await;
    let credential = key.get(&started);
    let late = finish(&thief, "sign-in", &started["id"], credential).await;
    assert_eq!(late.error(), (400, "invalid".into()));
    let started = thief
        .post("/api/passkeys/sign-in/start", json!({}))
        .await
        .ok();
    let credential = Authenticator::new().create(&json!({"options": {"publicKey": {
        "rp": {"id": "envelope.example"},
        "authenticatorSelection": {"residentKey": "required", "userVerification": "required"},
        "user": {"id": "AAAA"},
        "challenge": started["options"]["publicKey"]["challenge"],
    }}}));
    let other = finish(&thief, "sign-up", &started["id"], credential).await;
    assert_eq!(other.error(), (400, "invalid".into()));
    assert!(thief.who().await.is_none());
}

#[tokio::test]
async fn a_passkey_that_is_not_right_opens_nothing() {
    let world = world!();
    let (mut key, _) = sign_up(&world.browser(), "Ada").await;
    let (bens, _) = sign_up(&world.browser(), "Ben").await;
    let browser = world.browser();
    type Change<'a> = &'a dyn Fn(&mut Authenticator);
    let wrong: [(&str, Change<'_>); 7] = [
        ("the person was not checked", &|key| {
            key.flags = USER_PRESENT
        }),
        ("it was made for a copy of our site", &|key| {
            key.origin = "https://envelope.example.evil.example";
        }),
        ("it is for another site", &|key| key.site = "evil.example"),
        ("it says it is Ben's", &|key| key.user = bens.user.clone()),
        ("it says it is Ben's passkey", &|key| {
            key.user = bens.user.clone();
            key.id = bens.id.clone();
        }),
        ("nobody has it", &|key| key.id = vec![1; 32]),
        // It does not know how often it was used.
        ("it is a copy", &|key| key.counter = 0),
    ];
    sign_in(&browser, &mut key).await.ok();
    for (why, change) in wrong {
        let (id, user, counter) = (key.id.clone(), key.user.clone(), key.counter);
        change(&mut key);
        let answer = sign_in(&browser, &mut key).await;
        assert_eq!(answer.error(), (403, "forbidden".into()), "{why}");
        (key.id, key.user, key.counter) = (id, user, counter);
        key.flags = USER_PRESENT | USER_VERIFIED;
        key.origin = ORIGIN;
        key.site = "envelope.example";
    }
    sign_in(&browser, &mut key).await.ok();
}

#[tokio::test]
async fn a_new_account_needs_what_the_server_asks_for() {
    let world = world!(SignUps::Invite(vec!["first".into(), "second-code".into()]));
    let browser = world.browser();
    let start = async |body: Value| browser.post("/api/passkeys/sign-up/start", body).await;
    for invite in [
        Value::Null,
        json!(""),
        json!("firs"),
        json!("first "),
        json!("FIRST"),
    ] {
        let answer = start(json!({"name": "Ada", "invite": invite})).await;
        // Spaces around it are how people paste.
        if invite == "first " {
            answer.ok();
        } else {
            assert_eq!(answer.error(), (403, "forbidden".into()), "{invite}");
        }
    }
    let mut key = Authenticator::new();
    let started = start(json!({"name": "Ada", "invite": "second-code"}))
        .await
        .ok();
    let credential = key.create(&started);
    finish(&browser, "sign-up", &started["id"], credential)
        .await
        .ok();
    assert_eq!(
        browser.get("/api/session/methods").await.ok()["signUps"],
        "invite"
    );
    // Who is here already needs no code.
    sign_in(&world.browser(), &mut key).await.ok();

    // One at a time: they may share a database.
    drop(world);
    let world = world!(SignUps::Closed);
    let answer = world
        .browser()
        .post(
            "/api/passkeys/sign-up/start",
            json!({"name": "Ada", "invite": "first"}),
        )
        .await;
    assert_eq!(answer.error(), (403, "forbidden".into()));
}

#[tokio::test]
async fn more_passkeys_are_added_by_who_is_signed_in() {
    let world = world!();
    let ada = world.browser();
    let (first, session) = sign_up(&ada, "Ada").await;
    let started = ada
        .post("/api/passkeys/add/start", json!({"name": "My phone"}))
        .await
        .ok();
    // The device that has one does not make a second.
    let there = &started["options"]["publicKey"]["excludeCredentials"];
    assert_eq!(there[0]["id"], json!(encoded(&first.id)));
    let mut phone = Authenticator::new();
    let credential = phone.create(&started);

    // Ben cannot finish what Ada began, which would give his phone her mail.
    let ben = world.browser();
    sign_up(&ben, "Ben").await;
    let answer = finish(&ben, "add", &started["id"], credential).await;
    assert_eq!(answer.error(), (400, "invalid".into()));
    assert_eq!(
        world
            .browser()
            .post("/api/passkeys/add/start", json!({}))
            .await
            .error(),
        (401, "signedOut".into())
    );

    let started = ada
        .post("/api/passkeys/add/start", json!({"name": "My phone"}))
        .await
        .ok();
    let credential = phone.create(&started);
    let added = finish(&ada, "add", &started["id"], credential).await.ok();
    assert_eq!(added["name"], "My phone");
    assert_eq!(ada.get("/api/passkeys").await.ok()[1], added);
    assert_eq!(ada.get("/api/session").await.ok()["recoverable"], true);
    let there = sign_in(&world.browser(), &mut phone).await.ok();
    assert_eq!(there["user"]["id"], session["user"]["id"]);

    // Removed, it is no way in any more.
    let id = added["id"].as_str().unwrap();
    ada.delete(&format!("/api/passkeys/{id}")).await.ok();
    let answer = sign_in(&world.browser(), &mut phone).await;
    assert_eq!(answer.error(), (403, "forbidden".into()));

    // One that somebody has already cannot be added by another, nor sign up.
    let new = world.browser();
    let started = new
        .post("/api/passkeys/sign-up/start", json!({"name": "Eve"}))
        .await
        .ok();
    let mut copy = Authenticator::new();
    copy.id = first.id.clone();
    let credential = copy.create(&started);
    let answer = finish(&new, "sign-up", &started["id"], credential).await;
    assert_eq!(answer.error(), (400, "invalid".into()));
    assert_eq!(world.count("people").await, 2);
    let started = ben.post("/api/passkeys/add/start", json!({})).await.ok();
    let mut copy = Authenticator::new();
    copy.id = first.id.clone();
    let credential = copy.create(&started);
    let answer = finish(&ben, "add", &started["id"], credential).await;
    assert_eq!(answer.error(), (400, "invalid".into()));
}
