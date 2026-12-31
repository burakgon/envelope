use axum::body::Body;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use envelope_cloud::Directory;
use http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, SET_COOKIE};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

use super::dsql::{on_dsql, rounds, tables};
use super::{ORIGIN, world};
use crate::secret;
use crate::store::transaction;

#[tokio::test]
async fn a_session_says_who_it_is_and_what_there_is() {
    let world = world!();
    let ada = world.person("Ada").await;
    let id = ada.id().await;
    let answer = ada.get("/api/session").await;
    assert_eq!(answer.headers[CACHE_CONTROL], "no-store");
    // Every start gives the cookie another year.
    let cookie = answer.headers[SET_COOKIE].to_str().unwrap().to_owned();
    assert!(cookie.starts_with("__Host-envelope=") && cookie.contains("Max-Age=31536000;"));
    let session = answer.ok();
    let created = session["user"]["createdAt"].as_i64().unwrap();
    assert!((crate::now() - created) < 60_000);
    assert_eq!(
        session,
        json!({
            "user": {"id": id, "name": "Ada", "email": null, "createdAt": created, "mayInvite": false},
            "device": session["device"],
            "connect": {"google": true, "microsoft": true},
            "recoverable": false,
            "recoveryCodeAt": null,
            "version": "1.2.3",
        })
    );
    let devices = ada.get("/api/devices").await.ok();
    assert_eq!(devices[0]["id"], session["device"]);
    assert_eq!(devices[0]["current"], true);
    assert_eq!(devices[0]["kind"], "browser");
    assert_eq!(devices[0]["name"], "Firefox on Linux");
    assert_eq!(
        world.browser().get("/api/session/methods").await.ok(),
        json!({"passkey": true, "google": true, "microsoft": true, "signUps": "open"})
    );
    ada.patch("/api/account", json!({"name": " Ada  Lovelace\n"}))
        .await
        .ok();
    assert_eq!(
        ada.get("/api/session").await.ok()["user"]["name"],
        "Ada Lovelace"
    );
    let nameless = ada
        .patch("/api/account", json!({"name": "\u{202e} "}))
        .await;
    assert_eq!(nameless.error(), (400, "invalid".into()));
}

#[tokio::test]
async fn made_up_credentials_are_nobodys_and_cost_nothing() {
    let world = world!();
    let ada = world.person("Ada").await;
    let real = ada.cookie();
    let cookie = |value: &str| format!("__Host-envelope={value}");
    let made_up = secret::token("");
    for bad in [
        String::new(),
        cookie(""),
        cookie("x"),
        cookie(&made_up),
        cookie(&secret::hash(real.split_once('=').unwrap().1)),
        format!("envelope={}", real.split_once('=').unwrap().1),
        real[..real.len() - 1].to_owned(),
    ] {
        let browser = world.browser();
        browser.set_cookies(&bad);
        assert_eq!(
            browser.get("/api/session").await.error(),
            (401, "signedOut".into())
        );
    }
    let before = world.statements().len();
    let browser = world.browser();
    for _ in 0..50 {
        browser.set_cookies(&cookie(&secret::token("")));
        assert!(browser.who().await.is_none());
        assert!(world.who(&secret::token("enva_")).await.is_none());
        assert!(world.who(&secret::token("env_")).await.is_none());
    }
    assert_eq!(world.statements().len(), before);
    // One that was good once costs a question now and then.
    let gone = world.person("Gone").await;
    let old = gone.cookie();
    gone.post("/api/session/sign-out", json!({})).await.ok();
    world.accounts.known.forget_recent().await;
    let before = world.statements().len();
    gone.set_cookies(&old);
    for _ in 0..50 {
        assert!(gone.who().await.is_none());
    }
    assert_eq!(world.statements().len(), before + 1);

    // A session's cookie is no token, and a token no cookie; and with a wrong
    // token the cookie beside it does not count.
    let value = real.split_once('=').unwrap().1;
    assert!(world.who(value).await.is_none());
    let (_, token) = ada.token(&["mail.read"]).await;
    let browser = world.browser();
    browser.set_cookies(&cookie(&token));
    assert!(browser.who().await.is_none());
    for bad in ["Bearer x", "Bearer", "Basic eDp5", "Bearer enva_x"] {
        let answer = ada
            .request(Method::GET, "/api/session", &[("authorization", bad)], None)
            .await;
        assert_eq!(answer.error(), (401, "signedOut".into()), "{bad}");
    }
}

#[tokio::test]
async fn another_site_cannot_act_for_somebody() {
    let world = world!();
    let ada = world.person("Ada").await;
    let send = async |headers: &[(&str, &str)]| {
        let body = json!({"name": "Mallory"});
        ada.request(Method::PATCH, "/api/account", headers, Some(body))
            .await
    };
    for from in [
        &[("sec-fetch-site", "cross-site")][..],
        &[("sec-fetch-site", "same-site")],
        &[("sec-fetch-site", "none")],
        &[("sec-fetch-site", "cross-site"), ("origin", ORIGIN)],
        &[("origin", "https://evil.example")],
        &[("origin", "null")],
        &[("origin", "https://envelope.example.evil.example")],
        &[],
    ] {
        assert_eq!(
            send(from).await.error(),
            (403, "forbidden".into()),
            "{from:?}"
        );
    }
    assert_eq!(ada.get("/api/session").await.ok()["user"]["name"], "Ada");
    send(&[("origin", ORIGIN)]).await.ok();
    send(&[("sec-fetch-site", "same-origin")]).await.ok();
}

#[tokio::test]
async fn everything_about_a_person_is_theirs_alone() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (agent, _) = ada.token(&["mail.read"]).await;
    let device = ada.who().await.unwrap().id();
    world
        .sql(&format!(
            "INSERT INTO passkeys (id, person, name, credential, created_at) \
             VALUES ('key', '{0}', 'Key', '{{}}', 1), ('other', '{0}', 'Other', '{{}}', 2)",
            ada.id().await
        ))
        .await;
    let identity = Uuid::new_v4();
    world
        .sql(&format!(
            "INSERT INTO identities (provider, subject, id, person, created_at) \
             VALUES ('google', '1', '{identity}', '{}', 1)",
            ada.id().await
        ))
        .await;
    for path in [
        format!("/api/devices/{device}"),
        format!("/api/agents/{agent}"),
        format!("/api/identities/{identity}"),
        "/api/passkeys/key".into(),
        // A device is no agent and the other way round, for its own person
        // too.
    ] {
        assert_eq!(
            ben.delete(&path).await.error(),
            (404, "notFound".into()),
            "{path}"
        );
    }
    let renamed = ben
        .patch("/api/passkeys/key", json!({"name": "Mine"}))
        .await;
    assert_eq!(renamed.error(), (404, "notFound".into()));
    for list in ["/api/agents", "/api/passkeys", "/api/identities"] {
        assert_eq!(ben.get(list).await.ok(), json!([]), "{list}");
    }
    assert_eq!(
        ben.get("/api/devices").await.ok().as_array().unwrap().len(),
        1
    );

    assert_eq!(ada.get("/api/agents").await.ok()[0]["id"], json!(agent));
    let device_as_agent = ada.delete(&format!("/api/agents/{device}")).await;
    assert_eq!(device_as_agent.error(), (404, "notFound".into()));
    let agent_as_device = ada.delete(&format!("/api/devices/{agent}")).await;
    assert_eq!(agent_as_device.error(), (404, "notFound".into()));
    ada.patch("/api/passkeys/key", json!({"name": "Mine"}))
        .await
        .ok();
    assert_eq!(ada.get("/api/passkeys").await.ok()[0]["name"], "Mine");
    ada.delete("/api/passkeys/key").await.ok();
    ada.delete(&format!("/api/identities/{identity}"))
        .await
        .ok();
    ada.delete(&format!("/api/agents/{agent}")).await.ok();
}

#[tokio::test]
async fn an_agent_has_no_part_in_the_account() {
    let world = world!();
    let ada = world.person("Ada").await;
    let every = [
        "mail.read",
        "mail.modify",
        "mail.draft",
        "mail.send",
        "calendar.read",
        "calendar.write",
        "contacts.read",
        "contacts.write",
        "tasks.read",
        "tasks.write",
    ];
    let (id, token) = ada.token(&every).await;
    let who = world.who(&token).await.unwrap();
    assert!(!who.is_person());
    let bearer = format!("Bearer {token}");
    for (method, path) in [
        (Method::GET, "/api/session"),
        (Method::PATCH, "/api/account"),
        (Method::POST, "/api/recovery"),
        (Method::GET, "/api/identities"),
        (
            Method::DELETE,
            "/api/identities/00000000-0000-0000-0000-000000000000",
        ),
        (Method::POST, "/api/passkeys/add/start"),
        (Method::POST, "/api/passkeys/add/finish"),
        (Method::GET, "/api/passkeys"),
        (Method::PATCH, "/api/passkeys/x"),
        (Method::DELETE, "/api/passkeys/x"),
        (Method::GET, "/api/devices"),
        (
            Method::DELETE,
            "/api/devices/00000000-0000-0000-0000-000000000000",
        ),
        (Method::GET, "/api/agents"),
        (Method::DELETE, &format!("/api/agents/{id}")),
        (Method::POST, "/api/agents/tokens"),
        (Method::POST, "/api/oauth/decision"),
    ] {
        let body = json!({
            "name": "x", "scopes": ["mail.read"], "request": "", "allow": true, "id": "x",
            "credential": {}, "accounts": null, "expiresInDays": null,
        });
        let answer = world
            .browser()
            .request(
                method.clone(),
                path,
                &[("authorization", &bearer)],
                Some(body),
            )
            .await;
        assert_eq!(answer.error(), (403, "forbidden".into()), "{method} {path}");
    }
    // Nor does a consent page see whose agent it is.
    let start = world
        .browser()
        .request(
            Method::GET,
            "/auth/google/start?add=1",
            &[
                ("authorization", &bearer),
                ("sec-fetch-site", "same-origin"),
            ],
            None,
        )
        .await;
    assert_eq!(start.error(), (403, "forbidden".into()));
}

#[tokio::test]
async fn signing_out_ends_it_at_once() {
    let world = world!();
    let ada = world.person("Ada").await;
    let other = world.sign_in(ada.id().await).await;
    let cookie = ada.cookie();
    let answer = ada.post("/api/session/sign-out", json!({})).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(answer.headers["clear-site-data"], "\"cache\"");
    assert_eq!(ada.cookie(), "");
    ada.set_cookies(&cookie);
    // Although it was looked up a moment ago; and when it is looked up again.
    assert!(ada.who().await.is_none());
    world.accounts.known.forget_recent().await;
    assert!(ada.who().await.is_none());

    // From another device, which is in the list.
    ada.set_cookies(&world.sign_in(other.id().await).await.cookie());
    let device = ada.who().await.unwrap().id();
    let devices = other.get("/api/devices").await.ok();
    assert_eq!(devices.as_array().unwrap().len(), 2);
    other.delete(&format!("/api/devices/{device}")).await.ok();
    assert_eq!(
        ada.get("/api/session").await.error(),
        (401, "signedOut".into())
    );
    let current = other.who().await.unwrap().id();
    let answer = other.delete(&format!("/api/devices/{current}")).await;
    assert_eq!(answer.headers["clear-site-data"], "\"cache\"");
    assert_eq!(other.cookie(), "");
    // Nobody is signed in any more, which is fine.
    other.post("/api/session/sign-out", json!({})).await.ok();
}

#[tokio::test]
async fn a_tab_that_slept_gets_nothing_of_who_signed_in_since() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (ada, id) = (ada.id().await.to_string(), ben.id().await.to_string());
    let ours = ("sec-fetch-site", "same-origin");
    for (method, path) in [
        (Method::GET, "/api/session"),
        (Method::POST, "/api/session/sign-out"),
    ] {
        for not_ben in [&ada, "", "x"] {
            let headers = [ours, ("x-envelope-person", not_ben)];
            let answer = ben.request(method.clone(), path, &headers, None).await;
            assert_eq!(answer.error(), (401, "signedOut".into()), "{path}");
        }
        let headers = [ours, ("x-envelope-person", id.as_str())];
        ben.request(method, path, &headers, None).await.ok();
    }
    assert!(ben.who().await.is_none());
}

#[tokio::test]
async fn sessions_end_when_they_are_not_used() {
    let world = world!();
    let ada = world.person("Ada").await;
    let id = ada.id().await;
    let code = ada.recovery_code().await;
    // Somebody else's computer: until it is closed, or half a day.
    let visit = world.browser();
    let body = json!({"code": code, "remember": false});
    let answer = visit.post("/api/recovery/sign-in", body).await;
    let cookie = answer.headers[SET_COOKIE].to_str().unwrap().to_owned();
    assert!(
        !cookie.contains("Max-Age") && !cookie.contains("Expires"),
        "{cookie}"
    );
    answer.ok();
    let answer = visit.get("/api/session").await;
    assert!(
        answer.headers.get(SET_COOKIE).is_none(),
        "it must not become a year"
    );
    let lasts = "sessions WHERE expires_at - seen_at = 12 * 3600000";
    assert_eq!(world.count(lasts).await, 1);
    assert_eq!(
        world
            .count("sessions WHERE expires_at - seen_at = 365 * 86400000::bigint")
            .await,
        1
    );

    // Being used keeps it for as long again, written now and then.
    world
        .sql("UPDATE sessions SET seen_at = seen_at - 1000000, expires_at = 0")
        .await;
    world.accounts.known.forget_recent().await;
    assert!(visit.who().await.is_none());
    assert!(ada.who().await.is_none());
    let half_an_hour = 31 * 60 * 1000;
    let now = crate::now();
    world
        .sql(&format!(
            "UPDATE sessions SET seen_at = {}, expires_at = {}",
            now - half_an_hour,
            now + 60_000
        ))
        .await;
    world.accounts.known.forget_recent().await;
    assert_eq!(visit.id().await, id);
    world.until(lasts, 1).await;
}

#[tokio::test]
async fn a_sign_in_makes_a_new_session_and_ends_the_one_before() {
    let world = world!();
    let ada = world.person("Ada").await;
    let code = ada.recovery_code().await;
    let before = ada.cookie();
    let session = ada
        .post("/api/recovery/sign-in", json!({"code": code}))
        .await
        .ok();
    assert_eq!(session["user"]["id"], json!(ada.id().await));
    assert_ne!(ada.cookie(), before);
    let old = world.browser();
    old.set_cookies(&before);
    assert!(old.who().await.is_none());
    // A session that somebody put there before the sign-in stays nobody's.
    let made_up = format!("__Host-envelope={}", secret::token(""));
    let victim = world.browser();
    victim.set_cookies(&made_up);
    victim
        .post("/api/recovery/sign-in", json!({"code": code}))
        .await
        .ok();
    assert_ne!(victim.cookie(), made_up);
    old.set_cookies(&made_up);
    world.accounts.known.forget_recent().await;
    assert!(old.who().await.is_none());
    // One person has only so many.
    let person = ada.id().await;
    for _ in 0..105 {
        world.sign_in(person).await;
    }
    assert_eq!(world.count("sessions").await, 100);
}

/// Everything that opens the account later on, or keeps Ada out of it.
fn what_outlives_a_session(passkey: &str, identity: Uuid) -> Vec<(Method, String, Option<Value>)> {
    let token = json!({"name": "x", "scopes": ["mail.read"], "accounts": null});
    vec![
        (Method::GET, "/api/session/fresh".into(), None),
        (Method::POST, "/api/recovery".into(), Some(json!({}))),
        (
            Method::POST,
            "/api/passkeys/add/start".into(),
            Some(json!({})),
        ),
        (Method::DELETE, format!("/api/passkeys/{passkey}"), None),
        (Method::DELETE, format!("/api/identities/{identity}"), None),
        (Method::POST, "/api/agents/tokens".into(), Some(token)),
    ]
}

#[tokio::test]
async fn a_browser_left_open_gives_nobody_a_way_in_that_stays() {
    let world = world!();
    let ada = world.browser();
    super::passkeys::sign_up(&ada, "Ada").await;
    let id = ada.id().await;
    let passkeys = ada.get("/api/passkeys").await.ok();
    let passkey = passkeys[0]["id"].as_str().unwrap();
    let identity = Uuid::new_v4();
    world
        .sql(&format!(
            "INSERT INTO identities (provider, subject, id, person, created_at) \
             VALUES ('google', '1', '{identity}', '{id}', 1)"
        ))
        .await;
    let code = ada.recovery_code().await;
    let again = (403, "signInAgain".to_owned());
    let ask = async |headers: &[(&str, &str)], what: &(Method, String, Option<Value>)| {
        let (method, path, body) = what.clone();
        let ours = [headers, &[("sec-fetch-site", "same-origin")]].concat();
        ada.request(method, &path, &ours, body).await
    };

    // Whoever has got hold of the desktop app's token, however new it is.
    let app = super::oauth::app(&ada).await;
    let bearer = format!("Bearer {}", app.access);
    let as_app = [("authorization", bearer.as_str())];
    for what in what_outlives_a_session(passkey, identity) {
        assert_eq!(ask(&as_app, &what).await.error(), again, "{what:?}");
    }
    // Whoever sits down at a browser where Ada signed in some time ago.
    ada.signed_in_long_ago().await;
    for what in what_outlives_a_session(passkey, identity) {
        assert_eq!(ask(&[], &what).await.error(), again, "{what:?}");
    }
    assert_eq!(world.count("pending").await, 0);
    assert_eq!(world.count("tokens WHERE kind = 'token'").await, 0);
    // All that needs nothing special still goes, and so does signing out a
    // device that is lost.
    for path in [
        "/api/session",
        "/api/devices",
        "/api/agents",
        "/api/passkeys",
    ] {
        ada.get(path).await.ok();
    }

    // Ada signs in again where she is.
    let before = ada.cookie();
    let session = ada
        .post("/api/recovery/sign-in", json!({"code": code}))
        .await
        .ok();
    assert_eq!(session["user"]["id"], json!(id));
    for what in what_outlives_a_session(passkey, identity) {
        ask(&[], &what).await.ok();
    }
    // Who has a copy of the cookie from before has nothing now.
    let copy = world.browser();
    copy.set_cookies(&before);
    assert!(copy.who().await.is_none());
}

#[tokio::test]
async fn signing_in_again_goes_on_with_what_was_there() {
    let world = world!();
    let ada = world.person("Ada").await;
    let code = ada.recovery_code().await;
    let directory: &dyn Directory = &world.accounts;
    let sign_in = async |body: Value| {
        let answer = ada.post("/api/recovery/sign-in", body).await;
        let cookie = answer.headers[SET_COOKIE].to_str().unwrap().to_owned();
        answer.ok();
        cookie
    };
    let visits = "sessions WHERE expires_at - seen_at = 12 * 3600000";
    // Somebody else's computer.
    sign_in(json!({"code": code, "remember": false})).await;
    let target = envelope_cloud::PushTarget {
        endpoint: "https://push.example/1".into(),
        p256dh: URL_SAFE_NO_PAD.encode([4; 65]),
        auth: URL_SAFE_NO_PAD.encode([5; 16]),
        app: None,
    };
    let who = ada.who().await.unwrap();
    directory
        .add_push_target(&who, target.clone())
        .await
        .unwrap();
    assert_eq!(directory.push_targets(who.user).await.unwrap().len(), 1);

    let cookie = sign_in(json!({"code": code})).await;
    assert!(!cookie.contains("Max-Age"), "it must not become a year");
    assert_eq!(world.count(visits).await, 1);
    assert_eq!(directory.push_targets(who.user).await.unwrap(), [target]);
    // It can be made one by saying so.
    let cookie = sign_in(json!({"code": code, "remember": true})).await;
    assert!(cookie.contains("Max-Age=31536000;"));
    assert_eq!(world.count(visits).await, 0);
    // Ben at the same browser gets nothing of hers, nor she of his.
    let ben = world.person("Ben").await;
    let bens = ben.recovery_code().await;
    sign_in(json!({"code": bens})).await;
    assert!(directory.push_targets(who.user).await.unwrap().is_empty());
    assert_eq!(world.count("push_targets").await, 0);
}

#[tokio::test]
async fn a_recovery_code_opens_one_account_however_it_is_typed() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    assert_eq!(ada.get("/api/session").await.ok()["recoverable"], false);
    let first = ada.recovery_code().await;
    let bens = ben.recovery_code().await;
    assert_ne!(first, bens);
    let session = ada.get("/api/session").await.ok();
    assert_eq!(session["recoverable"], true);
    let made = session["recoveryCodeAt"].as_i64().unwrap();
    assert!((crate::now() - made) < 60_000);
    // It is not in the database.
    let bare = first.replace('-', "");
    for kept in [&first, &bare] {
        assert_eq!(
            world
                .count(&format!("people WHERE recovery LIKE '%{kept}%'"))
                .await,
            0
        );
    }
    let browser = world.browser();
    for typed in [
        first.clone(),
        format!(" {} ", bare.to_lowercase()),
        first.replace('-', " "),
    ] {
        let session = browser
            .post("/api/recovery/sign-in", json!({"code": typed}))
            .await
            .ok();
        assert_eq!(session["user"]["id"], json!(ada.id().await));
    }
    let second = ada.recovery_code().await;
    let browser = world.browser();
    for wrong in [
        first.as_str(),
        "",
        "x",
        "00000-00000-00000-00000-00000",
        &second[1..],
    ] {
        let answer = browser
            .post("/api/recovery/sign-in", json!({"code": wrong}))
            .await;
        assert_eq!(answer.error(), (403, "forbidden".into()), "{wrong}");
    }
    browser
        .post("/api/recovery/sign-in", json!({"code": second}))
        .await
        .ok();
    // Six at once are enough for anybody; the right one does not help then.
    let answer = browser
        .post("/api/recovery/sign-in", json!({"code": second}))
        .await;
    assert_eq!(answer.error(), (429, "tooMany".into()));
    world
        .browser()
        .post("/api/recovery/sign-in", json!({"code": second}))
        .await
        .ok();
}

#[tokio::test]
async fn one_way_to_sign_in_is_always_left() {
    let world = world!();
    let ada = world.person("Ada").await;
    let id = ada.id().await;
    let add = async |keys: &[&str]| {
        for key in keys {
            world
                .sql(&format!(
                    "INSERT INTO passkeys (id, person, name, credential, created_at) \
                     VALUES ('{key}', '{id}', 'Key', '{{}}', 1)"
                ))
                .await;
        }
    };
    add(&["a"]).await;
    let only = ada.delete("/api/passkeys/a").await;
    assert_eq!(only.error(), (400, "invalid".into()));
    assert_eq!(world.count("passkeys").await, 1);
    // Two that go at the same moment: one of them stays, every time.
    for round in 0..rounds(20) {
        add(&["b"]).await;
        let (a, b) = tokio::join!(ada.delete("/api/passkeys/a"), ada.delete("/api/passkeys/b"));
        assert_eq!(world.count("passkeys").await, 1, "round {round}");
        let refused = [&a, &b]
            .iter()
            .filter(|x| x.status == StatusCode::BAD_REQUEST)
            .count();
        assert_eq!(refused, 1, "{} {}", a.status, b.status);
        world.sql("DELETE FROM passkeys").await;
        add(&["a"]).await;
    }
    // With a recovery code it can go.
    ada.recovery_code().await;
    ada.delete("/api/passkeys/a").await.ok();
}

#[tokio::test]
async fn tokens_made_by_hand_do_what_they_say_until_they_end() {
    let world = world!();
    let ada = world.person("Ada").await;
    let make = async |body: Value| ada.post("/api/agents/tokens", body).await;
    let good = json!({
        "name": " My\nscript ", "scopes": ["mail.read", "tasks.write"], "accounts": [1, 3],
        "expiresInDays": 30,
    });
    let made = make(good.clone()).await.ok();
    let token = made["token"].as_str().unwrap();
    assert!(token.starts_with("env_"));
    let agent = &made["agent"];
    let created = agent["createdAt"].as_i64().unwrap();
    assert_eq!(
        *agent,
        json!({
            "id": agent["id"], "name": "My script", "uri": null, "kind": "token",
            "scopes": ["mail.read", "tasks.write"], "accounts": [1, 3], "createdAt": created,
            "lastUsedAt": null, "expiresAt": created + 30 * 86_400_000_i64,
        })
    );
    assert_eq!(ada.get("/api/agents").await.ok(), json!([agent]));
    assert_eq!(
        world
            .count(&format!("tokens WHERE token = '{token}'"))
            .await,
        0
    );
    let who = world.who(token).await.unwrap();
    let envelope_cloud::Via::Agent(grant) = &who.via else {
        panic!("{who:?}")
    };
    assert_eq!(grant.scopes.to_string(), "mail.read tasks.write");
    assert_eq!(grant.accounts, Some(vec![1, 3]));
    assert_eq!(grant.name, "My script");
    assert!(grant.by_hand);
    // The same by its id alone, for those who come without the token; and for
    // nobody but the person whose it is.
    let directory: &dyn envelope_cloud::Directory = &world.accounts;
    let ben = world.person("Ben").await.id().await;
    let known = directory.grant(who.user, grant.id).await.unwrap();
    assert_eq!(known.as_ref(), Some(grant));
    assert!(directory.grant(ben, grant.id).await.unwrap().is_none());
    assert!(directory.grant(who.user, ben).await.unwrap().is_none());

    let with = |key: &str, value: Value| {
        let mut body = good.clone();
        body[key] = value;
        body
    };
    for bad in [
        with("scopes", json!([])),
        with("scopes", json!(["app"])),
        with("scopes", json!(["mail.read", "app"])),
        with("scopes", json!(["mail.read", "everything"])),
        with("name", json!(" ")),
        with("expiresInDays", json!(0)),
        with("expiresInDays", json!(-1)),
        with("expiresInDays", json!(4000)),
        with("accounts", json!("all")),
    ] {
        assert_eq!(
            make(bad.clone()).await.error(),
            (400, "invalid".into()),
            "{bad}"
        );
    }
    assert!(make(with("expiresInDays", Value::Null)).await.ok()["agent"]["expiresAt"].is_null());

    // Revoked: at once.
    ada.delete(&format!("/api/agents/{}", agent["id"].as_str().unwrap()))
        .await
        .ok();
    assert!(world.who(token).await.is_none());
    assert!(directory.grant(who.user, grant.id).await.unwrap().is_none());
    assert_eq!(world.count("tokens").await, 1);
    // Expired.
    let (id, token) = ada.token(&["mail.read"]).await;
    assert!(directory.grant(who.user, id).await.unwrap().is_some());
    world.sql("UPDATE tokens SET expires_at = 1000").await;
    world
        .sql("UPDATE grants SET expires_at = 1000 WHERE expires_at IS NOT NULL")
        .await;
    assert!(world.who(&token).await.is_none());
    assert!(directory.grant(who.user, id).await.unwrap().is_none());

    // At most 200, however fast they are made.
    let person = ada.id().await;
    world.sql("DELETE FROM grants").await;
    world
        .sql(&format!(
            "INSERT INTO grants (id, person, kind, name, scopes, resource, created_at) \
             SELECT gen_random_uuid(), '{person}', 'token', 'x', 'mail.read', 'r', 1 \
             FROM generate_series(1, 195)"
        ))
        .await;
    let made = std::iter::repeat_with(|| make(good.clone())).take(12);
    let made = futures_join(made).await;
    let good = made
        .iter()
        .filter(|answer| answer.status.is_success())
        .count();
    assert_eq!(good, 5);
    assert_eq!(world.count("grants").await, 200);
}

/// All of them at once.
pub async fn futures_join<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut pending: Vec<_> = futures.map(|future| (Box::pin(future), None)).collect();
    std::future::poll_fn(|cx| {
        let mut ready = true;
        for (future, output) in &mut pending {
            if output.is_none() {
                match future.as_mut().poll(cx) {
                    std::task::Poll::Ready(value) => *output = Some(value),
                    std::task::Poll::Pending => ready = false,
                }
            }
        }
        if ready {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    pending
        .into_iter()
        .filter_map(|(_, output)| output)
        .collect()
}

#[tokio::test]
async fn a_person_who_is_forgotten_is_gone() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let id = ada.id().await;
    let (_, token) = ada.token(&["mail.read"]).await;
    let (_, bens) = ben.token(&["mail.read"]).await;
    let code = ada.recovery_code().await;
    assert!(world.who(&token).await.is_some());
    world.accounts.delete(id).await.unwrap();
    // At once, though both were just looked up.
    assert!(ada.who().await.is_none());
    assert!(world.who(&token).await.is_none());
    let answer = world
        .browser()
        .post("/api/recovery/sign-in", json!({"code": code}))
        .await;
    assert_eq!(answer.error(), (403, "forbidden".into()));
    for table in ["people", "sessions", "grants", "tokens"] {
        assert_eq!(world.count(table).await, 1, "{table}: only Ben's");
    }
    assert_eq!(world.count("leaving").await, 0);
    assert!(ben.who().await.is_some());
    assert!(world.who(&bens).await.is_some());
    // Again does no harm.
    world.accounts.delete(id).await.unwrap();
}

#[tokio::test]
async fn whoever_runs_the_server_sees_who_is_there_and_can_end_an_account() {
    let world = world!();
    let ada = world.browser();
    super::passkeys::sign_up(&ada, "Ada").await;
    let ben = world.person("Ben").await;
    let (id, bens) = (ada.id().await, ben.id().await);
    ada.recovery_code().await;
    let (_, token) = ada.token(&["mail.read"]).await;
    let app = super::oauth::app(&ada).await;
    world
        .sql("UPDATE people SET created_at = created_at - 1000 WHERE name = 'Ada'")
        .await;
    world
        .sql(&format!(
            "INSERT INTO identities (provider, subject, id, person, created_at) VALUES \
             ('google', 'a', '{bens}', '{bens}', 1), ('google', 'b', '{bens}', '{bens}', 1), \
             ('microsoft', 'a', '{bens}', '{bens}', 1)"
        ))
        .await;
    let people = world.accounts.people().await.unwrap();
    let ids: Vec<Uuid> = people.iter().map(|somebody| somebody.id).collect();
    assert_eq!(ids, [id, bens]);
    let somebody = &people[0];
    assert_eq!((somebody.name.as_str(), somebody.passkeys), ("Ada", 1));
    assert_eq!((somebody.google, somebody.microsoft), (0, 0));
    // The app is a device, not an agent.
    assert_eq!((somebody.recovery_code, somebody.agents), (true, 1));
    let other = &people[1];
    assert_eq!((other.passkeys, other.google, other.microsoft), (0, 2, 1));
    assert_eq!((other.recovery_code, other.agents), (false, 0));
    assert!(somebody.created_at <= somebody.seen_at && somebody.seen_at <= crate::now());
    let found = world.accounts.somebody(id).await.unwrap();
    assert_eq!(found.as_ref(), Some(somebody));
    // Somebody comes after this one, but it is nobody's.
    let nobody = Uuid::nil();
    assert_eq!(world.accounts.somebody(nobody).await.unwrap(), None);

    // Another process ends the account; this one answers from memory.
    let outside = crate::state::Outside::new("1").unwrap();
    let config = world.accounts.config.clone();
    let beside = crate::Accounts::with(config, outside).await.unwrap();
    for token in [&token, &app.access] {
        assert!(world.who(token).await.is_some());
    }
    assert!(ada.who().await.is_some());
    beside.leave(id).await.unwrap();
    assert!(ada.who().await.is_some());
    // Until it looks who is leaving, before it erases anything.
    assert_eq!(world.accounts.leaving().await.unwrap(), [id]);
    assert!(ada.who().await.is_none());
    for token in [&token, &app.access] {
        assert!(world.who(token).await.is_none());
    }
    assert_eq!(world.accounts.somebody(id).await.unwrap(), None);
    assert_eq!(ben.id().await, bens);

    // However many there are, each is there once.
    world
        .sql(
            "INSERT INTO people (id, name, mailbox_key, cell, created_at, seen_at) \
             SELECT gen_random_uuid(), 'Somebody', 'k', 'a', 1, 1 FROM generate_series(1, 1100)",
        )
        .await;
    let people = world.accounts.people().await.unwrap();
    let ids: std::collections::HashSet<Uuid> = people.iter().map(|p| p.id).collect();
    assert_eq!((people.len(), ids.len()), (1101, 1101));
    assert_eq!(people.last().unwrap().id, bens);
}

#[tokio::test]
async fn who_leaves_is_gone_at_once_and_remembered_until_their_mailbox_is_too() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (id, bens) = (ada.id().await, ben.id().await);
    let (_, token) = ada.token(&["mail.read"]).await;
    let code = ada.recovery_code().await;
    assert!(world.who(&token).await.is_some());
    assert!(world.accounts.leaving().await.unwrap().is_empty());

    world.accounts.leave(id).await.unwrap();
    assert!(ada.who().await.is_none());
    assert!(world.who(&token).await.is_none());
    let back = world.browser();
    let answer = back
        .post("/api/recovery/sign-in", json!({"code": code}))
        .await;
    assert_eq!(answer.error(), (403, "forbidden".into()));
    // Another server, which starts now, knows no more than the database.
    let mut config = world.accounts.config.clone();
    let start = async |config| {
        let outside = crate::state::Outside::new("1").unwrap();
        crate::Accounts::with(config, outside).await.unwrap()
    };
    let next = start(config.clone()).await;
    let headers = http::HeaderMap::from_iter([(http::header::COOKIE, {
        let cookie: http::HeaderValue = ada.cookie().parse().unwrap();
        cookie
    })]);
    let directory: &dyn envelope_cloud::Directory = &next;
    assert!(directory.who(&headers).await.unwrap().is_none());
    // Nobody opens the mailbox again, and without its key nobody can.
    assert!(directory.mailbox_key(id).await.is_err());
    assert!(directory.had_mailbox(id).await.is_err());
    assert_eq!(directory.mailboxes().await.unwrap(), [bens]);
    assert_eq!(world.count("tokens").await, 0);

    // It finishes what the one before has begun, as often as it takes.
    assert_eq!(next.leaving().await.unwrap(), [id]);
    next.leave(id).await.unwrap();
    assert_eq!(next.leaving().await.unwrap(), [id]);
    config.cell = "another".into();
    let elsewhere = start(config).await;
    assert!(elsewhere.leaving().await.unwrap().is_empty());
    next.delete(id).await.unwrap();
    assert!(next.leaving().await.unwrap().is_empty());
    world.accounts.delete(id).await.unwrap();
    // Nobody has to be there to leave,
    next.leave(Uuid::new_v4()).await.unwrap();
    assert!(next.leaving().await.unwrap().is_empty());
    // who is gone hears no more of what goes wrong,
    let cleo = world.person("Cleo").await;
    let id = cleo.id().await;
    world.sql("ALTER TABLE codes RENAME TO elsewhere").await;
    next.leave(id).await.unwrap();
    assert_eq!(next.leaving().await.unwrap(), [id]);
    world.sql("ALTER TABLE elsewhere RENAME TO codes").await;
    next.delete(id).await.unwrap();
    // and the others stay.
    assert_eq!(ben.id().await, bens);
    assert_eq!(world.count("leaving").await, 0);
}

/// Whoever hears of an error believes that the agent is still there, and does
/// not stop what it left to be sent.
#[tokio::test]
async fn what_has_ended_is_no_error_whatever_becomes_of_the_rest() {
    if on_dsql() {
        return eprintln!("skipped: Aurora DSQL has no triggers");
    }
    let world = world!();
    let ada = world.person("Ada").await;
    world
        .sql(
            "CREATE FUNCTION busy() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
             RAISE EXCEPTION 'busy' USING ERRCODE = '40001'; END $$",
        )
        .await;
    let agents = [
        ada.token(&["mail.read"]).await,
        ada.token(&["mail.read"]).await,
    ];
    let busy = [("UPDATE", "people"), ("DELETE", "tokens")];
    for ((when, table), (id, token)) in busy.into_iter().zip(agents) {
        assert!(world.who(&token).await.is_some());
        world
            .sql(&format!(
                "CREATE TRIGGER busy BEFORE {when} ON {table} EXECUTE FUNCTION busy()"
            ))
            .await;
        ada.delete(&format!("/api/agents/{id}")).await.ok();
        assert!(world.who(&token).await.is_none());
    }
}

#[tokio::test]
async fn whoever_holds_a_token_cannot_keep_its_owner_from_ending_it() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    let world = world!();
    let ada = world.person("Ada").await;
    let code = ada.recovery_code().await;
    let app = super::oauth::app(&ada).await;
    let device = world.who(&app.access).await.unwrap().id();
    let bearer = format!("Bearer {}", app.access);
    let headers = [("authorization", bearer.as_str())];
    let (done, refused) = (AtomicBool::new(false), AtomicU32::new(0));
    // Changes her name all the time, and with it her row in the database.
    let thief = async |n: usize| {
        let program = world.browser();
        for round in 0.. {
            if done.load(Relaxed) {
                break;
            }
            let name = Some(json!({"name": format!("Ada {n} {round}")}));
            let answer = program
                .request(Method::PATCH, "/api/account", &headers, name)
                .await;
            refused.fetch_add(
                u32::from(answer.status == StatusCode::TOO_MANY_REQUESTS),
                Relaxed,
            );
            tokio::task::yield_now().await;
        }
    };
    let owner = async {
        // What it may do at once is over soon.
        for _ in 0..12_000 {
            if refused.load(Relaxed) >= 8 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let elsewhere = world.browser();
        let answer = elsewhere
            .post("/api/recovery/sign-in", json!({"code": code}))
            .await;
        answer.ok();
        let answer = ada.delete(&format!("/api/devices/{device}")).await;
        done.store(true, Relaxed);
        answer.ok();
    };
    tokio::join!(owner, futures_join((0..8).map(thief)));
    assert!(world.who(&app.access).await.is_none());
    // Her own allowance is another one, and one for each of her devices.
    ada.patch("/api/account", json!({"name": "Ada"})).await.ok();
}

#[tokio::test]
async fn what_is_revoked_ends_though_nobody_waits_for_the_answer() {
    let world = world!();
    let ada = world.person("Ada").await;
    let (id, token) = ada.token(&["mail.read"]).await;
    assert!(world.who(&token).await.is_some());
    world.until("grants WHERE used_at IS NOT NULL", 1).await;
    // The database is busy with it (Aurora DSQL is far enough away),
    let mut busy = world.accounts.store.begin().await.unwrap();
    sqlx::query("SELECT id FROM grants FOR UPDATE")
        .execute(&mut *busy)
        .await
        .unwrap();
    // and Ada closes the page.
    let path = format!("/api/agents/{id}");
    let asked = tokio::time::timeout(std::time::Duration::from_millis(100), ada.delete(&path));
    assert!(asked.await.is_err());
    busy.rollback().await.unwrap();
    for _ in 0..500 {
        if world.who(&token).await.is_none() {
            assert_eq!(world.count("grants").await, 0);
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("it goes on reading her mail");
}

#[tokio::test]
async fn signing_in_and_leaving_can_meet() {
    let world = world!();
    for _ in 0..rounds(20) {
        let ada = world.person("Ada").await;
        let id = ada.id().await;
        let code = ada.recovery_code().await;
        let back = world.browser();
        let (left, _) = tokio::join!(
            world.accounts.leave(id),
            back.post("/api/recovery/sign-in", json!({"code": code})),
        );
        left.unwrap();
        world.accounts.known.forget_recent().await;
        assert!(back.who().await.is_none());
        for table in ["people", "sessions"] {
            assert_eq!(world.count(table).await, 0, "{table}");
        }
    }
}

#[tokio::test]
async fn a_mistake_in_a_request_is_said_as_every_other() {
    let world = world!();
    let ada = world.person("Ada").await;
    let request = Request::patch("/api/account")
        .header(CONTENT_TYPE, "application/json")
        .header("cookie", ada.cookie())
        .header("sec-fetch-site", "same-origin")
        .body(Body::from("{"))
        .unwrap();
    assert_eq!(world.send(request).await.error(), (400, "invalid".into()));
    let answer = ada.patch("/api/account", json!({"nam": "x"})).await;
    assert_eq!(answer.error(), (400, "invalid".into()));
    let request = Request::get("/api/session")
        .header(AUTHORIZATION, &b"Bearer \xff"[..])
        .body(Body::empty())
        .unwrap();
    assert_eq!(world.send(request).await.error(), (401, "signedOut".into()));
}

#[tokio::test]
async fn what_matters_for_security_is_in_the_log() {
    let world = world!();
    let ada = world.person("Ada").await;
    let code = ada.recovery_code().await;
    let elsewhere = world.browser();
    let recover = async |code: &str| {
        let body = json!({"code": code});
        elsewhere.post("/api/recovery/sign-in", body).await.status
    };
    assert_eq!(recover("not one of ours").await, StatusCode::FORBIDDEN);
    assert_eq!(recover(&code).await, StatusCode::OK);
    let (agent, token) = ada.token(&["mail.read"]).await;
    let as_agent = [("authorization", &*format!("Bearer {token}"))];
    let answer = ada
        .request(Method::GET, "/api/agents", &as_agent, None)
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    let from_afar = [("sec-fetch-site", "cross-site")];
    let path = format!("/api/agents/{agent}");
    let answer = ada.request(Method::DELETE, &path, &from_afar, None).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    ada.delete(&path).await.ok();
    let device = elsewhere.get("/api/session").await.ok()["device"].clone();
    let path = format!("/api/devices/{}", device.as_str().unwrap());
    ada.delete(&path).await.ok();
    ada.post("/api/session/sign-out", json!({})).await.ok();

    let mut lines = super::log::lines().into_iter();
    for expected in [
        "made a recovery code",
        "a wrong recovery code",
        "signed in",
        "made a token for an agent",
        "an agent asked for its person's settings",
        "refused a request from another site",
        "revoked an agent",
        "signed out a device",
        "signed out",
    ] {
        let found = lines.find(|line| line.contains(expected));
        assert!(found.is_some(), "no \"{expected}\" after the one before");
    }
}

#[tokio::test]
async fn transactions_that_meet_are_run_again() {
    let world = world!();
    let ada = world.person("Ada").await;
    let person = ada.id().await;
    let accounts = &world.accounts;
    let one = async || {
        let store = &accounts.store;
        transaction!(store, tx => {
            crate::store::Store::turn(tx, person).await?;
            let n: i64 = sqlx::query_scalar("SELECT count(*) FROM pending")
                .fetch_one(&mut *tx)
                .await?;
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            sqlx::query("INSERT INTO pending (id, kind, data, expires_at) VALUES ($1, 'x', '', 0)")
                .bind(n.to_string())
                .execute(&mut *tx)
                .await?;
        })
        .unwrap();
    };
    futures_join((0..8).map(|_| one())).await;
    assert_eq!(world.count("pending").await, 8);
    // What anybody can begin goes first and often, however much of it there is:
    // also when it is as many as go at a time.
    world
        .sql(
            "INSERT INTO pending (id, kind, data, expires_at) \
             SELECT 'n' || n, 'x', '', 0 FROM generate_series(1, 192) AS n",
        )
        .await;
    let sweep = accounts.store.sweep(false);
    let in_time = tokio::time::timeout(std::time::Duration::from_secs(30), sweep);
    in_time.await.expect("it ends");
    assert_eq!(world.count("pending").await, 0);
    // One table that fails keeps none of the others.
    world.sql("UPDATE sessions SET expires_at = 1000").await;
    accounts.store.sweep(false).await;
    assert_eq!(world.count("sessions").await, 1);
    world.sql("ALTER TABLE codes RENAME TO elsewhere").await;
    accounts.store.sweep(true).await;
    world.sql("ALTER TABLE elsewhere RENAME TO codes").await;
    assert_eq!(world.count("sessions").await, 0);
    let lines = super::log::lines();
    let failed = lines.iter().filter(|line| line.contains("could not sweep"));
    assert_eq!(failed.count(), 1);
}

#[tokio::test]
async fn servers_that_start_together_make_one_schema() {
    let world = world!();
    let aws = crate::store::Aws::default();
    let database = &world.accounts.config.database;
    let connect = || crate::store::Store::connect(database, &aws);
    // They get in each other's way somewhere else every time.
    for _ in 0..rounds(8) {
        // As at the very first start.
        for table in tables(&world.accounts.store).await {
            world.sql(&format!("DROP TABLE {table}")).await;
        }
        for store in futures_join((0..4).map(|_| connect())).await {
            store.unwrap();
        }
    }
    let ada = world.person("Ada").await;
    // And when it is there already, which changes nothing.
    let before = world.statements().len();
    connect().await.unwrap();
    for statement in &world.statements()[before..] {
        let reads = ["SELECT", "SET"]
            .iter()
            .any(|s| statement.text.starts_with(s));
        assert!(reads, "{statement}");
    }
    assert!(ada.who().await.is_some());
    // A database from before the last steps gets them, and keeps its people.
    world.sql("DROP TABLE leaving").await;
    world.sql("DROP TABLE ended_agents").await;
    world.sql("DROP TABLE invites").await;
    world
        .sql("ALTER TABLE people RENAME COLUMN recovery_at TO before")
        .await;
    world
        .sql("ALTER TABLE people RENAME COLUMN may_invite TO before_that")
        .await;
    world
        .sql("UPDATE envelope_schema SET version = version - 7")
        .await;
    assert!(world.accounts.leaving().await.is_err());
    connect().await.unwrap();
    assert!(world.accounts.leaving().await.unwrap().is_empty());
    ada.recovery_code().await;
    assert_eq!(world.count("people WHERE recovery_at > 0").await, 1);
    let id = ada.id().await;
    assert!(world.accounts.let_invite(id, true).await.unwrap());
    assert_eq!(world.count("invites").await, 0);
    assert_eq!(world.count("people").await, 1);
    // The indexes are built by and by.
    let ready = "pg_index i JOIN pg_class c ON c.oid = i.indexrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = current_schema() AND i.indisvalid AND NOT i.indisprimary";
    let indexes = crate::store::indexes();
    world.until(ready, i64::try_from(indexes).unwrap()).await;
}

#[tokio::test]
async fn on_a_developers_computer_cookies_do_without_https() {
    let world = world!();
    let mut config = world.accounts.config.clone();
    config.public_url = "http://localhost:18300".parse().unwrap();
    let outside = crate::state::Outside::new("1").unwrap();
    let accounts = crate::Accounts::with(config, outside).await.unwrap();
    let cookie = accounts.set_cookie(accounts.session_cookie(), "x", Some(60));
    assert_eq!(
        cookie,
        "envelope=x; Path=/; Max-Age=60; HttpOnly; SameSite=Lax"
    );
    let cookie = world
        .accounts
        .set_cookie(world.accounts.session_cookie(), "x", Some(60));
    assert_eq!(
        cookie,
        "__Host-envelope=x; Path=/; Max-Age=60; HttpOnly; Secure; SameSite=Lax"
    );
}

#[tokio::test]
async fn being_ready_is_asked_for_seldom() {
    let world = world!();
    let before = world.statements().len();
    for _ in 0..20 {
        world.accounts.ready().await.unwrap();
    }
    assert_eq!(world.statements().len(), before + 1);
    world.accounts.store.pool().close().await;
    world.accounts.ready().await.unwrap();
    world
        .accounts
        .ready_at
        .store(0, std::sync::atomic::Ordering::Relaxed);
    assert!(world.accounts.ready().await.is_err());
}

#[tokio::test]
async fn an_address_that_asks_too_much_waits() {
    let world = world!();
    let none = http::HeaderMap::new();
    let peer = |last: u8| Some(std::net::IpAddr::from([192, 0, 2, last]));
    let mut asked = 0;
    while world.accounts.may_ask(&none, peer(1)).is_ok() {
        asked += 1;
        assert!(asked < 100);
    }
    assert!(asked >= 60);
    world.accounts.may_ask(&none, peer(2)).unwrap();
}
