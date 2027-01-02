//! The client against a stand-in server, over a network that goes wrong.

mod network;
mod server;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::wire::Pace;
use crate::{Begun, Client, Event, Failure, Keep, Pages, Reply, Server, Setup};
use server::{Stand, Turn};

/// A keyring that writes down when it is used, and can be locked.
#[derive(Default)]
struct Ring {
    session: Mutex<Option<String>>,
    locked: AtomicBool,
    journal: Arc<Mutex<Vec<String>>>,
}

impl Ring {
    fn session(&self) -> Option<Value> {
        let session = self.session.lock();
        session.as_ref().map(|s| serde_json::from_str(s).unwrap())
    }

    /// The access token it has.
    fn access(&self) -> Option<String> {
        Some(self.session()?["access"].as_str().unwrap().to_owned())
    }

    fn ask(&self) -> Result<(), String> {
        match self.locked.load(Ordering::SeqCst) {
            true => Err("locked".into()),
            false => Ok(()),
        }
    }
}

#[async_trait]
impl Keep for Ring {
    async fn load(&self) -> Result<Option<String>, String> {
        self.ask()?;
        Ok(self.session.lock().clone())
    }

    async fn save(&self, session: &str) -> Result<(), String> {
        self.ask()?;
        // Not faster than a real one, so that what must wait for it does.
        tokio::time::sleep(Duration::from_millis(5)).await;
        *self.session.lock() = Some(session.into());
        let access = self.access().unwrap();
        self.journal.lock().push(format!("kept {access}"));
        Ok(())
    }

    async fn clear(&self) -> Result<(), String> {
        self.ask()?;
        *self.session.lock() = None;
        self.journal.lock().push("cleared".into());
        Ok(())
    }
}

struct Test {
    server: Stand,
    ring: Arc<Ring>,
    client: Client,
    dir: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        self.client.stop_listening();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pace() -> Pace {
    Pace {
        quiet: Duration::from_millis(400),
        held: Duration::from_millis(100),
        answer: Duration::from_secs(2),
        pause: Duration::from_millis(500),
        probe: Duration::from_millis(150),
        settle: Duration::from_millis(20),
        first_wait: Duration::from_millis(10),
        longest_wait: Duration::from_millis(80),
        patience: Duration::from_millis(1000),
        remembered: Duration::from_millis(2500),
        tokens: Duration::from_millis(400),
        sign_in: Duration::from_millis(1500),
    }
}

// Quicker than `envelope_net::http`, and with the old protocol too. Everything
// is on this computer here.
#[allow(clippy::disallowed_methods)]
fn http1() -> reqwest::ClientBuilder {
    reqwest::Client::builder().no_proxy()
}

/// As over TLS with a real server: one connection for everything.
fn http2() -> reqwest::ClientBuilder {
    http1().http2_prior_knowledge()
}

impl Test {
    /// With nobody signed in.
    async fn signed_out(http: fn() -> reqwest::ClientBuilder) -> Test {
        use rand::RngExt;
        let server = Stand::start().await;
        let ring = Arc::new(Ring {
            journal: server.at.journal.clone(),
            ..Ring::default()
        });
        let dir =
            std::env::temp_dir().join(format!("envelope-client-{:x}", rand::rng().random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let client = Test::client(&server, &ring, &dir, http);
        Test {
            server,
            ring,
            client,
            dir,
        }
    }

    fn client(
        server: &Stand,
        ring: &Arc<Ring>,
        dir: &std::path::Path,
        http: fn() -> reqwest::ClientBuilder,
    ) -> Client {
        let setup = Setup {
            server: Server::parse(&server.address()).unwrap(),
            keep: ring.clone(),
            files: dir.join("cache"),
            device: None,
            files_limit: 100_000,
        };
        Client::with(setup, pace(), http).unwrap()
    }

    /// With a session from before in the keyring, whose access token is `a1`.
    async fn new(http: fn() -> reqwest::ClientBuilder) -> Test {
        let test = Test::signed_out(http).await;
        let (access, refresh) = test.server.at.grant();
        *test.ring.session.lock() = Some(
            json!({
                "server": test.server.address(),
                "access": access,
                "refresh": refresh,
                "expiresAt": 4_000_000_000_000_i64,
            })
            .to_string(),
        );
        test
    }

    fn journal(&self) -> Vec<String> {
        self.server.at.journal.lock().clone()
    }

    /// How often tokens were asked for successfully.
    fn renewals(&self) -> usize {
        let journal = self.journal();
        journal.iter().filter(|e| e.contains(" became ")).count()
    }

    async fn ask(&self) -> Result<Value, Failure> {
        let reply = self.client.call("folders", "{}").await?;
        Ok(serde_json::from_str(&reply.json).unwrap())
    }

    /// Listens, and gives what is heard.
    fn listen(&self, after: Option<&str>) -> Heard {
        let heard = Heard::default();
        let all = heard.0.clone();
        self.client.listen(after.map(Into::into), move |id, event| {
            all.lock().push((id.map(Into::into), event));
        });
        heard
    }
}

/// Events with their ids, in the order they came.
type Events = Vec<(Option<String>, Event)>;

#[derive(Default)]
struct Heard(Arc<Mutex<Events>>);

impl Heard {
    fn count(&self, is: impl Fn(&Event) -> bool) -> usize {
        self.0.lock().iter().filter(|(_, e)| is(e)).count()
    }

    fn hellos(&self) -> usize {
        self.count(|e| matches!(e, Event::Hello(_)))
    }

    /// The numbers of the engine's events, in the order they came.
    fn numbers(&self) -> Vec<u64> {
        let heard = self.0.lock();
        heard
            .iter()
            .filter_map(|(_, e)| match e {
                Event::Engine(data) => serde_json::from_str::<Value>(data).unwrap()["n"].as_u64(),
                _ => None,
            })
            .collect()
    }
}

/// Waits until something is so, and fails when it does not come to that.
#[track_caller]
fn until(what: &str, is: impl Fn() -> bool) -> impl Future<Output = ()> {
    let place = std::panic::Location::caller();
    async move {
        let began = Instant::now();
        while !is() {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "{place}: this did not happen: {what}"
            );
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

// ----- the session -----------------------------------------------------------------

#[tokio::test]
async fn a_hundred_calls_renew_the_session_once() {
    for http in [http1, http2] {
        let test = Test::new(http).await;
        test.server.at.expire();
        let calls = (0..100).map(|_| test.ask());
        for answer in futures::future::join_all(calls).await {
            answer.unwrap();
        }
        assert_eq!(test.renewals(), 1);
        assert_eq!(test.ring.access().as_deref(), Some("a2"));
        test.ask().await.unwrap();
        assert_eq!(test.renewals(), 1);
    }
}

#[tokio::test]
async fn new_tokens_are_kept_before_they_are_used() {
    let test = Test::new(http1).await;
    test.server.at.expire();
    test.ask().await.unwrap();
    assert_eq!(test.journal(), ["r1 became r2", "kept a2", "used a2"]);
}

#[tokio::test]
async fn an_answer_that_was_lost_is_asked_for_again() {
    let test = Test::new(http2).await;
    test.ask().await.unwrap();
    test.server.at.expire();
    // The server moves on to a new pair, and nobody hears of it.
    test.server.net.deaf(true);
    let asked = tokio::spawn({
        let client = test.client.clone();
        async move { client.session().tokens(None).await }
    });
    asked.await.unwrap().unwrap();
    test.client.session().age(Duration::ZERO);
    let asking = tokio::spawn({
        let client = test.client.clone();
        async move { client.call("folders", "{}").await }
    });
    until("the server moves on", || test.renewals() == 1).await;
    test.server.net.deaf(false);
    test.server.net.cut();
    asking.await.unwrap().unwrap();
    assert!(test.renewals() >= 2);
    assert!(!test.server.at.is_over(), "it looked like theft");
    let newest = test.ring.access().unwrap();
    assert_eq!(test.journal().last(), Some(&format!("used {newest}")));
}

#[tokio::test]
async fn an_answer_that_was_lost_is_asked_for_after_a_new_start_too() {
    let test = Test::new(http1).await;
    test.server.at.expire();
    test.server.net.deaf(true);
    let failure = test.client.session().renewed_for_test().await.unwrap_err();
    assert!(failure.is_network(), "{failure:?}");
    assert!(test.renewals() >= 1);
    assert_eq!(test.ring.access().as_deref(), Some("a1"));
    // Hours later, after a new start.
    test.server.net.deaf(false);
    test.server.net.cut();
    let client = Test::client(&test.server, &test.ring, &test.dir, http1);
    client.call("folders", "{}").await.unwrap();
    assert!(!test.server.at.is_over());
}

#[tokio::test]
async fn a_renewal_outlives_who_asked_for_it() {
    let test = Test::new(http1).await;
    *test.server.at.tokens_take.lock() = Duration::from_millis(100);
    // Leaves once the server was asked for the next pair.
    let ask_and_leave = async || {
        test.server.at.expire();
        test.server.at.asked.lock().clear();
        let client = test.client.clone();
        let asking = tokio::spawn(async move { client.call("folders", "{}").await });
        until("the server is asked", || {
            !test.server.at.asked.lock().is_empty()
        })
        .await;
        asking.abort();
        assert!(asking.await.is_err(), "it was to be left in the middle");
    };
    ask_and_leave().await;
    until("the new pair is kept", || {
        test.ring.access().as_deref() == Some("a2")
    })
    .await;
    // And an app that quits waits for it.
    ask_and_leave().await;
    test.client.close().await;
    assert_eq!(test.ring.access().as_deref(), Some("a3"));
}

#[tokio::test]
async fn tokens_are_renewed_before_their_time_is_up() {
    let test = Test::new(http1).await;
    test.ask().await.unwrap();
    // Some minutes left: nobody waits, but the next pair is fetched.
    test.client.session().age(Duration::from_secs(120));
    *test.server.at.tokens_take.lock() = Duration::from_millis(200);
    test.ask().await.unwrap();
    assert_eq!(
        test.ring.access().as_deref(),
        Some("a1"),
        "it was waited for"
    );
    until("the next pair", || {
        test.ring.access().as_deref() == Some("a2")
    })
    .await;
    *test.server.at.tokens_take.lock() = Duration::ZERO;
    // None left: they are fetched first.
    test.client.session().age(Duration::from_secs(5));
    test.server.at.expire();
    test.ask().await.unwrap();
    assert_eq!(test.renewals(), 2);
    // Offline, tokens that are still good go on being used.
    test.client.session().age(Duration::from_secs(120));
    *test.server.at.tokens_say.lock() = Some((503, ""));
    for _ in 0..5 {
        test.ask().await.unwrap();
    }
}

#[tokio::test]
async fn being_offline_signs_nobody_out() {
    let test = Test::new(http1).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    test.server.at.expire();
    test.server.net.down().await;
    for _ in 0..3 {
        assert!(test.ask().await.unwrap_err().is_network());
    }
    until("it is said", || {
        heard.count(|e| *e == Event::Online(false)) == 1
    })
    .await;
    assert!(!test.client.is_online());
    test.server.net.up().await;
    until("the stream again", || heard.hellos() == 2).await;
    assert!(test.client.is_online());
    test.ask().await.unwrap();
    assert_eq!(heard.count(|e| *e == Event::SignedOut), 0);
    assert_eq!(heard.count(|e| *e == Event::Online(true)), 1);
    assert_eq!(heard.count(|e| *e == Event::Lost), 1);
}

#[tokio::test]
async fn only_the_servers_own_word_ends_a_session() {
    let test = Test::new(http1).await;
    test.server.at.expire();
    for (status, body) in [
        (500, ""),
        (502, "<html>Bad gateway</html>"),
        (503, "{\"message\":\"…\",\"kind\":\"network\"}"),
        (429, "{\"error\":\"slow_down\"}"),
        // A page somebody on the way puts in between, on any status.
        (200, "<html>Sign in to this hotel's network</html>"),
        (200, "{}"),
        (400, "<html>invalid_grant</html>"),
        (401, "{\"error\":\"invalid_grant\"}"),
        (403, "{\"error\":\"invalid_grant\"}"),
        (400, "{\"error\":\"invalid_client\"}"),
    ] {
        *test.server.at.tokens_say.lock() = Some((status, body));
        let failure = test.ask().await.unwrap_err();
        assert!(!failure.is_signed_out(), "{status} {body}: {failure:?}");
        assert!(test.client.is_signed_in().await.unwrap(), "{status} {body}");
        assert_eq!(test.ring.access().as_deref(), Some("a1"), "{status} {body}");
    }
    *test.server.at.tokens_say.lock() = None;
    test.ask().await.unwrap();
    // This is it.
    test.server.at.expire();
    *test.server.at.tokens_say.lock() = Some((400, "{\"error\":\"invalid_grant\"}"));
    assert!(test.ask().await.unwrap_err().is_signed_out());
    assert!(!test.client.is_signed_in().await.unwrap());
    assert_eq!(test.ring.session(), None);
}

#[tokio::test]
async fn signed_out_on_another_device() {
    let test = Test::new(http2).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    test.server.at.end_grant();
    test.server.at.say_bye();
    until("it is said", || {
        heard.count(|e| *e == Event::SignedOut) == 1
    })
    .await;
    assert_eq!(test.ring.session(), None);
    assert!(test.ask().await.unwrap_err().is_signed_out());
    // It does not go on asking.
    let refused = test.journal().len();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(test.journal().len(), refused);
    assert_eq!(heard.count(|e| *e == Event::SignedOut), 1);
}

#[tokio::test]
async fn signing_out_while_the_session_is_renewed_stays_signed_out() {
    let test = Test::new(http1).await;
    test.server.at.expire();
    *test.server.at.tokens_take.lock() = Duration::from_millis(100);
    let asking = tokio::spawn({
        let client = test.client.clone();
        async move { client.call("folders", "{}").await }
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(test.client.sign_out().await.unwrap());
    assert!(asking.await.unwrap().unwrap_err().is_signed_out());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(test.ring.session(), None);
    assert!(!test.client.is_signed_in().await.unwrap());
    assert!(test.server.at.is_over());
}

#[tokio::test]
async fn signing_out_works_offline() {
    let test = Test::new(http1).await;
    test.ask().await.unwrap();
    test.server.net.down().await;
    assert!(!test.client.sign_out().await.unwrap());
    assert_eq!(test.ring.session(), None);
    assert!(test.ask().await.unwrap_err().is_signed_out());
}

#[tokio::test]
async fn a_locked_keyring_is_not_signed_out_and_loses_nothing() {
    let test = Test::new(http1).await;
    test.ring.locked.store(true, Ordering::SeqCst);
    let failure = test.ask().await.unwrap_err();
    assert_eq!(failure.kind, "keyring");
    assert!(test.client.is_signed_in().await.is_err());
    test.ring.locked.store(false, Ordering::SeqCst);
    test.ask().await.unwrap();
    // It does not take the new pair, which is the only good one: it is used,
    // and kept later.
    test.server.at.expire();
    test.ring.locked.store(true, Ordering::SeqCst);
    test.ask().await.unwrap();
    assert_eq!(test.ring.access().as_deref(), Some("a1"));
    test.ring.locked.store(false, Ordering::SeqCst);
    until("it is kept", || test.ring.access().as_deref() == Some("a2")).await;
}

#[tokio::test]
async fn a_session_is_for_the_server_that_gave_it() {
    let test = Test::new(http1).await;
    let elsewhere = Stand::start().await;
    let client = Test::client(&elsewhere, &test.ring, &test.dir, http1);
    assert!(!client.is_signed_in().await.unwrap());
    assert!(
        client
            .call("folders", "")
            .await
            .unwrap_err()
            .is_signed_out()
    );
    assert_eq!(elsewhere.net.made(), 0);
    assert!(test.ring.session().is_some());
}

// ----- signing in ------------------------------------------------------------------

/// A browser that goes where it is sent.
async fn browse(url: &str) -> (u16, String) {
    let response = http1().build().unwrap().get(url).send().await.unwrap();
    (response.status().as_u16(), response.text().await.unwrap())
}

// The person's browser, which is not Envelope's connection: only on this computer.
#[allow(clippy::disallowed_methods)]
#[tokio::test]
async fn signing_in() {
    let test = Test::signed_out(http1).await;
    assert!(!test.client.is_signed_in().await.unwrap());
    let sign_in = test.client.sign_in().await.unwrap();
    let back = test.server.at.allow(sign_in.url());
    let port = url::Url::parse(&back).unwrap().port().unwrap();
    let pages = Pages::default();
    let browser = async {
        // A connection opened ahead that says nothing, the page's icon, and
        // an old tab: none of them is an answer.
        let _idle = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        assert_eq!(
            browse(&format!("http://127.0.0.1:{port}/favicon.ico"))
                .await
                .0,
            404
        );
        let old = back.replace("state=", "state=x");
        assert_eq!(browse(&old).await.0, 400);
        browse(&back).await
    };
    let (done, (status, page)) = tokio::join!(sign_in.finish(&pages), browser);
    done.unwrap();
    assert_eq!(status, 200);
    assert!(page.contains("You're signed in"), "{page}");
    assert!(test.client.is_signed_in().await.unwrap());
    test.ask().await.unwrap();
    // The computer's name goes with it, once.
    let name = if cfg!(target_os = "macos") {
        let mut asks = std::process::Command::new("scutil");
        let said = asks.args(["--get", "ComputerName"]).output().unwrap();
        String::from_utf8(said.stdout).unwrap()
    } else {
        std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap()
    };
    let given = test.server.at.asked.lock().clone();
    if name.trim() != "localhost" {
        assert_eq!(given["device_name"], name.trim());
    }
    test.server.at.expire();
    test.ask().await.unwrap();
    assert!(!test.server.at.asked.lock().contains_key("device_name"));
}

/// The system hands the app what its browser comes back with.
#[tokio::test]
async fn signing_in_on_a_phone() {
    let to = "io.github.burakgon.envelope:/signed-in";
    let test = Test::signed_out(http1).await;
    let sign_in = test.client.sign_in_to(to).unwrap();
    let back = test.server.at.allow(sign_in.url());
    assert!(back.starts_with(to), "{back}");
    // A page that was still open from before.
    let old = back.replace("state=", "state=x");
    let failure = test.client.sign_in_to(to).unwrap().finish(&old).await;
    assert_eq!(failure.unwrap_err().kind, "auth");
    assert!(!test.client.is_signed_in().await.unwrap());

    sign_in.finish(&back).await.unwrap();
    assert!(test.client.is_signed_in().await.unwrap());
    test.ask().await.unwrap();

    // The person says no.
    let test = Test::signed_out(http1).await;
    let sign_in = test.client.sign_in_to(to).unwrap();
    let back = test.server.at.allow(sign_in.url());
    let no = back.replace("code=", "error=access_denied&was=");
    let failure = sign_in.finish(&no).await.unwrap_err();
    assert_eq!(failure.kind, "cancelled");
    assert!(!test.client.is_signed_in().await.unwrap());
}

/// Android ends an app that nobody looks at, also while its person is at the
/// server's page. What that comes back with starts it anew.
#[tokio::test]
async fn a_sign_in_outlives_the_app_that_began_it() {
    let to = "io.github.burakgon.envelope:/signed-in";
    let test = Test::signed_out(http1).await;
    let sign_in = test.client.sign_in_to(to).unwrap();
    let back = test.server.at.allow(sign_in.url());
    let kept = serde_json::to_string(&sign_in.begun()).unwrap();
    drop(sign_in);

    let begun: Begun = serde_json::from_str(&kept).unwrap();
    // Of another one, or nobody's.
    assert!(!begun.is_answered_by(&back.replace("state=", "state=x")));
    assert!(!begun.is_answered_by("io.github.burakgon.envelope:/signed-in"));
    assert!(begun.is_answered_by(&back));
    test.client
        .sign_in_begun(begun)
        .finish(&back)
        .await
        .unwrap();
    assert!(test.client.is_signed_in().await.unwrap());
    test.ask().await.unwrap();
}

/// What comes back is there before Envelope is in front again, and that makes
/// new connections: what they were with the page of the browser over it, nobody
/// knows.
#[tokio::test]
async fn coming_to_the_front_does_not_break_a_sign_in_off() {
    let to = "io.github.burakgon.envelope:/signed-in";
    let test = Test::signed_out(http1).await;
    let _ = test.client.request("GET", "/healthz", None).await;
    let sign_in = test.client.sign_in_to(to).unwrap();
    let back = test.server.at.allow(sign_in.url());
    test.server.net.die();
    *test.server.at.tokens_take.lock() = Duration::from_millis(60);
    let signing = tokio::spawn(async move { sign_in.finish(&back).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    test.client.woke();
    signing.await.unwrap().unwrap();
    assert!(test.client.is_signed_in().await.unwrap());
}

#[tokio::test]
async fn a_sign_in_that_is_not_completed() {
    let test = Test::signed_out(http1).await;
    let go = async |change: &dyn Fn(String) -> String| {
        let sign_in = test.client.sign_in().await.unwrap();
        let back = change(test.server.at.allow(sign_in.url()));
        let pages = Pages::default();
        let (done, (_, page)) = tokio::join!(sign_in.finish(&pages), browse(&back));
        assert!(page.contains("Sign-in was not completed"), "{page}");
        assert!(!test.client.is_signed_in().await.unwrap());
        done.unwrap_err()
    };
    let without = |url: &str, name: &str| {
        let mut url = url::Url::parse(url).unwrap();
        let rest: Vec<(String, String)> = url
            .query_pairs()
            .into_owned()
            .filter(|(key, _)| key != name)
            .collect();
        url.query_pairs_mut().clear().extend_pairs(rest);
        url
    };
    // The person says no.
    let failure = go(&|url| {
        let mut url = without(&url, "code");
        url.query_pairs_mut().append_pair("error", "access_denied");
        url.into()
    })
    .await;
    assert_eq!(failure.kind, "cancelled");
    // Another server's code, or one of who knows whom: it goes nowhere.
    test.server.at.asked.lock().clear();
    let failure = go(&|url| {
        let mut url = without(&url, "iss");
        url.query_pairs_mut()
            .append_pair("iss", "https://envelope.example.com");
        url.into()
    })
    .await;
    assert!(failure.message.contains("https://envelope.example.com"));
    go(&|url| without(&url, "iss").into()).await;
    assert!(test.server.at.asked.lock().is_empty());
    // A code that is not for us.
    go(&|url| url.replace("code=c", "code=x")).await;
    // Nobody comes back.
    let sign_in = test.client.sign_in().await.unwrap();
    let failure = sign_in.finish(&Pages::default()).await.unwrap_err();
    assert_eq!(failure.kind, "cancelled");
}

// ----- calls -----------------------------------------------------------------------

#[tokio::test]
async fn the_connection_the_app_makes() {
    let test = Test::new(envelope_net::http).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    test.ask().await.unwrap();
    let file = test
        .client
        .upload_bytes("a.txt", vec![1; 10])
        .await
        .unwrap();
    assert_eq!(file.path, "upload:u1/a.txt");
}

/// The number of the run that this is the answer of.
fn count(reply: Result<Reply, Failure>) -> u64 {
    let answer: Value = serde_json::from_str(&reply.unwrap().json).unwrap();
    answer["count"].as_u64().unwrap()
}

#[tokio::test]
async fn a_change_is_made_once_however_often_it_is_asked_for() {
    let test = Test::new(http1).await;
    let send = || test.client.call("send", "{\"delayMs\":0}");
    let ran = || test.server.at.ran.lock().len();
    let next = |turn| test.server.at.turns.lock().push_back(turn);

    // Its answer is lost, and once more: in the end it is that of the first.
    next(Turn::BreaksOff);
    next(Turn::BreaksOff);
    assert_eq!((count(send().await), ran()), (1, 1));
    // The connection ends before anything came back.
    test.server.net.deaf(true);
    let sending = tokio::spawn({
        let client = test.client.clone();
        async move { client.call("send", "{}").await }
    });
    until("it arrives", || ran() == 2).await;
    test.server.net.deaf(false);
    test.server.net.cut();
    assert_eq!((count(sending.await.unwrap()), ran()), (2, 2));
    // Something on the way answers, which cannot know.
    next(Turn::Say(502, "<html>"));
    assert_eq!((count(send().await), ran()), (3, 3));
    // The server says itself that it is busy.
    let busy = "{\"message\":\"…\",\"kind\":\"network\"}";
    next(Turn::Say(503, busy));
    next(Turn::Say(503, busy));
    assert_eq!((count(send().await), ran()), (4, 4));
    // Two of the same are two.
    assert_eq!((count(send().await), ran()), (5, 5));

    // No connection at all: it waits a moment for one. (On one that ends just
    // as something is sent on it, nobody knows again: these have none yet.)
    let fresh = || Test::client(&test.server, &test.ring, &test.dir, http1);
    test.server.net.down().await;
    let net = test.server.net.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        net.up().await;
    });
    fresh().call("send", "{\"delayMs\":0}").await.unwrap();
    assert_eq!(ran(), 6);
    // And for none it does not wait for long.
    test.server.net.down().await;
    let failure = fresh().call("send", "{}").await.unwrap_err();
    assert!(failure.is_network() && failure.unsent, "{failure:?}");
}

#[tokio::test]
async fn what_may_have_been_done_is_not_said_to_have_failed() {
    let test = Test::new(http1).await;
    let ran = || test.server.at.ran.lock().len();
    let ask = |command: &'static str, key: Option<&'static str>| {
        let client = test.client.clone();
        test.server.net.deaf(true);
        tokio::spawn(async move { client.call_as(command, "{\"id\":1}", key).await })
    };
    // The server does it, and is gone before it can say so.
    let gone_after = async |number: usize| {
        until("it arrives", || ran() == number).await;
        test.server.net.down().await;
        test.server.net.deaf(false);
    };

    // Whoever keeps the change hears soon that it is open, though the last
    // tries did not even get out. Asked for later it is not made again.
    let key = Some("k1");
    let began = Instant::now();
    let asking = ask("set_flags", key);
    gone_after(1).await;
    let failure = asking.await.unwrap().unwrap_err();
    assert!(failure.is_network() && !failure.unsent, "{failure:?}");
    assert!(began.elapsed() < pace().remembered);
    assert!(!test.client.is_online());
    test.server.net.up().await;
    let again = test.client.call_as("set_flags", "{\"id\":1}", key).await;
    assert_eq!((count(again), ran()), (1, 1));

    // All others are asked for longer than anybody would wait, and as soon as
    // the server is back.
    let asking = ask("send", None);
    gone_after(2).await;
    tokio::time::sleep(pace().patience + pace().longest_wait * 2).await;
    assert!(!asking.is_finished() && !test.client.is_online());
    test.server.net.up().await;
    assert_eq!((count(asking.await.unwrap()), ran()), (2, 2));

    // Until the server would not remember it.
    let asking = ask("send", None);
    gone_after(3).await;
    let failure = asking.await.unwrap().unwrap_err();
    assert_eq!((failure.kind.as_str(), failure.unsent), ("unsure", false));
}

#[tokio::test]
async fn a_command_that_only_reads_is_asked_again() {
    for http in [http1, http2] {
        let test = Test::new(http).await;
        test.server.at.turns.lock().push_back(Turn::BreaksOff);
        assert_eq!(test.ask().await.unwrap()["count"], 2);
        let bad = Turn::Say(502, "<html>Bad gateway</html>");
        test.server.at.turns.lock().push_back(bad);
        test.ask().await.unwrap();
        // What the server answers itself is the answer.
        for (status, kind) in [(400, "invalid"), (404, "notFound"), (500, "error")] {
            let body = format!("{{\"message\":\"No.\",\"kind\":\"{kind}\"}}").leak();
            test.server
                .at
                .turns
                .lock()
                .push_back(Turn::Say(status, body));
            let failure = test.ask().await.unwrap_err();
            assert_eq!(
                (failure.message.as_str(), failure.kind.as_str()),
                ("No.", kind)
            );
        }
        test.server.at.turns.lock().push_back(Turn::Answer(
            "{\"err\":{\"message\":\"Wrong password.\",\"kind\":\"auth\"}}".into(),
        ));
        assert_eq!(test.ask().await.unwrap_err().kind, "auth");
    }
}

#[tokio::test]
async fn a_slow_command_may_take_its_time() {
    let test = Test::new(http1).await;
    // Longer than any pause that is allowed, but never silent.
    let slow = Turn::Slowly(pace().pause * 2);
    test.server.at.turns.lock().push_back(slow);
    assert_eq!(test.ask().await.unwrap()["command"], "folders");
}

#[tokio::test]
async fn requests_do_not_wait_on_a_dead_connection() {
    let test = Test::new(http2).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    test.ask().await.unwrap();
    assert_eq!(test.server.net.made(), 1, "HTTP/2 needs one connection");
    // Another network: the old connection is dead and does not say so.
    test.server.net.die();
    let asking = tokio::spawn({
        let client = test.client.clone();
        async move { client.call("folders", "{}").await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    let began = Instant::now();
    test.client.network_changed();
    asking.await.unwrap().unwrap();
    assert!(began.elapsed() < Duration::from_millis(350));
    until("the stream again", || heard.hellos() == 2).await;
    // After a sleep nobody even looks.
    test.server.net.die();
    test.client.woke();
    let began = Instant::now();
    test.ask().await.unwrap();
    assert!(began.elapsed() < Duration::from_millis(100));
    until("the stream once more", || heard.hellos() == 3).await;
}

#[tokio::test]
async fn an_ai_run_streams_and_can_be_cancelled() {
    let test = Test::new(http2).await;
    let words = Mutex::new(Vec::new());
    let run = |prompt: &str| {
        let task = json!({ "prompt": prompt }).to_string();
        let words = &words;
        let client = test.client.clone();
        async move {
            client
                .ai_run(&task, move |event| {
                    let event: Value = serde_json::from_str(event.get()).unwrap();
                    words
                        .lock()
                        .push(event["text"].as_str().unwrap().to_owned());
                })
                .await
        }
    };
    assert_eq!(run("so many words").await.unwrap(), "so many words");
    assert_eq!(*words.lock(), ["so", "many", "words"]);
    // It ends when nobody listens any more.
    let left = tokio::time::timeout(Duration::from_millis(60), run("on forever")).await;
    assert!(left.is_err());
    until("the server stops", || {
        test.server.at.ai_runs.load(Ordering::SeqCst) == 0
    })
    .await;
    // Half an answer is none, and a run that costs money is not run twice.
    words.lock().clear();
    assert!(run("it breaks").await.unwrap_err().is_network());
    assert_eq!(*words.lock(), ["it", "breaks"]);
}

#[tokio::test]
async fn routes_about_the_account() {
    let test = Test::new(http1).await;
    let devices = test
        .client
        .request("GET", "/api/devices", None)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&devices).unwrap()[0]["id"],
        "d1"
    );
    let body = Some("{\"focused\":true,\"stream\":\"s1\"}");
    let nothing = test.client.request("POST", "/api/presence", body).await;
    assert_eq!(nothing.unwrap(), "null");
    // Nothing else can be reached this way.
    for path in [
        "/oauth/token",
        "https://example.com/",
        "/api/../oauth/token",
        "api",
    ] {
        assert_eq!(
            test.client
                .request("GET", path, None)
                .await
                .unwrap_err()
                .kind,
            "invalid"
        );
    }
    for command in ["", "Folders", "../devices", "folders?x=1"] {
        assert_eq!(
            test.client.call(command, "").await.unwrap_err().kind,
            "unknown"
        );
    }
}

// ----- events ----------------------------------------------------------------------

#[tokio::test]
async fn nothing_that_happens_is_missed_or_heard_twice() {
    for http in [http1, http2] {
        let test = Test::new(http).await;
        let heard = test.listen(None);
        until("the stream", || heard.hellos() == 1).await;
        let say = |n: u64| {
            test.server
                .at
                .say("engine", &json!({ "type": "x", "n": n }))
        };
        for n in 0..200 {
            say(n);
            match n % 50 {
                // It breaks off, in the middle of things.
                20 => test.server.net.cut(),
                40 => test.server.net.die(),
                45 => test.client.woke(),
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        until("everything", || heard.numbers().len() >= 200).await;
        assert_eq!(heard.numbers(), (0..200).collect::<Vec<_>>());
        assert_eq!(heard.count(|e| *e == Event::Reset), 0);
        assert_eq!(test.server.at.streams.lock()[0], None);
        let ids: Vec<_> = heard
            .0
            .lock()
            .iter()
            .filter_map(|(id, _)| id.clone())
            .collect();
        assert_eq!(ids.last().unwrap(), "e1.200");
    }
}

#[tokio::test]
async fn a_server_that_started_again_says_that_all_may_be_stale() {
    let test = Test::new(http1).await;
    // As this app did, some time ago.
    let heard = test.listen(Some("e1.0"));
    until("the stream", || heard.hellos() == 1).await;
    assert_eq!(heard.count(|e| *e == Event::Reset), 0);
    test.server.at.say("engine", &json!({ "n": 1 }));
    test.server.at.say(
        "setting",
        &json!({ "key": "theme", "value": "dark", "from": "d2" }),
    );
    // One nobody knows yet is passed over.
    test.server.at.say("tomorrow", &json!({}));
    test.server
        .at
        .say("connect", &json!({ "state": "s", "ok": {} }));
    until("all of it", || {
        heard.count(|e| matches!(e, Event::Connect(_))) == 1
            && heard.count(|e| matches!(e, Event::Setting(s) if s.contains("dark"))) == 1
            && heard.numbers() == [1]
    })
    .await;
    test.server.at.restart();
    test.server.net.cut();
    until("the reset", || heard.count(|e| *e == Event::Reset) == 1).await;
    assert_eq!(
        test.server.at.streams.lock().last().unwrap().as_deref(),
        Some("e1.4")
    );
    test.server.at.say("engine", &json!({ "n": 2 }));
    until("it goes on", || heard.numbers() == [1, 2]).await;
    test.server.net.cut();
    until("the third stream", || heard.hellos() == 3).await;
    assert_eq!(heard.count(|e| *e == Event::Reset), 1);
}

#[tokio::test]
async fn a_stream_that_falls_silent_is_given_up() {
    let test = Test::new(http1).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    // While the server says that it is there, it stays.
    tokio::time::sleep(pace().quiet * 2).await;
    assert_eq!(heard.hellos(), 1);
    test.server.at.silent.store(true, Ordering::SeqCst);
    let began = Instant::now();
    until("a new stream", || heard.hellos() == 2).await;
    assert!(began.elapsed() >= pace().quiet - Duration::from_millis(60));
}

#[tokio::test]
async fn a_change_of_the_network_leaves_a_good_connection_alone() {
    let test = Test::new(http2).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    for _ in 0..3 {
        test.client.network_changed();
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    assert_eq!((heard.hellos(), test.server.net.made()), (1, 1));
}

#[tokio::test]
async fn the_end_of_a_token_is_not_the_end_of_the_session() {
    let test = Test::new(http2).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    test.server.at.say("engine", &json!({ "n": 1 }));
    until("the first", || heard.numbers() == [1]).await;
    // After an hour, as the server sees it.
    test.server.at.expire();
    test.server.at.say_bye();
    test.server.at.say("engine", &json!({ "n": 2 }));
    until("the next stream", || heard.hellos() == 2).await;
    until("the second", || heard.numbers() == [1, 2]).await;
    assert_eq!(test.renewals(), 1);
    assert_eq!(heard.count(|e| *e == Event::SignedOut), 0);
    assert_eq!(heard.count(|e| *e == Event::Reset), 0);
}

#[tokio::test]
async fn a_server_that_sends_everybody_away_is_not_overrun() {
    let test = Test::new(http1).await;
    let heard = test.listen(None);
    until("the stream", || heard.hellos() == 1).await;
    let streams = || test.server.at.streams.lock().len();
    let before = streams();
    // Every stream ends as soon as it began.
    let net = test.server.net.clone();
    let cutting = tokio::spawn(async move {
        loop {
            net.cut();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    cutting.abort();
    assert!(streams() - before < 25, "{} streams", streams() - before);
    until("it comes back", || test.client.is_online()).await;
}

#[tokio::test]
async fn the_phone_is_quiet_while_a_window_is_in_front() {
    let test = Test::new(http2).await;
    let heard = test.listen(None);
    let told = || -> Vec<(String, bool)> {
        let presence = test.server.at.presence.lock();
        let one = |p: &Value| {
            let stream = p["stream"].as_str().unwrap().to_owned();
            (stream, p["focused"].as_bool().unwrap())
        };
        presence.iter().map(one).collect()
    };
    until("the stream", || heard.hellos() == 1).await;
    until("nobody looks", || told() == [("s1".into(), false)]).await;
    test.client.in_front(true);
    until("somebody does", || told().len() == 2).await;
    // From one window to the next.
    test.client.in_front(false);
    test.client.in_front(true);
    tokio::time::sleep(Duration::from_millis(80)).await;
    // The next stream is told, too.
    test.server.net.cut();
    until("the next stream", || {
        told().last() == Some(&("s2".into(), true))
    })
    .await;
    test.client.in_front(false);
    until("gone", || told().last() == Some(&("s2".into(), false))).await;
    let still: Vec<_> = told()
        .into_iter()
        .filter(|t| *t == ("s1".into(), false))
        .collect();
    assert_eq!(still.len(), 1, "the focus was only on its way");
}

// ----- files -----------------------------------------------------------------------

/// Bytes that are not the same anywhere.
fn data(size: usize) -> Vec<u8> {
    (0..size as u32)
        .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
        .take(size)
        .collect()
}

#[tokio::test]
async fn an_upload_that_breaks_off_is_sent_again() {
    for http in [http1, http2] {
        let test = Test::new(http).await;
        let file = test.dir.join("Übersicht 50%.pdf");
        let content = data(3_000_000);
        std::fs::write(&file, &content).unwrap();
        test.server.at.uploads_break.lock().push_back(1_000_000);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let progress = seen.clone();
        let sent = test
            .client
            .upload(&file, move |done, of| progress.lock().push((done, of)))
            .await
            .unwrap();
        assert_eq!(sent.path, "upload:u1/Übersicht 50%.pdf");
        assert_eq!(sent.size, content.len() as u64);
        let uploads = test.server.at.uploads.lock();
        assert_eq!(uploads.len(), 1);
        assert!(uploads[0].1 == content, "it arrived as something else");
        let seen = seen.lock();
        assert_eq!(seen.last(), Some(&(3_000_000, 3_000_000)));
        assert_eq!(seen.iter().filter(|(done, _)| *done == 0).count(), 2);
    }
}

#[tokio::test]
async fn uploads_that_cannot_be() {
    let test = Test::new(http1).await;
    let upload = |path: PathBuf| {
        let client = test.client.clone();
        async move { client.upload(&path, |_, _| {}).await }
    };
    assert!(
        !upload(test.dir.join("missing"))
            .await
            .unwrap_err()
            .is_network()
    );
    assert_eq!(upload(test.dir.clone()).await.unwrap_err().kind, "invalid");
    // One the server would not take is not sent, the largest one is.
    let large = test.dir.join("large.bin");
    let size = |size| {
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(size).unwrap();
    };
    size(crate::LARGEST_FILE + 1);
    let failure = upload(large.clone()).await.unwrap_err();
    let said = serde_json::to_value(&failure).unwrap();
    assert_eq!(
        (&said["kind"], &said["file"], &said["unsent"]),
        (&json!("tooLarge"), &json!("large.bin"), &json!(true))
    );
    assert!(test.server.at.uploads.lock().is_empty());
    size(crate::LARGEST_FILE);
    assert_eq!(
        upload(large.clone()).await.unwrap().size,
        crate::LARGEST_FILE
    );
    // What the server has against one is passed on.
    test.server.at.uploads_full.store(true, Ordering::Relaxed);
    let failure = upload(large).await.unwrap_err();
    assert_eq!(
        (failure.kind.as_str(), failure.message.as_str()),
        ("tooLarge", "Too much is waiting.")
    );
    test.server.at.uploads_full.store(false, Ordering::Relaxed);
    test.server.at.uploads.lock().clear();
    // Bytes that are no file, and no bytes.
    let sent = test
        .client
        .upload_bytes("image.png", data(10))
        .await
        .unwrap();
    assert_eq!(sent.filename, "image.png");
    test.client
        .upload_bytes("empty.txt", Vec::new())
        .await
        .unwrap();
    let uploads = test.server.at.uploads.lock();
    assert_eq!((uploads[0].1.len(), uploads[1].1.len()), (10, 0));
}

#[tokio::test]
async fn a_download_goes_on_where_it_broke_off() {
    for http in [http1, http2] {
        let test = Test::new(http).await;
        let content = data(500_000);
        let files = &test.server.at.files;
        files.lock().insert("f1/plan b.pdf".into(), content.clone());
        test.server
            .at
            .downloads_break
            .lock()
            .extend([100_000, 50_000, 1, 200_000]);
        let target = test.dir.join("plan.pdf");
        std::fs::write(&target, "the one before").unwrap();
        test.client
            .download("f1/plan%20b.pdf", &target, true)
            .await
            .unwrap();
        assert!(
            std::fs::read(&target).unwrap() == content,
            "it is something else now"
        );
        let ranges: Vec<_> = test
            .server
            .at
            .fetched
            .lock()
            .iter()
            .map(|(_, r)| r.clone())
            .collect();
        let range = |from: usize| Some(format!("bytes={from}-"));
        assert_eq!(
            ranges,
            [
                None,
                range(100_000),
                range(150_000),
                range(150_001),
                range(350_001)
            ]
        );
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // One that does not work out leaves everything as it was.
        std::fs::write(&target, "the one before").unwrap();
        for file in [
            "f1/gone.pdf",
            "f1/../../oauth",
            "f1",
            "../x",
            "f1/a?b",
            "f1/",
        ] {
            let failure = test
                .client
                .download(file, &target, false)
                .await
                .unwrap_err();
            assert_eq!(failure.kind, "notFound", "{file}");
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"the one before");
        assert_eq!(std::fs::read_dir(&test.dir).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn a_file_that_changed_meanwhile_is_not_put_together_from_two() {
    let test = Test::new(http1).await;
    let files = &test.server.at.files;
    files.lock().insert("f1/a.txt".into(), vec![1; 1000]);
    test.server.at.downloads_break.lock().push_back(500);
    let target = test.dir.join("a.txt");
    let client = test.client.clone();
    let fetching = tokio::spawn({
        let target = target.clone();
        async move { client.download("f1/a.txt", &target, false).await }
    });
    until("the first half", || {
        !test.server.at.fetched.lock().is_empty()
    })
    .await;
    files.lock().insert("f1/a.txt".into(), vec![2; 1000]);
    fetching.await.unwrap().unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), vec![2; 1000]);
}

#[tokio::test]
async fn pictures_are_fetched_once() {
    let test = Test::new(http2).await;
    let picture = data(5000);
    let fetched = || test.server.at.fetched.lock().len();
    let put = |path: &str| {
        let files = &test.server.at.files;
        files.lock().insert(path.into(), picture.clone());
    };
    put("inline/7/logo@example.com");
    put("attachment/3?v=u1-100");
    put("attachment/3?v=u1-200");
    put("attachment/4");

    // Twenty at once, as a message with the same picture in it twenty times.
    let show = || test.client.inline(7, "logo@example.com", Some("u1-100"));
    for picture in futures::future::join_all((0..20).map(|_| show())).await {
        let picture = picture.unwrap();
        assert_eq!(picture.mime, "image/png");
        assert_eq!(std::fs::read(picture.path).unwrap(), data(5000));
    }
    assert_eq!(fetched(), 1);
    // The number of an attachment means another one later.
    test.client.attachment(3, Some("u1-100")).await.unwrap();
    test.client.attachment(3, Some("u1-200")).await.unwrap();
    test.client.attachment(3, Some("u1-100")).await.unwrap();
    assert_eq!(fetched(), 3);
    // Without saying which one it is, it is asked whether it is still good.
    let first = test.client.attachment(4, None).await.unwrap();
    assert_eq!(test.client.attachment(4, None).await.unwrap(), first);
    assert_eq!(fetched(), 5);
    let changed = &test.server.at.files;
    changed.lock().insert("attachment/4".into(), vec![9; 9]);
    let second = test.client.attachment(4, None).await.unwrap();
    assert_eq!(std::fs::read(&second.path).unwrap(), vec![9; 9]);

    // Offline and after a new start, what was seen is there.
    test.server.net.down().await;
    let again = Test::client(&test.server, &test.ring, &test.dir, http2);
    again
        .inline(7, "logo@example.com", Some("u1-100"))
        .await
        .unwrap();
    assert_eq!(again.attachment(4, None).await.unwrap(), second);
    assert!(
        again
            .attachment(3, Some("u1-300"))
            .await
            .unwrap_err()
            .is_network()
    );
    // And for the next person it is not.
    again.sign_out().await.unwrap();
    assert!(!test.dir.join("cache").exists());
}

#[tokio::test]
async fn the_cache_lets_go_of_what_was_used_longest_ago() {
    let test = Test::new(http1).await;
    let files = &test.server.at.files;
    // 100 KB fit, of these nine.
    for id in 0..20 {
        files
            .lock()
            .insert(format!("attachment/{id}?v=1"), data(11_000));
    }
    let show = |id: i64| test.client.attachment(id, Some("1"));
    for id in 0..9 {
        let file = show(id).await.unwrap();
        // Some time passes.
        let about = file.path.with_file_name(".about");
        let then = std::time::SystemTime::now() - Duration::from_secs(1_000_000 - id as u64 * 1000);
        std::fs::File::options()
            .append(true)
            .open(about)
            .unwrap()
            .set_modified(then)
            .unwrap();
    }
    assert_eq!(test.server.at.fetched.lock().len(), 9);
    // The first one is looked at again, and is not the oldest any more.
    show(0).await.unwrap();
    let last = show(9).await.unwrap();
    assert!(last.path.exists());
    let fetched = |id: i64| {
        let path = format!("attachment/{id}?v=1");
        test.server
            .at
            .fetched
            .lock()
            .iter()
            .filter(|(p, _)| *p == path)
            .count()
    };
    show(0).await.unwrap();
    show(8).await.unwrap();
    assert_eq!((fetched(0), fetched(8)), (1, 1));
    show(1).await.unwrap();
    assert_eq!(fetched(1), 2);
}

// ----- commands with files of this computer ---------------------------------------

#[tokio::test]
async fn files_of_this_computer_go_where_commands_need_them() {
    let test = Test::new(http1).await;
    let here = |name: &str| test.dir.join(name).to_string_lossy().into_owned();
    std::fs::write(here("a.eml"), "one").unwrap();
    std::fs::write(here("b.eml"), "two").unwrap();
    std::fs::create_dir(here("folder")).unwrap();
    let seen = Mutex::new(HashMap::new());
    let progress = |path: &str, done: u64, of: u64| {
        seen.lock().insert(path.to_owned(), (done, of));
    };
    let run = async |command: &str, args: Value| {
        let answer = test
            .client
            .run(command, &args.to_string(), Some("k"), &progress)
            .await?;
        Ok::<Value, Failure>(serde_json::from_str(&answer).unwrap())
    };

    // Picked files are sent, and are called by where they are from then on.
    let args = json!({ "paths": [here("a.eml"), here("folder"), here("b.eml")] });
    let infos = run("file_info", args).await.unwrap();
    assert_eq!(infos[0]["path"], "upload:u1/a.eml");
    assert_eq!(infos[1]["filename"], "b.eml");
    assert_eq!(infos.as_array().unwrap().len(), 2);
    assert_eq!(seen.lock()[&here("a.eml")], (3, 3));
    // It is still here, to be looked at.
    let sent = |path| test.client.sent(path);
    assert_eq!(sent("upload:u2/b.eml"), Some(here("b.eml").into()));
    assert_eq!(sent("upload:u3/b.eml"), None);

    let said = run(
        "folder_import",
        json!({ "id": 3, "paths": [here("a.eml"), "upload:u2/b.eml"] }),
    );
    let said = said.await.unwrap();
    assert_eq!(
        said["args"],
        json!({ "id": 3, "paths": ["upload:u3/a.eml", "upload:u2/b.eml"] })
    );

    // A draft, whose text is passed on as it is.
    let draft = json!({ "id": null, "upload": true, "data": {
        "subject": "Übersicht", "html": "<p>1.50</p>",
        "attachments": [
            { "path": here("b.eml"), "filename": "b.eml" },
            { "path": "upload:u1/a.eml", "filename": "a.eml" },
            { "attachmentId": 7, "path": null, "filename": "c" },
        ],
    }});
    let mut expected = draft.clone();
    expected["data"]["attachments"][0]["path"] = "upload:u4/b.eml".into();
    assert_eq!(run("save_draft", draft).await.unwrap()["args"], expected);
    let plain = json!({ "id": 1, "upload": false, "data": { "subject": "" } });
    assert_eq!(
        run("save_draft", plain.clone()).await.unwrap()["args"],
        plain
    );

    // What is written comes to where it was wanted.
    let files = &test.server.at.files;
    files.lock().insert("f1/key.asc".into(), b"secret".to_vec());
    let turn = Turn::Answer("{\"ok\":null,\"download\":\"f1/key.asc\"}".into());
    test.server.at.turns.lock().push_back(turn);
    let args =
        json!({ "fingerprint": "F", "secret": true, "passphrase": null, "path": here("key.asc") });
    assert_eq!(run("crypto_export_file", args).await.unwrap(), Value::Null);
    let sent = test.server.at.ran.lock().last().unwrap().1.clone();
    assert_eq!(sent["path"], "download:key.asc");
    assert_eq!(std::fs::read(here("key.asc")).unwrap(), b"secret");
    // An export that was stopped wrote nothing.
    let turn = Turn::Answer("{\"ok\":{\"cancelled\":true}}".into());
    test.server.at.turns.lock().push_back(turn);
    let args = json!({ "id": 1, "path": here("all.mbox") });
    run("folder_export", args).await.unwrap();
    assert!(!test.dir.join("all.mbox").exists());

    // Attachments, into a folder where one name is taken.
    files.lock().insert("attachment/1".into(), vec![1]);
    files.lock().insert("attachment/2".into(), vec![2]);
    std::fs::write(test.dir.join("folder/1"), "mine").unwrap();
    let args = json!({ "ids": [1, 2, 1], "dir": here("folder") });
    let written = run("attachments_save_all", args).await.unwrap();
    let there = |name: &str| here(&format!("folder/{name}"));
    assert_eq!(written, json!([there("1 (2)"), there("2"), there("1 (3)")]));
    assert_eq!(std::fs::read(there("1")).unwrap(), b"mine");
    assert_eq!(std::fs::read(there("1 (3)")).unwrap(), [1]);
    run("attachment_save", json!({ "id": 2, "target": here("two") }))
        .await
        .unwrap();
    assert_eq!(std::fs::read(here("two")).unwrap(), [2]);

    // Everything else goes as it came.
    assert_eq!(
        run("folders", json!({})).await.unwrap()["command"],
        "folders"
    );
}
