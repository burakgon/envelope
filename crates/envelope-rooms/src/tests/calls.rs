//! Commands over HTTP.

use super::*;

fn header<'a>(response: &'a Response, name: &str) -> &'a str {
    response
        .headers()
        .get(name)
        .map_or("", |v| v.to_str().unwrap())
}

/// A server that streams answers soon.
fn hasty() -> Server {
    Server::with(Setup {
        timing: Timing {
            plain: Duration::from_millis(100),
            alive: Duration::from_millis(100),
            goes_on: Duration::from_millis(100),
            ..Timing::default()
        },
        ..Setup::default()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn quick_answers_are_plain_and_slow_ones_keep_the_line_open() {
    let server = hasty();
    let who = server.people.join();
    server.room(&who).await;
    let quick = server.post(&who, "/api/call/settings_get", "").await;
    assert_eq!(quick.status(), StatusCode::OK);
    assert_eq!(header(&quick, "content-type"), "application/json");
    assert!(!header(&quick, "content-length").is_empty());
    assert_eq!(header(&quick, "cache-control"), "no-store");
    let text = text_of(quick).await;
    assert!(text.starts_with("{\"ok\":{"), "{text}");

    let slow = server
        .post(&who, "/api/call/test_slow", r#"{"ms":450}"#)
        .await;
    assert_eq!(slow.status(), StatusCode::OK);
    assert!(header(&slow, "content-length").is_empty());
    assert_eq!(header(&slow, "cache-control"), "no-store, no-transform");
    assert_eq!(header(&slow, "x-accel-buffering"), "no");
    let text = text_of(slow).await;
    assert_eq!(text.trim_start(), "{\"ok\":\"done\"}");
    let spaces = text.len() - text.trim_start().len();
    assert!((3..=5).contains(&spaces), "{text:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_fail_in_the_answer_and_requests_with_a_status() {
    let server = hasty();
    let who = server.people.join();
    for (command, args, kind) in [
        ("nothing_like_it", "{}", "unknown"),
        ("threads", "{}", "invalid"),
        ("settings_set", "[1]", "invalid"),
        ("settings_get", "{", "invalid"),
        ("draft", r#"{"id":12345}"#, "notFound"),
        ("test_panic", "{}", "error"),
    ] {
        let path = format!("/api/call/{command}");
        let got = server.post(&who, &path, args).await;
        assert_eq!(got.status(), StatusCode::OK, "{command}");
        let answer = json_of(got).await;
        assert_eq!(answer["err"]["kind"], kind, "{command}: {answer}");
    }
    let got = server
        .post(&who, "/api/call/settings_get", vec![0xff, 0xfe])
        .await;
    assert_eq!(json_of(got).await["err"]["kind"], "invalid");

    // Bodies: a megabyte, more where pictures are pasted.
    let large = |size: usize| json!({ "key": "signature", "value": "x".repeat(size) }).to_string();
    let got = server
        .post(&who, "/api/call/search_people", large(1 << 20))
        .await;
    assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(got).await["kind"], "tooLarge");
    let got = server
        .post(&who, "/api/call/settings_set", large(5 << 20))
        .await;
    assert_eq!(got.status(), StatusCode::OK);
    assert_eq!(json_of(got).await, json!({ "ok": null }));
    let got = server
        .post(&who, "/api/call/settings_set", large(40 << 20))
        .await;
    assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let kept = server.ok(&who, "settings_get", json!({})).await;
    assert_eq!(kept["signature"].as_str().map(str::len), Some(5 << 20));

    let got = server
        .ok(&who, "test_file", json!({ "name": "Übersicht 1.csv" }))
        .await;
    assert_eq!(got, Value::Null);
    let got = server
        .post(
            &who,
            "/api/call/test_file",
            r#"{"name":"Übersicht #1.csv"}"#,
        )
        .await;
    let file = json_of(got).await["download"].as_str().unwrap().to_owned();
    assert!(file.ends_with("/%C3%9Cbersicht%20%231.csv"), "{file}");
    let got = server.get(&who, &format!("/api/files/{file}")).await;
    assert_eq!(bytes_of(got).await, b"made");
}

#[tokio::test(flavor = "multi_thread")]
async fn who_leaves_stops_what_only_reads_and_nothing_else() {
    let server = Arc::new(hasty());
    let who = server.people.join();
    server.room(&who).await;
    let (begun, ended) = (&server.commands.begun, &server.commands.ended);
    for (command, goes_on) in [("test_slow", 0), ("test_slow_change", 1)] {
        for batch in [false, true] {
            begun.store(0, Ordering::SeqCst);
            ended.store(0, Ordering::SeqCst);
            let asking = tokio::spawn({
                let (server, who) = (server.clone(), who.clone());
                async move {
                    let args = json!({ "ms": 300 });
                    if batch {
                        let calls =
                            json!({ "calls": [{ "id": 1, "command": command, "args": args }] });
                        server.post(&who, "/api/call", calls.to_string()).await
                    } else {
                        let path = format!("/api/call/{command}");
                        server.post(&who, &path, args.to_string()).await
                    }
                }
            });
            until("it runs", || begun.load(Ordering::SeqCst) == 1).await;
            asking.abort();
            drop(asking.await);
            tokio::time::sleep(Duration::from_millis(500)).await;
            let n = ended.load(Ordering::SeqCst);
            assert_eq!(n, goes_on, "{command}, batch: {batch}");
        }
    }
}

/// The answers to calls sent together, in the order they came.
async fn all_at_once(server: &Server, who: &Who, calls: &[Value]) -> Vec<Value> {
    let calls = json!({ "calls": calls }).to_string();
    let got = server.post(who, "/api/call", calls).await;
    assert_eq!(header(&got, "content-type"), "application/x-ndjson");
    text_of(got)
        .await
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l:?}")))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn several_at_once_answer_as_they_end() {
    let server = hasty();
    let who = server.people.join();
    let calls = [
        json!({ "id": 1, "command": "test_slow", "args": { "ms": 400 } }),
        json!({ "id": "a\"b", "command": "settings_get" }),
        json!({ "id": 2.5, "command": "nothing_like_it", "args": {} }),
        json!({ "id": 7, "command": "test_panic", "args": null }),
        json!({ "id": 8, "command": "settings_get", "args": {} }),
    ];
    let answers = all_at_once(&server, &who, &calls).await;
    let ids: Vec<&Value> = answers.iter().map(|a| &a["id"]).collect();
    // The slow one does not keep the other one waiting that only reads.
    assert_eq!(json!(ids), json!(["a\"b", 1, 2.5, 7, 8]));
    assert!(answers[0]["ok"].is_object());
    assert_eq!(answers[1]["ok"], "done");
    assert_eq!(answers[2]["err"]["kind"], "unknown");
    assert_eq!(answers[3]["err"]["kind"], "error");
    assert!(answers[4]["ok"].is_object(), "one that panics ends alone");
    let calls = json!({ "calls": [calls[0]] }).to_string();
    let text = text_of(server.post(&who, "/api/call", calls).await).await;
    assert!(
        text.starts_with(" ") && text.contains(" {\"id\":1,"),
        "a sign of life: {text:?}"
    );

    for wrong in [
        "",
        "{}",
        r#"{"calls":[{"command":"folders"}]}"#,
        r#"{"calls":[{"id":{"a":1},"command":"folders"}]}"#,
        r#"{"calls":[{"id":null,"command":"folders"}]}"#,
        &json!({ "calls": [{ "id": "x".repeat(65), "command": "folders" }] }).to_string(),
        &json!({ "calls": vec![json!({ "id": 1, "command": "folders" }); 101] }).to_string(),
    ] {
        let got = server.post(&who, "/api/call", wrong.to_owned()).await;
        assert_eq!(got.status(), StatusCode::BAD_REQUEST, "{wrong:.80}");
        assert_eq!(json_of(got).await["kind"], "invalid");
    }
    let none = server.post(&who, "/api/call", r#"{"calls":[]}"#).await;
    assert_eq!(text_of(none).await, "");
}

/// A star that is set and taken away again at once is gone, and whoever looks
/// in between sees it.
#[tokio::test(flavor = "multi_thread")]
async fn changes_sent_together_count_in_their_order() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let account = files::seed_account(&room.engine);
    let raw =
        "From: maya@example.net\r\nSubject: Stars\r\nMessage-ID: <1@example.net>\r\n\r\nHi\r\n";
    let message = files::seed_message(&room.engine, account, 1, raw);
    let star = |id: usize, flagged: bool| {
        let change = json!({ "seen": null, "flagged": flagged });
        json!({ "id": id, "command": "set_flags", "args": {
            "threadIds": [], "messageIds": [message], "change": change,
        }})
    };
    let look = |id: usize| json!({ "id": id, "command": "message", "args": { "id": message } });

    for last in [false, true, false] {
        let calls: Vec<Value> = (0..100).map(|n| star(n, (n % 2 == 1) == last)).collect();
        let answers = all_at_once(&server, &who, &calls).await;
        for (n, answer) in answers.iter().enumerate() {
            assert_eq!(answer["id"], n);
            assert!(answer["err"].is_null(), "{answer}");
        }
        assert_eq!(answers.len(), 100);
        let now = server.ok(&who, "message", json!({ "id": message })).await;
        assert_eq!(now["messages"][0]["flags"]["flagged"], last);
    }

    let slow = json!({ "id": 0, "command": "test_slow", "args": { "ms": 200 } });
    let calls = [
        slow,
        star(1, true),
        look(2),
        look(3),
        star(4, false),
        look(5),
    ];
    let answers = all_at_once(&server, &who, &calls).await;
    let place = |id: usize| answers.iter().position(|a| a["id"] == id).unwrap();
    let mut order: Vec<usize> = (0..6).map(place).collect();
    // The two in the middle come as they end.
    order[2..4].sort();
    assert_eq!(order, [0, 1, 2, 3, 4, 5]);
    for (id, seen) in [(2, true), (3, true), (5, false)] {
        let message = &answers[place(id)]["ok"]["messages"][0];
        assert_eq!(message["flags"]["flagged"], seen, "{id}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_person_does_not_slow_the_others_down() {
    let server = Arc::new(Server::new());
    let (busy, other) = (server.people.join(), server.people.join());
    server.room(&busy).await;
    server.room(&other).await;
    let asking: Vec<_> = (0..200)
        .map(|_| {
            let (server, who) = (server.clone(), busy.clone());
            tokio::spawn(async move {
                let slow = server.post(&who, "/api/call/test_slow", r#"{"ms":30000}"#);
                slow.await.status()
            })
        })
        .collect();
    until("it is busy", || {
        server.commands.begun.load(Ordering::SeqCst) >= 4
    })
    .await;
    let start = std::time::Instant::now();
    for _ in 0..20 {
        server.ok(&other, "folders", json!({})).await;
    }
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    // Beyond what one person may ask for at once, they are told to wait. There is room again as soon as one of the
    // others is through, so all of them have to have asked by then.
    until("those beyond it are told", || {
        asking.iter().filter(|asked| asked.is_finished()).count() >= 200 - 64
    })
    .await;
    server.commands.let_go.cancel();
    let mut refused = 0;
    for asked in asking {
        match asked.await.unwrap() {
            StatusCode::TOO_MANY_REQUESTS => refused += 1,
            status => assert_eq!(status, StatusCode::OK),
        }
    }
    assert_eq!(refused, 200 - 64);
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_runs_come_word_by_word_and_stop_with_the_reader() {
    let server = Server::new();
    let who = server.people.join();
    let task = json!({ "task": { "kind": "ask", "question": "How are you?" } }).to_string();
    let got = server.post(&who, "/api/ai/run", task.clone()).await;
    assert_eq!(got.status(), StatusCode::OK);
    assert_eq!(header(&got, "content-type"), "application/x-ndjson");
    let text = text_of(got).await;
    assert_eq!(
        text,
        "{\"event\":{\"type\":\"delta\",\"text\":\"Hel\"}}\n\
         {\"event\":{\"type\":\"delta\",\"text\":\"lo\"}}\n\
         {\"ok\":\"Hello\"}\n"
    );
    assert_eq!(server.commands.ended.load(Ordering::SeqCst), 1);

    // Four at a time; whoever goes away makes room.
    let mut runs = Vec::new();
    for _ in 0..4 {
        let mut body = server
            .post(&who, "/api/ai/run", task.clone())
            .await
            .into_body();
        body.frame().await.unwrap().unwrap();
        runs.push(body);
    }
    let got = server.post(&who, "/api/ai/run", task.clone()).await;
    assert_eq!(got.status(), StatusCode::TOO_MANY_REQUESTS);
    drop(runs);
    let got = server.post(&who, "/api/ai/run", task).await;
    assert_eq!(got.status(), StatusCode::OK);
    drop(got);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ended = server.commands.ended.load(Ordering::SeqCst);
    assert_eq!(ended, 1, "nobody read the others to their end");
}
