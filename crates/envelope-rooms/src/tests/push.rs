//! Notifications, sent to a push service of our own and opened as a browser
//! does.

use super::*;
use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD as BASE64;
use envelope_core::model::{EngineEvent, ThreadSummary};
use web_push_native::jwt_simple::algorithms::{ECDSAP256PublicKeyLike, ES256KeyPair};
use web_push_native::jwt_simple::claims::NoCustomClaims;
use web_push_native::p256::SecretKey;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const VAPID: [u8; 32] = [9; 32];
const AUTH: [u8; 16] = [5; 16];

fn browser_key() -> SecretKey {
    SecretKey::from_slice(&[7; 32]).unwrap()
}

fn target(service: &MockServer, name: &str) -> Value {
    let public = browser_key().public_key().to_sec1_bytes();
    json!({
        "endpoint": format!("{}/{name}", service.uri()),
        "expirationTime": null,
        "keys": { "p256dh": BASE64.encode(public), "auth": BASE64.encode(AUTH) },
    })
}

fn pusher() -> Pusher {
    Pusher::new(&BASE64.encode(VAPID), &PUBLIC_URL.parse().unwrap()).unwrap()
}

fn server() -> Server {
    Server::with(Setup {
        pusher: Some(pusher().plain()),
        ..Setup::default()
    })
}

async fn answer(service: &MockServer, at: &str, with: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(at))
        .respond_with(with)
        .mount(service)
        .await;
}

/// What the browser reads of everything sent so far.
async fn sent(service: &MockServer) -> Vec<Value> {
    let requests = service.received_requests().await.unwrap();
    requests
        .iter()
        .map(|r| {
            assert_eq!(r.headers["content-encoding"], "aes128gcm");
            assert!(
                r.headers["authorization"]
                    .to_str()
                    .unwrap()
                    .starts_with("vapid t=")
            );
            assert!(r.body.len() < 4096, "push services take 4 KB");
            let text = web_push_native::decrypt(r.body.clone(), &browser_key(), &AUTH);
            serde_json::from_slice(&text.unwrap()).unwrap()
        })
        .collect()
}

async fn until_sent(service: &MockServer, n: usize) -> Vec<Value> {
    for _ in 0..200 {
        if service.received_requests().await.unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // And no more than that.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let all = sent(service).await;
    assert_eq!(all.len(), n, "{all:?}");
    all
}

fn thread(id: i64, subject: &str) -> ThreadSummary {
    serde_json::from_value(json!({
        "id": id, "accountId": 1, "subject": subject, "snippet": "See you there",
        "lastDate": 1, "messageCount": 1, "unreadCount": 1, "flagged": false,
        "hasAttachments": false, "draftCount": 0,
        "participants": [{ "name": "Maya Chen", "email": "maya@example.net" }],
        "lastSender": null, "folderIds": [1], "category": null, "isInvite": false,
        "muted": false, "snoozedUntil": null,
    }))
    .unwrap()
}

fn new_mail(threads: Vec<ThreadSummary>) -> EngineEvent {
    EngineEvent::NewMail {
        account_id: 1,
        threads,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn who_does_not_look_is_told_by_their_settings() {
    let service = MockServer::start().await;
    answer(&service, "/phone", ResponseTemplate::new(201)).await;
    let server = server();
    let (who, other) = (server.people.join(), server.people.join());
    let key = json_of(server.get(&who, "/api/push/key").await).await;
    assert_eq!(
        BASE64.decode(key["key"].as_str().unwrap()).unwrap().len(),
        65
    );
    let on = target(&service, "phone").to_string();
    let got = server.post(&who, "/api/push", on).await;
    assert_eq!(got.status(), StatusCode::NO_CONTENT);
    let room = server.room(&who).await;

    // Of what happens to somebody else they hear nothing.
    server
        .room(&other)
        .await
        .engine
        .emit(new_mail(vec![thread(1, "Not yours")]));
    let long = "ü".repeat(5000);
    let many = (0..30).map(|n| thread(n, &long)).collect();
    room.engine.emit(new_mail(vec![thread(812, "Lunch")]));
    let told = until_sent(&service, 1).await.remove(0);
    assert_eq!(told["type"], "newMail");
    assert_eq!(told["count"], 1);
    assert_eq!(told["silent"], false);
    assert!(told["slip"].is_string());
    assert_eq!(
        told["threads"],
        json!([{
            "id": 812, "from": "Maya Chen", "email": "maya@example.net",
            "subject": "Lunch", "snippet": "See you there",
        }])
    );
    room.engine.emit(new_mail(many));
    let told = until_sent(&service, 2).await.remove(1);
    assert_eq!(told["count"], 30);
    assert_eq!(told["threads"].as_array().unwrap().len(), 4);

    // Neither text where the list shows none, nor sound where none is wanted.
    let set = |key: &str, value: Value| {
        let args = json!({ "key": key, "value": value });
        let (server, who) = (&server, &who);
        async move { server.ok(who, "settings_set", args).await }
    };
    set("previewLines", json!(0)).await;
    set("notificationSound", json!(false)).await;
    room.engine.emit(new_mail(vec![thread(1, "Quiet")]));
    let told = until_sent(&service, 3).await.remove(2);
    assert_eq!(told["silent"], true);
    assert!(told["threads"][0].get("snippet").is_none(), "{told}");

    // What the desktop is quiet about, this is too.
    set("notifications", json!(false)).await;
    set("calendarNotifications", json!(false)).await;
    set("taskNotifications", json!(false)).await;
    let reminder = || EngineEvent::Reminder {
        event_id: 3,
        title: "Dentist".into(),
        start: envelope_core::db::now_ms() + 600_000,
        location: Some(" ".into()),
    };
    room.engine.emit(new_mail(vec![thread(1, "Off")]));
    room.engine.emit(reminder());
    room.engine.emit(EngineEvent::AccountsChanged);
    until_sent(&service, 3).await;

    // A window in front shows it itself.
    for key in [
        "notifications",
        "calendarNotifications",
        "taskNotifications",
    ] {
        set(key, json!(true)).await;
    }
    let mut device = server.listen(&who).await;
    let stream = device.expect("hello").await.data["stream"].clone();
    let focus = |focused: bool| {
        let body = json!({ "stream": stream, "focused": focused }).to_string();
        server.post(&who, "/api/presence", body)
    };
    assert_eq!(focus(true).await.status(), StatusCode::NO_CONTENT);
    room.engine.emit(new_mail(vec![thread(1, "In front")]));
    until_sent(&service, 3).await;
    assert_eq!(focus(false).await.status(), StatusCode::NO_CONTENT);
    room.engine.emit(reminder());
    let told = until_sent(&service, 4).await.remove(3);
    assert_eq!(told["type"], "reminder");
    assert_eq!(told["location"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_button_works_where_nobody_is_signed_in() {
    let service = MockServer::start().await;
    answer(&service, "/phone", ResponseTemplate::new(201)).await;
    let server = server();
    let who = server.people.join();
    let on = target(&service, "phone").to_string();
    server.post(&who, "/api/push", on.clone()).await;
    let room = server.room(&who).await;

    // One message can be put away or marked as read; of several, none.
    room.engine.emit(new_mail(vec![thread(812, "Lunch")]));
    let told = until_sent(&service, 1).await.remove(0);
    let slip = told["slip"].as_str().unwrap().to_owned();
    room.engine
        .emit(new_mail(vec![thread(1, "One"), thread(2, "Two")]));
    let told = until_sent(&service, 2).await.remove(1);
    assert!(told.get("slip").is_none(), "{told}");

    let press = |slip: &str, button: &str| {
        let request = Request::builder()
            .method("POST")
            .uri(format!("/api/push/act/{button}"))
            .header("authorization", format!("Slip {slip}"))
            .body(Body::empty())
            .unwrap();
        let server = &server;
        async move { server.send(request).await.status() }
    };
    assert_eq!(press(&slip, "archive").await, StatusCode::NO_CONTENT);
    assert_eq!(press(&slip, "read").await, StatusCode::NO_CONTENT);
    let ran = server.commands.ran.lock().clone();
    assert_eq!(ran, ["archive_from_inbox", "set_flags"]);
    // It is for nothing else, and nothing passes for it.
    assert_eq!(press(&slip, "complete").await, StatusCode::BAD_REQUEST);
    assert_eq!(press(&slip, "delete").await, StatusCode::BAD_REQUEST);
    for not_one in ["", "x", &slip[1..], &slip.to_uppercase()] {
        let got = press(not_one, "archive").await;
        assert_eq!(got, StatusCode::UNAUTHORIZED, "{not_one:?}");
    }
    let bearer = Request::builder()
        .method("POST")
        .uri("/api/push/act/archive")
        .header("authorization", format!("Bearer {slip}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(server.send(bearer).await.status(), StatusCode::UNAUTHORIZED);
    // Nor does it open anything else.
    let elsewhere = Request::builder()
        .uri("/api/push/key")
        .header("authorization", format!("Slip {slip}"))
        .body(Body::empty())
        .unwrap();
    let got = server.send(elsewhere).await.status();
    assert_eq!(got, StatusCode::UNAUTHORIZED);

    // With the notifications of a device its slips end.
    let endpoint = json!({ "endpoint": format!("{}/phone", service.uri()) });
    let off = ask(&who, "DELETE", "/api/push", endpoint.to_string());
    assert_eq!(server.send(off).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(press(&slip, "archive").await, StatusCode::UNAUTHORIZED);
    assert_eq!(server.commands.ran.lock().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn browsers_that_are_gone_are_forgotten_and_others_are_not() {
    let service = MockServer::start().await;
    let server = server();
    let who = server.people.join();
    for (name, status) in [("gone", 410), ("never", 404), ("busy", 500), ("no", 403)] {
        let answered = ResponseTemplate::new(status).insert_header("retry-after", "0");
        answer(&service, &format!("/{name}"), answered).await;
        let on = target(&service, name).to_string();
        let got = server.post(&who, "/api/push", on).await;
        assert_eq!(got.status(), StatusCode::NO_CONTENT);
    }
    let left = || {
        let targets = server.people.targets.lock();
        let mut names: Vec<String> = targets[&who.user]
            .iter()
            .map(|t| t.endpoint.rsplit('/').next().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    let room = server.room(&who).await;
    room.engine.emit(new_mail(vec![thread(1, "Hi")]));
    until("the two are forgotten", || left().len() == 2).await;
    // The busy one was asked twice.
    until_sent(&service, 5).await;
    assert_eq!(left(), ["busy", "no"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_can_be_sent_to_is_taken() {
    let server = Server::with(Setup {
        // As it runs for people: only https.
        pusher: Some(pusher()),
        ..Setup::default()
    });
    let who = server.people.join();
    let public = BASE64.encode(browser_key().public_key().to_sec1_bytes());
    let auth = BASE64.encode(AUTH);
    let add = |endpoint: &str, public: &str, auth: &str| {
        let keys = json!({ "p256dh": public, "auth": auth });
        let body = json!({ "endpoint": endpoint, "keys": keys }).to_string();
        server.post(&who, "/api/push", body)
    };
    let good = "https://push.example.net/abc";
    for (endpoint, public, auth) in [
        ("http://push.example.net/abc", &*public, &*auth),
        ("ftp://push.example.net/abc", &public, &auth),
        ("https://user:secret@push.example.net/", &public, &auth),
        ("file:///etc/passwd", &public, &auth),
        ("nonsense", &public, &auth),
        (good, "AAAA", &auth),
        (good, &public, "AAAA"),
        (good, "", ""),
    ] {
        let got = add(endpoint, public, auth).await;
        assert_eq!(got.status(), StatusCode::BAD_REQUEST, "{endpoint}");
    }
    let long = format!("https://push.example.net/{}", "x".repeat(3000));
    assert_eq!(add(&long, &public, &auth).await.status(), 400);
    // The same browser again counts once; 30 are enough for anybody.
    for n in 0..30 {
        let endpoint = format!("{good}{n}");
        assert_eq!(add(&endpoint, &public, &auth).await.status(), 204);
    }
    assert_eq!(add(&format!("{good}0"), &public, &auth).await.status(), 204);
    assert_eq!(add(good, &public, &auth).await.status(), 400);

    let none = Server::new();
    let who = none.people.join();
    let key = json_of(none.get(&who, "/api/push/key").await).await;
    assert_eq!(key, json!({ "key": null, "apple": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_of_several_long_letters_still_fits() {
    let service = MockServer::start().await;
    answer(&service, "/phone", ResponseTemplate::new(201)).await;
    let server = server();
    let who = server.people.join();
    let on = target(&service, "phone").to_string();
    server.post(&who, "/api/push", on).await;
    let room = server.room(&who).await;
    // Three bytes each, as in Japanese.
    let long = "\u{4f1a}".repeat(500);
    let mut letters: Vec<_> = (0..4).map(|n| thread(n, &long)).collect();
    for letter in &mut letters {
        letter.snippet = long.clone();
    }
    room.engine.emit(new_mail(letters));
    let told = until_sent(&service, 1).await.remove(0);
    let threads = told["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 4);
    for one in threads {
        let subject = one["subject"].as_str().unwrap();
        assert!(subject.chars().count() > 20, "{told}");
        assert_eq!(one["email"], "maya@example.net");
    }
}

// ----- iPhones -------------------------------------------------------------------

/// A server that sends to an Apple of our own, and the key it signs with.
fn server_with_apple(service: &MockServer) -> (Server, ES256KeyPair) {
    let pair = ES256KeyPair::generate();
    // As the file from Apple has it, but for the ends of its lines.
    let file = pair.to_pem().unwrap().replace('\n', " ");
    let mut apple = Apple::new(&format!("TEAM123456:KEY1234567:{file}")).unwrap();
    apple.at = Some(service.uri());
    let server = Server::with(Setup {
        pusher: Some(pusher().plain().with_apple(apple)),
        ..hears_soon()
    });
    (server, pair)
}

fn iphone(token: &str) -> Value {
    let public = browser_key().public_key().to_sec1_bytes();
    json!({
        "endpoint": format!("https://api.push.apple.com/3/device/{token}"),
        "keys": { "p256dh": BASE64.encode(public), "auth": BASE64.encode(AUTH) },
    })
}

async fn asked(service: &MockServer, n: usize) -> Vec<wiremock::Request> {
    for _ in 0..300 {
        if service.received_requests().await.unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let all = service.received_requests().await.unwrap();
    assert_eq!(all.len(), n);
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn iphones_are_told_by_apple_which_cannot_read_it() {
    let service = MockServer::start().await;
    let token = "0a".repeat(32);
    let at = format!("/3/device/{token}");
    answer(&service, &at, ResponseTemplate::new(200)).await;
    let (server, pair) = server_with_apple(&service);
    let who = server.people.join();
    let key = json_of(server.get(&who, "/api/push/key").await).await;
    assert_eq!(key["apple"], true);
    let got = server.post(&who, "/api/push", iphone(&token).to_string());
    assert_eq!(got.await.status(), StatusCode::NO_CONTENT);
    let room = server.room(&who).await;

    room.engine.emit(new_mail(vec![thread(812, "Lunch")]));
    let long = "\u{4f1a}".repeat(500);
    let many = (0..30).map(|n| thread(n, &long)).collect();
    room.engine.emit(new_mail(many));
    room.engine.emit(EngineEvent::SendUnclear {
        outbox_id: 4,
        subject: "Quiet".into(),
    });
    let now = envelope_core::db::now_ms() / 1000;
    let mut told: Vec<(Value, String)> = Vec::new();
    for request in asked(&service, 3).await {
        let head = |name: &str| request.headers[name].to_str().unwrap().to_owned();
        assert_eq!(head("apns-topic"), "io.github.burakgon.Envelope");
        assert_eq!(head("apns-push-type"), "alert");
        assert_eq!(head("apns-priority"), "10");
        let lasts = head("apns-expiration").parse::<i64>().unwrap() - now;
        assert!((lasts - 12 * 60 * 60).abs() < 10, "{lasts}");
        // Signed as Apple wants it: by whom and when, and nothing else.
        let bearer = head("authorization");
        let bearer = bearer.strip_prefix("Bearer ").unwrap();
        let part = |n: usize| -> Value {
            let part = BASE64.decode(bearer.split('.').nth(n).unwrap()).unwrap();
            serde_json::from_slice(&part).unwrap()
        };
        assert_eq!(part(0)["alg"], "ES256");
        assert_eq!(part(0)["kid"], "KEY1234567");
        let claims = part(1);
        assert_eq!(claims["iss"], "TEAM123456");
        assert!((claims["iat"].as_i64().unwrap() - now).abs() < 10);
        assert_eq!(claims.as_object().unwrap().len(), 2, "{claims}");
        let known = pair
            .public_key()
            .verify_token::<NoCustomClaims>(bearer, None);
        assert!(known.is_ok(), "{known:?}");

        assert!(request.body.len() <= 4096, "Apple takes 4 KB");
        let outside: Value = serde_json::from_slice(&request.body).unwrap();
        assert!(!outside.to_string().contains("Lunch"));
        assert_eq!(outside["aps"]["mutable-content"], 1);
        assert_eq!(outside["about"], head("apns-collapse-id"));
        let sealed = BASE64.decode(outside["sealed"].as_str().unwrap()).unwrap();
        let inside = web_push_native::decrypt(sealed, &browser_key(), &AUTH).unwrap();
        let inside: Value = serde_json::from_slice(&inside).unwrap();
        let quiet = outside["aps"].get("sound").is_none();
        assert_eq!(quiet, inside["silent"] == true);
        told.push((inside, head("apns-collapse-id")));
    }
    told.sort_by_key(|(inside, _)| inside["count"].as_i64());
    let abouts: Vec<&str> = told.iter().map(|(_, about)| &**about).collect();
    assert_eq!(
        abouts,
        [r#""envelope""#, r#"{"mail":812}"#, r#"{"mail":null}"#]
    );
    assert_eq!(told[0].0["type"], "sendUnclear");
    let one = &told[1].0;
    assert_eq!(one["threads"][0]["subject"], "Lunch");
    assert!(one["slip"].is_string(), "{one}");
    assert!(one["unread"].is_number(), "{one}");
    let several = &told[2].0;
    assert_eq!(several["count"], 30);
    assert_eq!(several["threads"].as_array().unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn iphones_without_envelope_are_forgotten_and_an_old_signature_is_renewed() {
    let service = MockServer::start().await;
    let (server, _) = server_with_apple(&service);
    let who = server.people.join();
    let why = |status: u16, reason: &str| {
        ResponseTemplate::new(status).set_body_json(json!({ "reason": reason }))
    };
    let tokens = ["01", "02", "03", "04"].map(|t| t.repeat(32));
    let at = |n: usize| format!("/3/device/{}", tokens[n]);
    answer(&service, &at(0), why(410, "Unregistered")).await;
    answer(&service, &at(1), why(400, "BadDeviceToken")).await;
    answer(&service, &at(2), why(403, "InvalidProviderToken")).await;
    // Too old once, and then another one is there.
    Mock::given(method("POST"))
        .and(path(at(3)))
        .respond_with(why(403, "ExpiredProviderToken"))
        .up_to_n_times(1)
        .mount(&service)
        .await;
    answer(&service, &at(3), ResponseTemplate::new(200)).await;
    for token in &tokens {
        let got = server.post(&who, "/api/push", iphone(token).to_string());
        assert_eq!(got.await.status(), StatusCode::NO_CONTENT);
    }
    let room = server.room(&who).await;
    room.engine.emit(new_mail(vec![thread(1, "Hi")]));
    let all = asked(&service, 5).await;
    let last = all.iter().filter(|r| r.url.path() == at(3)).count();
    assert_eq!(last, 2);
    let left = || server.people.targets.lock()[&who.user].len();
    until("the two are forgotten", || left() == 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn iphones_are_not_taken_without_a_key_nor_by_a_wrong_name() {
    let token = "0a".repeat(32);
    let server = server();
    let who = server.people.join();
    let got = server.post(&who, "/api/push", iphone(&token).to_string());
    assert_eq!(got.await.status(), StatusCode::BAD_REQUEST);

    let service = MockServer::start().await;
    let (server, _) = server_with_apple(&service);
    let who = server.people.join();
    let (short, not_hex) = ("ab".repeat(8), "zz".repeat(32));
    let (further, asks) = (format!("{token}/x"), format!("{token}?a=b"));
    for wrong in ["", &short, &not_hex, &further, &asks] {
        let got = server.post(&who, "/api/push", iphone(wrong).to_string());
        assert_eq!(got.await.status(), StatusCode::BAD_REQUEST, "{wrong}");
    }
    for wrong in ["", "TEAM:KEY", "TEAM:KEY:nonsense!", "TEAM:KEY:AAAA"] {
        assert!(Apple::new(wrong).is_err(), "{wrong}");
    }
}

// ----- what nobody needs any more ------------------------------------------------

/// Letters that wait to be read, as conversations.
async fn letters(server: &Server, who: &Who, n: u32) -> Vec<ThreadSummary> {
    let room = server.room(who).await;
    let account = files::seed_account(&room.engine);
    let letter = |uid: u32| {
        let raw = format!(
            "From: Maya Chen <maya@example.net>\r\nTo: alex@example.com\r\nSubject: Letter {uid}\r\n\
             Message-ID: <{uid}@example.net>\r\n\r\nSee you there\r\n"
        );
        let message = files::seed_message(&room.engine, account, uid, &raw);
        let of = "SELECT thread_id FROM messages WHERE id = ?";
        let thread = |c: &rusqlite::Connection| {
            let thread = c.query_row(of, [message], |r| r.get(0))?;
            envelope_core::db::mail::thread_summary(c, thread)
        };
        room.engine.db.read(thread).unwrap()
    };
    (1..=n).map(letter).collect()
}

/// Somebody with letters, a browser and a phone, which get notifications.
async fn at_two_places(server: &Server, service: &MockServer) -> (Who, Who, Vec<ThreadSummary>) {
    let browser = server.people.join();
    let phone = server.people.sign_in(browser.user, Via::App);
    for (who, name) in [(&browser, "browser"), (&phone, "phone")] {
        answer(service, &format!("/{name}"), ResponseTemplate::new(201)).await;
        let on = target(service, name).to_string();
        let got = server.post(who, "/api/push", on).await;
        assert_eq!(got.status(), StatusCode::NO_CONTENT);
    }
    let letters = letters(server, &browser, 4).await;
    (browser, phone, letters)
}

fn hears_soon() -> Setup {
    Setup {
        pusher: Some(pusher().plain()),
        timing: Timing {
            quietly: Duration::from_millis(30),
            ..Timing::default()
        },
        ..Setup::default()
    }
}

async fn reads(server: &Server, who: &Who, thread: &ThreadSummary) {
    let args = json!({ "threadIds": [thread.id], "messageIds": [], "change": { "seen": true } });
    server.ok(who, "set_flags", args).await;
}

fn anything() -> EngineEvent {
    EngineEvent::MailChanged {
        account_id: 1,
        folder_ids: Vec::new(),
        thread_ids: Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_hears_quietly_what_was_read_elsewhere() {
    let service = MockServer::start().await;
    let server = Server::with(hears_soon());
    let (who, phone, letters) = at_two_places(&server, &service).await;
    let room = server.room(&who).await;
    let several = r#"{"mail":null}"#;
    let known = |letter: &ThreadSummary| format!(r#"{{"mail":{}}}"#, letter.id);

    // Of several together all have to be read.
    room.engine.emit(new_mail(letters[..2].to_vec()));
    until_sent(&service, 2).await;
    reads(&server, &who, &letters[0]).await;
    until_sent(&service, 2).await;
    reads(&server, &who, &letters[1]).await;
    let told = until_sent(&service, 3).await.remove(2);
    assert_eq!(told["type"], "gone");
    assert_eq!(told["gone"], json!([several]));
    assert_eq!(told["unread"], 2);
    let now = envelope_core::db::now_ms();
    assert!((now - told["at"].as_i64().unwrap()).abs() < 10_000);
    // A browser would have to show something for it.
    let request = service.received_requests().await.unwrap().remove(2);
    assert_eq!(request.url.path(), "/phone");
    assert_eq!(request.headers["urgency"], "normal");
    assert_eq!(request.headers["topic"], "gone");

    // It hears of it with the next one that shows.
    room.engine.emit(new_mail(vec![letters[2].clone()]));
    for told in until_sent(&service, 5).await.split_off(3) {
        assert_eq!(told["type"], "newMail");
        assert_eq!(told["gone"], json!([several]));
    }

    // Envelope on the phone takes them back by itself while it is in front.
    let mut device = server.listen(&phone).await;
    let stream = device.expect("hello").await.data["stream"].clone();
    let focus = |focused: bool| {
        let body = json!({ "stream": stream, "focused": focused }).to_string();
        server.post(&phone, "/api/presence", body)
    };
    assert_eq!(focus(true).await.status(), StatusCode::NO_CONTENT);
    reads(&server, &who, &letters[2]).await;
    until_sent(&service, 5).await;
    assert_eq!(focus(false).await.status(), StatusCode::NO_CONTENT);
    room.engine.emit(new_mail(vec![letters[3].clone()]));
    for told in until_sent(&service, 7).await.split_off(5) {
        assert_eq!(told["gone"], json!([several, known(&letters[2])]));
    }
    // Once is enough.
    room.engine.emit(anything());
    until_sent(&service, 7).await;

    // One that was put off comes again as it was, read: it stays.
    room.engine.emit(new_mail(vec![letters[2].clone()]));
    until_sent(&service, 9).await;
    room.engine.emit(anything());
    until_sent(&service, 9).await;
    reads(&server, &who, &letters[3]).await;
    let told = until_sent(&service, 10).await.remove(9);
    assert_eq!(told["gone"], json!([several, known(&letters[3])]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_hears_of_a_task_that_was_done_and_after_a_new_start() {
    let service = MockServer::start().await;
    let server = Server::with(hears_soon());
    let (who, _, letters) = at_two_places(&server, &service).await;
    let room = server.room(&who).await;
    let task = json!({
        "listId": room.engine.ensure_local_task_list().unwrap(),
        "title": "Water the plants",
        "dueAt": envelope_core::db::now_ms() - 1000,
    });
    let task = server
        .ok(&who, "task_create", json!({ "input": task }))
        .await;
    // The engine says by itself that it is due.
    let told = until_sent(&service, 2).await.pop().unwrap();
    assert_eq!(told["type"], "taskDue");
    let args = json!({ "id": task["id"], "completed": true });
    server.ok(&who, "task_complete", args).await;
    let told = until_sent(&service, 3).await.pop().unwrap();
    let done = format!(r#"{{"task":{}}}"#, task["id"]);
    assert_eq!(told["gone"], json!([done]));

    // What the devices were told of outlives the server.
    room.engine.emit(new_mail(vec![letters[0].clone()]));
    until_sent(&service, 5).await;
    drop(room);
    server.rooms.close().await;
    let next = Server::with(Setup {
        people: server.people.clone(),
        store: server.store.clone(),
        ..hears_soon()
    });
    reads(&next, &who, &letters[0]).await;
    let told = until_sent(&service, 6).await.pop().unwrap();
    let known = format!(r#"{{"mail":{}}}"#, letters[0].id);
    assert_eq!(told["gone"], json!([done, known]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iphone_is_woken_and_shows_nothing_for_what_is_gone() {
    let service = MockServer::start().await;
    let token = "0b".repeat(32);
    let at = format!("/3/device/{token}");
    answer(&service, &at, ResponseTemplate::new(200)).await;
    let (server, _) = server_with_apple(&service);
    let who = server.people.join();
    let phone = server.people.sign_in(who.user, Via::App);
    let got = server.post(&phone, "/api/push", iphone(&token).to_string());
    assert_eq!(got.await.status(), StatusCode::NO_CONTENT);
    let letters = letters(&server, &who, 1).await;
    let room = server.room(&who).await;
    room.engine.emit(new_mail(letters.clone()));
    asked(&service, 1).await;
    reads(&server, &who, &letters[0]).await;
    let request = asked(&service, 2).await.remove(1);
    let head = |name: &str| request.headers[name].to_str().unwrap();
    assert_eq!(head("apns-push-type"), "background");
    assert_eq!(head("apns-priority"), "5");
    let outside: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(outside["aps"], json!({ "content-available": 1 }));
    let sealed = BASE64.decode(outside["sealed"].as_str().unwrap()).unwrap();
    let inside = web_push_native::decrypt(sealed, &browser_key(), &AUTH).unwrap();
    let inside: Value = serde_json::from_slice(&inside).unwrap();
    let known = format!(r#"{{"mail":{}}}"#, letters[0].id);
    assert_eq!(inside["gone"], json!([known]));
    assert_eq!(inside["unread"], 0);
}
