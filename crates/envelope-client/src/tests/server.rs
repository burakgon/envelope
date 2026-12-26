//! A stand-in for Envelope's server: the routes a client uses, as ROUTES.md of
//! `envelope-accounts` and `envelope-rooms` describe them, and ways for each
//! of them to go wrong.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use futures::StreamExt;
use futures::channel::mpsc;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use super::network::Network;

pub struct Stand {
    pub net: Network,
    pub at: Arc<At>,
}

/// What a command's turn is, when it is not to go well.
pub enum Turn {
    /// This status and body, and nothing is done.
    Say(u16, &'static str),
    /// It is done, and the answer breaks off in the middle.
    BreaksOff,
    /// It is done, and takes this long, with spaces meanwhile.
    Slowly(Duration),
    /// The answer, instead of what was asked for.
    Answer(String),
}

#[derive(Default)]
pub struct Grants {
    count: u32,
    /// Tokens that are good to ask with.
    pub access: HashSet<String>,
    current: Option<Pair>,
    /// The refresh token before, good until the current pair is used.
    before: Option<String>,
    over: bool,
}

struct Pair {
    access: String,
    refresh: String,
    used: bool,
}

struct Code {
    code: String,
    challenge: String,
    redirect: String,
}

/// Everything the server knows and does.
#[derive(Default)]
pub struct At {
    /// What happened, in order, also in the keyring.
    pub journal: Arc<Mutex<Vec<String>>>,
    pub grants: Mutex<Grants>,
    code: Mutex<Option<Code>>,
    /// Fields of the last request for tokens.
    pub asked: Mutex<HashMap<String, String>>,
    /// What the token endpoint says instead.
    pub tokens_say: Mutex<Option<(u16, &'static str)>>,
    /// For how long the token endpoint thinks.
    pub tokens_take: Mutex<Duration>,
    pub ran: Mutex<Vec<(String, Value)>>,
    /// Changes by their keys: what was asked, and the answer.
    done: Mutex<HashMap<String, (String, String)>>,
    pub turns: Mutex<VecDeque<Turn>>,
    /// AI runs somebody still listens to.
    pub ai_runs: AtomicUsize,

    pub epoch: Mutex<String>,
    events: Mutex<Vec<(u64, String)>>,
    news: watch::Sender<u64>,
    bye: watch::Sender<u64>,
    /// Streams that were opened: the last id they came with.
    pub streams: Mutex<Vec<Option<String>>>,
    /// Nothing is said on streams, not even that they are there.
    pub silent: AtomicBool,
    pub presence: Mutex<Vec<Value>>,

    pub uploads: Mutex<Vec<(String, Vec<u8>)>>,
    /// The next uploads break off after so many bytes.
    pub uploads_break: Mutex<VecDeque<usize>>,
    /// Uploads are refused.
    pub uploads_full: AtomicBool,
    pub files: Mutex<HashMap<String, Vec<u8>>>,
    /// The next downloads break off after so many bytes.
    pub downloads_break: Mutex<VecDeque<usize>>,
    /// Downloads: the path and the range asked for.
    pub fetched: Mutex<Vec<(String, Option<String>)>>,
}

type S = State<(Arc<At>, Network)>;

impl Stand {
    pub async fn start() -> Stand {
        let at = Arc::new(At::default());
        *at.epoch.lock() = "e1".into();
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let net = Network::to(listener.local_addr().unwrap()).await;
        let app = Router::new()
            .route("/healthz", get(|| async { "ok\n" }))
            .route("/oauth/token", post(tokens))
            .route("/oauth/revoke", post(revoke))
            .route("/api/call/{command}", post(call))
            .route("/api/ai/run", post(ai_run))
            .route("/api/devices", get(devices))
            .route("/api/events", get(events))
            .route("/api/presence", post(presence))
            .route("/api/files", post(upload))
            .route("/api/files/{id}/{name}", get(file))
            .route("/api/attachments/{id}", get(attachment))
            .route("/api/inline/{message}/{cid}", get(inline))
            .with_state((at.clone(), net.clone()));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Stand { net, at }
    }

    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.net.port)
    }
}

impl At {
    pub fn note(&self, what: impl Into<String>) {
        self.journal.lock().push(what.into());
    }

    /// A session for a client that signed in before: access and refresh.
    pub fn grant(&self) -> (String, String) {
        let mut grants = self.grants.lock();
        *grants = Grants {
            count: grants.count,
            ..Grants::default()
        };
        grants.next()
    }

    /// The hour of every access token is over.
    pub fn expire(&self) {
        self.grants.lock().access.clear();
    }

    /// The person signed this device out somewhere else.
    pub fn end_grant(&self) {
        let mut grants = self.grants.lock();
        grants.access.clear();
        grants.over = true;
    }

    pub fn is_over(&self) -> bool {
        self.grants.lock().over
    }

    /// Something happened in the mailbox.
    pub fn say(&self, event: &str, data: &Value) {
        let seq = {
            let mut events = self.events.lock();
            let seq = events.last().map_or(1, |(seq, _)| seq + 1);
            events.push((seq, format!("event: {event}\ndata: {data}\n\n")));
            seq
        };
        self.news.send_replace(seq);
    }

    /// The server starts again: a new count of events, and none from before.
    pub fn restart(&self) {
        *self.epoch.lock() = "e2".into();
        self.events.lock().clear();
    }

    pub fn say_bye(&self) {
        self.bye.send_modify(|n| *n += 1);
    }

    /// Where a browser goes once the person allowed the client whose page
    /// this is.
    pub fn allow(&self, page: &str) -> String {
        let page = url::Url::parse(page).unwrap();
        assert_eq!(page.path(), "/oauth/authorize");
        let given: HashMap<_, _> = page.query_pairs().into_owned().collect();
        assert_eq!(given["client_id"], "envelope-desktop");
        assert_eq!(given["scope"], "app");
        assert_eq!(given["response_type"], "code");
        assert_eq!(given["code_challenge_method"], "S256");
        let count = {
            let mut grants = self.grants.lock();
            grants.count += 1;
            grants.count
        };
        let code = format!("c{count}");
        *self.code.lock() = Some(Code {
            code: code.clone(),
            challenge: given["code_challenge"].clone(),
            redirect: given["redirect_uri"].clone(),
        });
        let issuer = page.origin().ascii_serialization();
        let mut back = url::Url::parse(&given["redirect_uri"]).unwrap();
        back.query_pairs_mut()
            .append_pair("code", &code)
            .append_pair("state", &given["state"])
            .append_pair("iss", &issuer);
        back.into()
    }

    fn allowed(&self, headers: &HeaderMap) -> Result<(), Box<Response>> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "))
            .unwrap_or_default()
            .to_owned();
        let mut grants = self.grants.lock();
        if grants.access.contains(&token) {
            if let Some(pair) = &mut grants.current
                && pair.access == token
                && !pair.used
            {
                pair.used = true;
                self.note(format!("used {token}"));
            }
            return Ok(());
        }
        let body = json!({ "message": "Sign in to continue.", "kind": "signedOut" });
        Err(Box::new(
            (StatusCode::UNAUTHORIZED, axum::Json(body)).into_response(),
        ))
    }
}

impl Grants {
    fn next(&mut self) -> (String, String) {
        self.count += 1;
        let (access, refresh) = (format!("a{}", self.count), format!("r{}", self.count));
        self.access.insert(access.clone());
        self.current = Some(Pair {
            access: access.clone(),
            refresh: refresh.clone(),
            used: false,
        });
        (access, refresh)
    }

    /// The rule of docs/CLOUD.md: the token before is good until one of the
    /// pair that replaced it was used. After that it is somebody else's.
    fn refresh(&mut self, token: &str) -> Option<(String, String)> {
        let current = self.current.as_ref()?;
        let good = !self.over
            && (current.refresh == token
                || (!current.used && self.before.as_deref() == Some(token)));
        if !good {
            self.over = true;
            self.access.clear();
            return None;
        }
        if current.refresh != token {
            let unused = current.access.clone();
            self.access.remove(&unused);
        }
        self.before = Some(token.to_owned());
        Some(self.next())
    }
}

async fn tokens(State((at, _)): S, Form(form): Form<HashMap<String, String>>) -> Response {
    *at.asked.lock() = form.clone();
    let wait = *at.tokens_take.lock();
    tokio::time::sleep(wait).await;
    let said = *at.tokens_say.lock();
    if let Some((status, body)) = said {
        return (StatusCode::from_u16(status).unwrap(), body).into_response();
    }
    let given = match form.get("grant_type").map(String::as_str) {
        Some("refresh_token") => {
            let given = at.grants.lock().refresh(&form["refresh_token"]);
            match &given {
                Some((_, new)) => at.note(format!("{} became {new}", form["refresh_token"])),
                None => at.note(format!("refused {}", form["refresh_token"])),
            }
            given
        }
        Some("authorization_code") => {
            let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
            at.code
                .lock()
                .take()
                .filter(|c| {
                    c.code == form["code"]
                        && c.challenge == proof
                        && c.redirect == form["redirect_uri"]
                })
                .map(|_| at.grant())
        }
        _ => None,
    };
    match given {
        Some((access, refresh)) => axum::Json(json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": 3600,
            "refresh_token": refresh,
            "scope": "app",
        }))
        .into_response(),
        None => (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant" })),
        )
            .into_response(),
    }
}

async fn revoke(State((at, _)): S, Form(form): Form<HashMap<String, String>>) -> StatusCode {
    at.note(format!("revoked {}", form["token"]));
    let mut grants = at.grants.lock();
    let known = grants
        .current
        .as_ref()
        .is_some_and(|c| c.refresh == form["token"])
        || grants.before.as_deref() == Some(&form["token"]);
    if known {
        grants.over = true;
        grants.access.clear();
    }
    StatusCode::OK
}

fn broken() -> std::io::Error {
    std::io::Error::other("broken off")
}

async fn call(
    State((at, _)): S,
    Path(command): Path<String>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    let turn = at.turns.lock().pop_front();
    if let Some(Turn::Say(status, body)) = turn {
        return (
            StatusCode::from_u16(status).unwrap(),
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response();
    }
    let key = headers
        .get("idempotency-key")
        .map(|v| v.to_str().unwrap().to_owned());
    // Everything that changes something can be asked for again.
    assert_eq!(key.is_none(), envelope_model::only_reads(&command));
    let known = key
        .as_ref()
        .and_then(|key| at.done.lock().get(key).cloned());
    let answer = match known {
        Some((asked, answer)) => {
            assert_eq!(asked, format!("{command} {body}"), "a key for two things");
            answer
        }
        None => {
            let args: Value = serde_json::from_str(&body).unwrap();
            let count = {
                let mut ran = at.ran.lock();
                ran.push((command.clone(), args.clone()));
                ran.len()
            };
            let ok = json!({ "command": command, "args": args, "count": count });
            let answer = json!({ "ok": ok }).to_string();
            if let Some(key) = key {
                let asked = format!("{command} {body}");
                at.done.lock().insert(key, (asked, answer.clone()));
            }
            answer
        }
    };
    match turn {
        Some(Turn::BreaksOff) => {
            let pieces = vec![
                Ok(Bytes::copy_from_slice(&answer.as_bytes()[..10])),
                Err(broken()),
            ];
            Body::from_stream(futures::stream::iter(pieces)).into_response()
        }
        Some(Turn::Slowly(wait)) => {
            let (say, said) = mpsc::unbounded::<Result<Bytes, std::io::Error>>();
            tokio::spawn(async move {
                for _ in 0..4 {
                    let _ = say.unbounded_send(Ok(Bytes::from_static(b" ")));
                    tokio::time::sleep(wait / 4).await;
                }
                let _ = say.unbounded_send(Ok(answer.into()));
            });
            Body::from_stream(said).into_response()
        }
        Some(Turn::Answer(answer)) => answer.into_response(),
        _ => answer.into_response(),
    }
}

/// Counts itself while somebody listens.
struct Counted(Arc<At>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.ai_runs.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Says the words of the prompt one by one; `forever` never ends, `breaks`
/// ends without a result.
async fn ai_run(State((at, _)): S, headers: HeaderMap, body: String) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    let task: Value = serde_json::from_str(&body).unwrap();
    let words: Vec<String> = task["task"]["prompt"]
        .as_str()
        .unwrap()
        .split(' ')
        .map(Into::into)
        .collect();
    at.ai_runs.fetch_add(1, Ordering::SeqCst);
    let (say, said) = mpsc::unbounded::<Result<Bytes, std::io::Error>>();
    tokio::spawn(async move {
        let line = |v: Value| Ok(Bytes::from(format!("{v}\n")));
        for word in &words {
            let _ = say.unbounded_send(line(json!({ "event": { "type": "delta", "text": word } })));
            let _ = say.unbounded_send(Ok(Bytes::from_static(b" \n")));
            tokio::time::sleep(Duration::from_millis(5)).await;
            if word == "breaks" {
                return;
            }
            while word == "forever" && !say.is_closed() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        let _ = say.unbounded_send(line(json!({ "ok": words.join(" ") })));
    });
    let counted = Counted(at);
    Body::from_stream(said.map(move |piece| {
        let _ = &counted;
        piece
    }))
    .into_response()
}

async fn devices(State((at, _)): S, headers: HeaderMap) -> Response {
    match at.allowed(&headers) {
        Ok(()) => axum::Json(json!([{ "id": "d1", "current": true }])).into_response(),
        Err(refused) => *refused,
    }
}

async fn events(
    State((at, _)): S,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    // Not every computer knows its own.
    let known = iana_time_zone::get_timezone().is_ok();
    assert_eq!(query.contains_key("tz"), known);
    assert_eq!(headers[header::ACCEPT_ENCODING], "identity");
    let last = headers
        .get("last-event-id")
        .map(|v| v.to_str().unwrap().to_owned());
    let number = {
        let mut streams = at.streams.lock();
        streams.push(last.clone());
        streams.len()
    };
    let (say, said) = mpsc::unbounded::<Result<Bytes, std::io::Error>>();
    tokio::spawn(async move {
        let mut news = at.news.subscribe();
        let mut bye = at.bye.subscribe();
        let epoch = at.epoch.lock().clone();
        let newest = at.events.lock().last().map_or(0, |(seq, _)| *seq);
        let resumed = last
            .as_deref()
            .and_then(|id| id.strip_prefix(&format!("{epoch}."))?.parse::<u64>().ok());
        let mut place = resumed.unwrap_or(newest);
        let hello = json!({
            "epoch": epoch,
            "seq": place,
            "version": "1.2.3",
            "stream": format!("s{number}"),
            "resumed": resumed.is_some(),
        });
        let send = |text: String| say.unbounded_send(Ok(text.into())).is_ok();
        send(format!(
            "id: {epoch}.{place}\nevent: hello\ndata: {hello}\n\n"
        ));
        if last.is_some() && resumed.is_none() {
            send(format!("id: {epoch}.{place}\nevent: reset\ndata: {{}}\n\n"));
        }
        loop {
            let missed: Vec<(u64, String)> = at
                .events
                .lock()
                .iter()
                .filter(|(seq, _)| *seq > place)
                .cloned()
                .collect();
            for (seq, text) in missed {
                place = seq;
                send(format!("id: {epoch}.{seq}\n{text}"));
            }
            tokio::select! {
                _ = news.changed() => {}
                _ = bye.changed() => {
                    send(format!("id: {epoch}.{place}\nevent: bye\ndata: {{}}\n\n"));
                    return;
                }
                () = tokio::time::sleep(Duration::from_millis(50)) => {
                    let silent = at.silent.load(Ordering::SeqCst);
                    if !silent && !send(":\n\n".into()) {
                        return;
                    }
                }
            }
            if say.is_closed() {
                return;
            }
        }
    });
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(said),
    )
        .into_response()
}

async fn presence(State((at, _)): S, headers: HeaderMap, body: String) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    at.presence
        .lock()
        .push(serde_json::from_str(&body).unwrap());
    StatusCode::NO_CONTENT.into_response()
}

async fn upload(
    State((at, net)): S,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    let size: usize = headers[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let breaks = at.uploads_break.lock().pop_front();
    let mut all = Vec::new();
    let mut pieces = body.into_data_stream();
    while let Some(piece) = pieces.next().await {
        let Ok(piece) = piece else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        all.extend_from_slice(&piece);
        if breaks.is_some_and(|after| all.len() >= after) {
            net.cut();
            std::future::pending::<()>().await;
        }
    }
    let name = query["name"].clone();
    let id = {
        let mut uploads = at.uploads.lock();
        uploads.push((name.clone(), all));
        uploads.len()
    };
    if at.uploads_full.load(Ordering::Relaxed) {
        let body = json!({ "message": "Too much is waiting.", "kind": "tooLarge" });
        return (StatusCode::PAYLOAD_TOO_LARGE, axum::Json(body)).into_response();
    }
    axum::Json(json!({
        "path": format!("upload:u{id}/{name}"),
        "filename": name,
        "mimeType": "application/octet-stream",
        "size": size,
    }))
    .into_response()
}

async fn file(state: S, Path((id, name)): Path<(String, String)>, headers: HeaderMap) -> Response {
    give(state, format!("{id}/{name}"), headers).await
}

async fn attachment(
    state: S,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let version = query.get("v").map_or(String::new(), |v| format!("?v={v}"));
    give(state, format!("attachment/{id}{version}"), headers).await
}

async fn inline(
    state: S,
    Path((message, cid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    give(state, format!("inline/{message}/{cid}"), headers).await
}

async fn give(State((at, _)): S, path: String, headers: HeaderMap) -> Response {
    if let Err(refused) = at.allowed(&headers) {
        return *refused;
    }
    let header = |name| {
        headers
            .get(name)
            .map(|v: &axum::http::HeaderValue| v.to_str().unwrap())
    };
    let range = header(header::RANGE).map(ToOwned::to_owned);
    at.fetched.lock().push((path.clone(), range.clone()));
    let Some(data) = at.files.lock().get(&path).cloned() else {
        let body = json!({ "message": "This file is not available any more.", "kind": "notFound" });
        return (StatusCode::NOT_FOUND, axum::Json(body)).into_response();
    };
    let tag = format!(
        "\"{}\"",
        URL_SAFE_NO_PAD.encode(&Sha256::digest(&data)[..8])
    );
    if header(header::IF_NONE_MATCH) == Some(&tag) {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response();
    }
    let from = range
        .filter(|_| header(header::IF_RANGE).is_none_or(|t| t == tag))
        .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
        .unwrap_or(0usize);
    let name = path.rsplit('/').next().unwrap();
    let mut response = Response::builder()
        .header(header::ETAG, tag)
        .header(header::CONTENT_LENGTH, data.len() - from)
        .header(header::CONTENT_TYPE, "image/png")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{name}\"").replace('?', "_"),
        );
    if from > 0 {
        let all = data.len();
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {from}-{}/{all}", all - 1),
        );
    }
    let breaks = at.downloads_break.lock().pop_front();
    let rest = data[from..].to_vec();
    let body = match breaks {
        Some(after) => {
            let (say, said) = mpsc::unbounded::<Result<Bytes, std::io::Error>>();
            let _ = say.unbounded_send(Ok(rest[..after].to_vec().into()));
            tokio::spawn(async move {
                // What was sent gets there first.
                tokio::time::sleep(Duration::from_millis(30)).await;
                let _ = say.unbounded_send(Err(broken()));
            });
            Body::from_stream(said)
        }
        None => Body::from(rest),
    };
    response.body(body).unwrap()
}
