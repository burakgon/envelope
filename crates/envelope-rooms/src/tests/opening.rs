//! Opening and closing: the worst that could happen is that somebody gets an
//! empty mailbox in place of their own.

use super::*;
use crate::rooms::STORING;
use envelope_cloud::Mailboxes;
use envelope_core::db::{misc, now_ms};
use futures::StreamExt;
use futures::future::join_all;

/// Opens the mailbox and says what came of it.
async fn status(server: &Server, who: &Who) -> StatusCode {
    server
        .post(who, "/api/call/settings_get", "{}")
        .await
        .status()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_moves_to_another_machine_with_everything_in_it() {
    let one = Server::new();
    let who = one.people.join();
    one.leave_a_mark(&who, "here").await;
    let account = files::seed_account(&one.room(&who).await.engine);
    let draft = json!({ "accountId": account, "subject": "Not sent yet", "html": "<p>Hi</p>" });
    let id = one
        .ok(
            &who,
            "save_draft",
            json!({ "id": null, "data": draft, "upload": false }),
        )
        .await;
    let engine = one.room(&who).await.engine.clone();
    engine.set_time_zone(chrono_tz::Europe::Istanbul).unwrap();
    engine
        .secrets
        .set("account:1:password", "hunter2")
        .await
        .unwrap();
    drop(engine);
    one.rooms.close().await;
    assert!(one.people.kept.lock().contains(&who.user));

    let two = one.another();
    assert_eq!(two.mark(&who).await, "here");
    let draft = two.ok(&who, "draft", json!({ "id": id })).await;
    assert_eq!(draft["data"]["subject"], "Not sent yet", "{draft}");
    let room = two.room(&who).await;
    assert_eq!(room.engine.time_zone(), chrono_tz::Europe::Istanbul);
    let secret = room.engine.secrets.get("account:1:password").await.unwrap();
    assert_eq!(secret.as_deref(), Some("hunter2"));

    // Nothing in the store can be read without the key.
    for (path, data) in two.store.everything().await {
        for word in ["Not sent yet", "hunter2", "SQLite format 3"] {
            let found = data.windows(word.len()).any(|w| w == word.as_bytes());
            assert!(!found, "{word:?} in {path}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_waits_for_one_opening() {
    let server = Server::new();
    let who = server.people.join();
    let all = join_all((0..50).map(|_| status(&server, &who))).await;
    assert!(all.iter().all(|s| *s == StatusCode::OK), "{all:?}");
    assert_eq!(server.people.keys_asked.load(Ordering::SeqCst), 1);
    server.rooms.close().await;

    // Also when it fails: one try, one answer for all.
    let two = server.another();
    two.people.keys_asked.store(0, Ordering::SeqCst);
    two.people.down.store(true, Ordering::SeqCst);
    let inner = &two.rooms.inner;
    let all = join_all((0..50).map(|_| inner.enter(who.user))).await;
    assert!(all.iter().all(|r| matches!(r, Err(Error::Unavailable(_)))));
    assert_eq!(two.people.keys_asked.load(Ordering::SeqCst), 1);
    two.people.down.store(false, Ordering::SeqCst);
    assert!(inner.enter(who.user).await.is_err(), "a moment's pause");
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert_eq!(status(&two, &who).await, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_leaves_does_not_stop_the_opening() {
    let server = Server::new();
    let who = server.people.join();
    server.store.slow_ms.store(50, Ordering::SeqCst);
    let first = server.rooms.inner.enter(who.user);
    let left = tokio::time::timeout(Duration::from_millis(20), first).await;
    assert!(left.is_err(), "it is still opening");
    assert_eq!(status(&server, &who).await, StatusCode::OK);
    assert_eq!(server.people.keys_asked.load(Ordering::SeqCst), 1);
}

/// Whatever request to the store fails, once or from then on: the person gets
/// their mailbox or an error, and has their mailbox once the store is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_fails_at_any_step_never_costs_a_mailbox() {
    let one = Server::new();
    let who = one.people.join();
    one.leave_a_mark(&who, "mine").await;
    one.rooms.close().await;

    let mut refused = 0;
    for (n, more) in (0..12).flat_map(|n| [(n, 0), (n, usize::MAX)]) {
        let two = one.another();
        two.store.fails(n, more);
        let result = two.rooms.inner.enter(who.user).await;
        match result {
            Ok(room) => {
                let mark = room.engine.get_setting("mark").unwrap();
                assert_eq!(mark, Some("mine".into()), "failing at {n}, {more} more");
            }
            Err(e) => {
                refused += 1;
                assert!(matches!(e, Error::Unavailable(_)), "{e:?}");
            }
        }
        two.store.works();
        two.rooms.close().await;
        // Another machine still, so that nothing left on that disk helps.
        let three = one.another();
        assert_eq!(three.mark(&who).await, "mine", "after failing at {n}");
        three.rooms.close().await;
    }
    assert!(refused >= 2, "the store was asked at all");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_mailbox_that_cannot_be_stored_is_not_there() {
    let people = Arc::new(People::default());
    let store = Arc::new(Troubled::new(InMemory::new()));
    let mut refused = 0;
    for n in 0..8 {
        let pause = Duration::from_millis(100);
        let server = Server::with(Setup {
            people: people.clone(),
            store: store.clone(),
            timing: Timing {
                pause,
                ..Timing::default()
            },
            ..Setup::default()
        });
        let who = people.join();
        store.fails(n, usize::MAX);
        let opened = server.rooms.inner.enter(who.user).await.is_ok();
        store.works();
        if opened {
            continue;
        }
        refused += 1;
        let database = server.place(&who).join("data/envelope.db");
        assert!(!database.exists(), "failing at {n} left a mailbox");
        assert!(!people.kept.lock().contains(&who.user));
        // The next try begins from nothing, here and elsewhere.
        tokio::time::sleep(pause).await;
        server.leave_a_mark(&who, "new").await;
        server.rooms.close().await;
        assert_eq!(server.another().mark(&who).await, "new");
    }
    assert!(refused >= 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_mailbox_is_not_replaced_by_an_empty_one() {
    let one = Server::new();
    let who = one.people.join();
    one.leave_a_mark(&who, "mine").await;
    one.rooms.close().await;

    // A store that has nothing of anybody: the wrong one, or emptied.
    let wrong = Server::with(Setup {
        people: one.people.clone(),
        ..Setup::default()
    });
    let refused = wrong.rooms.inner.enter(who.user).await.err().unwrap();
    assert!(matches!(refused, Error::Internal(_)), "{refused:?}");
    assert!(
        wrong.store.everything().await.is_empty(),
        "nothing was stored"
    );
    assert!(!wrong.place(&who).join("data/envelope.db").exists());

    // The directory forgot, but the store remembers.
    one.people.kept.lock().clear();
    let copies = format!("{}/mailbox", who.user);
    envelope_replica::erase(&*one.store, &copies.into())
        .await
        .unwrap();
    let two = one.another();
    let refused = two.rooms.inner.enter(who.user).await.err().unwrap();
    assert!(matches!(refused, Error::Internal(_)), "{refused:?}");

    // Neither can tell: no empty one either.
    let new = one.people.join();
    let three = one.another();
    three.people.down.store(true, Ordering::SeqCst);
    assert!(three.rooms.inner.enter(new.user).await.is_err());
    three.people.down.store(false, Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_machine_that_opens_last_has_the_mailbox() {
    let one = Server::new();
    let who = one.people.join();
    one.leave_a_mark(&who, "first").await;
    let room = one.room(&who).await;
    room.flush().await.unwrap();
    let mut stream = one.get(&who, "/api/events").await.into_body();
    stream.frame().await.unwrap().unwrap();

    let two = one.another();
    assert_eq!(two.mark(&who).await, "first");
    two.leave_a_mark(&who, "second").await;
    two.room(&who).await.flush().await.unwrap();

    // The first one learns of it as it stores something, and lets go: its
    // streams end, and what it did meanwhile is nowhere.
    room.engine.set_setting("mark", &json!("lost")).unwrap();
    assert!(room.flush().await.is_err());
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(frame) = stream.frame().await {
            frame.unwrap();
        }
    });
    end.await.expect("the stream ends");
    until("it is behind for as long as it is there", || {
        one.rooms.status().behind > Duration::ZERO
    })
    .await;

    // It takes the mailbox back as it is now when it is asked again, also
    // while something still holds on to the old one: `room` does.
    let started = std::time::Instant::now();
    assert_eq!(one.mark(&who).await, "second");
    assert!(
        started.elapsed() > Duration::from_secs(4),
        "it waited for it"
    );
    let now = one.room(&who).await;
    for n in 0..50 {
        // Both of them at work: the old one must not break the new one.
        let _ = room.engine.set_setting("old", &json!("x".repeat(n * 100)));
        now.engine
            .set_setting("new", &json!("y".repeat(n * 100)))
            .unwrap();
    }
    drop(room);
    // The check goes wrong on a connection that knew an older search index.
    now.engine.db.rest();
    now.engine
        .db
        .read(|c| {
            let sound: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            assert_eq!(sound, "ok");
            Ok(())
        })
        .unwrap();
    assert_eq!(now.engine.get_setting("old").unwrap(), None);
    drop(now);
    one.rooms.close().await;
    let three = one.another();
    let kept = three.ok(&who, "settings_get", json!({})).await;
    assert_eq!(kept["mark"], "second");
    assert_eq!(kept["new"].as_str().map(str::len), Some(4900));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_mailbox_does_not_come_back() {
    let server = Server::new();
    let (gone, stays) = (server.people.join(), server.people.join());
    server.leave_a_mark(&gone, "gone").await;
    server.leave_a_mark(&stays, "stays").await;
    server.rooms.inner.person(gone.user);

    // The store fails: it is still closed, and the next try goes through.
    server.store.fails(0, usize::MAX);
    assert!(server.rooms.erase(gone.user).await.is_err());
    server.store.works();
    assert_eq!(status(&server, &gone).await, StatusCode::UNAUTHORIZED);
    server.rooms.erase(gone.user).await.unwrap();

    assert!(!server.place(&gone).exists());
    let left = server.store.everything().await;
    assert!(!left.is_empty());
    let of_gone = |path: &str| path.starts_with(&gone.user.to_string());
    assert!(!left.iter().any(|(path, _)| of_gone(path)), "{left:?}");
    *server.people.running.lock() = vec![gone.user, stays.user];
    let _ = tokio::time::timeout(Duration::from_millis(300), server.rooms.wake()).await;
    assert_eq!(status(&server, &gone).await, StatusCode::UNAUTHORIZED);
    assert!(!server.place(&gone).exists());
    assert_eq!(server.mark(&stays).await, "stays");
}

/// Also not a picture that was still being fetched, and not when the server
/// breaks off in the middle of deleting.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_a_deleted_mailbox_stays_on_the_disk() {
    let server = Server::with(Setup {
        timing: Timing {
            rest: Duration::from_millis(50),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let wake = |server: &Server| {
        let rooms = server.rooms.clone();
        tokio::spawn(async move { rooms.wake().await })
    };
    let (gone, stays, odd) = (
        server.people.join(),
        server.people.join(),
        server.people.join(),
    );
    for who in [&gone, &stays, &odd] {
        server.leave_a_mark(who, "here").await;
    }
    let waking = wake(&server);
    server.rooms.erase(gone.user).await.unwrap();
    let late = server.place(&gone).join("cache/account-1/att-7");
    let comes_late = || {
        std::fs::create_dir_all(&late).unwrap();
        std::fs::write(late.join("holiday.jpg"), "a picture").unwrap();
    };
    comes_late();
    until("what came late is gone", || !server.place(&gone).exists()).await;
    waking.abort();
    let _ = waking.await;

    server.rooms.close().await;
    comes_late();
    server.people.delete(gone.user);
    // Nobody knows this one either, but the store has their mailbox: it could
    // be the directory that is wrong.
    server.people.delete(odd.user);
    let server = server.again().await;
    let waking = wake(&server);
    until("what a crash left is gone", || {
        !server.place(&gone).exists()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    waking.abort();
    assert!(server.place(&odd).join("data/envelope.db").exists());
    assert_eq!(server.mark(&stays).await, "here");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_while_it_opens_and_is_used() {
    let server = Arc::new(Server::new());
    server.store.slow_ms.store(20, Ordering::SeqCst);
    let who = server.people.join();
    let asking: Vec<_> = (0..20)
        .map(|_| {
            let (server, who) = (server.clone(), who.clone());
            tokio::spawn(async move { status(&server, &who).await })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(30)).await;
    server.rooms.erase(who.user).await.unwrap();
    for asked in asking {
        let status = asked.await.unwrap();
        assert!(
            matches!(status.as_u16(), 200 | 401 | 503),
            "a proper answer: {status}"
        );
    }
    assert!(!server.place(&who).exists());
    assert!(server.store.everything().await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_stops_in_order() {
    let server = Arc::new(Server::new());
    let people: Vec<Who> = (0..20).map(|_| server.people.join()).collect();
    for who in &people {
        server.leave_a_mark(who, &who.user.to_string()).await;
    }
    let mut stream = server.get(&people[0], "/api/events").await.into_body();
    // Something that is still being done, and an agent with its engine.
    let busy = tokio::spawn({
        let (server, who) = (server.clone(), people[1].clone());
        async move {
            server
                .call(&who, "test_slow_change", json!({ "ms": 700 }))
                .await
        }
    });
    let agent = server.rooms.open(people[2].user).await.unwrap();
    until("the slow command runs", || {
        server.commands.begun.load(Ordering::SeqCst) == 1
    })
    .await;

    let closing = tokio::spawn({
        let server = server.clone();
        async move { server.rooms.close().await }
    });
    // Streams end at once, and nobody new comes in, with a word to come back.
    let end = tokio::time::timeout(Duration::from_millis(500), async {
        while let Some(frame) = stream.frame().await {
            frame.unwrap();
        }
    });
    end.await.expect("the stream ends");
    let late = server
        .post(&people[3], "/api/call/settings_get", "{}")
        .await;
    assert_eq!(late.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(late.headers().contains_key("retry-after"));
    assert_eq!(json_of(late).await["kind"], "network");
    assert_eq!(busy.await.unwrap(), Ok(json!("done")));
    assert!(!closing.is_finished(), "the agent is waited for");
    drop(agent);
    closing.await.unwrap();

    let next = server.another();
    for who in &people {
        assert_eq!(next.mark(who).await, who.user.to_string());
    }
}

/// A command that the closing overtakes failed for no reason of its own.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_closing_mailbox_refuses_is_asked_again() {
    let server = Arc::new(Server::with(Setup {
        timing: Timing {
            patience: Duration::from_millis(50),
            ..Timing::default()
        },
        ..Setup::default()
    }));
    let who = server.people.join();
    let late = tokio::spawn({
        let (server, who) = (server.clone(), who.clone());
        async move { server.call(&who, "test_late", json!({ "ms": 2000 })).await }
    });
    until("the command runs", || {
        server.commands.begun.load(Ordering::SeqCst) == 1
    })
    .await;
    server.rooms.close().await;
    assert_eq!(late.await.unwrap().unwrap_err()["kind"], "network");
}

/// systemd waits for so long and no longer, however many mailboxes there are
/// and whatever is wrong with the store.
#[tokio::test(flavor = "multi_thread")]
async fn the_server_stops_in_time_without_its_store() {
    let server = Server::with(Setup {
        timing: Timing {
            closing: Duration::from_secs(4),
            ..Timing::default()
        },
        ..Setup::default()
    });
    // They do not all store at once.
    let people: Vec<Who> = (0..STORING + 6).map(|_| server.people.join()).collect();
    let server = &server;
    let all_write = |mark: &'static str| {
        futures::stream::iter(&people).for_each_concurrent(8, move |who| async move {
            server.leave_a_mark(who, mark).await;
        })
    };
    all_write("stored").await;
    server.store.slow_ms.store(60_000, Ordering::SeqCst);
    all_write("only here").await;
    let start = std::time::Instant::now();
    server.rooms.close().await;
    let took = start.elapsed();
    assert!(took > Duration::from_secs(3), "it tried: {took:?}");
    // One round after the other would be eight.
    assert!(took < Duration::from_secs(7), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn mailboxes_run_while_somebody_wants_them() {
    let server = Server::with(Setup {
        timing: Timing {
            round: Duration::from_millis(50),
            rest: Duration::from_millis(50),
            let_go: Duration::from_millis(100),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let people: Vec<Who> = (0..5).map(|_| server.people.join()).collect();
    *server.people.running.lock() = people.iter().map(|w| w.user).collect();
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    let open = |who: &Who| server.rooms.inner.if_open(who.user).is_some();
    until("all of them run", || people.iter().all(open)).await;

    // One is not wanted any more, one is but somebody still listens.
    let stream = server.get(&people[1], "/api/events").await;
    *server.people.running.lock() = people[2..].iter().map(|w| w.user).collect();
    // `open` uses it, which would keep it: look at the numbers.
    let mailboxes = || server.rooms.status().mailboxes;
    until("it is let go", || mailboxes() == 4).await;
    assert!(!open(&people[0]));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(mailboxes(), 4, "somebody listens");
    drop(stream);
    until("this one too", || mailboxes() == 3).await;
    until("their disk is free", || !server.place(&people[1]).exists()).await;
    assert!(people[2..].iter().all(open));
    // Who comes back is there at once.
    assert_eq!(status(&server, &people[0]).await, StatusCode::OK);
    waking.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn two_servers_do_not_share_a_disk() {
    let server = Server::new();
    let config = server.rooms.inner.config.clone();
    let second = Rooms::new(config, server.people.clone());
    assert!(matches!(second.err(), Some(Error::Internal(_))));
}

/// What the store did not take as a mailbox closed is on this disk only. It is
/// neither deleted nor forgotten, and the numbers show it.
#[tokio::test(flavor = "multi_thread")]
async fn changes_that_were_not_stored_are_told_and_stored_later() {
    let server = Server::with(Setup {
        timing: Timing {
            round: Duration::from_millis(100),
            let_go: Duration::from_millis(100),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let status = || server.rooms.status();
    assert_eq!(status(), crate::Status::default());
    let who = server.people.join();
    let mut stream = server.get(&who, "/api/events").await.into_body();
    stream.frame().await.unwrap().unwrap();
    let now = status();
    assert_eq!((now.mailboxes, now.streams), (1, 1));
    drop(stream);
    let room = server.room(&who).await;
    room.flush().await.unwrap();
    assert_eq!(status().behind, Duration::ZERO);

    // The store fails while the mailbox is let go.
    server.store.fails(0, usize::MAX);
    server.leave_a_mark(&who, "only here").await;
    drop(room);
    until("it waits", || status().behind > Duration::ZERO).await;
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    until("it is let go", || status().mailboxes == 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        status().behind > Duration::from_millis(300),
        "{:?}",
        status()
    );
    let database = server.place(&who).join("data/envelope.db");
    assert!(database.exists(), "the only copy");

    // It comes back by itself, stores them, and goes.
    server.store.works();
    until("the disk is free", || !database.exists()).await;
    until("nothing waits", || status().behind == Duration::ZERO).await;
    waking.abort();
    assert_eq!(server.another().mark(&who).await, "only here");
}

/// Things are done on the strength of it that must not be done twice, such as
/// sending mail.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_called_stored_that_may_not_be() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    server.leave_a_mark(&who, "stored").await;
    room.flush().await.unwrap();

    server.store.fails(0, usize::MAX);
    server.leave_a_mark(&who, "only here").await;
    assert!(room.flush().await.is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let shut = |room: Use| {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        let storing = Some(&server.rooms.inner.storing);
        async move { (room.shut(Duration::ZERO, until, storing).await, room) }
    };
    let (stored, room) = shut(room).await;
    assert!(stored.is_err());
    server.store.works();
    assert!(room.flush().await.is_err(), "nobody can say so any more");
    let (stored, room) = shut(room).await;
    assert!(stored.is_err(), "nor now");
    // How long it has waited is not forgotten with the replica.
    assert!(
        room.behind() >= Duration::from_millis(200),
        "{:?}",
        room.behind()
    );

    // Also when all went well: what comes after was not looked at.
    let other = server.people.join();
    let room = server.room(&other).await;
    server.leave_a_mark(&other, "stored").await;
    let (stored, room) = shut(room).await;
    stored.unwrap();
    assert_eq!(room.behind(), Duration::ZERO);
    assert!(room.flush().await.is_err());
}

/// The store was away when the server stopped. Whoever has the changes on this
/// disk need not come back for them to be stored.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_earlier_run_left_on_the_disk_is_stored() {
    let server = Server::with(Setup {
        timing: Timing {
            round: Duration::from_millis(100),
            let_go: Duration::from_millis(100),
            // It tries for that long.
            closing: Duration::from_secs(2),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    server.leave_a_mark(&who, "stored").await;
    server.room(&who).await.flush().await.unwrap();
    server.store.fails(0, usize::MAX);
    server.leave_a_mark(&who, "only here").await;
    server.rooms.close().await;
    assert!(server.rooms.status().behind > Duration::ZERO);
    server.store.works();

    // Neither the directory nor the store are there at first.
    let server = server.again().await;
    server.people.down.store(true, Ordering::SeqCst);
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    tokio::time::sleep(Duration::from_millis(250)).await;
    server.store.fails(0, usize::MAX);
    server.people.down.store(false, Ordering::SeqCst);
    let asked = server.store.asked.load(Ordering::SeqCst);
    until("the store was asked", || {
        server.store.asked.load(Ordering::SeqCst) > asked
    })
    .await;
    server.store.works();
    until("the disk is free", || !server.place(&who).exists()).await;
    waking.abort();
    assert_eq!(server.another().mark(&who).await, "only here");
}

/// A message is handed to its mail server, and called stopped, only once the
/// store knows. Else the machine that opens the mailbox next would send it
/// again, or after all.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_was_stopped_is_stopped_on_every_machine() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let account = files::seed_account(&room.engine);
    let data = json!({
        "accountId": account,
        "to": [{ "name": null, "email": "maya@example.net" }],
        "subject": "Too early",
        "html": "<p>Hi</p>",
    });
    let send = json!({ "draftId": null, "data": data, "delayMs": 600_000, "sendAt": null });
    let id = server.ok(&who, "send", send).await.as_i64().unwrap();
    room.flush().await.unwrap();

    server.store.fails(0, usize::MAX);
    let stopped = room.engine.stop_send(id).await;
    assert!(
        matches!(stopped, Err(envelope_core::Error::NotStored(_))),
        "{stopped:?}"
    );
    server.store.works();
    room.engine.stop_send(id).await.unwrap();
    // Without a word from the first machine, as if it had burnt down.
    let next = server.another();
    assert_eq!(next.ok(&who, "outbox", json!({})).await, json!([]));
}

/// Queues mail for much later; their numbers.
async fn queue<const N: usize>(server: &Server, who: &Who) -> [i64; N] {
    let room = server.room(who).await;
    let account = files::seed_account(&room.engine);
    let mut sent = [0; N];
    for id in &mut sent {
        let data = json!({
            "accountId": account,
            "to": [{ "name": null, "email": "maya@example.net" }],
            "subject": "Lunch",
            "html": "<p>Hi</p>",
        });
        let send = json!({ "draftId": null, "data": data, "delayMs": 600_000, "sendAt": null });
        *id = server.ok(who, "send", send).await.as_i64().unwrap();
    }
    sent
}

/// Leaves queued mail behind, each due at a time of its own. The work in the
/// mailbox has ended by then: else what is due could still go out from there.
async fn leave<const N: usize>(room: &Use, sent: [i64; N], due: [i64; N]) {
    room.engine.close().await;
    room.engine.db.with_writer(|c| {
        for (id, due) in sent.iter().zip(due) {
            let set = "UPDATE outbox SET send_at = ? WHERE id = ?";
            c.execute(set, (due, id)).unwrap();
        }
    });
    room.flush().await.unwrap();
}

/// Writes down that an agent sent these, as envelope-mcp does.
fn of_an_agent(room: &Use, sent: &[i64]) {
    let agent = Uuid::new_v4().to_string();
    let noted = room.engine.db.write(|tx| {
        for id in sent {
            misc::kv_set(tx, &format!("agent.sending.{id}"), &agent)?;
        }
        Ok(())
    });
    noted.unwrap();
}

fn in_outbox(room: &Use, id: i64) -> misc::OutboxRow {
    let row = room.engine.db.read(|c| misc::outbox_get(c, id));
    row.unwrap().unwrap()
}

/// An agent that lost its access may have left mail behind, which is stopped
/// once the mailbox is open. After a night without a server all of it is due.
#[tokio::test(flavor = "multi_thread")]
async fn agents_mail_waits_a_moment_after_opening() {
    let server = Server::new();
    let who = server.people.join();
    let next_week = now_ms() + 7 * 24 * 3_600_000;
    let sent @ [own, noted, keyed, later] = queue(&server, &who).await;
    let room = server.room(&who).await;
    of_an_agent(&room, &[noted, later]);
    // A moment before there is a note there is only the key.
    let key = "INSERT INTO send_keys (key, outbox_id, at) VALUES ('mcp:x:1:1', ?, ?)";
    let kept = room.engine.db.write(|tx| {
        tx.execute(key, (keyed, now_ms()))?;
        Ok(())
    });
    kept.unwrap();
    leave(&room, sent, [1, 1, 1, next_week]).await;

    let next = server.another();
    let before = now_ms();
    let room = next.room(&who).await;
    let after = now_ms();
    // It has no server, but it was its turn.
    until("the person's own is sent", || {
        in_outbox(&room, own).state != "queued"
    })
    .await;
    for id in [noted, keyed] {
        let row = in_outbox(&room, id);
        assert_eq!((row.state.as_str(), row.attempts), ("queued", 0));
        assert!((before + 30_000..=after + 30_000).contains(&row.send_at));
    }
    assert_eq!(in_outbox(&room, later).send_at, next_week);
}

/// It waits on while an agent is still to be stopped, or nobody can say so.
#[tokio::test(flavor = "multi_thread")]
async fn agents_mail_waits_for_the_directory() {
    let server = Server::new();
    let who = server.people.join();
    let [sent] = queue(&server, &who).await;
    let room = server.room(&who).await;
    of_an_agent(&room, &[sent]);
    leave(&room, [sent], [1]).await;

    server.people.to_stop.lock().insert(who.user);
    let next = server.another_with(Timing {
        agents_wait: Duration::from_millis(1500),
        ..Timing::default()
    });
    let room = next.room(&who).await;
    let waits_on = async || {
        let before = in_outbox(&room, sent).send_at;
        until("it is told to wait on", || {
            in_outbox(&room, sent).send_at > before
        })
        .await;
        assert_eq!(in_outbox(&room, sent).state, "queued");
    };
    waits_on().await;
    server.people.down.store(true, Ordering::SeqCst);
    server.people.to_stop.lock().clear();
    // The first may have been asked for before it was down.
    waits_on().await;
    waits_on().await;
    server.people.down.store(false, Ordering::SeqCst);
    until("it is sent", || in_outbox(&room, sent).state != "queued").await;
}

/// But not for ever, whatever is wrong there.
#[tokio::test(flavor = "multi_thread")]
async fn agents_mail_goes_out_in_the_end() {
    let server = Server::with(Setup {
        timing: Timing {
            agents_wait: Duration::from_millis(600),
            agents_most: Duration::from_secs(1),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    let [sent] = queue(&server, &who).await;
    let room = server.room(&who).await;
    of_an_agent(&room, &[sent]);
    leave(&room, [sent], [1]).await;

    server.people.to_stop.lock().insert(who.user);
    let next = server.another();
    let room = next.room(&who).await;
    until("it is sent", || in_outbox(&room, sent).state != "queued").await;
}

/// Somebody deletes their account. From then on the directory does not know
/// them any more, and their mailbox may be open and busy.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_deletes_their_account_is_gone_at_once() {
    let server = Arc::new(Server::with(Setup {
        timing: Timing {
            round: Duration::from_millis(20),
            soon: Duration::from_millis(20),
            ..Timing::default()
        },
        ..Setup::default()
    }));
    let who = server.people.join();
    let app = server.people.sign_in(who.user, Via::App);
    server.leave_a_mark(&who, "here").await;
    let mut events = server.get(&app, "/api/events").await.into_body();
    events.frame().await.unwrap().unwrap();
    let agent = Mailboxes::open(&server.rooms, who.user).await.unwrap();
    let call = |command: &'static str| {
        let (server, who) = (server.clone(), who.clone());
        tokio::spawn(async move {
            let path = format!("/api/call/{command}");
            server.post(&who, &path, r#"{"ms":600000}"#).await
        })
    };
    let calls = [call("test_slow"), call("test_slow_change")];
    until("both run", || {
        server.commands.begun.load(Ordering::SeqCst) == 2
    })
    .await;
    // What opens mailboxes by itself has them on its list a moment longer.
    *server.people.running.lock() = vec![who.user];
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });

    server.people.delete(who.user);
    let start = std::time::Instant::now();
    let twice = futures::join!(server.rooms.erase(who.user), server.rooms.erase(who.user));
    assert!(twice.0.is_ok() && twice.1.is_ok(), "{twice:?}");
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    while let Some(piece) = events.frame().await {
        piece.unwrap();
    }
    drop(agent);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let again = Mailboxes::open(&server.rooms, who.user).await;
    assert!(matches!(again.err(), Some(Error::SignedOut)));
    server.rooms.touched(who.user);
    assert!(server.store.everything().await.is_empty());
    assert!(!server.place(&who).exists());
    assert_eq!(server.rooms.status(), crate::Status::default());
    // The server does it again for whoever is left over.
    server.rooms.erase(who.user).await.unwrap();
    calls.iter().for_each(|c| c.abort());
    waking.abort();
}

/// The store does not answer, or fails, just as somebody deletes their
/// account. Nobody waits for it, and later all of it goes.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_does_not_wait_for_a_store_in_trouble() {
    let server = Arc::new(Server::new());
    let (open, opens) = (server.people.join(), server.people.join());
    for who in [&open, &opens] {
        server.leave_a_mark(who, "here").await;
    }
    server.rooms.close().await;
    let server = Arc::new(Arc::into_inner(server).unwrap().again().await);
    server.leave_a_mark(&open, "changed").await;

    // One of them opens and waits for a store that takes for ever.
    server.store.slow_ms.store(600_000, Ordering::SeqCst);
    let asking = tokio::spawn({
        let (server, who) = (server.clone(), opens.clone());
        async move { status(&server, &who).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    server.store.fails(0, usize::MAX);
    let start = std::time::Instant::now();
    for who in [&open, &opens] {
        server.people.delete(who.user);
        assert!(server.rooms.erase(who.user).await.is_err());
        // It is not on this machine any more, whatever the store says.
        assert!(!server.place(who).exists());
        let again = Mailboxes::open(&server.rooms, who.user).await;
        assert!(matches!(again.err(), Some(Error::SignedOut)));
    }
    assert!(start.elapsed() < Duration::from_secs(8));
    assert_eq!(asking.await.unwrap(), StatusCode::UNAUTHORIZED);
    assert_eq!(server.rooms.status(), crate::Status::default());

    server.store.slow_ms.store(0, Ordering::SeqCst);
    server.store.works();
    for who in [&open, &opens] {
        server.rooms.erase(who.user).await.unwrap();
    }
    assert!(server.store.everything().await.is_empty());
}

/// A mailbox that nobody uses is let go just as the store has trouble. What
/// was changed last is only on this disk then, and somebody was told that it
/// is done: it must not wait there for an hour, and not at all when the
/// server stops, as the next one may have another disk.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_store_did_not_take_goes_there_as_soon_as_it_works() {
    for stops in [false, true] {
        let server = Server::with(Setup {
            timing: Timing {
                let_go: Duration::from_millis(50),
                soon: Duration::from_millis(if stops { 600_000 } else { 100 }),
                ..Timing::default()
            },
            ..Setup::default()
        });
        let who = server.people.join();
        server.leave_a_mark(&who, "stored").await;
        server.room(&who).await.flush().await.unwrap();
        server.store.fails(0, usize::MAX);
        server.leave_a_mark(&who, "only here").await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        let waking = tokio::spawn({
            let rooms = server.rooms.clone();
            async move { rooms.wake().await }
        });
        until("it closed with something left", || {
            let status = server.rooms.status();
            status.mailboxes == 0 && status.behind > Duration::ZERO
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        server.store.works();
        if stops {
            waking.abort();
            server.rooms.close().await;
        } else {
            until("it is stored", || {
                server.rooms.status().behind == Duration::ZERO
            })
            .await;
            waking.abort();
        }
        assert_eq!(server.rooms.status().behind, Duration::ZERO);
        let next = server.another();
        assert_eq!(next.mark(&who).await, "only here", "stops: {stops}");
    }
}

/// Something in copying breaks: that is no other machine that has the mailbox
/// now. This disk has the only copy of what somebody was told is done.
#[tokio::test(flavor = "multi_thread")]
async fn copying_that_breaks_loses_nothing() {
    let ways = [(true, false), (false, true), (false, false)];
    join_all(ways.map(|(let_go, stops)| async move {
        let server = Server::with(Setup {
            timing: Timing {
                let_go: Duration::from_millis(if let_go { 50 } else { 600_000 }),
                soon: Duration::from_millis(100),
                ..Timing::default()
            },
            ..Setup::default()
        });
        let who = server.people.join();
        server.leave_a_mark(&who, "stored").await;
        let room = server.room(&who).await;
        room.flush().await.unwrap();
        server.leave_a_mark(&who, "only here").await;
        server.store.panics.store(true, Ordering::SeqCst);
        if !let_go && !stops {
            // It breaks while the mailbox is in use.
            room.urgent();
            until("it is cut off", || room.is_cut_off()).await;
            assert!(!room.is_lost());
        }
        drop(room);
        tokio::time::sleep(Duration::from_millis(60)).await;
        let waking = tokio::spawn({
            let rooms = server.rooms.clone();
            async move { rooms.wake().await }
        });
        if stops {
            let closing = tokio::spawn({
                let rooms = server.rooms.clone();
                async move { rooms.close().await }
            });
            tokio::time::sleep(Duration::from_millis(100)).await;
            server.store.panics.store(false, Ordering::SeqCst);
            closing.await.unwrap();
        } else {
            until("it closed with something left", || {
                let status = server.rooms.status();
                status.mailboxes == 0 && status.behind > Duration::ZERO
            })
            .await;
            assert!(server.place(&who).exists());
            server.store.panics.store(false, Ordering::SeqCst);
            until("it is stored", || {
                server.rooms.status().behind == Duration::ZERO
            })
            .await;
        }
        waking.abort();
        let next = server.another();
        assert_eq!(next.mark(&who).await, "only here", "{let_go} {stops}");
    }))
    .await;
}

/// What a person or an agent changes is in the store within seconds, and what
/// an earlier run of the server left at once. A machine can break at any time.
#[tokio::test(flavor = "multi_thread")]
async fn changes_do_not_wait_long_for_their_copy() {
    let server = Server::new();
    let (person, agent) = (server.people.join(), server.people.join());
    for who in [&person, &agent] {
        server.leave_a_mark(who, "old").await;
        server.room(who).await.flush().await.unwrap();
    }
    server.leave_a_mark(&person, "new").await;
    let engine = server.room(&agent).await.engine.clone();
    engine.set_setting("mark", &json!("new")).unwrap();
    server.rooms.touched(agent.user);
    drop(engine);
    let behind = async |who| server.room(who).await.behind();
    // Two minutes is what is not urgent may take.
    let stored = tokio::time::timeout(Duration::from_secs(8), async {
        for waits in [true, false] {
            for who in [&person, &agent] {
                while (behind(who).await > Duration::ZERO) != waits {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
    });
    stored
        .await
        .expect("both wait for the store, and are stored");
    let next = server.another();
    for who in [&person, &agent] {
        assert_eq!(next.mark(who).await, "new");
    }
}

/// Something makes the server break off soon after every start. It must not
/// keep everybody out by opening all mailboxes again each time.
#[tokio::test(flavor = "multi_thread")]
async fn after_many_bad_ends_mailboxes_open_only_for_those_who_come() {
    let quiet = Duration::from_millis(1500);
    let mut server = Server::with(Setup {
        timing: Timing {
            quiet,
            ..Timing::default()
        },
        ..Setup::default()
    });
    let (comes, away) = (server.people.join(), server.people.join());
    for who in [&comes, &away] {
        server.leave_a_mark(who, "here").await;
    }
    *server.people.running.lock() = vec![comes.user, away.user];
    server.rooms.close().await;
    // The first of these ended well, the others did not.
    for _ in 0..4 {
        server = server.again().await;
    }
    let start = std::time::Instant::now();
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.rooms.status().mailboxes, 0);
    assert_eq!(server.mark(&comes).await, "here");
    assert_eq!(server.rooms.status().mailboxes, 1);
    until("it goes on as always", || {
        server.rooms.status().mailboxes == 2
    })
    .await;
    assert!(start.elapsed() >= quiet, "{:?}", start.elapsed());
    waking.abort();
}

/// One mailbox makes the server break off. Once it is known which one, the
/// others go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_that_ends_the_server_stays_closed_until_its_person_comes() {
    let server = Server::with(Setup {
        timing: Timing {
            rest: Duration::from_millis(50),
            well: Duration::from_millis(300),
            apart: Duration::from_millis(10),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let [bad, beside, fine] = [(); 3].map(|()| server.people.join());
    for who in [&bad, &beside, &fine] {
        server.leave_a_mark(who, "here").await;
    }
    *server.people.running.lock() = vec![bad.user, beside.user, fine.user];
    server.rooms.close().await;
    let file = server.disk.path().join("mailboxes/runs.json");
    let kept = || -> Value { serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap() };
    assert_eq!(kept()["began"], json!([]), "a good end");
    // It broke off twice as it had just opened that one, and once with another.
    let left = json!({
        "began": [],
        "trying": [bad.user, beside.user],
        "suspects": { bad.user.to_string(): 1 },
    });
    std::fs::write(&file, left.to_string()).unwrap();

    let server = server.again().await;
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    let open = |who: &Who| server.rooms.inner.if_open(who.user).is_some();
    until("the last one is open", || open(&fine)).await;
    assert!(!open(&beside), "not at the same time");
    until("this one is as well", || open(&beside)).await;
    until("nothing happened", || {
        kept()["suspects"].as_object().unwrap().len() == 1
    })
    .await;
    assert!(!open(&bad));
    assert_eq!(server.mark(&bad).await, "here");
    until("nor now", || {
        kept()["suspects"].as_object().unwrap().is_empty()
    })
    .await;
    waking.abort();
}
