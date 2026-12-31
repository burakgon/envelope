//! Nobody reaches anything of anybody else's, whatever they guess. Two people
//! begin the same way, so their numbers are the same too: whatever is told
//! apart by number only would show.

use super::*;
use http::header;

/// A person with an account, a message, a draft, a file sent and a mark.
struct Home {
    who: Who,
    message: i64,
    draft: Value,
    file: String,
}

async fn home(server: &Server, name: &str) -> Home {
    let who = server.people.join();
    server.leave_a_mark(&who, name).await;
    let room = server.room(&who).await;
    let account = files::seed_account(&room.engine);
    let raw = format!(
        "From: friend@example.net\r\nTo: alex@example.com\r\nSubject: For {name}\r\n\
         Message-ID: <{name}@example.net>\r\n\r\nOnly for {name}\r\n"
    );
    let message = files::seed_message(&room.engine, account, 1, &raw);
    let data = json!({ "accountId": account, "subject": format!("Draft of {name}"), "html": "" });
    let draft = server
        .ok(
            &who,
            "save_draft",
            json!({ "id": null, "data": data, "upload": false }),
        )
        .await;
    let sent = server
        .post(
            &who,
            "/api/files?name=secret.txt",
            format!("file of {name}"),
        )
        .await;
    let file = json_of(sent).await["path"].as_str().unwrap().to_owned();
    Home {
        who,
        message,
        draft,
        file,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_never_meet() {
    let server = Server::new();
    let (a, b) = (home(&server, "ada").await, home(&server, "ben").await);
    assert_eq!(
        (a.message, &a.draft),
        (b.message, &b.draft),
        "the same numbers"
    );

    // Commands: each gets their own under the same number.
    for (me, name, other) in [(&a, "ada", "ben"), (&b, "ben", "ada")] {
        assert_eq!(server.mark(&me.who).await, name);
        for (command, args) in [
            ("draft", json!({ "id": me.draft })),
            ("message", json!({ "id": me.message })),
            (
                "threads",
                json!({ "query": {
                    "mailbox": { "kind": "unified", "role": "inbox" }, "offset": 0, "limit": 50,
                }}),
            ),
        ] {
            let got = server.ok(&me.who, command, args).await.to_string();
            assert!(got.contains(name), "{command}: {got}");
            assert!(!got.contains(other), "{command}: {got}");
        }
    }

    // Files: the exact name of somebody else's.
    let address = a.file.replace("upload:", "/api/files/");
    let own = server.get(&a.who, &address).await;
    assert_eq!(text_of(own).await, "file of ada");
    let others = server.get(&b.who, &address).await;
    assert_eq!(others.status(), StatusCode::NOT_FOUND);
    let read = server
        .call(&b.who, "file_info", json!({ "paths": [a.file] }))
        .await;
    assert!(!format!("{read:?}").contains("size"), "{read:?}");
    let paths = [
        a.file.replace(
            "upload:",
            &format!("upload:../../../{}/cache/files/", a.who.user),
        ),
        format!(
            "{}",
            server.place(&a.who).join("data/envelope.db").display()
        ),
        "/etc/passwd".into(),
    ];
    for path in paths {
        let read = server
            .call(&b.who, "file_open", json!({ "path": path }))
            .await;
        assert!(read.is_err(), "{path}: {read:?}");
    }

    // Events, and presence on somebody else's stream.
    let mut at_a = server.listen(&a.who).await;
    let mut at_b = server.listen(&b.who).await;
    let stream = at_a.expect("hello").await.data["stream"].clone();
    let last = at_b.expect("hello").await.id;
    server.leave_a_mark(&a.who, "ada again").await;
    let heard = at_a.expect("setting").await;
    assert_eq!(heard.data["value"], "ada again");
    at_b.quiet().await;
    let body = json!({ "stream": stream, "focused": true }).to_string();
    let got = server.post(&b.who, "/api/presence", body).await;
    assert_eq!(got.status(), StatusCode::NOT_FOUND);
    assert!(!server.room(&a.who).await.in_front());
    // An id of the other's stream does not open the other's past.
    let mut request = ask(&a.who, "GET", "/api/events", "");
    let headers = request.headers_mut();
    headers.insert("last-event-id", last.parse().unwrap());
    let mut mixed = events::Listening::new(server.send(request).await);
    assert_eq!(mixed.expect("hello").await.data["resumed"], false);
    mixed.expect("reset").await;

    // Browsers for notifications: only one's own go.
    let target = PushTarget {
        endpoint: "https://push.example.net/1".into(),
        p256dh: String::new(),
        auth: String::new(),
        app: None,
    };
    let targets = || server.people.targets.lock().get(&a.who.user).cloned();
    server
        .people
        .add_push_target(&a.who, target.clone())
        .await
        .unwrap();
    let body = json!({ "endpoint": target.endpoint }).to_string();
    for (who, left) in [(&b.who, 1), (&a.who, 0)] {
        let got = server
            .send(ask(who, "DELETE", "/api/push", body.clone()))
            .await;
        assert_eq!(got.status(), StatusCode::NO_CONTENT);
        assert_eq!(targets().map_or(0, |t| t.len()), left);
    }

    // What is on the disk and in the store is under each one's own key.
    let (one, two) = (server.place(&a.who), server.place(&b.who));
    let read = |place: &PathBuf| std::fs::read(place.join("data/envelope.db")).unwrap();
    // Closing would wait for these.
    drop((at_a, at_b, mixed));
    server.rooms.close().await;
    assert!(!read(&one).starts_with(b"SQLite format 3"));
    std::fs::copy(two.join("data/envelope.db"), one.join("data/envelope.db")).unwrap();
    let next = server.another();
    assert_eq!(next.mark(&a.who).await, "ada again");
}

/// Every route, without a session, with an agent's, and from other pages.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_person_gets_in() {
    let server = Server::new();
    let who = server.people.join();
    let agent = server.people.agent(who.user);
    let app = server.people.sign_in(who.user, Via::App);
    let id = Uuid::new_v4();
    let routes = [
        ("POST", "/api/call/settings_get".to_owned()),
        ("POST", "/api/call".into()),
        ("GET", "/api/events".into()),
        ("POST", "/api/presence".into()),
        ("POST", "/api/files?name=a".into()),
        ("GET", format!("/api/files/{id}/a")),
        ("GET", "/api/attachments/1".into()),
        ("GET", "/api/inline/1/a".into()),
        ("POST", "/api/ai/run".into()),
        ("POST", "/api/connect/google".into()),
        ("GET", "/api/agents/log".into()),
        ("GET", "/api/push/key".into()),
        ("POST", "/api/push".into()),
        ("DELETE", "/api/push".into()),
    ];
    for (method, path) in &routes {
        let nobody = Request::builder().method(*method).uri(path);
        let got = server.send(nobody.body(Body::from("{}")).unwrap()).await;
        assert_eq!(got.status(), StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(json_of(got).await["kind"], "signedOut");
        let got = server.send(ask(&agent, method, path, "{}")).await;
        assert_eq!(got.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(json_of(got).await["kind"], "forbidden");

        // From a page of somebody else's, with the person's cookie.
        let with = |name: &str, value: &str| {
            let mut request = ask(&who, method, path, "{}");
            let headers = request.headers_mut();
            headers.remove("sec-fetch-site");
            if !name.is_empty() {
                let name: http::HeaderName = name.parse().unwrap();
                headers.insert(name, value.parse().unwrap());
            }
            request
        };
        for (name, value, let_in) in [
            ("sec-fetch-site", "cross-site", false),
            ("sec-fetch-site", "same-site", false),
            ("sec-fetch-site", "none", false),
            ("origin", "https://evil.example.net", false),
            ("origin", "null", false),
            ("origin", "https://envelope.example.com.evil.net", false),
            ("", "", false),
            ("origin", PUBLIC_URL, true),
            ("sec-fetch-site", "same-origin", true),
        ] {
            let got = server.send(with(name, value)).await;
            let refused = got.status() == StatusCode::FORBIDDEN;
            // Other sites do not get to see what is read. Listening sets the
            // time zone, though.
            let watched = match (*method, path.as_str()) {
                ("GET", "/api/events") => !name.is_empty(),
                (method, _) => method != "GET",
            };
            assert_eq!(
                refused,
                watched && !let_in,
                "{method} {path} {name}: {value}: {}",
                got.status()
            );
        }
        // A token is never sent by a browser on its own.
        let got = server.send(ask(&app, method, path, "{}")).await;
        assert!(!matches!(got.status().as_u16(), 401 | 403), "{path}");
    }
    // Nothing of this opened a mailbox for somebody nobody knows.
    let known = server.rooms.inner.if_open(id).is_none();
    assert!(known);
    let odd = ask(&who, "GET", "/api/events", "");
    let (mut parts, body) = odd.into_parts();
    parts
        .headers
        .insert(header::COOKIE, "__Host-envelope=".parse().unwrap());
    let got = server.send(Request::from_parts(parts, body)).await;
    assert_eq!(got.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn who_cannot_be_told_is_not_let_in_and_not_signed_out() {
    let server = Server::new();
    let who = server.people.join();
    server.people.down.store(true, Ordering::SeqCst);
    let got = server.post(&who, "/api/call/settings_get", "{}").await;
    assert_eq!(got.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json_of(got).await["kind"], "network");
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_leave_a_log_for_the_person() {
    let server = Server::new();
    let who = server.people.join();
    let got = server.get(&who, "/api/agents/log?agent=x&limit=5").await;
    assert_eq!(got.status(), StatusCode::OK);
    assert_eq!(json_of(got).await, json!([]));
    let got = server.get(&who, "/api/agents/log?limit=x").await;
    assert_eq!(got.status(), StatusCode::BAD_REQUEST);
}
