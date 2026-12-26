//! The same request twice: browsers do that by themselves.

use super::*;
use futures::future::join_all;

/// Asks for a command with a key; `batch`: as one of several.
async fn with_key(
    server: &Server,
    who: &Who,
    batch: bool,
    key: &str,
    command: &str,
    args: Value,
) -> Value {
    if batch {
        let call = json!({ "id": 7, "key": key, "command": command, "args": args });
        let calls = json!({ "calls": [call] }).to_string();
        let mut answer = json_of(server.post(who, "/api/call", calls).await).await;
        assert_eq!(answer.as_object_mut().unwrap().remove("id"), Some(json!(7)));
        return answer;
    }
    let path = format!("/api/call/{command}");
    let mut request = ask(who, "POST", &path, args.to_string());
    let key = key.parse().unwrap();
    request.headers_mut().insert("idempotency-key", key);
    let got = server.send(request).await;
    assert_eq!(got.status(), StatusCode::OK);
    json_of(got).await
}

fn begun(server: &Server) -> usize {
    server.commands.begun.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_after_the_other_is_done_once_and_answered_the_same() {
    let server = Server::new();
    let who = server.people.join();
    let app = server.people.sign_in(who.user, Via::App);
    for batch in [false, true] {
        let key = format!("file {batch}");
        let file = json!({ "name": "a b.csv" });
        let first = with_key(&server, &who, batch, &key, "test_file", file.clone()).await;
        assert!(first["download"].is_string());
        // It may come back in another way than it came.
        for batch in [batch, !batch] {
            let again = with_key(&server, &who, batch, &key, "test_file", file.clone()).await;
            assert_eq!(again, first);
        }
        // Another device has keys of its own.
        let other = with_key(&server, &app, batch, &key, "test_file", file.clone()).await;
        assert_ne!(other["download"], first["download"]);
        // The key names one change.
        for (command, args) in [("delete_draft", file), ("test_file", json!({}))] {
            let wrong = with_key(&server, &who, batch, &key, command, args).await;
            assert_eq!(wrong["err"]["kind"], "invalid", "{command}: {wrong}");
        }

        // An error is an answer too.
        let key = format!("guess {batch}");
        let account = json!({ "email": "sam@example.com", "name": "", "password": "guess" });
        let before = begun(&server);
        for _ in 0..3 {
            let command = "account_add_password";
            let failed = with_key(&server, &who, batch, &key, command, account.clone()).await;
            assert_eq!(failed["err"]["kind"], "auth");
        }
        assert_eq!(begun(&server), before + 1);
    }
    // What only reads reads again.
    let slow = json!({ "ms": 1 });
    let before = begun(&server);
    for _ in 0..3 {
        with_key(&server, &who, false, "read", "test_slow", slow.clone()).await;
    }
    assert_eq!(begun(&server), before + 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn twenty_at_once_are_one_and_wait_for_it() {
    let server = Server::with(Setup {
        timing: Timing {
            plain: Duration::from_millis(100),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    let args = json!({ "ms": 400 });
    let start = std::time::Instant::now();
    let answers = join_all((0..20).map(|n| {
        let command = "test_slow_change";
        with_key(&server, &who, n % 2 == 1, "once", command, args.clone())
    }))
    .await;
    assert!(start.elapsed() >= Duration::from_millis(400));
    assert!(answers.iter().all(|a| *a == json!({ "ok": "done" })));
    assert_eq!(begun(&server), 1);
    let late = with_key(&server, &who, false, "once", "test_slow_change", args).await;
    assert_eq!(late, json!({ "ok": "done" }));
    assert_eq!(begun(&server), 1);
}

/// The connection breaks before the answer, and the same request comes again
/// while the first is still at work.
#[tokio::test(flavor = "multi_thread")]
async fn one_whose_line_broke_gets_the_answer_with_the_next() {
    let server = Arc::new(Server::new());
    let who = server.people.join();
    server.room(&who).await;
    let args = json!({ "ms": 500 });
    let asking = tokio::spawn({
        let (server, who, args) = (server.clone(), who.clone(), args.clone());
        async move { with_key(&server, &who, false, "k", "test_slow_change", args).await }
    });
    until("it runs", || begun(&server) == 1).await;
    asking.abort();
    drop(asking.await);
    let again = with_key(&server, &who, true, "k", "test_slow_change", args).await;
    assert_eq!(again, json!({ "ok": "done" }));
    assert_eq!(begun(&server), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_counts_again_after_a_while_and_when_nothing_came_of_it() {
    let server = Server::with(Setup {
        timing: Timing {
            remembers: Duration::from_millis(300),
            // Whoever looks closes it, also while it is used.
            let_go: Duration::ZERO,
            patience: Duration::from_millis(50),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    let args = json!({ "ms": 1 });
    let ask = || with_key(&server, &who, false, "k", "test_slow_change", args.clone());
    ask().await;
    ask().await;
    assert_eq!(begun(&server), 1);
    tokio::time::sleep(Duration::from_millis(350)).await;
    ask().await;
    assert_eq!(begun(&server), 2);

    // The mailbox closes under it: `network` says to ask again, and then it
    // has to be done.
    let args = json!({ "ms": 500 });
    let ask = || {
        with_key(
            &server,
            &who,
            false,
            "late",
            "test_late_change",
            args.clone(),
        )
    };
    let close = async {
        until("it runs", || begun(&server) == 3).await;
        let waking = server.rooms.wake();
        tokio::time::timeout(Duration::from_millis(100), waking).await
    };
    let (failed, _) = futures::join!(ask(), close);
    assert_eq!(failed["err"]["kind"], "network", "{failed}");
    assert_eq!(ask().await, json!({ "ok": null }));
    assert_eq!(server.mark(&who).await, "late");
    ask().await;
    assert_eq!(begun(&server), 4, "that one counts");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_a_short_text() {
    let server = Server::new();
    let who = server.people.join();
    for (key, fine) in [
        ("k".repeat(64), true),
        ("k".repeat(65), false),
        (String::new(), false),
    ] {
        let mut request = ask(&who, "POST", "/api/call/test_slow_change", "{}");
        let value = key.parse().unwrap();
        request.headers_mut().insert("idempotency-key", value);
        let one = server.send(request).await.status();
        let call = json!({ "id": 1, "key": key, "command": "test_slow_change" });
        let calls = json!({ "calls": [call] }).to_string();
        let many = server.post(&who, "/api/call", calls).await.status();
        let expected = match fine {
            true => StatusCode::OK,
            false => StatusCode::BAD_REQUEST,
        };
        assert_eq!(
            (one, many),
            (expected, expected),
            "{} characters",
            key.len()
        );
    }
}

/// A browser repeats a request by itself when the connection broke. Without a
/// draft nothing but the key says that it is the same message.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_goes_out_once() {
    let server = Server::new();
    let who = server.people.join();
    let engine = server.room(&who).await.engine.clone();
    let account = files::seed_account(&engine);
    let data = json!({
        "accountId": account,
        "to": [{ "name": null, "email": "maya@example.net" }],
        "subject": "Once",
        "html": "<p>Hi</p>",
    });
    let args = json!({ "draftId": null, "data": data, "delayMs": 600_000, "sendAt": null });
    let send = |key: &'static str, batch| with_key(&server, &who, batch, key, "send", args.clone());

    let first = send("one", false).await;
    assert!(first["ok"].is_i64(), "{first}");
    assert_eq!(send("one", false).await, first);
    let together = join_all((0..10).map(|n| send("two", n % 2 == 1))).await;
    assert_ne!(together[0], first);
    assert!(together.iter().all(|a| *a == together[0]), "{together:?}");
    let waiting = server.ok(&who, "outbox", json!({})).await;
    assert_eq!(waiting.as_array().unwrap().len(), 2, "{waiting}");

    // It went out meanwhile.
    engine
        .db
        .write(|tx| Ok(tx.execute("DELETE FROM outbox", [])?))
        .unwrap();
    assert_eq!(send("one", true).await, first);
    assert_eq!(send("two", false).await, together[0]);
    assert_eq!(server.ok(&who, "outbox", json!({})).await, json!([]));
}
