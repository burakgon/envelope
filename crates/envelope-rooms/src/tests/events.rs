//! Event streams, as devices read them.

use super::*;
use envelope_core::model::EngineEvent;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Event {
    pub id: String,
    pub name: String,
    pub data: Value,
}

/// A device that listens.
pub(super) struct Listening {
    body: Body,
    text: String,
    pub comments: usize,
}

impl Listening {
    pub fn new(response: Response) -> Listening {
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Listening {
            body: response.into_body(),
            text: String::new(),
            comments: 0,
        }
    }

    /// The next event; `None` at the end of the stream.
    pub async fn next(&mut self) -> Option<Event> {
        let next = async {
            loop {
                if let Some((one, rest)) = self.text.split_once("\n\n") {
                    let one = one.to_owned();
                    self.text = rest.to_owned();
                    if one.starts_with(':') {
                        self.comments += 1;
                        continue;
                    }
                    let field = |name: &str| {
                        let line = one.lines().find_map(|l| l.strip_prefix(name));
                        line.unwrap_or_else(|| panic!("no {name} in {one:?}"))
                            .to_owned()
                    };
                    return Some(Event {
                        id: field("id: "),
                        name: field("event: "),
                        data: serde_json::from_str(&field("data: ")).unwrap(),
                    });
                }
                let frame = self.body.frame().await?.unwrap();
                let data = frame.into_data().unwrap();
                self.text.push_str(std::str::from_utf8(&data).unwrap());
            }
        };
        tokio::time::timeout(Duration::from_secs(5), next)
            .await
            .expect("an event, or the end")
    }

    /// The next one of this name; others in between must not come.
    pub async fn expect(&mut self, name: &str) -> Event {
        let event = self.next().await.expect("an event");
        assert_eq!(event.name, name, "{event:?}");
        event
    }

    /// Nothing but signs of life comes for a while.
    pub async fn quiet(&mut self) {
        let next = tokio::time::timeout(Duration::from_millis(250), self.next()).await;
        assert!(next.is_err(), "{next:?}");
    }
}

impl Server {
    pub(super) async fn listen(&self, who: &Who) -> Listening {
        Listening::new(self.get(who, "/api/events").await)
    }

    async fn listen_from(&self, who: &Who, last: &str) -> Listening {
        let mut request = ask(who, "GET", "/api/events", "");
        let headers = request.headers_mut();
        headers.insert("last-event-id", last.parse().unwrap());
        Listening::new(self.send(request).await)
    }
}

/// With heartbeats every tenth of a second.
fn lively() -> Server {
    Server::with(Setup {
        timing: Timing {
            heartbeat: Duration::from_millis(100),
            ..Timing::default()
        },
        ..Setup::default()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_hears_what_happens_and_what_it_missed() {
    let server = Server::new();
    let who = server.people.join();
    let mut request = ask(&who, "GET", "/api/events?tz=Asia/Tokyo", "");
    let said = "ja-JP, ja;q=0.9, *;q=0.5, no_tag, en;q=0.8";
    let languages = http::HeaderValue::from_static(said);
    request.headers_mut().insert("accept-language", languages);
    let response = server.send(request).await;
    let headers = response.headers();
    assert_eq!(headers["cache-control"], "no-store, no-transform");
    assert_eq!(headers["x-accel-buffering"], "no");
    let mut device = Listening::new(response);
    let hello = device.expect("hello").await;
    assert_eq!(hello.data["version"], "1.2.3");
    assert_eq!(hello.data["resumed"], false);
    let epoch = hello.data["epoch"].as_str().unwrap().to_owned();
    let room = server.room(&who).await;
    assert_eq!(room.engine.time_zone(), chrono_tz::Asia::Tokyo);
    assert_eq!(room.engine.languages(), ["ja-JP", "ja", "en"]);

    let account = files::seed_account(&room.engine);
    room.engine.emit(EngineEvent::FoldersChanged {
        account_id: account,
    });
    let first = device.expect("engine").await;
    assert_eq!(
        first.data,
        json!({ "type": "foldersChanged", "accountId": account })
    );
    let seq: u64 = first
        .id
        .strip_prefix(&format!("{epoch}."))
        .unwrap()
        .parse()
        .unwrap();

    // It goes away; things happen; it comes back with the last id it has.
    drop(device);
    until("it is gone", || room.devices() == 0).await;
    server
        .ok(
            &who,
            "settings_set",
            json!({ "key": "theme", "value": "dark" }),
        )
        .await;
    room.engine.emit(EngineEvent::AccountsChanged);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut device = server.listen_from(&who, &first.id).await;
    let hello = device.expect("hello").await;
    assert_eq!(hello.data["resumed"], true);
    assert_eq!(hello.id, first.id, "it has not been told yet");
    let missed = device.expect("setting").await;
    assert_eq!(missed.id, format!("{epoch}.{}", seq + 1));
    assert_eq!(missed.data["key"], "theme");
    assert_eq!(missed.data["value"], "dark");
    assert_eq!(missed.data["from"], who.id().to_string());
    assert_eq!(
        device.expect("engine").await.data["type"],
        "accountsChanged"
    );
    device.quiet().await;

    // An app that kept the id itself, and one with nothing missed.
    let last = format!("{epoch}.{}", seq + 2);
    let mut device = Listening::new(server.get(&who, &format!("/api/events?last={last}")).await);
    assert_eq!(device.expect("hello").await.data["resumed"], true);
    device.quiet().await;

    // Ids that are none of this mailbox's: from another opening, from the
    // future, nonsense.
    for last in [
        "0123456789abcdef.1".to_owned(),
        format!("{epoch}.99999"),
        epoch.clone(),
        "x".into(),
    ] {
        let mut device = server.listen_from(&who, &last).await;
        assert_eq!(
            device.expect("hello").await.data["resumed"],
            false,
            "{last}"
        );
        assert_eq!(device.expect("reset").await.data, json!({}));
        device.quiet().await;
    }
    // Zones browsers make up change nothing.
    let mut device = Listening::new(server.get(&who, "/api/events?tz=Mars/Base").await);
    device.expect("hello").await;
    assert_eq!(room.engine.time_zone(), chrono_tz::Asia::Tokyo);
}

#[tokio::test(flavor = "multi_thread")]
async fn who_was_away_too_long_or_reads_too_slowly_starts_over() {
    let server = Server::new();
    let who = server.people.join();
    let mut slow = server.listen(&who).await;
    let hello = slow.expect("hello").await;
    let room = server.room(&who).await;
    // More than is kept, and more than a connection holds.
    let text = "x".repeat(1000);
    for n in 0..1000 {
        room.hub.publish("test", &json!({ "n": n, "text": text }));
    }
    let mut read = 0;
    while let Some(event) = slow.next().await {
        assert_eq!(event.name, "test");
        read += 1;
        assert!(read < 1000);
    }
    let mut back = server.listen_from(&who, &hello.id).await;
    assert_eq!(back.expect("hello").await.data["resumed"], false);
    back.expect("reset").await;
    // From here on it hears everything again.
    room.hub.publish("test", &json!({ "n": 1000 }));
    assert_eq!(back.expect("test").await.data["n"], 1000);
    until("the slow one is gone", || room.devices() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_shows_that_it_lives_and_ends_with_its_session() {
    let server = lively();
    let who = server.people.join();
    let mut here = server.listen(&who).await;
    here.expect("hello").await;
    let elsewhere = server.people.sign_in(who.user, Via::Browser);
    let mut there = server.listen(&elsewhere).await;
    there.expect("hello").await;

    // That nobody can tell is no reason to end it.
    server.people.down.store(true, Ordering::SeqCst);
    here.quiet().await;
    here.quiet().await;
    server.people.down.store(false, Ordering::SeqCst);

    server.people.sign_out(&who);
    let bye = here.expect("bye").await;
    assert_eq!(bye.data, json!({}));
    assert_eq!(here.next().await, None);
    assert!(here.comments >= 2, "{}", here.comments);
    let got = server.get(&who, "/api/events").await;
    assert_eq!(got.status(), StatusCode::UNAUTHORIZED);

    // The other one goes on.
    server
        .room(&who)
        .await
        .engine
        .emit(EngineEvent::AccountsChanged);
    there.expect("engine").await;
}

/// Signed out from another device: from then on it is told nothing of what is
/// new, long before the next heartbeat.
#[tokio::test(flavor = "multi_thread")]
async fn who_was_signed_out_hears_nothing_new() {
    let server = Server::new();
    let who = server.people.join();
    let mut lost = server.listen(&who).await;
    let hello = lost.expect("hello").await;
    let elsewhere = server.people.sign_in(who.user, Via::Browser);
    let mut there = server.listen(&elsewhere).await;
    there.expect("hello").await;
    let hub = server.room(&who).await.hub.clone();

    server.people.sign_out(&who);
    hub.publish("test", &json!({ "n": 1 }));
    let bye = lost.expect("bye").await;
    assert_eq!(bye.id, hello.id, "there was something it has not heard");
    assert_eq!(lost.next().await, None);
    assert_eq!(there.expect("test").await.data["n"], 1);
}

/// When nobody can tell whether a session goes on, what happens waits for that
/// once, and not with every event.
#[tokio::test(flavor = "multi_thread")]
async fn a_directory_that_hangs_holds_events_back_once() {
    let server = Server::new();
    let who = server.people.join();
    let mut device = server.listen(&who).await;
    device.expect("hello").await;
    let hub = server.room(&who).await.hub.clone();
    server.people.hangs.store(true, Ordering::SeqCst);
    hub.publish("test", &json!({ "n": 1 }));
    for _ in 0..8 {
        device.quiet().await;
    }
    assert_eq!(device.expect("test").await.data["n"], 1);
    let start = std::time::Instant::now();
    for n in 2..5 {
        hub.publish("test", &json!({ "n": n }));
        assert_eq!(device.expect("test").await.data["n"], n);
    }
    assert!(start.elapsed() < Duration::from_secs(3));
}

/// It must also end while events keep it busy: a session that was signed out
/// hears no more of the mail.
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_stream_ends_with_its_session_too() {
    let server = lively();
    let who = server.people.join();
    let mut device = server.listen(&who).await;
    device.expect("hello").await;
    let room = server.room(&who).await;
    let hub = room.hub.clone();
    let busy = tokio::spawn(async move {
        loop {
            hub.publish("test", &json!({}));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    server.people.sign_out(&who);
    let ended = async { while device.next().await.is_some_and(|e| e.name != "bye") {} };
    tokio::time::timeout(Duration::from_secs(2), ended)
        .await
        .expect("it ends");
    busy.abort();
}

/// The access token of an app ends every hour. It comes back with another one
/// of the same grant, and nothing was lost, told twice or pushed meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_renews_its_token_goes_on_where_it_was() {
    let server = lively();
    let browser = server.people.join();
    let app = server.people.sign_in(browser.user, Via::App);
    let first = server.people.renew(&app);
    let listen = |token: Uuid, last: Option<String>| {
        let mut request = ask_with(token, &app, "GET", "/api/events", "");
        if let Some(last) = last {
            let headers = request.headers_mut();
            headers.insert("last-event-id", last.parse().unwrap());
        }
        server.send(request)
    };
    let set = |token: Uuid, value: &str| {
        let body = json!({ "key": "theme", "value": value }).to_string();
        server.send(ask_with(
            token,
            &app,
            "POST",
            "/api/call/settings_set",
            body,
        ))
    };
    let presence = |token: Uuid, stream: &Value, focused: bool| {
        let body = json!({ "stream": stream, "focused": focused }).to_string();
        server.send(ask_with(token, &app, "POST", "/api/presence", body))
    };

    let mut device = Listening::new(listen(first, None).await);
    let hello = device.expect("hello").await;
    let stream = &hello.data["stream"];
    let there = presence(first, stream, true).await;
    assert_eq!(there.status(), StatusCode::NO_CONTENT);
    let room = server.room(&app).await;
    // It ends at the first heartbeat after the token did, not before.
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(room.devices(), 1);
    }
    assert_eq!(set(first, "dark").await.status(), StatusCode::OK);
    let own = device.expect("setting").await;
    let second = server.people.renew(&app);
    let bye = device.expect("bye").await;
    assert_eq!(bye.id, own.id, "it has been told of everything up to there");
    assert_eq!(device.next().await, None);
    drop(device);
    until("its stream is gone", || room.devices() == 0).await;

    // What happens in that second: nothing is pushed, for the app still shows
    // it, and nothing is lost.
    assert!(room.in_front());
    room.engine.emit(EngineEvent::AccountsChanged);
    let old = set(first, "light").await;
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(set(second, "light").await.status(), StatusCode::OK);

    let mut device = Listening::new(listen(second, Some(bye.id)).await);
    let hello = device.expect("hello").await;
    assert_eq!(hello.data["resumed"], true, "no reset");
    assert!(room.in_front(), "also before it says so itself");
    let missed = [device.next().await.unwrap(), device.next().await.unwrap()];
    let missed = |name: &str| missed.iter().find(|e| e.name == name).unwrap();
    assert_eq!(missed("engine").data["type"], "accountsChanged");
    // The same device: it knows its own setting, whichever token set it.
    assert_eq!(missed("setting").data["from"], own.data["from"]);
    assert_eq!(missed("setting").data["from"], app.id().to_string());
    device.quiet().await;

    // It speaks for itself again: what was left of the old stream is over.
    let stream = &hello.data["stream"];
    assert_eq!(presence(second, stream, false).await.status(), 204);
    assert!(!room.in_front());
}

#[tokio::test(flavor = "multi_thread")]
async fn windows_say_whether_they_are_in_front() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let presence = |stream: &Value, focused: bool| {
        let body = json!({ "stream": stream, "focused": focused }).to_string();
        server.post(&who, "/api/presence", body)
    };
    let mut one = server.listen(&who).await;
    let mut two = server.listen(&who).await;
    let (first, second) = (one.expect("hello").await, two.expect("hello").await);
    let (first, second) = (&first.data["stream"], &second.data["stream"]);
    let engine_knows = async || {
        let looks = room.engine.somebody_looks();
        tokio::time::timeout(Duration::from_millis(50), looks)
            .await
            .is_ok()
    };
    assert!(!room.in_front() && !engine_knows().await);
    assert_eq!(presence(first, true).await.status(), StatusCode::NO_CONTENT);
    assert!(room.in_front() && engine_knows().await);
    assert_eq!(
        presence(first, false).await.status(),
        StatusCode::NO_CONTENT
    );
    assert!(!room.in_front());

    // A page that is closed says so. Its stream may have ended before.
    assert_eq!(
        presence(second, true).await.status(),
        StatusCode::NO_CONTENT
    );
    drop(two);
    assert!(room.in_front(), "for a moment: it may come back");
    assert_eq!(
        presence(second, false).await.status(),
        StatusCode::NO_CONTENT
    );
    assert!(!room.in_front());
    assert_eq!(presence(second, true).await.status(), StatusCode::NOT_FOUND);
    let nowhere = json!(Uuid::new_v4());
    assert_eq!(
        presence(&nowhere, true).await.status(),
        StatusCode::NOT_FOUND
    );
    let wrong = server.post(&who, "/api/presence", "{}").await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_streams_end_the_one_that_is_most_likely_gone() {
    let server = Server::new();
    let who = server.people.join();
    let mut devices = Vec::new();
    for _ in 0..20 {
        let mut device = server.listen(&who).await;
        device.expect("hello").await;
        devices.push(device);
    }
    let room = server.room(&who).await;
    // All but the fifth take what they are sent.
    room.hub.publish("test", &json!(1));
    for (n, device) in devices.iter_mut().enumerate() {
        if n != 5 {
            device.expect("test").await;
        }
    }
    let mut another = server.listen(&who).await;
    another.expect("hello").await;
    let ended = async { while devices[5].next().await.is_some() {} };
    ended.await;
    room.hub.publish("test", &json!(2));
    for (n, device) in devices.iter_mut().enumerate() {
        if n != 5 {
            assert_eq!(device.expect("test").await.data, 2, "{n}");
        }
    }
    another.expect("test").await;
}

/// A window that is open all day needs no database for that. What a device
/// may have to hear again after a break stays, as long as another one listens.
#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_rests_while_devices_only_listen() {
    let server = Server::with(Setup {
        timing: Timing {
            rest: Duration::from_millis(50),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    let phone = server.people.sign_in(who.user, Via::App);
    let mut window = server.listen(&who).await;
    let stream = window.expect("hello").await.data["stream"].clone();
    let mut away = server.listen(&phone).await;
    let last = away.expect("hello").await.id;
    drop(away);
    let waking = tokio::spawn({
        let rooms = server.rooms.clone();
        async move { rooms.wake().await }
    });
    let room = server.rooms.inner.if_open(who.user).unwrap();
    room.engine
        .emit(EngineEvent::FoldersChanged { account_id: 7 });
    window.expect("engine").await;
    until("it rests", || room.rests()).await;

    // A window says every minute that it is in front.
    let front = json!({ "focused": true, "stream": stream }).to_string();
    let said = server.post(&who, "/api/presence", front).await;
    assert_eq!(said.status(), StatusCode::NO_CONTENT);
    assert!(room.rests() && room.in_front());
    let mut back = server.listen_from(&phone, &last).await;
    assert_eq!(back.expect("hello").await.data["resumed"], true);
    back.expect("engine").await;
    server.leave_a_mark(&who, "it is there at once").await;
    waking.abort();
}

/// Memory runs out when everybody comes at once. All threads are at work then,
/// more commands wait for one, and making room must not wait with them.
#[test]
fn mailboxes_rest_while_all_threads_are_taken() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .max_blocking_threads(8)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let server = Server::new();
        let who = server.people.join();
        let room = server.room(&who).await;
        server.leave_a_mark(&who, "here").await;
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for _ in 0..16 {
            let wait = wait.clone();
            tokio::task::spawn_blocking(move || {
                let _ = wait.lock().recv();
            });
        }
        let rest = server.rooms.inner.rest(Duration::ZERO);
        assert!(
            tokio::time::timeout(Duration::from_secs(10), rest)
                .await
                .is_ok()
        );
        assert!(room.rests());
        drop(go);
        assert_eq!(server.mark(&who).await, "here");
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_reach_the_other_devices() {
    let server = Server::new();
    let who = server.people.join();
    let mut device = server.listen(&who).await;
    device.expect("hello").await;
    let other = server.people.sign_in(who.user, Via::Browser);
    for (value, sent) in [
        (json!({ "a": [1, 2, "ü"] }), true),
        (Value::Null, true),
        (json!("x".repeat(20_000)), false),
    ] {
        let set = json!({ "key": "k", "value": value });
        server.ok(&other, "settings_set", set).await;
        let told = device.expect("setting").await.data;
        assert_eq!(told["key"], "k");
        assert_eq!(told["from"], other.id().to_string());
        assert_eq!(told.get("value"), sent.then_some(&value));
    }
    // Not when it was not set.
    let failed = server
        .call(&other, "settings_set", json!({ "key": 1 }))
        .await;
    assert!(failed.is_err());
    device.quiet().await;

    // The engine's events go on beside it, one for many of a kind.
    let room = server.room(&who).await;
    for _ in 0..50 {
        room.engine.emit(EngineEvent::AccountsChanged);
        room.engine.emit(EngineEvent::OutboxChanged);
    }
    let mut seen = Vec::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(300), device.next()).await
    {
        seen.push(event.data["type"].as_str().unwrap().to_owned());
    }
    assert!((2..=4).contains(&seen.len()), "{seen:?}");
}
