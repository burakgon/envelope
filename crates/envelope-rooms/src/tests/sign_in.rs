//! Adding a Google or Microsoft account. The danger is that somebody sends the
//! address of the provider's page to a person who then gives them their mail.

use super::*;

async fn begin(server: &Server, who: &Who) -> Value {
    let got = server
        .post(
            who,
            "/api/connect/google",
            r#"{"hint":" alex@example.com "}"#,
        )
        .await;
    assert_eq!(got.status(), StatusCode::OK);
    json_of(got).await
}

/// The person comes back from the provider in this browser.
async fn come_back(server: &Server, who: Option<&Who>, query: &str) -> Response {
    let path = format!("/connect/callback?{query}");
    let request = match who {
        Some(who) => ask(who, "GET", &path, ""),
        None => Request::get(&path).body(Body::empty()).unwrap(),
    };
    server.send(request).await
}

/// What a page tells the window that opened it.
fn told(page: &str) -> Value {
    let line = page
        .lines()
        .find_map(|l| l.strip_prefix("const message = "));
    serde_json::from_str(line.expect("a message").trim_end_matches(';')).unwrap()
}

async fn accounts(server: &Server, who: &Who) -> usize {
    let all = server.ok(who, "accounts", json!({})).await;
    all.as_array().unwrap().len()
}

/// Microsoft is asked about shared mailboxes only for one of them.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_may_be_for_a_shared_mailbox() {
    let server = Server::new();
    let who = server.people.join();
    let asks = async |body: &'static str| {
        let got = server.post(&who, "/api/connect/microsoft", body).await;
        assert_eq!(got.status(), StatusCode::OK, "{body}");
        let url: url::Url = json_of(got).await["url"].as_str().unwrap().parse().unwrap();
        let scope = url.query_pairs().find(|(k, _)| k == "scope").unwrap();
        scope.1.contains(".Shared")
    };
    assert!(!asks(r#"{"hint":"alex@example.com"}"#).await);
    assert!(!asks(r#"{"hint":"alex@example.com","mailbox":null}"#).await);
    let shared = r#"{"hint":"alex@example.com","mailbox":{"email":"info@example.com"}}"#;
    assert!(asks(shared).await);
    let wrong = r#"{"mailbox":{"name":"Info"}}"#;
    let refused = server.post(&who, "/api/connect/microsoft", wrong).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_added_where_it_was_asked_for_and_once() {
    let server = Server::new();
    let who = server.people.join();
    let begun = begin(&server, &who).await;
    let url: url::Url = begun["url"].as_str().unwrap().parse().unwrap();
    let asked = |name: &str| {
        let value = url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v);
        value.unwrap_or_default().into_owned()
    };
    assert_eq!(url.host_str(), Some("accounts.google.com"));
    assert_eq!(
        asked("redirect_uri"),
        format!("{PUBLIC_URL}/connect/callback")
    );
    assert_eq!(asked("login_hint"), "alex@example.com");
    let state = begun["state"].as_str().unwrap();
    assert_eq!(asked("state"), state);

    let mut device = server.listen(&who).await;
    device.expect("hello").await;
    let page = come_back(&server, Some(&who), &format!("state={state}&code=good")).await;
    assert_eq!(page.status(), StatusCode::OK);
    let headers = page.headers().clone();
    assert_eq!(headers["cross-origin-opener-policy"], "unsafe-none");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["referrer-policy"], "no-referrer");
    let page = text_of(page).await;
    let policy = headers["content-security-policy"].to_str().unwrap();
    let nonce = policy
        .split("'nonce-")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    assert!(page.contains(&format!("<script nonce=\"{nonce}\">")));
    let message = told(&page);
    assert_eq!(message["type"], "envelope-connect");
    assert_eq!(message["state"], state);
    assert_eq!(message["ok"]["email"], "alex@example.com");
    // The window learns of it by the events too.
    let event = loop {
        let event = device.next().await.unwrap();
        if event.name == "connect" {
            break event;
        }
    };
    assert_eq!(event.data["state"], state);
    assert_eq!(event.data["ok"], message["ok"]);
    assert_eq!(accounts(&server, &who).await, 1);

    // Again: the same is said, and nothing is done.
    let page = come_back(&server, Some(&who), &format!("state={state}&code=good")).await;
    assert_eq!(told(&text_of(page).await), message);
    assert_eq!(accounts(&server, &who).await, 1);
    assert_eq!(server.commands.begun.load(Ordering::SeqCst), 1);
}

/// Chrome on Android asks for the page, and gives it to Envelope's web app on
/// the home screen before it has an answer: that asks for it once more.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_may_come_twice_at_once() {
    let server = Server::new();
    let who = server.people.join();
    let app = server.people.sign_in(who.user, Via::App);
    for (answer, kind) in [("code=good", "ok"), ("error=access_denied", "err")] {
        let got = server
            .post(&app, "/api/connect/google", r#"{"phone":true}"#)
            .await;
        let begun = json_of(got).await;
        let query = format!("state={}&{answer}", begun["state"].as_str().unwrap());
        let (one, two) = tokio::join!(
            come_back(&server, Some(&who), &query),
            come_back(&server, Some(&who), &query),
        );
        let (one, two) = (text_of(one).await, text_of(two).await);
        assert!(told(&one)[kind].is_object(), "{one}");
        assert_eq!(told(&one), told(&two));
        // Whichever of them the person sees, it leads back to the phone.
        for page in [one, two] {
            assert!(
                page.contains("if (here || true) location.replace("),
                "{page}"
            );
        }
    }
    assert_eq!(server.commands.begun.load(Ordering::SeqCst), 1);
    assert_eq!(accounts(&server, &who).await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_elses_browser_gives_nothing_away() {
    let server = Server::new();
    let (mallory, victim) = (server.people.join(), server.people.join());
    let same = server.people.sign_in(mallory.user, Via::Browser);
    let app = server.people.sign_in(mallory.user, Via::App);
    let from_browser = begin(&server, &mallory).await;
    let from_app = begin(&server, &app).await;
    for begun in [&from_browser, &from_app] {
        let query = format!("state={}&code=good", begun["state"].as_str().unwrap());
        // The victim follows the address, signed in as themselves or not at all.
        let page = come_back(&server, Some(&victim), &query).await;
        assert_eq!(told(&text_of(page).await)["err"]["kind"], "invalid");
        let page = come_back(&server, None, &query).await;
        assert_eq!(page.status(), StatusCode::SEE_OTHER);
        let to = page.headers()["location"].to_str().unwrap();
        assert!(
            to.starts_with("/?next=%2Fconnect%2Fcallback%3Fstate%3D"),
            "{to}"
        );
        // An agent or an app of the same person's is no browser.
        let page = come_back(&server, Some(&app), &query).await;
        assert_eq!(told(&text_of(page).await)["err"]["kind"], "invalid");
    }
    assert_eq!(
        server.commands.begun.load(Ordering::SeqCst),
        0,
        "no code was used"
    );
    // Started in a browser it ends in that session only; for an app, which has
    // no browser, in any where the person is signed in.
    let query = |begun: &Value| format!("state={}&code=good", begun["state"].as_str().unwrap());
    let page = come_back(&server, Some(&same), &query(&from_browser)).await;
    assert_eq!(told(&text_of(page).await)["err"]["kind"], "invalid");
    let page = come_back(&server, Some(&same), &query(&from_app)).await;
    assert!(told(&text_of(page).await)["ok"].is_object());
    // And what came of it is theirs as well.
    let page = come_back(&server, Some(&victim), &query(&from_app)).await;
    assert_eq!(told(&text_of(page).await)["err"]["kind"], "invalid");
    assert_eq!(accounts(&server, &victim).await, 0);
    assert_eq!(accounts(&server, &mallory).await, 1);
}

/// A phone lets an app hear nothing while a page is in front of it: the page
/// goes back there, and the app asks what came of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_asks_how_it_ended() {
    let server = Server::new();
    let who = server.people.join();
    let app = server.people.sign_in(who.user, Via::App);
    let other = server.people.join();
    let begin = async |who: &Who| {
        let body = r#"{"phone":true}"#;
        let got = server.post(who, "/api/connect/google", body).await;
        json_of(got).await["state"].as_str().unwrap().to_owned()
    };
    let asked = async |who: &Who, state: &str| {
        let got = server.get(who, &format!("/api/connect/{state}")).await;
        (got.status().as_u16(), json_of(got).await)
    };
    const HOME: &str = "io.github.burakgon.envelope:/signed-in";

    let state = begin(&app).await;
    assert_eq!(
        asked(&app, &state).await,
        (200, json!({ "state": state, "back": false }))
    );
    let query = format!("state={state}&code=good");
    let page = text_of(come_back(&server, Some(&who), &query).await).await;
    let button = format!("<a class=\"button\" href=\"{HOME}\">");
    assert!(page.contains(&button), "{page}");
    assert!(
        page.contains("if (here || true) location.replace("),
        "{page}"
    );
    let (status, message) = asked(&app, &state).await;
    assert_eq!(status, 200);
    assert_eq!(message["ok"]["email"], "alex@example.com");
    // It says so as often as it is asked, and to nobody else.
    assert_eq!(asked(&app, &state).await.1, message);
    assert_eq!(asked(&other, &state).await.0, 404);
    assert_eq!(asked(&app, "google").await.0, 404);

    let state = begin(&app).await;
    let query = format!("state={state}&error=access_denied");
    let page = text_of(come_back(&server, Some(&who), &query).await).await;
    assert!(page.contains(HOME), "{page}");
    let (_, message) = asked(&app, &state).await;
    assert_eq!(message["err"]["kind"], "cancelled");

    // A browser stays where it is, whatever it says of itself.
    let state = begin(&who).await;
    let query = format!("state={state}&error=access_denied");
    let page = text_of(come_back(&server, Some(&who), &query).await).await;
    assert!(!page.contains(HOME), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_can_fail_in_many_ways_and_says_how() {
    let server = Server::new();
    let who = server.people.join();
    for (answer, kind) in [
        ("error=access_denied", "cancelled"),
        ("error=server_error&error_description=%3Cscript%3E", "auth"),
        ("code=wrong", "auth"),
        ("", "auth"),
    ] {
        let state = begin(&server, &who).await["state"].clone();
        let state = state.as_str().unwrap();
        let query = format!("state={state}&{answer}");
        let page = text_of(come_back(&server, Some(&who), &query).await).await;
        assert_eq!(told(&page)["err"]["kind"], kind, "{answer}");
        // What a provider says does not become part of the page.
        assert_eq!(page.matches("</script>").count(), 1, "{page}");
        assert!(!page.contains("<b>"));
    }
    for query in ["", "state=", "state=x&code=good", "code=good"] {
        let page = text_of(come_back(&server, Some(&who), query).await).await;
        assert_eq!(told(&page)["err"]["kind"], "invalid", "{query}");
    }
    for (path, body, status) in [
        ("/api/connect/example", "{}", 404),
        ("/api/connect/google", "", 400),
        ("/api/connect/google", "[]", 400),
    ] {
        let got = server.post(&who, path, body).await;
        assert_eq!(got.status(), status, "{path} {body}");
    }

    // Only the last ten are remembered: nobody fills the memory with them.
    let mut begun = Vec::new();
    for _ in 0..11 {
        begun.push(
            begin(&server, &who).await["state"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let query = |state: &str| format!("state={state}&error=access_denied");
    for (state, kind) in [(&begun[0], "invalid"), (&begun[1], "cancelled")] {
        let page = come_back(&server, Some(&who), &query(state)).await;
        assert_eq!(told(&text_of(page).await)["err"]["kind"], kind);
    }
}
