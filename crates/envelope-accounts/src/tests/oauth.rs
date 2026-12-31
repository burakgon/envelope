use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use axum::body::Body;
use envelope_cloud::{Directory, Error, Grant, Via, Who};
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_ORIGIN,
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE,
};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::task::JoinHandle;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::dsql::{on_dsql, rounds};
use super::{Answer, Browser, ORIGIN, World, pkce, query, world};
use crate::secret;

const AGENT: &str = "https://agent.example/client.json";
const BACK: &str = "https://agent.example/back";
const MINUTE: i64 = 60 * 1000;

/// An agent that describes itself on its site.
async fn publish(world: &World, id: &str, document: Value) {
    let at = id.strip_prefix("https://").unwrap();
    Mock::given(method("GET"))
        .and(path(format!("/{at}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(document))
        .mount(&world.outside)
        .await;
}

pub async fn publish_agent(world: &World) {
    let document = json!({
        "client_id": AGENT, "client_name": "Agent", "client_uri": "https://agent.example/about",
        "redirect_uris": [BACK, "http://localhost/cb"],
        "token_endpoint_auth_method": "none",
    });
    publish(world, AGENT, document).await;
}

fn encode(fields: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
}

/// The query of an authorization request, with some of it changed; an empty
/// value takes a parameter away.
fn asking(challenge: &str, with: &[(&str, &str)]) -> String {
    let mut fields = BTreeMap::from([
        ("client_id", AGENT),
        ("redirect_uri", BACK),
        ("response_type", "code"),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("resource", "https://envelope.example/mcp"),
        ("scope", "mail.read calendar.read"),
        ("state", "s t&a=te"),
    ]);
    fields.extend(with.iter().copied());
    let fields: Vec<_> = fields.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    encode(&fields)
}

/// The person says yes to these scopes.
async fn allow(browser: &Browser<'_>, query: &str, scopes: &[&str]) -> Answer {
    let decision = json!({
        "request": query, "allow": true, "scopes": scopes, "accounts": null,
    });
    browser.post("/api/oauth/decision", decision).await
}

#[track_caller]
fn decided(answer: Answer) -> (url::Url, BTreeMap<String, String>) {
    let to: url::Url = answer.ok()["redirect"].as_str().unwrap().parse().unwrap();
    let fields = query(&to);
    (to, fields)
}

/// What a client keeps.
#[derive(Clone, Debug)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

#[track_caller]
pub fn tokens(answer: Answer) -> Tokens {
    assert_eq!(answer.headers[CACHE_CONTROL], "no-store");
    let body = answer.ok();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    let get = |name: &str| body[name].as_str().unwrap().to_owned();
    Tokens {
        access: get("access_token"),
        refresh: get("refresh_token"),
    }
}

async fn exchange(world: &World, code: &str, verifier: &str, with: &[(&str, &str)]) -> Answer {
    let mut fields = BTreeMap::from([
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", AGENT),
        ("code_verifier", verifier),
        ("redirect_uri", BACK),
        ("resource", "https://envelope.example/mcp"),
    ]);
    fields.extend(with.iter().copied());
    let fields: Vec<_> = fields.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    world.form("/oauth/token", &fields).await
}

pub async fn refresh(world: &World, token: &str) -> Answer {
    let fields = [
        ("grant_type", "refresh_token"),
        ("refresh_token", token),
        ("client_id", AGENT),
    ];
    world.form("/oauth/token", &fields).await
}

/// An agent that this person has let in.
pub async fn let_in(browser: &Browser<'_>) -> Tokens {
    let (verifier, challenge) = pkce();
    let (_, answer) = decided(allow(browser, &asking(&challenge, &[]), &["mail.read"]).await);
    tokens(exchange(browser.world, &answer["code"], &verifier, &[]).await)
}

/// Our desktop app on the computer of this person.
pub async fn app(browser: &Browser<'_>) -> Tokens {
    let (verifier, challenge) = pkce();
    let back = "http://127.0.0.1:40123/signed-in";
    let of_app = [("client_id", "envelope-desktop"), ("redirect_uri", back)];
    let query = asking(&challenge, &[&of_app[..], &[("scope", "app")]].concat());
    let (_, answer) = decided(allow(browser, &query, &[]).await);
    tokens(exchange(browser.world, &answer["code"], &verifier, &of_app).await)
}

fn agent(who: &Who) -> &Grant {
    match &who.via {
        Via::Agent(grant) => grant,
        other => panic!("{other:?}"),
    }
}

fn no_grant() -> (u16, String) {
    (400, "invalid_grant".into())
}

/// As if this many minutes had passed for the tokens.
async fn later(world: &World, minutes: i64) {
    let ago = minutes * MINUTE;
    world
        .sql(&format!(
            "UPDATE tokens SET created_at = created_at - {ago}, expires_at = expires_at - {ago}, \
             replaced_at = replaced_at - {ago}"
        ))
        .await;
    world.accounts.known.forget_recent().await;
}

#[tokio::test]
async fn an_agent_finds_out_where_to_ask() {
    let world = world!();
    let get = async |path: &str| {
        let request = Request::get(path).header("origin", "https://claude.ai");
        world.send(request.body(Body::empty()).unwrap()).await
    };
    let read = json!(["mail.read", "calendar.read", "contacts.read", "tasks.read"]);
    for at in ["", "/mcp"] {
        let answer = get(&format!("/.well-known/oauth-protected-resource{at}")).await;
        assert_eq!(answer.headers[CONTENT_TYPE], "application/json");
        assert_eq!(answer.headers[ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert!(
            answer
                .headers
                .get(ACCESS_CONTROL_ALLOW_CREDENTIALS)
                .is_none()
        );
        let resource = answer.ok();
        assert_eq!(resource["resource"], "https://envelope.example/mcp");
        assert_eq!(
            resource["authorization_servers"],
            json!(["https://envelope.example"])
        );
        assert_eq!(resource["scopes_supported"], read);
    }
    let server = get("/.well-known/oauth-authorization-server").await.ok();
    for (name, value) in [
        ("issuer", json!(ORIGIN)),
        (
            "authorization_endpoint",
            json!("https://envelope.example/oauth/authorize"),
        ),
        (
            "token_endpoint",
            json!("https://envelope.example/oauth/token"),
        ),
        (
            "registration_endpoint",
            json!("https://envelope.example/oauth/register"),
        ),
        (
            "revocation_endpoint",
            json!("https://envelope.example/oauth/revoke"),
        ),
        (
            "scopes_supported",
            json!([
                "mail.read",
                "calendar.read",
                "contacts.read",
                "tasks.read",
                "offline_access"
            ]),
        ),
        ("code_challenge_methods_supported", json!(["S256"])),
        ("client_id_metadata_document_supported", json!(true)),
        ("token_endpoint_auth_methods_supported", json!(["none"])),
        (
            "authorization_response_iss_parameter_supported",
            json!(true),
        ),
        (
            "grant_types_supported",
            json!(["authorization_code", "refresh_token"]),
        ),
    ] {
        assert_eq!(server[name], value, "{name}");
    }
    let openid = get("/.well-known/openid-configuration").await;
    assert_eq!(openid.status, StatusCode::NOT_FOUND);

    // Scripts of other sites may ask, without anybody's cookies.
    for path in ["/oauth/token", "/oauth/register", "/oauth/revoke"] {
        let request = Request::options(path)
            .header("origin", "https://claude.ai")
            .header("access-control-request-method", "POST")
            .header(
                "access-control-request-headers",
                "content-type,mcp-protocol-version",
            );
        let answer = world.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert_eq!(answer.headers[ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert!(answer.headers.contains_key(ACCESS_CONTROL_ALLOW_HEADERS));
        assert!(
            answer
                .headers
                .get(ACCESS_CONTROL_ALLOW_CREDENTIALS)
                .is_none()
        );
    }
    // Not the ones with a cookie.
    let request = Request::get("/api/session").header("origin", "https://claude.ai");
    let answer = world.send(request.body(Body::empty()).unwrap()).await;
    assert!(answer.headers.get(ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
}

#[tokio::test]
async fn an_agent_gets_what_the_person_allows_and_no_more() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let (verifier, challenge) = pkce();
    let query = asking(&challenge, &[("scope", "mail.read mail.send app profile")]);
    world.accounts.authorize(&query).await.unwrap();

    // The page shows who asks, and where the answer goes.
    let request = format!("/api/oauth/request?{query}");
    let every = json!([
        "mail.read",
        "mail.modify",
        "mail.draft",
        "mail.send",
        "calendar.read",
        "calendar.write",
        "contacts.read",
        "contacts.write",
        "tasks.read",
        "tasks.write",
    ]);
    let mut expected = json!({
        "client": {
            "name": "Agent", "uri": "https://agent.example/about", "host": "agent.example",
            "firstParty": false,
        },
        "redirect": {"kind": "web", "host": "agent.example"},
        "scopes": ["mail.read", "mail.send"],
        "offered": every,
        "user": null,
        "before": null,
    });
    assert_eq!(world.browser().get(&request).await.ok(), expected);
    expected["user"] = ada.get("/api/session").await.ok()["user"].clone();
    assert_eq!(ada.get(&request).await.ok(), expected);

    // Nobody decides but the person, in a browser, on our page.
    let decision = json!({
        "request": query, "allow": true, "scopes": ["mail.read", "calendar.read"],
        "accounts": [2],
    });
    let path = "/api/oauth/decision";
    let nobody = world.browser().post(path, decision.clone()).await;
    assert_eq!(nobody.error(), (401, "signedOut".into()));
    let elsewhere = [("sec-fetch-site", "cross-site")];
    let forged = ada
        .request(Method::POST, path, &elsewhere, Some(decision.clone()))
        .await;
    assert_eq!(forged.error(), (403, "forbidden".into()));
    for scopes in [
        json!([]),
        json!(["app"]),
        json!(["mail.read", "app"]),
        json!(["x"]),
    ] {
        let mut more = decision.clone();
        more["scopes"] = scopes;
        assert_eq!(ada.post(path, more).await.error(), (400, "invalid".into()));
    }

    let (to, answer) = decided(ada.post(path, decision.clone()).await);
    assert_eq!(to.host_str(), Some("agent.example"));
    assert_eq!(to.path(), "/back");
    assert_eq!(answer["state"], "s t&a=te");
    assert_eq!(answer["iss"], ORIGIN);
    assert_eq!(answer.len(), 3);
    let given = exchange(&world, &answer["code"], &verifier, &[]).await;
    let said: Value = serde_json::from_slice(&given.body).unwrap();
    assert_eq!(said["scope"], "mail.read calendar.read");
    let tokens = tokens(given);
    let who = world.who(&tokens.access).await.unwrap();
    assert_eq!(who.user, ada.id().await);
    let grant = agent(&who);
    assert_eq!(grant.name, "Agent");
    assert_eq!(grant.scopes.to_string(), "mail.read calendar.read");
    assert_eq!(grant.accounts, Some(vec![2]));
    assert!(!grant.by_hand);
    let listed = &ada.get("/api/agents").await.ok()[0];
    assert_eq!(listed["id"], json!(grant.id));
    assert_eq!(listed["kind"], "oauth");
    assert_eq!(listed["uri"], "https://agent.example/about");
    assert!(listed["expiresAt"].is_null());
    // The refresh token opens nothing itself, and neither is in the database.
    assert!(world.who(&tokens.refresh).await.is_none());
    for token in [&tokens.access, &tokens.refresh, &answer["code"]] {
        assert_eq!(
            world
                .count(&format!("tokens WHERE token = '{token}'"))
                .await,
            0
        );
        assert_eq!(
            world.count(&format!("codes WHERE code = '{token}'")).await,
            0
        );
    }

    // Revoked, at once, with all of its tokens.
    ada.delete(&format!("/api/agents/{}", grant.id)).await.ok();
    assert!(world.who(&tokens.access).await.is_none());
    assert_eq!(refresh(&world, &tokens.refresh).await.error(), no_grant());
    assert_eq!(world.count("tokens").await, 0);

    // No, which is an answer too.
    let mut no = decision;
    no["allow"] = false.into();
    let (to, answer) = decided(ada.post(path, no).await);
    assert_eq!(to.host_str(), Some("agent.example"));
    assert_eq!(answer["error"], "access_denied");
    assert_eq!(answer["state"], "s t&a=te");
    assert_eq!(answer["iss"], ORIGIN);
    assert!(!answer.contains_key("code"));
}

#[tokio::test]
async fn a_client_that_comes_back_is_held_to_what_it_had() {
    let world = world!();
    publish_agent(&world).await;
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let ask = async |browser: &Browser<'_>, client: &str| {
        let query = asking(&pkce().1, &[("client_id", client)]);
        let asked = browser.get(&format!("/api/oauth/request?{query}")).await;
        asked.ok()["before"].clone()
    };
    let allow = async |scopes: Value, accounts: Value| {
        let (verifier, challenge) = pkce();
        let decision = json!({
            "request": asking(&challenge, &[]), "allow": true, "scopes": scopes,
            "accounts": accounts,
        });
        let (_, answer) = decided(ada.post("/api/oauth/decision", decision).await);
        exchange(&world, &answer["code"], &verifier, &[]).await.ok();
        // The next one is newer.
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(ask(&ada, AGENT).await, Value::Null);
    allow(json!(["mail.read"]), json!([2])).await;
    let first = json!({"scopes": ["mail.read"], "accounts": [2]});
    assert_eq!(ask(&ada, AGENT).await, first);
    allow(json!(["mail.read", "mail.draft"]), Value::Null).await;
    let second = json!({"scopes": ["mail.read", "mail.draft"], "accounts": null});
    assert_eq!(ask(&ada, AGENT).await, second);
    // Nobody else hears of it, no other client has it,
    assert_eq!(ask(&world.browser(), AGENT).await, Value::Null);
    assert_eq!(ask(&ben, AGENT).await, Value::Null);
    let other = "https://other.example/client.json";
    let document = json!({
        "client_id": other, "client_name": "Agent", "redirect_uris": [BACK],
    });
    publish(&world, other, document).await;
    assert_eq!(ask(&ada, other).await, Value::Null);
    // and what is revoked or has ended does not count.
    let newest = ada.get("/api/agents").await.ok()[0]["id"].clone();
    let newest = newest.as_str().unwrap();
    ada.delete(&format!("/api/agents/{newest}")).await.ok();
    assert_eq!(ask(&ada, AGENT).await, first);
    world.sql("UPDATE grants SET expires_at = 1000").await;
    assert_eq!(ask(&ada, AGENT).await, Value::Null);
}

#[tokio::test]
async fn a_request_that_could_send_the_answer_astray_is_shown_and_goes_nowhere() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let (_, challenge) = pkce();
    let twice = |field: &str, value: &str| {
        format!("{}&{}", asking(&challenge, &[]), encode(&[(field, value)]))
    };
    for query in [
        asking(&challenge, &[("client_id", "")]),
        asking(
            &challenge,
            &[("client_id", "https://unknown.example/client")],
        ),
        asking(&challenge, &[("client_id", "some-client")]),
        asking(
            &challenge,
            &[("client_id", "http://agent.example/client.json")],
        ),
        asking(&challenge, &[("redirect_uri", "")]),
        asking(&challenge, &[("redirect_uri", "https://evil.example/back")]),
        asking(
            &challenge,
            &[("redirect_uri", "https://agent.example/back?x=1")],
        ),
        asking(
            &challenge,
            &[("redirect_uri", "https://agent.example/other")],
        ),
        asking(&challenge, &[("redirect_uri", "http://127.0.0.1/cb")]),
        asking(&challenge, &[("redirect_uri", "javascript:alert(1)")]),
        twice("redirect_uri", "https://evil.example/back"),
        twice("client_id", "https://evil.example/client"),
        String::new(),
    ] {
        let page = world.accounts.authorize(&query).await.unwrap_err();
        assert_eq!(page.status(), StatusCode::BAD_REQUEST, "{query}");
        assert!(page.headers().get(http::header::LOCATION).is_none());
        assert_eq!(page.headers()[CONTENT_TYPE], "text/html; charset=utf-8");
        let asked = ada.get(&format!("/api/oauth/request?{query}")).await;
        assert_eq!(asked.error(), (400, "invalid".into()), "{query}");
        let allowed = allow(&ada, &query, &["mail.read"]).await;
        assert_eq!(allowed.error(), (400, "invalid".into()), "{query}");
    }
    assert_eq!(world.count("codes").await, 0);
}

#[tokio::test]
async fn other_mistakes_go_back_to_the_client() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let (_, challenge) = pkce();
    let good = asking(&challenge, &[]);
    for (query, error) in [
        (
            asking(&challenge, &[("response_type", "token")]),
            "unsupported_response_type",
        ),
        (
            asking(&challenge, &[("response_type", "")]),
            "unsupported_response_type",
        ),
        (asking("", &[]), "invalid_request"),
        (asking("short", &[]), "invalid_request"),
        (
            asking(&challenge, &[("code_challenge_method", "plain")]),
            "invalid_request",
        ),
        (
            asking(&challenge, &[("code_challenge_method", "")]),
            "invalid_request",
        ),
        (
            asking(&challenge, &[("resource", "https://evil.example/mcp")]),
            "invalid_target",
        ),
        (
            format!("{good}&resource=https%3A%2F%2Fevil.example"),
            "invalid_target",
        ),
        (format!("{good}&scope=mail.send"), "invalid_request"),
        (
            format!("{good}&Call+0800+1=1&Call+0800+1=1"),
            "invalid_request",
        ),
    ] {
        // To a program on the person's computer at once,
        let local = query.replace(
            &encode(&[("", BACK)])[1..],
            "http%3A%2F%2Flocalhost%3A7%2Fcb",
        );
        let response = world.accounts.authorize(&local).await.unwrap_err();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{local}");
        let to = response.headers()[http::header::LOCATION].to_str().unwrap();
        let to: url::Url = to.parse().unwrap();
        assert_eq!((to.host_str(), to.port()), (Some("localhost"), Some(7)));
        let answer = super::query(&to);
        assert_eq!(answer["error"], error, "{query}");
        assert_eq!(answer["state"], "s t&a=te");
        assert_eq!(answer["iss"], ORIGIN);
        // to another site only when the person goes there: a link to us must
        // not end on somebody's copy of our own sign-in page.
        let response = world.accounts.authorize(&query).await.unwrap_err();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{query}");
        assert!(response.headers().get(http::header::LOCATION).is_none());
        let page = axum::body::to_bytes(response.into_body(), 1 << 16).await;
        let page = String::from_utf8(page.unwrap().to_vec()).unwrap();
        assert!(page.contains("Go to agent.example</a>"), "{page}");
        assert!(!page.contains("0800"), "nobody else speaks here: {page}");
        let link = page.split_once("href=\"").unwrap().1;
        let link = link.split_once('"').unwrap().0.replace("&amp;", "&");
        let answer = super::query(&link.parse().unwrap());
        assert_eq!(answer["error"], error, "{query}");
        assert_eq!(answer["state"], "s t&a=te");
        // The page cannot be made to say yes to it either.
        let (_, answer) = decided(allow(&ada, &query, &["mail.read"]).await);
        assert_eq!(answer["error"], error);
        assert!(!answer.contains_key("code"));
    }
    // What was not asked for properly is reading only.
    for scope in ["", "app", "openid profile"] {
        let query = asking(&challenge, &[("scope", scope), ("resource", "")]);
        world.accounts.authorize(&query).await.unwrap();
        let asked = ada.get(&format!("/api/oauth/request?{query}")).await.ok();
        assert_eq!(
            asked["scopes"],
            json!(["mail.read", "calendar.read", "contacts.read", "tasks.read"])
        );
    }
}

#[tokio::test]
async fn a_code_works_once_for_who_asked_for_it() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let code = async || {
        let (verifier, challenge) = pkce();
        let query = asking(&challenge, &[]);
        let (_, answer) = decided(allow(&ada, &query, &["mail.read"]).await);
        (answer["code"].clone(), verifier)
    };
    let (other, _) = pkce();
    for (with, error) in [
        (
            [("client_id", "https://evil.example/client")],
            "invalid_grant",
        ),
        ([("client_id", "envelope-desktop")], "invalid_grant"),
        ([("code_verifier", other.as_str())], "invalid_grant"),
        (
            [("redirect_uri", "https://evil.example/back")],
            "invalid_grant",
        ),
    ] {
        let (code, verifier) = code().await;
        let answer = exchange(&world, &code, &verifier, &with).await;
        assert_eq!(answer.error(), (400, error.into()), "{with:?}");
        // Whoever that was has the code, so it is spent for everybody.
        let answer = exchange(&world, &code, &verifier, &[]).await;
        assert_eq!(answer.error(), no_grant(), "{with:?}");
    }
    let (late, verifier) = code().await;
    world
        .sql("UPDATE codes SET expires_at = expires_at - 61000")
        .await;
    assert_eq!(
        exchange(&world, &late, &verifier, &[]).await.error(),
        no_grant()
    );
    for (with, error) in [
        ([("resource", "https://evil.example/mcp")], "invalid_target"),
        ([("client_id", "")], "invalid_request"),
        ([("code_verifier", "")], "invalid_request"),
        ([("grant_type", "")], "invalid_request"),
        ([("grant_type", "password")], "unsupported_grant_type"),
    ] {
        let (code, verifier) = code().await;
        let answer = exchange(&world, &code, &verifier, &with).await;
        assert_eq!(answer.error(), (400, error.into()), "{with:?}");
    }
    assert_eq!(world.count("grants").await, 0);

    // It came twice: somebody else has it, and may have been first.
    let (code_, verifier) = code().await;
    let given = tokens(exchange(&world, &code_, &verifier, &[("redirect_uri", "")]).await);
    assert!(world.who(&given.access).await.is_some());
    let again = exchange(&world, &code_, &verifier, &[]).await;
    assert_eq!(again.error(), no_grant());
    assert!(world.who(&given.access).await.is_none());
    assert_eq!(refresh(&world, &given.refresh).await.error(), no_grant());

    // And at the same moment: one gets tokens, which then end.
    for _ in 0..rounds(10) {
        let (code, verifier) = code().await;
        let (a, b) = tokio::join!(
            exchange(&world, &code, &verifier, &[]),
            exchange(&world, &code, &verifier, &[])
        );
        let good: Vec<Answer> = [a, b]
            .into_iter()
            .filter(|x| x.status.is_success())
            .collect();
        assert!(good.len() <= 1);
        for given in good {
            assert!(world.who(&tokens(given).access).await.is_none());
        }
        assert_eq!(world.count("grants").await, 0);
    }
}

#[tokio::test]
async fn a_lost_answer_costs_nothing_however_late() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let first = let_in(&ada).await;
    let lost = tokens(refresh(&world, &first.refresh).await);
    // The lid closed on it, and opens hours later.
    later(&world, 600).await;
    let second = tokens(refresh(&world, &first.refresh).await);
    // Only the newest that nobody used is alive.
    assert!(world.who(&lost.access).await.is_none());
    assert_eq!(refresh(&world, &lost.refresh).await.error(), no_grant());
    assert_eq!(
        ada.get("/api/agents").await.ok().as_array().unwrap().len(),
        1
    );
    assert!(world.who(&second.access).await.is_some());
    // That was used, so the client has it, and the one before is replaced:
    // some processes share it for a minute,
    let third = tokens(refresh(&world, &first.refresh).await);
    assert!(world.who(&third.access).await.is_some());
    assert!(world.who(&second.access).await.is_some());
    later(&world, 2).await;
    // and after that it is somebody else's.
    assert_eq!(refresh(&world, &first.refresh).await.error(), no_grant());
    for token in [&second.access, &third.access] {
        assert!(world.who(token).await.is_none());
    }
    assert_eq!(refresh(&world, &second.refresh).await.error(), no_grant());
    assert_eq!(ada.get("/api/agents").await.ok(), json!([]));
    assert_eq!(world.count("tokens").await, 0);
}

#[tokio::test]
async fn using_the_next_refresh_token_replaces_the_one_before() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let first = let_in(&ada).await;
    let second = tokens(refresh(&world, &first.refresh).await);
    // Hours later, without the access token ever having been used.
    later(&world, 300).await;
    let third = tokens(refresh(&world, &second.refresh).await);
    assert_eq!(world.count("tokens WHERE replaced_at IS NOT NULL").await, 1);
    assert!(world.who(&third.access).await.is_some());
    later(&world, 2).await;
    assert_eq!(refresh(&world, &first.refresh).await.error(), no_grant());
    assert!(world.who(&third.access).await.is_none());

    // Three months without a use, and it has ended by itself.
    let agent = let_in(&ada).await;
    later(&world, 91 * 24 * 60).await;
    assert_eq!(refresh(&world, &agent.refresh).await.error(), no_grant());
}

#[tokio::test]
async fn a_refresh_token_is_good_for_its_own_client() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let given = let_in(&ada).await;
    let ask = async |with: &[(&str, &str)]| {
        let mut fields = BTreeMap::from([
            ("grant_type", "refresh_token"),
            ("refresh_token", given.refresh.as_str()),
            ("client_id", AGENT),
        ]);
        fields.extend(with.iter().copied());
        let fields: Vec<_> = fields.into_iter().collect();
        world.form("/oauth/token", &fields).await
    };
    let other = ask(&[("client_id", "https://evil.example/client")]).await;
    assert_eq!(other.error(), no_grant());
    let other = ask(&[("resource", "https://evil.example/mcp")]).await;
    assert_eq!(other.error(), (400, "invalid_target".into()));
    let access = ask(&[("refresh_token", given.access.as_str())]).await;
    assert_eq!(access.error(), no_grant());
    // More scopes than were given are not to be had this way.
    let more = ask(&[("scope", "mail.read mail.send")]).await;
    assert_eq!(more.ok()["scope"], "mail.read");

    // For a secret there is no use here.
    let request = Request::post("/oauth/token")
        .header("authorization", "Basic eDp5")
        .body(Body::from("grant_type=refresh_token"))
        .unwrap();
    assert_eq!(
        world.send(request).await.error(),
        (401, "invalid_client".into())
    );

    // Tokens for something else than our mailbox are not for us.
    let token = tokens(ask(&[]).await).access;
    world
        .sql("UPDATE grants SET resource = 'https://other.example/mcp'")
        .await;
    assert!(world.who(&token).await.is_none());
}

#[tokio::test]
async fn processes_that_refresh_at_once_all_go_on() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    for _ in 0..rounds(10) {
        let first = let_in(&ada).await;
        later(&world, 60).await;
        let (a, b, c) = tokio::join!(
            refresh(&world, &first.refresh),
            refresh(&world, &first.refresh),
            refresh(&world, &first.refresh)
        );
        let all = [a, b, c].map(tokens);
        for given in &all {
            assert!(world.who(&given.access).await.is_some());
        }
        later(&world, 60).await;
        for given in &all {
            let next = tokens(refresh(&world, &given.refresh).await);
            assert!(world.who(&next.access).await.is_some());
        }
    }
    // Not without end.
    let first = let_in(&ada).await;
    for _ in 0..50 {
        tokens(refresh(&world, &first.refresh).await);
    }
    let answer = refresh(&world, &first.refresh).await;
    assert_eq!(answer.error(), (429, "temporarily_unavailable".into()));
}

#[tokio::test]
async fn the_first_use_and_a_repeated_refresh_can_meet() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let (mut used, mut dropped) = (0, 0);
    // How long a statement takes, about.
    let step = if on_dsql() { 40_000 } else { 40 };
    for round in 0..rounds(50) {
        let first = let_in(&ada).await;
        let second = tokens(refresh(&world, &first.refresh).await);
        // Old enough for the pair to be dropped when nobody used it.
        later(&world, 30).await;
        let wait = async |micros: u64, what: bool| {
            if what {
                tokio::time::sleep(std::time::Duration::from_micros(micros)).await;
            }
        };
        let (who, third) = tokio::join!(
            async {
                wait(round * step, round % 2 == 0).await;
                world.who(&second.access).await
            },
            async {
                wait(round * step, round % 2 == 1).await;
                refresh(&world, &first.refresh).await
            }
        );
        let third = tokens(third);
        world.accounts.known.forget_recent().await;
        if who.is_some() {
            // Whoever was let in with it goes on with it.
            used += 1;
            assert!(world.who(&second.access).await.is_some());
            tokens(refresh(&world, &second.refresh).await);
        } else {
            dropped += 1;
            assert!(world.who(&second.access).await.is_none());
            assert_eq!(refresh(&world, &second.refresh).await.error(), no_grant());
        }
        assert!(world.who(&third.access).await.is_some());
        tokens(refresh(&world, &third.refresh).await);
    }
    eprintln!("first use before the refresh: {used}, after it: {dropped}");
    assert!(used > 0 && dropped > 0, "{used} {dropped}: they never met");
}

#[tokio::test]
async fn a_first_use_that_cannot_be_written_is_a_use_all_the_same() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let first = let_in(&ada).await;
    let second = tokens(refresh(&world, &first.refresh).await);
    // To our own PostgreSQL we are its superuser, whom nothing is forbidden.
    let (stop, go_on) = if on_dsql() {
        (
            "REVOKE UPDATE ON tokens FROM admin",
            "GRANT UPDATE ON tokens TO admin",
        )
    } else {
        (
            "ALTER TABLE tokens ADD CONSTRAINT stop CHECK (replaced_at IS NULL) NOT VALID",
            "ALTER TABLE tokens DROP CONSTRAINT stop",
        )
    };
    world.sql(stop).await;
    assert!(world.who(&second.access).await.is_some());
    world.sql(go_on).await;
    assert_eq!(world.count("tokens WHERE replaced_at IS NOT NULL").await, 0);
    // The next lookup tries again.
    world.accounts.known.forget_recent().await;
    assert!(world.who(&second.access).await.is_some());
    assert_eq!(world.count("tokens WHERE replaced_at IS NOT NULL").await, 1);
}

#[tokio::test]
async fn the_desktop_app_signs_in_as_the_person() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let desktop = "envelope-desktop";
    let back = "http://127.0.0.1:40123/signed-in";
    let sign_in = async |with: &[(&str, &str)], user_agent: &str| {
        let (verifier, challenge) = pkce();
        let of_app = [
            ("client_id", desktop),
            ("redirect_uri", back),
            ("scope", "app"),
        ];
        let query = asking(&challenge, &of_app);
        // Whatever the page sends along.
        let (to, answer) = decided(allow(&ada, &query, &[]).await);
        assert_eq!(to.port(), Some(40123));
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", answer["code"].as_str()),
            ("client_id", desktop),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", back),
        ];
        fields.extend(with);
        world.form_as("/oauth/token", &fields, user_agent).await
    };
    let given = sign_in(
        &[("device_name", " Ada\u{202e}'s\n ThinkPad ")],
        "Envelope/0.7",
    )
    .await;
    let app = tokens(given);
    let who = world.who(&app.access).await.unwrap();
    assert!(who.is_person() && matches!(who.via, Via::App(_)));
    let newest = async || {
        let devices = ada.get("/api/devices").await.ok();
        let devices = devices.as_array().unwrap().clone();
        let app = devices.into_iter().filter(|d| d["kind"] == "app");
        app.max_by_key(|d| d["createdAt"].as_i64()).unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(newest().await, "Envelope on Ada's ThinkPad");
    sign_in(&[], "Envelope/0.7 (Windows NT 11.0)").await.ok();
    assert_eq!(newest().await, "Envelope on Windows");
    sign_in(&[("device_name", " ")], "Envelope/0.7").await.ok();
    assert_eq!(newest().await, "Envelope");
    sign_in(&[("device_name", &"n".repeat(100))], "Envelope/0.7")
        .await
        .ok();
    assert_eq!(newest().await, format!("Envelope on {}", "n".repeat(64)));
    assert_eq!(
        ada.get("/api/agents").await.ok(),
        json!([]),
        "it is no agent"
    );

    // It is the person for every route but the consent page.
    let bearer = format!("Bearer {}", app.access);
    let headers = [("authorization", bearer.as_str())];
    let browser = world.browser();
    let session = browser
        .request(Method::GET, "/api/session", &headers, None)
        .await
        .ok();
    assert_eq!(session["user"]["name"], "Ada");
    assert_eq!(session["device"], json!(who.id()));
    let (_, challenge) = pkce();
    let decision =
        json!({"request": asking(&challenge, &[]), "allow": true, "scopes": ["mail.read"]});
    let decided = browser
        .request(
            Method::POST,
            "/api/oauth/decision",
            &headers,
            Some(decision),
        )
        .await;
    assert_eq!(decided.error(), (403, "signInAgain".into()));

    // Another client gets neither its scope nor its name, and it goes to this
    // computer only.
    let given = let_in(&ada).await;
    assert!(!world.who(&given.access).await.unwrap().is_person());
    let (verifier, challenge) = pkce();
    let query = asking(&challenge, &[("scope", "app")]);
    let (_, answer) = super::oauth::decided(allow(&ada, &query, &["mail.read"]).await);
    let named = [("device_name", "Ada's ThinkPad")];
    let named = tokens(exchange(&world, &answer["code"], &verifier, &named).await);
    assert_eq!(
        agent(&world.who(&named.access).await.unwrap()).name,
        "Agent"
    );
    for elsewhere in [
        "https://evil.example/",
        "http://192.0.2.1:40123/",
        "envelope://x",
    ] {
        let query = asking(
            &challenge,
            &[("client_id", desktop), ("redirect_uri", elsewhere)],
        );
        assert!(world.accounts.authorize(&query).await.is_err());
        assert_eq!(
            allow(&ada, &query, &[]).await.error(),
            (400, "invalid".into())
        );
    }

    // Signing out ends it.
    browser
        .request(Method::POST, "/api/session/sign-out", &headers, None)
        .await
        .ok();
    assert!(world.who(&app.access).await.is_none());
    assert_eq!(
        world
            .count(&format!("grants WHERE id = '{}'", who.id()))
            .await,
        0
    );
}

/// As the desktop app, but for where the browser comes back to.
#[tokio::test]
async fn the_phone_app_signs_in_as_the_person() {
    let world = world!();
    let ada = world.person("Ada").await;
    let (phone, back) = ("envelope-phone", "io.github.burakgon.envelope:/signed-in");
    let of_app = [
        ("client_id", phone),
        ("redirect_uri", back),
        ("scope", "app"),
    ];
    let (verifier, challenge) = pkce();
    let query = asking(&challenge, &of_app);
    let asked = ada.get(&format!("/api/oauth/request?{query}")).await.ok();
    assert_eq!(asked["client"]["firstParty"], true);
    assert_eq!(
        asked["redirect"],
        json!({"kind": "app", "host": "io.github.burakgon.envelope"})
    );
    let (to, answer) = decided(allow(&ada, &query, &[]).await);
    // The app waits for an address that begins just so.
    assert!(to.as_str().starts_with(&format!("{back}?")), "{to}");
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", answer["code"].as_str()),
        ("client_id", phone),
        ("code_verifier", verifier.as_str()),
        ("redirect_uri", back),
        ("device_name", "Ada's Fold"),
    ];
    let given = world.form_as("/oauth/token", &fields, "Envelope/0.14");
    let app = tokens(given.await);
    let who = world.who(&app.access).await.unwrap();
    assert!(who.is_person() && matches!(who.via, Via::App(_)));
    let devices = ada.get("/api/devices").await.ok();
    let named = |d: &Value| d["kind"] == "app" && d["name"] == "Envelope on Ada's Fold";
    assert!(devices.as_array().unwrap().iter().any(named), "{devices}");

    // Neither a computer's way back nor another app's.
    for elsewhere in ["http://127.0.0.1:40123/signed-in", "cursor://signed-in"] {
        let query = asking(
            &challenge,
            &[("client_id", phone), ("redirect_uri", elsewhere)],
        );
        assert!(world.accounts.authorize(&query).await.is_err());
        let refused = allow(&ada, &query, &[]).await.error();
        assert_eq!(refused, (400, "invalid".into()));
    }
}

#[tokio::test]
async fn a_client_can_register_itself() {
    let world = world!();
    let ada = world.person("Ada").await;
    let register = async |body: Value| {
        let request = Request::post("/oauth/register")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()));
        world.send(request.unwrap()).await
    };
    let answer = register(json!({
        "client_name": "Curs\u{202e}or", "redirect_uris": ["cursor://oauth/callback"],
        "token_endpoint_auth_method": "client_secret_basic", "application_type": "native",
        "client_uri": "javascript:alert(1)", "scope": "app",
    }))
    .await;
    assert_eq!(answer.status, StatusCode::CREATED);
    let client = answer.ok();
    let id = client["client_id"].as_str().unwrap();
    assert_eq!(
        client,
        json!({
            "client_id": id, "client_id_issued_at": client["client_id_issued_at"],
            "client_name": "Cursor", "redirect_uris": ["cursor://oauth/callback"],
            "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
            "token_endpoint_auth_method": "none", "application_type": "native",
        })
    );
    let (verifier, challenge) = pkce();
    let here = [
        ("client_id", id),
        ("redirect_uri", "cursor://oauth/callback"),
    ];
    let query = asking(&challenge, &here);
    let asked = ada.get(&format!("/api/oauth/request?{query}")).await.ok();
    assert_eq!(asked["redirect"], json!({"kind": "app", "host": "cursor"}));
    // Its name is its own word.
    assert_eq!(
        asked["client"],
        json!({"name": "Cursor", "uri": null, "host": null, "firstParty": false})
    );
    let (to, answer) = decided(allow(&ada, &query, &["mail.read"]).await);
    assert_eq!(to.scheme(), "cursor");
    let given = tokens(exchange(&world, &answer["code"], &verifier, &here).await);
    assert!(world.who(&given.access).await.is_some());

    // Without a kind it is not said to be a website, and without a name it is
    // called by where it is.
    let bare = register(json!({"redirect_uris": ["http://127.0.0.1:1/cb"]}))
        .await
        .ok();
    assert!(bare.get("application_type").is_none());
    assert_eq!(bare["client_name"], "127.0.0.1");
    for (bad, error) in [
        (json!({}), "invalid_redirect_uri"),
        (json!({"redirect_uris": []}), "invalid_redirect_uri"),
        (
            json!({"redirect_uris": ["http://app.example/"]}),
            "invalid_redirect_uri",
        ),
        (
            json!({"redirect_uris": ["javascript:alert(1)"]}),
            "invalid_redirect_uri",
        ),
        (
            json!({"redirect_uris": ["https://a.example/#x"]}),
            "invalid_redirect_uri",
        ),
        (
            json!({"redirect_uris": "https://a.example/"}),
            "invalid_client_metadata",
        ),
        (json!("x"), "invalid_client_metadata"),
    ] {
        assert_eq!(
            register(bad.clone()).await.error(),
            (400, error.into()),
            "{bad}"
        );
    }
    // Nobody fills the database with them.
    let mut last = StatusCode::CREATED;
    for _ in 0..30 {
        last = register(json!({"redirect_uris": ["https://a.example/"]}))
            .await
            .status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    // Those that nobody let in go after a day.
    world.sql("UPDATE clients SET created_at = 1000").await;
    world.accounts.store.sweep(true).await;
    assert_eq!(world.count("clients").await, 1);
    assert!(world.accounts.authorize(&query).await.is_ok());
}

#[tokio::test]
async fn a_description_of_a_client_is_fetched_with_care() {
    let world = world!();
    publish_agent(&world).await;
    let (_, challenge) = pkce();
    let good = |id: &str| json!({"client_id": id, "client_name": "A", "redirect_uris": [BACK]});
    let ask = async |id: &str| {
        let query = asking(&challenge, &[("client_id", id)]);
        world.accounts.authorize(&query).await.is_ok()
    };
    // It is somebody else's.
    let copy = "https://copy.example/client.json";
    publish(&world, copy, good(AGENT)).await;
    assert!(!ask(copy).await);
    // It is long.
    let long = "https://long.example/client.json";
    let mut document = good(long);
    document["padding"] = "x".repeat(6000).into();
    publish(&world, long, document).await;
    assert!(!ask(long).await);
    // It is somewhere else.
    let moved = "https://moved.example/client.json";
    let to = format!("{}/agent.example/client.json", world.outside.uri());
    Mock::given(path("/moved.example/client.json"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", to))
        .mount(&world.outside)
        .await;
    assert!(!ask(moved).await);
    // Not found is not kept: it may be there in a moment.
    let new = "https://new.example/client.json";
    assert!(!ask(new).await);
    publish(&world, new, good(new)).await;
    assert!(ask(new).await);
    // A good one is, for a while.
    for _ in 0..5 {
        assert!(ask(AGENT).await);
    }
    let asked = world.outside.received_requests().await.unwrap();
    let asked = asked
        .iter()
        .filter(|r| r.url.path() == "/agent.example/client.json");
    assert_eq!(asked.count(), 1);
}

#[tokio::test]
async fn slow_descriptions_keep_nobody_else_waiting() {
    let world = world!();
    publish_agent(&world).await;
    let (_, challenge) = pkce();
    Mock::given(path("/x.slow.example/client.json"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(4)))
        .mount(&world.outside)
        .await;
    let ask = async |id: &str| {
        let query = asking(&challenge, &[("client_id", id)]);
        let started = Instant::now();
        let answer = world.accounts.authorize(&query).await;
        (answer.map_err(|page| page.status()), started.elapsed())
    };
    let others = ["a", "b", "c", "d", "e", "f"].map(|host| {
        let id = format!("https://{host}.slow.example/client.json");
        let delay = ResponseTemplate::new(200).set_delay(Duration::from_secs(4));
        (id, delay)
    });
    for (id, delay) in &others {
        let at = id.strip_prefix("https://").unwrap();
        Mock::given(path(format!("/{at}")))
            .respond_with(delay.clone())
            .mount(&world.outside)
            .await;
    }
    let slow = super::people::futures_join(others.iter().map(|(id, _)| ask(id)));
    let good = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        ask(AGENT).await
    };
    let (slow, (answer, took)) = tokio::join!(slow, good);
    assert!(answer.is_ok());
    assert!(took < Duration::from_secs(2), "{took:?}");
    // Of one site only some at once, whatever names it has; the others hear
    // that they may try again.
    let later = slow
        .iter()
        .filter(|(answer, _)| *answer == Err(StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(later.count(), 2);
    assert!(slow.iter().all(|(_, took)| *took < Duration::from_secs(6)));
}

/// It is no permission: everybody gets a refresh token.
#[tokio::test]
async fn asking_for_offline_access_changes_nothing() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let (verifier, challenge) = pkce();
    for (asked, given) in [
        ("mail.read offline_access", "mail.read"),
        (
            "offline_access",
            "mail.read calendar.read contacts.read tasks.read",
        ),
    ] {
        let query = asking(&challenge, &[("scope", asked)]);
        let request = format!("/api/oauth/request?{query}");
        let shown = ada.get(&request).await.ok();
        let given: Vec<&str> = given.split(' ').collect();
        assert_eq!(shown["scopes"], json!(given));
        let offered = shown["offered"].as_array().unwrap();
        assert!(!offered.contains(&json!("offline_access")));

        let (_, answer) = decided(allow(&ada, &query, &given).await);
        let code = answer["code"].as_str();
        let answer = exchange(&world, code, &verifier, &[("scope", asked)]).await;
        let answer = answer.ok();
        assert_eq!(answer["scope"], given.join(" "));
        // Nor does it matter in the client's later requests.
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", answer["refresh_token"].as_str().unwrap()),
            ("client_id", AGENT),
            ("scope", asked),
        ];
        let next = world.form("/oauth/token", &fields).await.ok();
        assert_eq!(next["scope"], given.join(" "));
        let who = world.who(next["access_token"].as_str().unwrap()).await;
        assert!(who.is_some());
    }
}

#[tokio::test]
async fn whoever_has_a_token_can_end_it() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    for which in ["access", "refresh"] {
        let given = let_in(&ada).await;
        assert!(world.who(&given.access).await.is_some());
        let token = if which == "access" {
            &given.access
        } else {
            &given.refresh
        };
        world.form("/oauth/revoke", &[("token", token)]).await.ok();
        assert!(world.who(&given.access).await.is_none());
        assert_eq!(refresh(&world, &given.refresh).await.error(), no_grant());
        // Again, or with something that was never one: the same answer.
        world.form("/oauth/revoke", &[("token", token)]).await.ok();
    }
    world.form("/oauth/revoke", &[("token", "x")]).await.ok();
    let nothing = world.form("/oauth/revoke", &[]).await;
    assert_eq!(nothing.error(), (400, "invalid_request".into()));
}

/// What the server is asked to stop, as long as there is nothing wrong.
fn stopping(accounts: &crate::Accounts) -> (JoinHandle<()>, UnboundedReceiver<(Uuid, Uuid)>) {
    let (tell, told) = mpsc::unbounded_channel();
    let accounts = accounts.clone();
    let task = tokio::spawn(async move {
        let stop = |person, agent| {
            let _ = tell.send((person, agent));
            async { Ok(()) }
        };
        accounts.stop_ended(stop).await;
    });
    (task, told)
}

#[tokio::test]
async fn the_mail_of_an_agent_is_stopped_however_it_ends() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let person = ada.id().await;
    let (_task, mut told) = stopping(&world.accounts);
    let grant = async |token: &str| world.who(token).await.unwrap().id();

    // A code that comes twice.
    let (verifier, challenge) = pkce();
    let (_, answer) = decided(allow(&ada, &asking(&challenge, &[]), &["mail.read"]).await);
    let given = tokens(exchange(&world, &answer["code"], &verifier, &[]).await);
    let id = grant(&given.access).await;
    let again = exchange(&world, &answer["code"], &verifier, &[]).await;
    assert_eq!(again.error(), no_grant());
    assert_eq!(told.recv().await, Some((person, id)));

    // A refresh token that somebody else has used meanwhile.
    let given = let_in(&ada).await;
    let id = grant(&given.access).await;
    let next = tokens(refresh(&world, &given.refresh).await);
    assert_eq!(grant(&next.access).await, id);
    later(&world, 2).await;
    assert_eq!(refresh(&world, &given.refresh).await.error(), no_grant());
    assert_eq!(told.recv().await, Some((person, id)));

    // Given back.
    let given = let_in(&ada).await;
    let id = grant(&given.access).await;
    for _ in 0..2 {
        let token = [("token", given.refresh.as_str())];
        world.form("/oauth/revoke", &token).await.ok();
    }
    assert_eq!(told.recv().await, Some((person, id)));

    // Signed out, as devices are, with the agent's own token.
    let (id, token) = ada.token(&["mail.send"]).await;
    let request =
        Request::post("/api/session/sign-out").header(AUTHORIZATION, format!("Bearer {token}"));
    world.send(request.body(Body::empty()).unwrap()).await.ok();
    assert!(world.who(&token).await.is_none());
    assert_eq!(told.recv().await, Some((person, id)));
    world.until("ended_agents", 0).await;

    // A device leaves nothing, and what a time that has run out leaves was
    // allowed when it was planned.
    let device = grant(&app(&ada).await.access).await;
    ada.delete(&format!("/api/devices/{device}")).await.ok();
    world
        .sign_in(person)
        .await
        .post("/api/session/sign-out", json!({}))
        .await
        .ok();
    ada.token(&["mail.read"]).await;
    world.sql("UPDATE grants SET expires_at = 1").await;
    world.accounts.store.sweep(true).await;
    assert_eq!(world.count("grants").await, 0);
    assert_eq!(world.count("ended_agents").await, 0);
    assert!(told.is_empty());
}

#[tokio::test]
async fn no_crash_and_no_slow_mailbox_lets_an_agents_mail_go_out() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (person, bens) = (ada.id().await, ben.id().await);
    // The person removes an agent, and whoever did that stops its mail: so
    // nobody else is told, but it is noted, should the server die now.
    let (first, _) = ada.token(&["mail.send"]).await;
    let (before, _) = ada.token(&["mail.send"]).await;
    let (task, mut told) = stopping(&world.accounts);
    // As it starts it looks for what is left. That is behind it once it has
    // stopped the mail of this one.
    assert!(world.accounts.end(person, before).await.unwrap());
    assert_eq!(told.recv().await, Some((person, before)));
    world.until("ended_agents", 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    ada.delete(&format!("/api/agents/{first}")).await.ok();
    assert_eq!(world.count("ended_agents").await, 1);
    assert!(told.is_empty());
    task.abort();
    // The next one stops it as it starts. One of another cell does not.
    let start = async |cell: &str| {
        let mut config = world.accounts.config.clone();
        config.cell = cell.into();
        let outside = crate::state::Outside::new("1").unwrap();
        crate::Accounts::with(config, outside).await.unwrap()
    };
    let (elsewhere, mut not_told) = stopping(&start("another").await);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(not_told.try_recv().is_err());
    elsewhere.abort();
    let next = start(&world.accounts.config.cell).await;
    let (task, mut told) = stopping(&next);
    assert_eq!(told.recv().await, Some((person, first)));
    world.until("ended_agents", 0).await;
    task.abort();

    // One takes for ever, one fails and one panics, twice each, and nobody
    // else has to wait for them.
    let (tell, mut told) = mpsc::unbounded_channel();
    let mut wrong = Vec::new();
    for _ in 0..3 {
        wrong.push(ada.token(&["mail.send"]).await.0);
    }
    let (slow, fails, panics) = (wrong[0], wrong[1], wrong[2]);
    let accounts = world.accounts.clone();
    tokio::spawn(async move {
        let times = std::sync::Mutex::new(BTreeMap::<Uuid, u32>::new());
        let stop = |_, agent| {
            let _ = tell.send(agent);
            let times = {
                let mut times = times.lock().unwrap();
                let times = times.entry(agent).or_default();
                *times += 1;
                *times
            };
            async move {
                match agent {
                    _ if agent == slow => std::future::pending().await,
                    _ if agent == fails && times < 3 => Err(Error::Unavailable("a test".into())),
                    _ if agent == panics && times < 3 => panic!("a test"),
                    _ => Ok(()),
                }
            }
        };
        accounts.stop_ended(stop).await;
    });
    for agent in [slow, fails, panics] {
        assert!(world.accounts.end(person, agent).await.unwrap());
    }
    let (last, _) = ben.token(&["mail.send"]).await;
    assert!(world.accounts.end(bens, last).await.unwrap());
    let mut times = BTreeMap::<Uuid, u32>::new();
    while times.values().sum::<u32>() < 1 + 3 + 3 + 1 {
        *times.entry(told.recv().await.unwrap()).or_default() += 1;
    }
    assert_eq!(
        times,
        BTreeMap::from([(slow, 1), (fails, 3), (panics, 3), (last, 1)])
    );
    // What is not stopped stays noted, until its person leaves.
    world.until("ended_agents", 1).await;
    world.accounts.leave(person).await.unwrap();
    assert_eq!(world.count("ended_agents").await, 0);
}

#[tokio::test]
async fn an_agent_whose_mail_can_never_be_stopped_makes_no_other_late() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (never, _) = ada.token(&["mail.send"]).await;
    let (once, _) = ben.token(&["mail.send"]).await;
    let (tell, mut told) = mpsc::unbounded_channel();
    let accounts = world.accounts.clone();
    tokio::spawn(async move {
        let failed = std::sync::atomic::AtomicBool::new(false);
        let stop = |_, agent| {
            let _ = tell.send(agent);
            let works = agent == once && failed.swap(true, std::sync::atomic::Ordering::Relaxed);
            async move {
                match works {
                    true => Ok(()),
                    false => Err(Error::Unavailable("a test".into())),
                }
            }
        };
        accounts.stop_ended(stop).await;
    });
    assert!(world.accounts.end(ada.id().await, never).await.unwrap());
    // Until it waits for minutes.
    for _ in 0..6 {
        assert_eq!(told.recv().await, Some(never));
    }
    assert!(world.accounts.end(ben.id().await, once).await.unwrap());
    let started = Instant::now();
    let mut tries = 0;
    while tries < 2 {
        tries += usize::from(told.recv().await == Some(once));
    }
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
}

/// It sends what is due as it opens, which can be long after the agent ended.
#[tokio::test]
async fn before_a_mailbox_opens_the_mail_of_its_ended_agents_is_asked_for() {
    let world = world!();
    let (ada, ben) = (world.person("Ada").await, world.person("Ben").await);
    let (person, bens) = (ada.id().await, ben.id().await);
    let (_task, mut told) = stopping(&world.accounts);
    let (first, _) = ada.token(&["mail.send"]).await;
    assert!(world.accounts.end(person, first).await.unwrap());
    assert_eq!(told.recv().await, Some((person, first)));
    world.until("ended_agents", 0).await;
    // Noted, but nobody was told: as by another process, or when the first
    // try failed.
    let (second, _) = ada.token(&["mail.send"]).await;
    let ended = world.accounts.end_quietly(person, second).await.unwrap();
    assert_eq!(ended, crate::people::Ended::Agent);
    world.accounts.mailbox_key(bens).await.unwrap();
    assert!(!world.accounts.agents_to_stop(bens).await.unwrap());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(told.is_empty());
    world.accounts.mailbox_key(person).await.unwrap();
    assert_eq!(told.recv().await, Some((person, second)));
    world.until("ended_agents", 0).await;
    assert!(!world.accounts.agents_to_stop(person).await.unwrap());
    // Whoever holds mail back until then asks, and that has it looked at, too.
    let (third, _) = ada.token(&["mail.send"]).await;
    world.accounts.end_quietly(person, third).await.unwrap();
    assert!(world.accounts.agents_to_stop(person).await.unwrap());
    assert_eq!(told.recv().await, Some((person, third)));
}

#[tokio::test]
async fn guessing_tokens_ends_soon_and_good_ones_do_not_count() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    // Many agents of many people, who all ask from one address.
    let mut given = let_in(&ada).await;
    for _ in 0..70 {
        let agent = let_in(&world.person("Ben").await).await;
        given = tokens(refresh(&world, &agent.refresh).await);
    }
    let mut refused = 0;
    while refresh(&world, &secret::token("envr_")).await.status == StatusCode::BAD_REQUEST {
        refused += 1;
        assert!(refused < 100);
    }
    let answer = refresh(&world, &given.refresh).await;
    assert_eq!(answer.error(), (429, "temporarily_unavailable".into()));
}

#[tokio::test]
async fn an_agent_that_always_wants_new_tokens_has_to_wait() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let mut given = let_in(&ada).await;
    let mut times = 0;
    loop {
        let answer = refresh(&world, &given.refresh).await;
        if answer.status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        given = tokens(answer);
        times += 1;
        assert!(times < 200, "it never ends");
    }
    assert!(times >= 60, "{times}");
}

#[tokio::test]
async fn an_old_agent_makes_room_for_a_new_one() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let person = ada.id().await;
    let oldest = let_in(&ada).await;
    assert!(world.who(&oldest.access).await.is_some());
    world.until("grants WHERE used_at > 1000", 1).await;
    world.sql("UPDATE grants SET used_at = 1000").await;
    world
        .sql(&format!(
            "INSERT INTO grants (id, person, kind, name, scopes, resource, created_at) \
             SELECT gen_random_uuid(), '{person}', 'oauth', 'x', 'mail.read', 'r', 2000 \
             FROM generate_series(1, 199)"
        ))
        .await;
    let id = world.who(&oldest.access).await.unwrap().id();
    let (_task, mut told) = stopping(&world.accounts);
    let newest = let_in(&ada).await;
    assert_eq!(world.count("grants").await, 200);
    assert!(world.who(&newest.access).await.is_some());
    assert!(world.who(&oldest.access).await.is_none());
    assert_eq!(told.recv().await, Some((person, id)));
}

/// What a device costs.
#[tokio::test]
async fn a_device_asks_the_database_seldom() {
    let world = world!();
    publish_agent(&world).await;
    let ada = world.person("Ada").await;
    let given = let_in(&ada).await;
    ada.who().await.unwrap();
    world.who(&given.access).await.unwrap();
    world.until("grants WHERE used_at IS NOT NULL", 1).await;
    // It is there before the answer to its COMMIT, which counts, is read.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let before = world.statements().len();
    for _ in 0..500 {
        ada.who().await.unwrap();
        world.who(&given.access).await.unwrap();
    }
    assert_eq!(world.statements().len(), before, "between two lookups");

    // One lookup once the answer is old, and a second statement when "last
    // used" is.
    let asks = async |browser: bool, expected: usize| {
        let before = world.statements().len();
        world.accounts.known.forget_recent().await;
        if browser {
            ada.who().await.unwrap();
        } else {
            world.who(&given.access).await.unwrap();
        }
        // The second one goes out while nobody waits for it.
        for _ in 0..500 {
            if world.statements().len() >= before + expected {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(world.statements().len(), before + expected);
    };
    for browser in [true, false] {
        asks(browser, 1).await;
    }
    world
        .sql(&format!(
            "UPDATE sessions SET seen_at = seen_at - {}",
            31 * MINUTE
        ))
        .await;
    world
        .sql(&format!(
            "UPDATE grants SET used_at = used_at - {}",
            31 * MINUTE
        ))
        .await;
    for browser in [true, false] {
        asks(browser, 2).await;
        asks(browser, 1).await;
    }
    // What an app does once an hour.
    let before = world.statements().len();
    let next = tokens(refresh(&world, &given.refresh).await);
    let refreshed = world.statements().len();
    world.who(&next.access).await.unwrap();
    let used = world.statements().len();
    eprintln!(
        "a refresh: {}, its first use: {}",
        refreshed - before,
        used - refreshed
    );
    for statement in &world.statements()[before..] {
        eprintln!("    {statement}");
    }
    // Each with its COMMIT; of the BEGIN before, sqlx does not tell.
    assert_eq!((refreshed - before, used - refreshed), (4, 5));
}
