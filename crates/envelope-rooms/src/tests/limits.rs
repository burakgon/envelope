//! What one person can take from the others: threads, memory, disk, time.

use std::convert::Infallible;
use std::sync::atomic::AtomicU64;

use super::*;
use crate::limits;
use crate::memory::Memory;
use bytes::Bytes;
use envelope_core::db::misc;
use envelope_core::model::DraftInput;
use futures::future::join_all;
use futures::{StreamExt, stream};
use tokio::time::timeout;

const MB: usize = 1024 * 1024;

fn server(timing: Timing) -> Arc<Server> {
    Arc::new(Server::with(Setup {
        timing,
        ..Setup::default()
    }))
}

/// Asks in a task of its own.
fn asks(
    server: &Arc<Server>,
    who: &Who,
    path: &str,
    body: impl Into<String>,
) -> tokio::task::JoinHandle<Response> {
    let (server, who, path, body) = (server.clone(), who.clone(), path.to_owned(), body.into());
    tokio::spawn(async move { server.post(&who, &path, body).await })
}

/// What works on a thread cannot be stopped. Who asks for it and hangs up at
/// once, again and again, must not get more threads by that.
#[tokio::test(flavor = "multi_thread")]
async fn who_asks_and_hangs_up_takes_nobodys_threads() {
    let server = server(Timing::default());
    let who = server.people.join();
    server.room(&who).await;
    let commands = &server.commands;
    let batch = json!({ "calls": [
        { "id": 1, "command": "test_thread", "args": { "ms": 300 } },
        { "id": 2, "command": "test_thread", "args": { "ms": 300 } },
    ]});
    for n in 0..60 {
        let asking = match n % 2 {
            0 => asks(&server, &who, "/api/call/test_thread", r#"{"ms":300}"#),
            _ => asks(&server, &who, "/api/call", batch.to_string()),
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        asking.abort();
        drop(asking.await);
    }
    assert!(commands.begun.load(Ordering::SeqCst) >= 4);
    until("they end", || commands.threads.load(Ordering::SeqCst) == 0).await;
    assert_eq!(commands.most_threads.load(Ordering::SeqCst), 4);
    // Everybody who waited for a place when nobody waited for them is gone.
    let begun = commands.begun.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(commands.begun.load(Ordering::SeqCst), begun);
    server.ok(&who, "folders", json!({})).await;
}

/// Answers in memory that nobody reads are limited, wait for each other, and
/// go after a while.
#[tokio::test(flavor = "multi_thread")]
async fn who_asks_and_never_reads_fills_nobodys_memory() {
    let stalls = Duration::from_secs(2);
    let server = server(Timing {
        stalls,
        ..Timing::default()
    });
    let (who, other) = (server.people.join(), server.people.join());
    server.room(&who).await;
    let length = 15 * MB + "{\"ok\":\"\"}".len();
    let asking: Vec<_> = (0..20)
        .map(|_| asks(&server, &who, "/api/call/test_large", r#"{"mb":15}"#))
        .collect();
    let answered = || asking.iter().filter(|a| a.is_finished()).count();
    until("some are answered", || answered() == 4).await;
    // Four fit in, and the next four have their places as they wait.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(answered(), 4);
    assert_eq!(server.commands.begun.load(Ordering::SeqCst), 8);
    // Nobody else notices.
    let got = server.ok(&other, "test_large", json!({ "mb": 15 })).await;
    assert_eq!(got.as_str().unwrap().len(), 15 * MB);

    // Those that nobody takes go, and the others get their turn.
    let (unread, read): (Vec<_>, Vec<_>) = asking.into_iter().partition(|a| a.is_finished());
    let read = join_all(read.into_iter().map(async |asked| {
        let got = asked.await.unwrap();
        assert_eq!(got.headers()["content-length"], length.to_string());
        bytes_of(got).await.len()
    }));
    assert_eq!(read.await, [length; 16]);
    for asked in unread {
        let got = asked.await.unwrap();
        assert_eq!(got.status(), StatusCode::OK);
        assert!(got.into_body().collect().await.is_err(), "it broke off");
    }
}

/// Whole messages are in memory more than once while an answer is made of
/// them. The next one is not made before there is room for that one.
#[tokio::test(flavor = "multi_thread")]
async fn messages_that_nobody_reads_are_few() {
    let server = server(Timing::default());
    let who = server.people.join();
    server.room(&who).await;
    let asking: Vec<_> = (0..20)
        .map(|_| asks(&server, &who, "/api/call/message_source", r#"{"mb":40}"#))
        .collect();
    let answered = || asking.iter().filter(|a| a.is_finished()).count();
    until("one is answered", || answered() == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(answered(), 1);
    // This one, and two that wait for room.
    assert_eq!(server.commands.begun.load(Ordering::SeqCst), 3);
    asking.iter().for_each(|a| a.abort());
}

/// Puts a draft of so many megabytes into their mailbox.
async fn draft(server: &Server, who: &Who, mb: usize) {
    let engine = &server.room(who).await.engine;
    let data = DraftInput {
        account_id: files::seed_account(engine),
        html: "x".repeat(mb * MB),
        ..DraftInput::default()
    };
    let saved = engine.db.write(|tx| misc::draft_save(tx, None, &data));
    saved.unwrap();
}

/// So are lists of drafts with many pictures in them.
#[tokio::test(flavor = "multi_thread")]
async fn long_lists_that_nobody_reads_are_few() {
    let server = server(Timing::default());
    let who = server.people.join();
    draft(&server, &who, 40).await;
    let asking: Vec<_> = (0..20)
        .map(|_| asks(&server, &who, "/api/call/drafts", "{}"))
        .collect();
    let answered = || asking.iter().filter(|a| a.is_finished()).count();
    until("one is answered", || answered() == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(answered(), 1);
    let free = server.rooms.inner.messages.available_permits();
    assert_eq!(free, limits::MESSAGES_FOR_ALL - 2, "two wait for room");
    asking.iter().for_each(|a| a.abort());
}

/// Large bodies of all people have a few places. Whoever waits for something
/// of their own does not keep one meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn who_is_busy_keeps_no_place_of_all_people() {
    let server = server(Timing::default());
    let text = "x".repeat(2 * MB);
    let set = json!({ "key": "signature", "value": text }).to_string();
    let mut asking = Vec::new();
    for n in 1..=limits::LARGE_FOR_ALL {
        let who = server.people.join();
        let busy = |_| asks(&server, &who, "/api/call/test_thread", r#"{"ms":8000}"#);
        asking.extend((0..4).map(busy));
        let threads = &server.commands.threads;
        until("all their places are taken", || {
            threads.load(Ordering::SeqCst) == 4 * n
        })
        .await;
        asking.push(asks(&server, &who, "/api/call/settings_set", &*set));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let other = server.people.join();
    let sent = server.post(&other, "/api/call/settings_set", set);
    let sent = timeout(Duration::from_secs(5), sent).await;
    assert_eq!(sent.unwrap().status(), StatusCode::OK);
    server.commands.let_go.cancel();
    for asked in asking {
        assert_eq!(asked.await.unwrap().status(), StatusCode::OK);
    }
}

/// A line of a batch that nobody takes ends the batch, but not its changes.
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_nobody_reads_still_changes_what_it_should() {
    let server = server(Timing {
        stalls: Duration::from_millis(300),
        ..Timing::default()
    });
    let who = server.people.join();
    let mut calls: Vec<Value> = (0..10)
        .map(|n| json!({ "id": n, "command": "test_large", "args": { "mb": 10 } }))
        .collect();
    let mark = json!({ "key": "mark", "value": "made" });
    calls.push(json!({ "id": 10, "command": "settings_set", "args": mark }));
    let calls = json!({ "calls": calls }).to_string();
    let got = server.post(&who, "/api/call", calls).await;
    for _ in 0..100 {
        if server.mark(&who).await == "made" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(server.mark(&who).await, "made");
    assert!(got.into_body().collect().await.is_err());
}

/// Large drafts are on the disk until all of them is there, so somebody whose
/// line is slow, or who only pretends, keeps nobody waiting.
#[tokio::test(flavor = "multi_thread")]
async fn large_bodies_that_never_end_keep_nobody_waiting() {
    let server = server(Timing::default());
    let mut asking = Vec::new();
    for _ in 0..20 {
        let who = server.people.join();
        let server = server.clone();
        asking.push(tokio::spawn(async move {
            let pieces = (0..40).map(|_| Bytes::from(vec![b' '; MB / 16]));
            let body = stream::iter(pieces).chain(stream::pending());
            let body = body.map(Ok::<_, Infallible>);
            let body = Body::from_stream(body);
            server.post(&who, "/api/call/settings_set", body).await
        }));
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let who = server.people.join();
    let signature = "x".repeat(3 * MB);
    let set = json!({ "key": "signature", "value": signature });
    let start = std::time::Instant::now();
    server.ok(&who, "settings_set", set).await;
    assert!(start.elapsed() < Duration::from_secs(5));
    let kept = server.ok(&who, "settings_get", json!({})).await;
    assert_eq!(kept["signature"], json!(signature));
    for asking in asking {
        assert!(!asking.is_finished());
        asking.abort();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_grows_in_memory_is_refused_before_anybody_takes_it_apart() {
    let server = server(Timing::default());
    let who = server.people.join();
    let heavy = |size: usize| {
        let list = vec![r#"{"a":0}"#; size / 8].join(",");
        format!(r#"{{"key":"heavy","value":[{list}]}}"#)
    };
    for size in [MB / 2, 20 * MB] {
        let got = server
            .post(&who, "/api/call/settings_set", heavy(size))
            .await;
        assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE, "{size}");
    }
    let set = heavy(MB / 2);
    let calls = format!(r#"{{"calls":[{{"id":1,"command":"settings_set","args":{set}}}]}}"#);
    let got = server.post(&who, "/api/call", calls).await;
    assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    // These say where a notification goes, or that a window is in front.
    for path in ["/api/presence", "/api/push", "/api/connect/google"] {
        let got = server.post(&who, path, " ".repeat(20_000)).await;
        let status = got.status();
        // No notifications here at all.
        let none = path == "/api/push" && status == StatusCode::NOT_FOUND;
        assert!(
            none || status == StatusCode::PAYLOAD_TOO_LARGE,
            "{path}: {status}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn files_wait_for_their_turn_and_go_when_nobody_takes_them() {
    // Long enough that a busy computer is not taken for somebody who left.
    let stalls = Duration::from_secs(2);
    let server = server(Timing {
        stalls,
        ..Timing::default()
    });
    let who = server.people.join();
    let sent = server
        .post(&who, "/api/files?name=a.bin", vec![7; 2 * MB])
        .await;
    let path = json_of(sent).await["path"].as_str().unwrap().to_owned();
    let path = path.replace("upload:", "/api/files/");
    let start = std::time::Instant::now();
    let held = join_all((0..16).map(|_| server.get(&who, &path))).await;
    assert!(held.iter().all(|got| got.status() == StatusCode::OK));
    // A page with many pictures gets all of them, a few at a time.
    let more = join_all((0..60).map(|_| async {
        let got = server.get(&who, &path).await;
        assert_eq!(got.status(), StatusCode::OK);
        bytes_of(got).await.len()
    }));
    assert!(more.await.iter().all(|size| *size == 2 * MB));
    assert!(start.elapsed() >= stalls, "they waited");
    for got in held {
        assert!(got.into_body().collect().await.is_err(), "it was let go");
    }
}

/// Mail providers block an address that guesses passwords, and it is the one
/// everybody's mail comes in by.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_guesses_passwords_from_our_address() {
    let server = server(Timing::default());
    let (who, other) = (server.people.join(), server.people.join());
    let account = json!({ "email": "sam@example.com", "name": "", "password": "guess" });
    let guess = async |who: &Who| {
        let failed = server
            .call(who, "account_add_password", account.clone())
            .await;
        failed.unwrap_err()["kind"].as_str().unwrap().to_owned()
    };
    for _ in 0..20 {
        assert_eq!(guess(&who).await, "auth");
    }
    assert_eq!(guess(&who).await, "tooMany");
    assert_eq!(server.commands.begun.load(Ordering::SeqCst), 20);
    // Renaming an account is no try, a new password for it is one.
    let account = files::seed_account(&server.room(&who).await.engine);
    let label = json!({ "id": account, "patch": { "label": "Work" } });
    server.ok(&who, "account_update", label).await;
    for (command, args) in [
        (
            "account_update",
            json!({ "id": account, "patch": { "p\u{61}ssword": "guess" } }),
        ),
        (
            "account_update",
            json!({ "id": account, "patch": { "davPassword": "guess" } }),
        ),
        (
            "account_dav_sign_in",
            json!({ "id": account, "username": "sam", "password": "guess" }),
        ),
    ] {
        let refused = server.call(&who, command, args).await;
        assert_eq!(refused.unwrap_err()["kind"], "tooMany", "{command}");
    }
    assert_eq!(guess(&other).await, "auth");
}

/// What stays free is for the databases: without it nobody's mail comes in.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_is_nearly_full_takes_no_files() {
    let server = server(Timing {
        kept_free: |size| size,
        ..Timing::default()
    });
    let who = server.people.join();
    let got = server.post(&who, "/api/files?name=a.txt", "a").await;
    assert_eq!(got.status(), StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(json_of(got).await["kind"], "noRoom");
    let export = json!({ "bookId": null, "path": "download:contacts.vcf" });
    let made = server.call(&who, "contacts_export", export).await;
    assert_eq!(made.unwrap_err()["kind"], "noRoom");
    server.leave_a_mark(&who, "the rest goes on").await;
}

/// Another zone moves every event in the calendar. Whoever opens streams with
/// ever other zones must not have the threads of the whole server for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_time_zone_waits_for_its_turn() {
    let server = server(Timing::default());
    let who = server.people.join();
    let zone = |tz: &str| format!("/api/events?tz={tz}");
    drop(server.get(&who, &zone("Asia/Tokyo")).await);
    let calls: Vec<_> = (0..4)
        .map(|_| asks(&server, &who, "/api/call/test_thread", r#"{"ms":800}"#))
        .collect();
    until("they run", || {
        server.commands.threads.load(Ordering::SeqCst) == 4
    })
    .await;
    let soon = Duration::from_millis(300);
    let (known, new) = (zone("Asia/Tokyo"), zone("Europe/Paris"));
    let known = timeout(soon, server.get(&who, &known)).await;
    assert_eq!(known.unwrap().status(), StatusCode::OK);
    assert!(timeout(soon, server.get(&who, &new)).await.is_err());
    join_all(calls).await;
    let got = server.get(&who, &new).await;
    assert_eq!(got.status(), StatusCode::OK);
    let engine = &server.room(&who).await.engine;
    assert_eq!(engine.time_zone().name(), "Europe/Paris");
}

/// When memory runs out, those that nobody looks at make room, and only those
/// who are there stay. The system would slow down everybody else.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_server_works_for_those_who_are_there() {
    static USED: AtomicU64 = AtomicU64::new(100);
    let server = server(Timing {
        memory: || {
            Some(Memory {
                used: USED.load(Ordering::SeqCst),
                most: 1000,
            })
        },
        measured: Duration::from_millis(20),
        round: Duration::from_millis(50),
        rest_early: Duration::ZERO,
        ..Timing::default()
    });
    let [there, unused, comes] = [(); 3].map(|()| server.people.join());
    for who in [&there, &unused] {
        server.leave_a_mark(who, "here").await;
    }
    *server.people.running.lock() = vec![there.user, unused.user];
    let stream = server.get(&there, "/api/events").await;
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    let mailboxes = || server.rooms.status().mailboxes;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(mailboxes(), 2);

    USED.store(780, Ordering::SeqCst);
    until("one makes room", || mailboxes() == 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(mailboxes(), 1, "it is not opened again by itself");
    assert_eq!(server.mark(&there).await, "here");
    // Its person gets in, as long as there is some.
    assert_eq!(server.mark(&unused).await, "here");

    USED.store(900, Ordering::SeqCst);
    assert_eq!(server.rooms.refused(), 0);
    let refused = server.post(&comes, "/api/call/folders", "").await;
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.headers()["retry-after"], "30");
    assert_eq!(json_of(refused).await["kind"], "network");
    assert_eq!(server.mark(&there).await, "here");
    // What takes much of it waits.
    let message = server.call(&there, "message_source", json!({ "id": 1 }));
    assert_eq!(message.await.unwrap_err()["kind"], "tooMany");
    assert_eq!(server.ok(&there, "drafts", json!({})).await, json!([]));
    draft(&server, &there, 5).await;
    let drafts = server.call(&there, "drafts", json!({})).await;
    assert_eq!(drafts.unwrap_err()["kind"], "tooMany");
    // A little less is not enough for more than one.
    USED.store(780, Ordering::SeqCst);
    let refused = server.post(&comes, "/api/call/folders", "").await;
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!((server.rooms.refused(), server.rooms.refused()), (2, 0));

    USED.store(100, Ordering::SeqCst);
    server.leave_a_mark(&comes, "there is room").await;
    until("all are back", || mailboxes() == 3).await;
    drop(stream);
    // The server stops as always, also when it is full.
    USED.store(900, Ordering::SeqCst);
    waking.abort();
    server.rooms.close().await;
    assert_eq!(mailboxes(), 0);
    USED.store(100, Ordering::SeqCst);
    assert_eq!(server.another().mark(&unused).await, "here");
}
