//! Invitations: who can make them, whom they let in, and when they end.

use http::Method;
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;

use super::dsql::rounds;
use super::passkeys::{Authenticator, finish};
use super::{Answer, Browser, ORIGIN, World, query, world};
use crate::SignUps;

/// A server where one comes in by invitation, or with the code "static".
fn by_invitation() -> SignUps {
    SignUps::Invite(vec!["static".into()])
}

/// Somebody whom the server's owner lets invite others.
async fn inviter<'w>(world: &'w World, name: &str) -> Browser<'w> {
    let somebody = world.person(name).await;
    let id = somebody.id().await;
    assert!(world.accounts.let_invite(id, true).await.unwrap());
    somebody
}

/// A new invitation: its id, and the code in its link.
async fn invite(from: &Browser<'_>) -> (Uuid, String) {
    let made = from.post("/api/invites", json!({})).await.ok();
    assert!(made["invite"]["joined"].is_null());
    let link: Url = made["link"].as_str().unwrap().parse().unwrap();
    assert_eq!(link.origin().ascii_serialization(), ORIGIN);
    assert_eq!(link.path(), "/");
    let id = made["invite"]["id"].as_str().unwrap().parse().unwrap();
    (id, query(&link)["invite"].clone())
}

async fn start(browser: &Browser<'_>, name: &str, code: &str) -> Answer {
    let body = json!({"name": name, "invite": code});
    browser.post("/api/passkeys/sign-up/start", body).await
}

/// All of a sign-up, or the error it ends with.
async fn come(browser: &Browser<'_>, name: &str, code: &str) -> Answer {
    let answer = start(browser, name, code).await;
    if !answer.status.is_success() {
        return answer;
    }
    let started = answer.ok();
    let credential = Authenticator::new().create(&started);
    finish(browser, "sign-up", &started["id"], credential).await
}

async fn list(from: &Browser<'_>) -> Vec<Value> {
    let list = from.get("/api/invites").await.ok();
    list.as_array().unwrap().clone()
}

fn refused() -> (u16, String) {
    (403, "forbidden".into())
}

#[tokio::test]
async fn an_invitation_lets_one_person_in_and_says_who_it_was() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    assert_eq!(
        ada.get("/api/session").await.ok()["user"]["mayInvite"],
        true
    );
    assert_eq!(list(&ada).await, Vec::<Value>::new());

    let (first, code) = invite(&ada).await;
    let (second, _) = invite(&ada).await;
    let waiting = list(&ada).await;
    assert_eq!(waiting.len(), 2);
    let ids: Vec<&Value> = waiting.iter().map(|one| &one["id"]).collect();
    assert!(ids.contains(&&json!(first)) && ids.contains(&&json!(second)));
    for one in &waiting {
        let days = one["expiresAt"].as_i64().unwrap() - one["createdAt"].as_i64().unwrap();
        assert_eq!(days, 14 * 24 * 60 * 60 * 1000);
    }
    // A copy of the database lets nobody in.
    let kept = format!("invites WHERE code LIKE '%{}%'", code.replace('-', ""));
    assert_eq!(world.count(&kept).await, 0);
    assert_eq!(
        world.count(&format!("invites WHERE code = '{code}'")).await,
        0
    );

    // However it is typed.
    let ben = world.browser();
    let typed = format!(" {} ", code.to_uppercase().replace('-', " "));
    let session = come(&ben, "Ben", &typed).await.ok();
    assert_eq!(session["user"]["name"], "Ben");
    // Whoever is invited cannot go on inviting.
    assert_eq!(session["user"]["mayInvite"], false);
    let now = list(&ada).await;
    assert_eq!(now.len(), 2);
    // Those that wait come first.
    assert_eq!(now[0]["id"], json!(second));
    assert_eq!(now[1]["id"], json!(first));
    assert_eq!(now[1]["joined"]["name"], "Ben");
    assert!(now[1]["joined"]["at"].as_i64().unwrap() > 0);

    // The link is used up.
    let eve = world.browser();
    assert_eq!(come(&eve, "Eve", &code).await.error(), refused());
    assert_eq!(world.count("people").await, 2);
    // The codes of the server's settings go on, for any number of people.
    for name in ["Cy", "Dee"] {
        come(&world.browser(), name, "static").await.ok();
    }
    assert_eq!(list(&ada).await.len(), 2);

    // They are called what they call themselves now.
    ben.patch("/api/account", json!({"name": "Benjamin"}))
        .await
        .ok();
    assert_eq!(list(&ada).await[1]["joined"]["name"], "Benjamin");
}

#[tokio::test]
async fn only_whom_the_server_lets_can_invite() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    let (id, code) = invite(&ada).await;
    let ben = world.person("Ben").await;
    let session = ben.get("/api/session").await.ok();
    assert_eq!(session["user"]["mayInvite"], false);
    assert_eq!(ben.get("/api/invites").await.error(), refused());
    let answer = ben.post("/api/invites", json!({})).await;
    assert_eq!(answer.error(), refused());
    // Nor does anybody touch another one's.
    let there = format!("/api/invites/{id}");
    assert_eq!(ben.delete(&there).await.error().0, 404);
    let nobody = world.browser();
    assert_eq!(nobody.get("/api/invites").await.error().0, 401);
    // An agent has nothing to do with it, and no other site has.
    let (_, token) = ada.token(&["mail.read"]).await;
    let bearer = format!("Bearer {token}");
    for method in [Method::GET, Method::POST] {
        let headers = [("authorization", bearer.as_str())];
        let answer = world
            .browser()
            .request(method, "/api/invites", &headers, None)
            .await;
        assert_eq!(answer.error(), refused());
    }
    let elsewhere = [("sec-fetch-site", "cross-site")];
    let answer = ada
        .request(Method::POST, "/api/invites", &elsewhere, Some(json!({})))
        .await;
    assert_eq!(answer.error(), refused());
    assert_eq!(list(&ada).await.len(), 1);

    // Once they may no longer, what waits is worth nothing.
    let ada_id = ada.id().await;
    assert!(world.accounts.let_invite(ada_id, false).await.unwrap());
    assert_eq!(ada.get("/api/invites").await.error(), refused());
    assert_eq!(
        come(&world.browser(), "Eve", &code).await.error(),
        refused()
    );
    assert_eq!(world.count("invites").await, 0);
    assert!(
        !world
            .accounts
            .let_invite(Uuid::new_v4(), true)
            .await
            .unwrap()
    );

    // Where everybody can come in by themselves, or nobody can, there is
    // nothing to invite to. One at a time: they may share a database.
    drop((ada, ben, nobody));
    drop(world);
    for sign_ups in [SignUps::Open, SignUps::Closed] {
        let world = world!(sign_ups);
        let ada = inviter(&world, "Ada").await;
        let session = ada.get("/api/session").await.ok();
        assert_eq!(session["user"]["mayInvite"], false);
        assert_eq!(ada.post("/api/invites", json!({})).await.error(), refused());
    }
}

#[tokio::test]
async fn an_invitation_can_be_taken_back_until_somebody_came() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    let (id, code) = invite(&ada).await;
    // Begun with it, and taken back before the end.
    let ben = world.browser();
    let started = start(&ben, "Ben", &code).await.ok();
    let there = format!("/api/invites/{id}");
    ada.delete(&there).await.ok();
    assert_eq!(ada.delete(&there).await.error().0, 404);
    assert_eq!(start(&ben, "Ben", &code).await.error(), refused());
    let credential = Authenticator::new().create(&started);
    let answer = finish(&ben, "sign-up", &started["id"], credential).await;
    assert_eq!(answer.error(), refused());
    assert_eq!(world.count("people").await, 1);

    let (id, code) = invite(&ada).await;
    come(&ben, "Ben", &code).await.ok();
    let there = format!("/api/invites/{id}");
    assert_eq!(ada.delete(&there).await.error().0, 404);
    assert_eq!(list(&ada).await.len(), 1);
}

#[tokio::test]
async fn of_two_who_come_with_the_same_one_is_let_in() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    for round in 1..=rounds(10) as i64 {
        let (_, code) = invite(&ada).await;
        let (ben, eve) = (world.browser(), world.browser());
        // Both see that it is good, and make a passkey.
        let mut begun = Vec::new();
        for (browser, name) in [(&ben, "Ben"), (&eve, "Eve")] {
            let started = start(browser, name, &code).await.ok();
            let credential = Authenticator::new().create(&started);
            begun.push((browser, started["id"].clone(), credential));
        }
        let [(b, b_id, b_key), (e, e_id, e_key)] = begun.try_into().ok().unwrap();
        let (one, other) = tokio::join!(
            finish(b, "sign-up", &b_id, b_key),
            finish(e, "sign-up", &e_id, e_key)
        );
        let in_now = [&one, &other].map(|answer| answer.status.is_success());
        assert_ne!(in_now[0], in_now[1], "one of them");
        let out = if in_now[0] { other } else { one };
        assert_eq!(out.error(), refused());
        assert_eq!(world.count("people").await, 1 + round);
    }
}

#[tokio::test]
async fn the_last_day_counts_in_full() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    let (_, code) = invite(&ada).await;
    // Half a day after the fourteenth has begun, and then another half.
    world
        .sql("UPDATE invites SET expires_at = expires_at - 14 * 86400000 - 43200000")
        .await;
    assert_eq!(list(&ada).await.len(), 1);
    start(&world.browser(), "Ben", &code).await.ok();
    world
        .sql("UPDATE invites SET expires_at = expires_at - 43200000")
        .await;
    assert_eq!(list(&ada).await, Vec::<Value>::new());
    let late = start(&world.browser(), "Eve", &code).await;
    assert_eq!(late.error(), refused());
}

#[tokio::test]
async fn an_invitation_ends() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    let (_, code) = invite(&ada).await;
    let (_, other) = invite(&ada).await;
    let ben = world.browser();
    let started = start(&ben, "Ben", &code).await.ok();
    world
        .sql("UPDATE invites SET expires_at = created_at - 1")
        .await;
    assert_eq!(list(&ada).await, Vec::<Value>::new());
    let eve = world.browser();
    assert_eq!(start(&eve, "Eve", &code).await.error(), refused());
    // Who has begun with it in time can go on, also when it is swept then.
    world.accounts.store.sweep(true).await;
    let credential = Authenticator::new().create(&started);
    finish(&ben, "sign-up", &started["id"], credential)
        .await
        .ok();
    assert_eq!(list(&ada).await[0]["joined"]["name"], "Ben");
    // A day later the other one is gone altogether, and Ben's stays.
    world
        .sql("UPDATE invites SET expires_at = expires_at - 86400001")
        .await;
    world.accounts.store.sweep(true).await;
    assert_eq!(world.count("invites").await, 1);
    assert_eq!(list(&ada).await.len(), 1);
    assert_eq!(start(&eve, "Eve", &other).await.error(), refused());
}

#[tokio::test]
async fn there_are_only_so_many_that_wait() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    for _ in 0..50 {
        invite(&ada).await;
    }
    let answer = ada.post("/api/invites", json!({})).await;
    assert_eq!(answer.error(), (400, "invalid".into()));
    // Those that have ended are no longer in the way.
    world
        .sql("UPDATE invites SET expires_at = created_at - 1")
        .await;
    invite(&ada).await;
}

#[tokio::test]
async fn nothing_is_left_of_who_leaves() {
    let world = world!(by_invitation());
    let ada = inviter(&world, "Ada").await;
    let (_, code) = invite(&ada).await;
    let (_, open) = invite(&ada).await;
    let ben = world.browser();
    come(&ben, "Ben", &code).await.ok();
    // Whom Ada invited goes, and with them what says that they were here.
    let id = ben.id().await;
    world.accounts.delete(id).await.unwrap();
    assert_eq!(list(&ada).await.len(), 1);
    assert_eq!(world.count("invites").await, 1);
    // Ada goes, and whom she invited does not come any more.
    let id = ada.id().await;
    world.accounts.delete(id).await.unwrap();
    assert_eq!(world.count("invites").await, 0);
    assert_eq!(
        come(&world.browser(), "Eve", &open).await.error(),
        refused()
    );
}

#[tokio::test]
async fn made_up_codes_ask_the_database_nothing() {
    let world = world!(by_invitation());
    let browser = world.browser();
    let before = world.statements().len();
    for code in ["", "wrong", "static!", "aaaa-bbbb-ccc", "uuuu-uuuu-uuuu"] {
        assert_eq!(start(&browser, "Eve", code).await.error(), refused());
    }
    assert_eq!(world.statements().len(), before);
}
