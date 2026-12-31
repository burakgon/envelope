use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use envelope_cloud::{Directory, Error, PushTarget};
use http::HeaderMap;
use http::header::COOKIE;
use uuid::Uuid;

use super::{Statement, World, world};

const MONTH: i64 = 30 * 24 * 60 * 60 * 1000;

fn directory(world: &World) -> Arc<dyn Directory> {
    Arc::new(world.accounts.clone())
}

fn target(endpoint: &str) -> PushTarget {
    PushTarget {
        endpoint: endpoint.into(),
        p256dh: URL_SAFE_NO_PAD.encode([4; 65]),
        auth: URL_SAFE_NO_PAD.encode([5; 16]),
        app: None,
    }
}

#[tokio::test]
async fn a_mailbox_key_is_one_persons_and_kept_wrapped() {
    let world = world!();
    let directory = directory(&world);
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (ada, ben) = (ada.id().await, ben.id().await);
    let key = directory.mailbox_key(ada).await.unwrap();
    assert_eq!(directory.mailbox_key(ada).await.unwrap(), key);
    assert_ne!(directory.mailbox_key(ben).await.unwrap(), key);
    // Whoever can write to the database cannot give one's key to the other.
    world
        .sql(&format!(
            "UPDATE people SET mailbox_key = (SELECT mailbox_key FROM people WHERE id = '{ada}') \
             WHERE id = '{ben}'"
        ))
        .await;
    assert!(directory.mailbox_key(ben).await.is_err());
    assert!(matches!(
        directory.mailbox_key(Uuid::new_v4()).await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn whether_there_was_a_mailbox_is_known_or_an_error() {
    let world = world!();
    let directory = directory(&world);
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (ada, ben) = (ada.id().await, ben.id().await);
    assert!(!directory.had_mailbox(ada).await.unwrap());
    directory.mailbox_kept(ada).await.unwrap();
    assert!(directory.had_mailbox(ada).await.unwrap());
    assert!(!directory.had_mailbox(ben).await.unwrap());

    // Said again, the first time stays.
    world
        .sql("UPDATE people SET mailbox_at = 5 WHERE mailbox_at IS NOT NULL")
        .await;
    directory.mailbox_kept(ada).await.unwrap();
    assert_eq!(world.count("people WHERE mailbox_at = 5").await, 1);

    // Nobody is not somebody without a mailbox.
    let nobody = Uuid::new_v4();
    assert!(matches!(
        directory.had_mailbox(nobody).await,
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        directory.mailbox_kept(nobody).await,
        Err(Error::NotFound(_))
    ));

    // A database that does not know says so, whatever was known before.
    world
        .sql("ALTER TABLE people RENAME COLUMN mailbox_at TO elsewhere")
        .await;
    assert!(matches!(
        directory.had_mailbox(ada).await,
        Err(Error::Internal(_))
    ));
    assert!(matches!(
        directory.had_mailbox(ben).await,
        Err(Error::Internal(_))
    ));
    assert!(directory.mailbox_kept(ben).await.is_err());
    world
        .sql("ALTER TABLE people RENAME COLUMN elsewhere TO mailbox_at")
        .await;
    assert!(directory.had_mailbox(ada).await.unwrap());
    world.accounts.store.pool().close().await;
    assert!(matches!(
        directory.had_mailbox(ada).await,
        Err(Error::Unavailable(_))
    ));
    assert!(matches!(
        directory.had_mailbox(ben).await,
        Err(Error::Unavailable(_))
    ));
    assert!(matches!(
        directory.mailbox_kept(ben).await,
        Err(Error::Unavailable(_))
    ));
}

#[tokio::test]
async fn mailboxes_are_those_of_people_whose_mail_somebody_wants() {
    let world = world!();
    let directory = directory(&world);
    let long_ago = crate::now() - MONTH - 1;
    let mut people = Vec::new();
    for name in [
        "session",
        "agent",
        "notifications",
        "signed out",
        "away",
        "elsewhere",
    ] {
        people.push((name, world.person(name).await));
    }
    let ids: Vec<Uuid> = {
        let mut ids = Vec::new();
        for (_, browser) in &people {
            ids.push(browser.id().await);
        }
        ids
    };
    let (_, token) = people[1].1.token(&["mail.read"]).await;
    let asked = world.who(&token).await.unwrap();
    assert_eq!(asked.user, ids[1]);
    let who = people[2].1.who().await.unwrap();
    directory
        .add_push_target(&who, target("https://push.example/1"))
        .await
        .unwrap();
    people[3]
        .1
        .post("/api/session/sign-out", serde_json::json!({}))
        .await
        .ok();
    // The agent's "last used" is written in passing.
    world.until("grants WHERE used_at IS NOT NULL", 1).await;

    // All but the first and the one who signed out were not here for long.
    let expected = |names: &[&str]| {
        let mut expected: Vec<Uuid> = people
            .iter()
            .zip(&ids)
            .filter(|((name, _), _)| names.contains(name))
            .map(|(_, id)| *id)
            .collect();
        expected.sort();
        expected
    };
    let found = async || {
        let mut found = directory.mailboxes().await.unwrap();
        found.sort();
        found
    };
    world
        .sql("UPDATE people SET cell = 'other' WHERE name = 'elsewhere'")
        .await;
    assert_eq!(
        found().await,
        expected(&["session", "agent", "notifications", "signed out", "away"])
    );
    world
        .sql(&format!(
            "UPDATE people SET seen_at = {long_ago} WHERE name <> 'signed out'"
        ))
        .await;
    world
        .sql(&format!(
            "UPDATE sessions SET seen_at = {long_ago} WHERE person <> '{}'",
            ids[0]
        ))
        .await;
    assert_eq!(
        found().await,
        expected(&["session", "agent", "notifications", "signed out"])
    );
    world
        .sql(&format!("UPDATE grants SET used_at = {long_ago}"))
        .await;
    world
        .sql(&format!("UPDATE people SET seen_at = {long_ago}"))
        .await;
    assert_eq!(found().await, expected(&["session", "notifications"]));
}

#[tokio::test]
async fn notifications_go_to_devices_that_are_signed_in() {
    let world = world!();
    let directory = directory(&world);
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (as_ada, as_ben) = (ada.who().await.unwrap(), ben.who().await.unwrap());
    let endpoints = async |user: Uuid| -> Vec<String> {
        let targets = directory.push_targets(user).await.unwrap();
        targets.into_iter().map(|t| t.endpoint).collect()
    };
    for bad in [
        PushTarget {
            endpoint: "http://push.example/1".into(),
            ..target("")
        },
        PushTarget {
            p256dh: "AA".into(),
            ..target("https://push.example/1")
        },
        PushTarget {
            auth: "!".into(),
            ..target("https://push.example/1")
        },
    ] {
        assert!(matches!(
            directory.add_push_target(&as_ada, bad).await,
            Err(Error::Invalid(_))
        ));
    }
    let (one, two) = ("https://push.example/1", "https://push.example/2");
    assert!(endpoints(as_ada.user).await.is_empty());
    directory
        .add_push_target(&as_ada, target(one))
        .await
        .unwrap();
    assert_eq!(endpoints(as_ada.user).await, [one]);
    directory
        .add_push_target(&as_ben, target(two))
        .await
        .unwrap();

    // Nobody removes another's.
    directory
        .remove_push_target(as_ben.user, one)
        .await
        .unwrap();
    assert_eq!(endpoints(as_ada.user).await, [one]);

    // The same browser with somebody else signed in: theirs from now on.
    directory
        .add_push_target(&as_ben, target(one))
        .await
        .unwrap();
    assert!(endpoints(as_ada.user).await.is_empty());
    assert_eq!(endpoints(as_ben.user).await.len(), 2);
    directory
        .remove_push_target(as_ben.user, two)
        .await
        .unwrap();
    assert_eq!(endpoints(as_ben.user).await, [one]);

    // The app says it again at every start, which is nothing new.
    let writes = |statements: Vec<Statement>| {
        let writes = statements
            .into_iter()
            .filter(|s| s.text.contains("INSERT INTO push_targets"));
        writes.count()
    };
    let before = writes(world.statements());
    directory
        .add_push_target(&as_ben, target(one))
        .await
        .unwrap();
    assert_eq!(writes(world.statements()), before);

    // With the session the notifications end, at once and for good.
    ben.post("/api/session/sign-out", serde_json::json!({}))
        .await
        .ok();
    assert!(endpoints(as_ben.user).await.is_empty());
    assert_eq!(world.count("push_targets").await, 0);

    // Which of them is an app of ours is known by how it is signed in.
    let bearer = format!("Bearer {}", super::oauth::app(&ada).await.access);
    let headers = HeaderMap::from_iter([(http::header::AUTHORIZATION, bearer.parse().unwrap())]);
    let app = world.accounts.who(&headers).await.unwrap().unwrap();
    for (who, endpoint) in [(&as_ada, one), (&app, two)] {
        directory
            .add_push_target(who, target(endpoint))
            .await
            .unwrap();
    }
    let mut apps: Vec<_> = directory.push_targets(as_ada.user).await.unwrap();
    apps.sort_by(|a, b| a.endpoint.cmp(&b.endpoint));
    let apps: Vec<_> = apps.into_iter().map(|t| t.app).collect();
    assert_eq!(apps, [None, Some(app.id())]);
}

#[tokio::test]
async fn without_the_database_who_was_here_a_moment_ago_still_is() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (asleep, gone) = (world.person("Asleep").await, world.person("Gone").await);
    let id = ada.id().await;
    ben.id().await;
    gone.id().await;
    ben.post("/api/session/sign-out", serde_json::json!({}))
        .await
        .ok();
    let ben_before = {
        // The cookie from before, which the browser has forgotten.
        gone.cookie()
    };
    let gone_id = gone.id().await;
    world.accounts.delete(gone_id).await.unwrap();

    world.accounts.store.pool().close().await;
    world.accounts.known.forget_recent().await;
    assert_eq!(ada.id().await, id);
    // Not somebody who was never seen, which is no answer rather than "no",
    let asked = |cookie: String| {
        let headers = HeaderMap::from_iter([(COOKIE, cookie.parse().unwrap())]);
        let accounts = world.accounts.clone();
        async move { accounts.who(&headers).await }
    };
    assert!(matches!(
        asked(asleep.cookie()).await,
        Err(Error::Unavailable(_))
    ));
    // and nobody who is gone.
    assert!(matches!(asked(ben_before).await, Ok(None)));
}

#[tokio::test]
async fn a_device_that_is_gone_keeps_nobodys_mail_coming() {
    let world = world!();
    let directory = directory(&world);
    let ada = world.person("Ada").await;
    let who = ada.who().await.unwrap();
    let endpoint = "https://push.example/1";
    directory
        .add_push_target(&who, target(endpoint))
        .await
        .unwrap();
    world.accounts.store.sweep(true).await;
    assert_eq!(world.count("push_targets").await, 1);
    let long_ago = crate::now() - MONTH - 1;
    world
        .sql(&format!("UPDATE people SET seen_at = {long_ago}"))
        .await;
    world
        .sql(&format!("UPDATE sessions SET seen_at = {long_ago}"))
        .await;
    assert_eq!(directory.mailboxes().await.unwrap(), [who.user]);
    // Not used for a year.
    world.sql("UPDATE sessions SET expires_at = 1000").await;
    world.accounts.targets.invalidate_all();
    assert!(directory.push_targets(who.user).await.unwrap().is_empty());
    world.accounts.store.sweep(true).await;
    assert_eq!(world.count("sessions").await, 0);
    assert_eq!(world.count("push_targets").await, 0);
    assert!(directory.mailboxes().await.unwrap().is_empty());
}
