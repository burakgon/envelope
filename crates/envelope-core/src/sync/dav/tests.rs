//! Calendars and contacts that want another user name and password than the
//! mail, against a server that has both.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use parking_lot::Mutex;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::*;
use crate::engine::{AccountPatch, EventSink, Paths};
use crate::model::{Account, Security, ServerConfig};

const QUARTER: i64 = 15 * 60 * 1000;

/// Who comes in, and who tried to: `user:password`.
struct Script {
    lets_in: &'static str,
    refused: Vec<String>,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Script>>);

/// A collection called `name`, of the kind that `kind` says.
fn collection(href: &str, name: &str, kind: &str) -> String {
    format!(
        "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:displayname>{name}</d:displayname>\
         {kind}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
    )
}

fn calendar(href: &str, name: &str, holds: &str) -> String {
    let kind = format!(
        "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>\
         <c:supported-calendar-component-set><c:comp name=\"{holds}\"/></c:supported-calendar-component-set>"
    );
    collection(href, name, &kind)
}

impl Respond for Shared {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut script = self.0.lock();
        let given = request.headers.get("authorization");
        let given = given.and_then(|h| h.to_str().ok()?.strip_prefix("Basic "));
        let given = given.map(|h| String::from_utf8(STANDARD.decode(h).unwrap()).unwrap());
        if given.as_deref() != Some(script.lets_in) {
            script.refused.extend(given);
            let asks = "Basic realm=\"sabre/dav\", charset=\"UTF-8\"";
            return ResponseTemplate::new(401).insert_header("WWW-Authenticate", asks);
        }
        let found = match (request.method.as_str(), request.url.path()) {
            ("PROPFIND", "/calendars/") => {
                calendar("/calendars/work/", "Work", "VEVENT")
                    + &calendar("/calendars/todo/", "To do", "VTODO")
            }
            ("PROPFIND", "/contacts/") => {
                let kind = "<d:resourcetype><d:collection/><r:addressbook/></d:resourcetype>";
                collection("/contacts/all/", "Friends", kind)
            }
            ("PROPFIND", path) => {
                let homes = "<d:current-user-principal><d:href>/me/</d:href></d:current-user-principal>\
                    <c:calendar-home-set><d:href>/calendars/</d:href></c:calendar-home-set>\
                    <r:addressbook-home-set><d:href>/contacts/</d:href></r:addressbook-home-set>";
                collection(path, "Alex", homes)
            }
            _ => String::new(),
        };
        ResponseTemplate::new(207).set_body_string(format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" \
             xmlns:r=\"urn:ietf:params:xml:ns:carddav\">{found}</d:multistatus>"
        ))
    }
}

#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<EngineEvent>>>);

impl EventSink for Events {
    fn emit(&self, event: EngineEvent) {
        self.0.lock().push(event);
    }
}

struct Fixture {
    engine: Engine,
    events: Events,
    script: Arc<Mutex<Script>>,
    _server: MockServer,
    account: i64,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    /// An account whose calendars were found on a server that does not know
    /// the user name and password of its mail.
    async fn new() -> Fixture {
        let script = Arc::new(Mutex::new(Script {
            lets_in: "AB12345:secret",
            refused: Vec::new(),
        }));
        let server = MockServer::start().await;
        let shared = Shared(script.clone());
        let mock = Mock::given(any()).respond_with(shared);
        mock.mount(&server).await;
        let dir = std::env::temp_dir().join(format!("envelope-dav-{}", uuid::Uuid::new_v4()));
        let paths = Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        };
        let events = Events::default();
        let engine = Engine::start(paths, events.clone()).unwrap();
        let config = AccountConfig {
            caldav_url: Some(server.uri()),
            ..AccountConfig::default()
        };
        let account = engine.db.write(|tx| {
            let (kind, email) = (AccountKind::Imap, "alex@example.com");
            mail::insert_account(tx, kind, "generic", email, "Alex", "#000", &config)
        });
        let account = account.unwrap();
        let password = secrets::password_key(account);
        engine.secrets.preload(&password, "mail");
        Fixture {
            engine,
            events,
            script,
            _server: server,
            account,
            dir,
        }
    }

    /// The same, signed in and with everything there.
    async fn signed_in() -> Fixture {
        let fx = Fixture::new().await;
        fx.engine.sync_now(None);
        fx.until(|fx| fx.view().dav_sign_in.is_some()).await;
        fx.sign_in("AB12345", "secret").await.unwrap();
        fx.until(|fx| fx.names() == ["Work", "To do", "Friends"])
            .await;
        fx.script.lock().refused.clear();
        fx
    }

    async fn sign_in(&self, user: &str, password: &str) -> Result<Account> {
        let password = password.to_owned();
        let signed_in = self
            .engine
            .sign_in_to_calendars(self.account, user, password);
        signed_in.await
    }

    async fn until(&self, there: impl Fn(&Fixture) -> bool) {
        for _ in 0..500 {
            if there(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let refused = &self.script.lock().refused;
        panic!("never: {:?}, refused {refused:?}", self.row().state);
    }

    /// The loops get to look at everything, once more.
    async fn go_round(&self) {
        self.engine.sync_now(None);
        tokio::time::sleep(Duration::from_millis(600)).await;
    }

    fn view(&self) -> Account {
        self.engine.account(self.account).unwrap()
    }

    fn row(&self) -> AccountRow {
        self.engine.account_row(self.account).unwrap()
    }

    fn set(&self, key: &str, value: Value) {
        let set = |tx: &Transaction<'_>| set_account_state_value(tx, self.account, key, &value);
        self.engine.db.write(set).unwrap();
    }

    fn refusals(&self) -> Vec<Refusal> {
        let row = self.row();
        let of = |server: Dav| server.refusal(&row);
        Dav::BOTH.into_iter().filter_map(of).collect()
    }

    /// Whether the interface heard that something about the account changed.
    fn was_told(&self) -> bool {
        let told = |e: &EngineEvent| matches!(e, EngineEvent::AccountsChanged);
        self.events.0.lock().iter().any(told)
    }

    /// Of its calendars, task lists and address books.
    fn names(&self) -> Vec<String> {
        let names = self.engine.db.read(|c| {
            let mut names = Vec::new();
            for table in ["calendars", "task_lists", "address_books"] {
                let sql = format!("SELECT name FROM {table} WHERE account_id = ? ORDER BY id");
                let mut st = c.prepare(&sql)?;
                for name in st.query_map([self.account], |r| r.get(0))? {
                    names.push(name?);
                }
            }
            Ok(names)
        });
        names.unwrap()
    }

    fn refused(&self) -> Vec<String> {
        let mut refused = self.script.lock().refused.clone();
        refused.sort();
        refused.dedup();
        refused
    }
}

#[tokio::test]
async fn calendars_and_contacts_have_a_sign_in_of_their_own() {
    let fx = Fixture::new().await;
    fx.engine.sync_now(None);
    fx.until(|fx| fx.view().dav_sign_in.is_some()).await;
    fx.until(Fixture::was_told).await;
    assert_eq!(fx.refused(), ["alex@example.com:mail"]);
    // It never let the person in: they may have another sign-in for it.
    let before = fx.view();
    assert_eq!(before.dav_sign_in, before.config.caldav_url);
    assert!(before.dav_sign_in.is_some() && !before.dav_refused);

    // A wrong one is said, and changes nothing.
    let error = fx.sign_in("AB12345", "guess").await.unwrap_err();
    assert!(matches!(error, Error::CalendarAuth(_)), "{error:?}");
    let shown = envelope_model::CallError::from(error);
    assert_eq!(shown.kind, "calendarAuth");
    assert!(shown.message.starts_with("127.0.0.1 "), "{}", shown.message);
    assert_eq!(fx.view().config.dav_username, None);
    let key = secrets::dav_password_key(fx.account);
    assert_eq!(fx.engine.secrets.get(&key).await.unwrap(), None);
    for (user, password) in [(" ", "secret"), ("AB12345", "")] {
        fx.sign_in(user, password).await.unwrap_err();
    }

    let account = fx.sign_in(" AB12345 ", "secret").await.unwrap();
    assert_eq!(account.config.dav_username.as_deref(), Some("AB12345"));
    assert!(!account.dav_refused && account.dav_sign_in.is_none());
    // The contacts are there as well, which nobody had said.
    assert_eq!(account.config.carddav_url, before.config.caldav_url);
    fx.until(|fx| fx.names() == ["Work", "To do", "Friends"])
        .await;
    assert_eq!(fx.refused(), ["AB12345:guess", "alex@example.com:mail"]);

    // The password of the mail stays with the mail.
    fx.script.lock().refused.clear();
    fx.go_round().await;
    let patch = AccountPatch {
        password: Some("new".into()),
        ..AccountPatch::default()
    };
    fx.engine.update_account(fx.account, patch).await.unwrap();
    fx.go_round().await;
    assert_eq!(fx.refused(), [""; 0]);
    let left = fx.names();
    assert_eq!(left, ["Work", "To do", "Friends"]);
}

#[tokio::test]
async fn a_server_that_refuses_is_asked_less_and_less() {
    let fx = Fixture::signed_in().await;
    fx.script.lock().lets_in = "AB12345:another";
    fx.engine.sync_now(None);
    fx.until(|fx| fx.refusals().len() == 2).await;
    // It went well until now: that may pass, and is not said yet.
    assert!(!fx.view().dav_refused);
    let tries = || fx.script.lock().refused.len();
    let first = tries();
    for _ in 0..2 {
        fx.go_round().await;
    }
    assert_eq!(tries(), first, "it was asked all the same");

    // A quarter of an hour later it is asked again, and remembers since when
    // it refuses. Now the person hears of it.
    let now = now_ms();
    let since = now - QUARTER - 1;
    for server in Dav::BOTH {
        fx.set(server.keys()[2], json!({ "since": since, "asked": since }));
    }
    fx.events.0.lock().clear();
    fx.engine.sync_now(None);
    fx.until(|fx| fx.refusals().iter().all(|r| r.asked >= now))
        .await;
    assert!(fx.refusals().iter().all(|r| r.since == since));
    assert!(tries() > first);
    fx.until(Fixture::was_told).await;
    assert!(fx.view().dav_refused);

    // With the new password it comes back at once.
    let patch = AccountPatch {
        dav_password: Some("another".into()),
        ..AccountPatch::default()
    };
    let account = fx.engine.update_account(fx.account, patch).await.unwrap();
    assert!(!account.dav_refused);
    let last = tries();
    fx.go_round().await;
    assert_eq!((tries(), fx.refusals().len()), (last, 0));

    // A server that let nobody in for a moment is forgiven by itself.
    fx.set("caldavRefused", json!({ "since": since, "asked": since }));
    fx.set("carddavRefused", json!({ "since": since, "asked": now }));
    fx.go_round().await;
    let left: Vec<i64> = fx.refusals().iter().map(|r| r.asked).collect();
    assert_eq!(left, [now], "only the contacts wait for their turn");
}

#[test]
fn the_longer_it_refuses_the_longer_it_is_left_alone() {
    let account = |since: i64, asked: i64| {
        let now = now_ms();
        let refusal = json!({ "since": now - since, "asked": now - asked });
        let mut account = account("generic", "mail.example.com");
        account.config.caldav_url = Some("https://example.com/".into());
        account.config.dav_username = Some("alex".into());
        account.state = json!({ "caldavRefused": refusal });
        account
    };
    for (since, asked, left_alone) in [
        (1, 1, true),
        (QUARTER - 1000, QUARTER - 1000, true),
        (QUARTER, QUARTER, false),
        (5 * QUARTER, 2 * QUARTER, true),
        (5 * QUARTER, 3 * QUARTER, false),
        (99 * QUARTER, 23 * QUARTER, true),
        (99 * QUARTER, 24 * QUARTER, false),
        // The clock went back.
        (-QUARTER, -QUARTER, false),
    ] {
        let mut account = account(since, asked);
        let alone = is_left_alone(&account, Dav::Calendars);
        assert_eq!(alone, left_alone, "since {since}, asked {asked}");
        assert!(is_refused(&account) && !is_left_alone(&account, Dav::Contacts));
        // It went well before: said when it is refused again.
        account.state["caldavHome"] = "https://example.com/alex/".into();
        assert_eq!(is_refused(&account), asked < since);
    }
    // One that signs in at Google has nothing to do with it.
    let mut account = account(1, 1);
    account.config.auth = AuthMethod::OAuthGoogle;
    assert!(!is_refused(&account) && !is_left_alone(&account, Dav::Calendars));
}

#[tokio::test]
async fn what_is_gone_takes_its_calendars_along() {
    let fx = Fixture::signed_in().await;
    let before = fx.row();
    let config = AccountConfig {
        caldav_url: None,
        carddav_url: None,
        ..before.config.clone()
    };
    let patch = AccountPatch {
        config: Some(config),
        ..AccountPatch::default()
    };
    let account = fx.engine.update_account(fx.account, patch).await.unwrap();
    assert_eq!(account.config.dav_username, None);
    assert!(!account.has_calendar && !account.has_contacts);
    assert_eq!(fx.names(), [""; 0]);
    let key = secrets::dav_password_key(fx.account);
    assert_eq!(fx.engine.secrets.get(&key).await.unwrap(), None);

    // A round that was under way brings nothing back, whatever comes of it.
    fx.engine.secrets.preload(&key, "secret");
    let engine = &fx.engine;
    let round = crate::sync::calendar::sync_account(engine, &before).await;
    round.unwrap_err();
    let round = crate::sync::contacts::sync_account(engine, &before, true).await;
    round.unwrap_err();
    assert_eq!(fx.names(), [""; 0]);
    let refused = Err::<(), _>(Error::Auth("no".into()));
    note(engine, &before, Dav::Calendars, &refused);
    assert_eq!(fx.row().state["caldavRefused"], Value::Null);
    assert_eq!(fx.row().state["caldavHome"], Value::Null);
}

#[test]
fn the_mail_goes_on_when_the_calendars_move() {
    let mail = |config: &AccountConfig| AccountConfig {
        save_sent_copy: Some(true),
        ..config.clone()
    };
    let one = account("generic", "mail.example.com").config;
    let other = AccountConfig {
        caldav_url: Some("https://example.com/".into()),
        dav_username: Some("alex".into()),
        ..one.clone()
    };
    assert!(!same(&one, &other) && same_mail(&one, &other));
    assert!(same(&one, &mail(&one)) && !same_mail(&one, &mail(&one)));
    let mut nowhere = AccountConfig {
        dav_username: Some("alex".into()),
        ..one.clone()
    };
    tidy(&mut nowhere);
    assert_eq!(nowhere, one);
}

/// An account with its mail at `host`.
fn account(provider: &str, host: &str) -> AccountRow {
    AccountRow {
        id: 1,
        kind: AccountKind::Imap,
        provider: provider.into(),
        email: "alex@example.com".into(),
        name: "Alex".into(),
        label: None,
        color: "#000".into(),
        config: AccountConfig {
            imap: Some(ServerConfig {
                host: host.into(),
                port: 993,
                security: Security::Tls,
                username: String::new(),
            }),
            ..AccountConfig::default()
        },
        state: json!({}),
        sort_order: 0,
        enabled: true,
    }
}

#[test]
fn infomaniak_offers_a_sign_in_for_calendars_and_contacts() {
    let there = Some("https://sync.infomaniak.com/");
    let known = account("infomaniak", "mail.infomaniak.com");
    // Added by hand, before Envelope knew it.
    let mut by_hand = account("generic", "Mail.Infomaniak.com");
    assert_eq!((offered(&known), offered(&by_hand)), (there, there));
    // An address that was guessed for it, where nothing was found: the
    // password must not go there.
    by_hand.config.caldav_url = Some("https://example.com".into());
    assert_eq!(offered(&by_hand), there);
    for account in [&known, &by_hand] {
        let config = with_sign_in(account, "AB12345").unwrap();
        let urls = [&config.caldav_url, &config.carddav_url];
        assert_eq!(urls.map(|url| url.as_deref()), [there; 2]);
        assert_eq!(config.dav_username.as_deref(), Some("AB12345"));
        assert_eq!(config.imap, account.config.imap);
    }
    // Refused there with the password of the mail, it is the same.
    by_hand.state = json!({ "caldavRefused": { "since": 1, "asked": 2 } });
    assert_eq!(offered(&by_hand), there);
    // Something was: it stays where it is.
    by_hand.state = json!({ "caldavHome": "https://example.com/dav/alex/" });
    assert_eq!(offered(&by_hand), None);
    let config = with_sign_in(&by_hand, "alex").unwrap();
    assert_eq!(config.caldav_url.as_deref(), Some("https://example.com"));
    assert_eq!(config.carddav_url, None);

    let mut signed_in = known.clone();
    signed_in.config = with_sign_in(&known, "AB12345").unwrap();
    assert_eq!(offered(&signed_in), None);
    for elsewhere in [
        account("generic", "mail.example.com"),
        account("generic", "infomaniak.com.example.com"),
    ] {
        assert_eq!(offered(&elsewhere), None);
        with_sign_in(&elsewhere, "alex").unwrap_err();
    }
}
