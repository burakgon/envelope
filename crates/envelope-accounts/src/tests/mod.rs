//! The whole crate against a real PostgreSQL, by its routes, as browsers,
//! providers and agents use it, and as those do who mean harm.
//!
//! Or against Aurora DSQL, when `ENVELOPE_TEST_DSQL` is the endpoint of a
//! cluster and AWS's usual variables say who may sign in there as `admin`. The
//! tests then take turns in the schema `accounts_test`, which they empty every
//! time and `nothing_is_left` removes in the end:
//!
//!     export AWS_PROFILE=… ENVELOPE_TEST_DSQL=<cluster>.dsql.<region>.on.aws
//!     cargo test -p envelope-accounts
//!     cargo test -p envelope-accounts -- --ignored nothing_is_left

mod directory;
mod dsql;
mod invites;
mod log;
mod oauth;
mod oidc;
mod passkeys;
mod people;

use std::collections::BTreeMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub use dsql::address as dsql_address;
pub use log::{Statement, listen};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{self, ConnectInfo, State};
use axum::middleware::from_fn;
use axum::routing::delete;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use envelope_cloud::{Result, Who};
use http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE, USER_AGENT};
use http::{HeaderMap, HeaderName, Method, Request, StatusCode};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;
use wiremock::MockServer;

use crate::oidc::Endpoints;
use crate::people::NewPerson;
use crate::state::Outside;
use crate::store::{ask, transaction};
use crate::{Accounts, Config, ProviderClient, SameOrigin, SignUps, secret};

pub const ORIGIN: &str = "https://envelope.example";
const FIREFOX: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:145.0) Gecko/20100101 Firefox/145.0";

/// A PostgreSQL of our own, on a socket in a directory of its own. It ends,
/// and its directory goes, when the process of the tests does, however that
/// comes: the shell that started it waits on a pipe that closes then.
struct Cluster {
    directory: PathBuf,
    /// Its input is the pipe.
    _shell: Child,
}

fn cluster() -> Option<&'static Cluster> {
    static CLUSTER: OnceLock<Option<Cluster>> = OnceLock::new();
    CLUSTER
        .get_or_init(|| match start_cluster() {
            Ok(cluster) => Some(cluster),
            Err(why) => {
                eprintln!(
                    "SKIPPED: the tests of envelope-accounts that need a database need \
                     PostgreSQL's initdb and postgres: {why}"
                );
                None
            }
        })
        .as_ref()
}

fn start_cluster() -> Result<Cluster, String> {
    let bin = postgres_binaries().ok_or("they are not in PATH or /usr/lib/postgresql/*/bin")?;
    let directory = tempfile::Builder::new()
        .prefix("envelope-pg-")
        .tempdir()
        .map_err(|e| e.to_string())?
        .keep();
    if let Err(why) = empty_cluster(&bin.join("initdb"), &directory.join("data")) {
        let _ = std::fs::remove_dir_all(&directory);
        return Err(why);
    }
    let log = std::fs::File::create(directory.join("log")).map_err(|e| e.to_string())?;
    let shell = Command::new("sh")
        .arg("-c")
        .arg(
            "\"$1\" -D \"$2/data\" -k \"$2\" -c listen_addresses= -c fsync=off \
             -c synchronous_commit=off -c full_page_writes=off -c max_connections=1000 \
             </dev/null & \
             server=$!; read -r _; kill -INT $server; wait $server; rm -rf \"$2\"",
        )
        .arg("sh")
        .arg(bin.join("postgres"))
        .arg(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| e.to_string())?;
    for _ in 0..200 {
        if directory.join(".s.PGSQL.5432").exists() {
            return Ok(Cluster {
                directory,
                _shell: shell,
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("it did not start".into())
}

/// What `initdb` makes, at `data`. It takes a quarter of a second, and where
/// every test is a process (cargo-nextest), each needs one: so the first is
/// kept beside the program of the tests, for the others to copy.
fn empty_cluster(initdb: &Path, data: &Path) -> Result<(), String> {
    let copy = |from: &Path, to: &Path| {
        let done = Command::new("cp").arg("-R").args([from, to]).status();
        done.is_ok_and(|status| status.success())
    };
    let kept = std::env::current_exe().ok().zip(initdb.metadata().ok());
    let kept = kept.and_then(|(program, about)| {
        // Another PostgreSQL makes another.
        let made = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
        let name = format!("initdb-{}-{}", made.ok()?.as_secs(), about.len());
        Some(program.with_file_name(name))
    });
    if kept
        .as_ref()
        .is_some_and(|kept| kept.exists() && copy(kept, data))
    {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(data);
    let made = Command::new(initdb)
        .args(["--no-sync", "--username=envelope", "--auth=trust"])
        .args(["--encoding=UTF8", "--locale=C", "-D"])
        .arg(data)
        .output()
        .map_err(|e| e.to_string())?;
    if !made.status.success() {
        return Err(String::from_utf8_lossy(&made.stderr).into_owned());
    }
    // It is there at once, whole, and only one of those that begin together
    // puts it there.
    if let Some(kept) = kept.filter(|kept| !kept.exists()) {
        let ours = kept.with_extension(std::process::id().to_string());
        if !copy(data, &ours) || std::fs::rename(&ours, &kept).is_err() {
            let _ = std::fs::remove_dir_all(&ours);
        }
    }
    Ok(())
}

fn postgres_binaries() -> Option<PathBuf> {
    let has_both = |at: &Path| at.join("initdb").is_file() && at.join("postgres").is_file();
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .find(|at| has_both(at))
        .or_else(|| {
            // Debian keeps them out of the way.
            let versions = std::fs::read_dir("/usr/lib/postgresql").ok()?;
            versions
                .filter_map(|entry| Some(entry.ok()?.path().join("bin")))
                .find(|at| has_both(at))
        })
}

/// The address of a database that nobody has used, in our own PostgreSQL.
async fn new_database() -> Option<String> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let cluster = cluster()?;
    let address = |name: &str| {
        format!(
            "postgres://envelope@localhost/{name}?host={}",
            cluster.directory.display()
        )
    };
    let mut admin = None;
    for _ in 0..100 {
        match PgConnection::connect(&address("postgres")).await {
            Ok(connection) => {
                admin = Some(connection);
                break;
            }
            // Still starting.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let mut admin = admin.expect("PostgreSQL takes connections");
    let name = format!("test{}", NEXT.fetch_add(1, Ordering::Relaxed));
    sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut admin)
        .await
        .unwrap();
    Some(address(&name))
}

/// The server and what is around it: a database of its own, a Google and a
/// Microsoft, and the sites that describe agents.
pub struct World {
    pub accounts: Accounts,
    router: axum::Router,
    pub outside: MockServer,
    _keys: tempfile::NamedTempFile,
    /// Of the tests that share one database.
    _turn: Option<dsql::Turn>,
}

/// Whatever a test was about: nothing of it that opens a door is in the log.
impl Drop for World {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            log::check();
        }
    }
}

/// Runs a test in a world of its own; without PostgreSQL there is none, and
/// the test only says so.
macro_rules! world {
    () => {
        world!(crate::SignUps::Open)
    };
    ($sign_ups:expr) => {
        match crate::tests::World::new($sign_ups).await {
            Some(world) => world,
            None => return,
        }
    };
}
use world;

async fn remove_agent(
    State(accounts): State<Accounts>,
    headers: HeaderMap,
    extract::Path(id): extract::Path<Uuid>,
) -> Result<StatusCode> {
    accounts.remove_agent(&headers, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks what the tests themselves ask the database.
const NOT_COUNTED: &str = "/* test */ ";

impl World {
    pub async fn new(sign_ups: SignUps) -> Option<World> {
        log::listen();
        let (database, turn) = match dsql::address() {
            Some(address) => (address, Some(dsql::turn().await)),
            None => (new_database().await?, None),
        };
        let mut keys = tempfile::NamedTempFile::new().unwrap();
        keys.write_all(STANDARD.encode([7; 32]).as_bytes()).unwrap();
        let outside = MockServer::start().await;
        let provider = |name: &str| Endpoints {
            authorize: format!("https://{name}.example/authorize"),
            token: format!("{}/{name}/token", outside.uri()),
            keys: format!("{}/{name}/keys", outside.uri()),
            issuer: match name {
                "google" => "https://accounts.google.com".into(),
                _ => "https://login.microsoftonline.com/{tenantid}/v2.0".into(),
            },
        };
        let client = |name: &str| {
            Some(ProviderClient {
                id: format!("{name}-client"),
                secret: format!("{name}-secret"),
            })
        };
        let accounts = Accounts::with(
            Config {
                public_url: ORIGIN.parse().unwrap(),
                database,
                keys: format!("file:{}", keys.path().display()),
                cell: "main".into(),
                sign_ups,
                google: client("google"),
                microsoft: client("microsoft"),
                cloudflare: false,
                version: "1.2.3".into(),
            },
            Outside {
                google: provider("google"),
                microsoft: provider("microsoft"),
                documents: Some(outside.uri().parse().unwrap()),
                ..Outside::new("1.2.3").unwrap()
            },
        )
        .await
        .unwrap();
        if turn.is_some() {
            dsql::empty(&accounts.store).await;
        }
        // As the server does it, which has the agent's mail to stop, too.
        let its_own = Router::new()
            .route("/api/agents/{id}", delete(remove_agent))
            .layer(SameOrigin::new(&accounts.config.public_url))
            .layer(from_fn(crate::to_the_end))
            .with_state(accounts.clone());
        Some(World {
            router: accounts.router().merge(its_own),
            accounts,
            outside,
            _keys: keys,
            _turn: turn,
        })
    }

    /// A browser that nobody has used here.
    pub fn browser(&self) -> Browser<'_> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let n = NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        Browser {
            world: self,
            cookies: Mutex::default(),
            address: SocketAddr::from(([10, n[1], n[2], n[3]], 1234)),
        }
    }

    /// Somebody new, signed in to a browser. How they came does not matter
    /// here; they have no way to come again.
    pub async fn person(&self, name: &str) -> Browser<'_> {
        let new = NewPerson::new(&self.accounts, Uuid::new_v4(), name.into(), None)
            .await
            .unwrap();
        let store = &self.accounts.store;
        transaction!(store, tx => { new.add(&self.accounts, tx).await? }).unwrap();
        self.sign_in(new.id).await
    }

    /// The same person in another browser.
    pub async fn sign_in(&self, person: Uuid) -> Browser<'_> {
        let browser = self.browser();
        let asking = crate::session::Browser {
            name: "Firefox on Linux".into(),
            session: None,
        };
        let store = &self.accounts.store;
        let signed_in = transaction!(store, tx => {
            self.accounts.sign_in(tx, person, &asking, None).await?
        })
        .unwrap();
        browser.keep(signed_in.cookie.to_str().unwrap());
        browser
    }

    pub async fn sql(&self, statement: &str) -> u64 {
        let statement = format!("{NOT_COUNTED}{statement}");
        ask!(self.accounts.store, db => {
            sqlx::raw_sql(AssertSqlSafe(statement.as_str())).execute(db)
        })
        .unwrap()
        .rows_affected()
    }

    pub async fn count(&self, from: &str) -> i64 {
        let statement = format!("{NOT_COUNTED}SELECT count(*) FROM {from}");
        ask!(self.accounts.store, db => {
            sqlx::query_scalar(AssertSqlSafe(statement.as_str())).fetch_one(db)
        })
        .unwrap()
    }

    /// Waits for what is written down while nobody waits for it.
    pub async fn until(&self, from: &str, count: i64) {
        for _ in 0..500 {
            if self.count(from).await == count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never {count} {from}");
    }

    /// What the code asked the database so far.
    pub fn statements(&self) -> Vec<Statement> {
        let mut statements = log::statements();
        statements.retain(|s| !s.text.contains(NOT_COUNTED.trim()));
        statements
    }

    pub async fn who(&self, token: &str) -> Option<Who> {
        let headers =
            HeaderMap::from_iter([(AUTHORIZATION, format!("Bearer {token}").parse().unwrap())]);
        self.accounts.find_who(&headers).await.unwrap()
    }

    pub async fn send(&self, request: Request<Body>) -> Answer {
        let (parts, body) = request.into_parts();
        let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
        let query = parts.uri.query().unwrap_or_default();
        log::never(&parts.headers, query, &body);
        let request = Request::from_parts(parts, Body::from(body));
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
        log::never(&parts.headers, "", &body);
        Answer {
            status: parts.status,
            headers: parts.headers,
            body,
        }
    }

    /// A form from a program, as agents send them.
    pub async fn form(&self, path: &str, fields: &[(&str, &str)]) -> Answer {
        self.form_as(path, fields, "Some-Agent/1.0").await
    }

    pub async fn form_as(&self, path: &str, fields: &[(&str, &str)], agent: &str) -> Answer {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        self.send(
            Request::post(path)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(USER_AGENT, agent)
                .extension(ConnectInfo(SocketAddr::from(([192, 0, 2, 7], 1))))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Answer {
    #[track_caller]
    pub fn ok(self) -> Value {
        assert!(
            self.status.is_success(),
            "{}: {}",
            self.status,
            String::from_utf8_lossy(&self.body)
        );
        if self.body.is_empty() {
            return Value::Null;
        }
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The error's status, and its `kind` or OAuth's `error`.
    #[track_caller]
    pub fn error(self) -> (u16, String) {
        let body: Value = serde_json::from_slice(&self.body).unwrap_or_default();
        let kind = body["kind"].as_str().or(body["error"].as_str());
        assert!(!self.status.is_success(), "{} {body}", self.status);
        (self.status.as_u16(), kind.unwrap_or_default().to_owned())
    }

    /// Where it sends the browser.
    #[track_caller]
    pub fn location(&self) -> Url {
        assert_eq!(self.status, StatusCode::SEE_OTHER);
        let to = self.headers[LOCATION].to_str().unwrap();
        ORIGIN.parse::<Url>().unwrap().join(to).unwrap()
    }
}

pub fn query(url: &Url) -> BTreeMap<String, String> {
    url.query_pairs().into_owned().collect()
}

/// A browser at the web app: it keeps cookies, and says where requests come
/// from.
pub struct Browser<'w> {
    pub world: &'w World,
    cookies: Mutex<BTreeMap<String, String>>,
    address: SocketAddr,
}

impl Browser<'_> {
    /// Keeps a cookie, or forgets it when it says so.
    pub fn keep(&self, set: &str) {
        let (cookie, attributes) = set.split_once(';').unwrap();
        let (name, value) = cookie.split_once('=').unwrap();
        for needed in ["Path=/", "HttpOnly", "Secure", "SameSite=Lax"] {
            assert!(attributes.split("; ").any(|a| a.trim() == needed), "{set}");
        }
        let mut cookies = self.cookies.lock().unwrap();
        if attributes.contains("Max-Age=0;") {
            cookies.remove(name);
        } else {
            cookies.insert(name.into(), value.into());
        }
    }

    pub fn cookie(&self) -> String {
        let cookies = self.cookies.lock().unwrap();
        let cookies: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        cookies.join("; ")
    }

    /// Takes over the cookies as they were.
    pub fn set_cookies(&self, header: &str) {
        *self.cookies.lock().unwrap() = header
            .split("; ")
            .filter_map(|c| c.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
    }

    /// A request with these headers besides those a browser always sends.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(USER_AGENT, FIREFOX)
            .header(COOKIE, self.cookie())
            .extension(ConnectInfo(self.address));
        for (name, value) in headers {
            request = request.header(HeaderName::try_from(*name).unwrap(), *value);
        }
        if body.is_some() {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let answer = self.world.send(request.body(body).unwrap()).await;
        for set in answer.headers.get_all(SET_COOKIE) {
            self.keep(set.to_str().unwrap());
        }
        answer
    }

    async fn ours(&self, method: Method, path: &str, body: Option<Value>) -> Answer {
        let from_us = [("sec-fetch-site", "same-origin")];
        self.request(method, path, &from_us, body).await
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.ours(Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Answer {
        self.ours(Method::POST, path, Some(body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Answer {
        self.ours(Method::PATCH, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Answer {
        self.ours(Method::DELETE, path, None).await
    }

    /// As if this browser's sign-in, and everybody else's, was too long ago
    /// for what outlives it.
    pub async fn signed_in_long_ago(&self) {
        self.world
            .sql("UPDATE sessions SET created_at = created_at - 15 * 60 * 1000")
            .await;
        self.world.accounts.known.forget_recent().await;
    }

    pub async fn who(&self) -> Option<Who> {
        let headers = HeaderMap::from_iter([(COOKIE, self.cookie().parse().unwrap())]);
        self.world.accounts.find_who(&headers).await.unwrap()
    }

    pub async fn id(&self) -> Uuid {
        self.who().await.unwrap().user
    }

    /// A token for an agent, made by hand.
    pub async fn token(&self, scopes: &[&str]) -> (Uuid, String) {
        let body = json!({"name": "Agent", "scopes": scopes, "accounts": null, "expiresInDays": 7});
        let made = self.post("/api/agents/tokens", body).await.ok();
        let id = made["agent"]["id"].as_str().unwrap().parse().unwrap();
        (id, made["token"].as_str().unwrap().to_owned())
    }

    /// A recovery code, which makes it possible to come back.
    pub async fn recovery_code(&self) -> String {
        let made = self.post("/api/recovery", json!({})).await.ok();
        made["code"].as_str().unwrap().to_owned()
    }
}

/// A PKCE verifier and its challenge.
pub fn pkce() -> (String, String) {
    let verifier = secret::token("");
    let challenge = secret::hash(&verifier);
    (verifier, challenge)
}
