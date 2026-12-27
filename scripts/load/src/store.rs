//! A stand-in for S3 that counts: what the server asks of its store, by kind
//! and bytes, is what the bill is made of. It answers as slowly as S3 does,
//! and keeps objects as files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::letters::{Dice, date};
use crate::{micros, now};

/// How long S3 takes, in milliseconds until its first byte; from its region,
/// in the median. The bytes then come at about 90 MB/s in one connection.
const PUT_MS: f64 = 30.0;
const GET_MS: f64 = 18.0;
const LIST_MS: f64 = 30.0;
const BYTES_PER_MS: f64 = 90_000.0;

#[derive(Default)]
struct Count {
    requests: AtomicU64,
    bytes: AtomicU64,
}

#[derive(Clone)]
struct Object {
    size: u64,
    tag: String,
    at: i64,
}

pub struct Store {
    dir: PathBuf,
    objects: Mutex<BTreeMap<String, Object>>,
    counts: [(&'static str, Count); 7],
    dice: Mutex<Dice>,
    /// Answers without waiting (to prepare a measurement).
    pub fast: AtomicBool,
    /// Answers everything with 503.
    pub broken: AtomicBool,
}

/// Requests and bytes by kind.
#[derive(Clone, Default, Serialize, PartialEq, Debug)]
pub struct Counts(pub BTreeMap<String, (u64, u64)>);

impl Counts {
    pub fn since(&self, before: &Counts) -> Counts {
        let mut out = self.clone();
        for (kind, (n, bytes)) in &mut out.0 {
            let (n0, bytes0) = before.0.get(kind).copied().unwrap_or_default();
            *n -= n0;
            *bytes -= bytes0;
        }
        out
    }

    pub fn of(&self, kind: &str) -> (u64, u64) {
        self.0.get(kind).copied().unwrap_or_default()
    }
}

type S3 = Arc<Store>;

impl Store {
    pub fn new(dir: PathBuf) -> std::io::Result<S3> {
        std::fs::create_dir_all(&dir)?;
        let mut objects = BTreeMap::new();
        for file in std::fs::read_dir(&dir)? {
            let file = file?;
            let name = file.file_name().to_string_lossy().into_owned();
            let object = Object {
                size: file.metadata()?.len(),
                tag: format!("{:x}", micros()),
                at: now(),
            };
            objects.insert(name.replace('+', "/"), object);
        }
        let count = |kind| (kind, Count::default());
        Ok(Arc::new(Store {
            dir,
            objects: Mutex::new(objects),
            counts: [
                "put",
                "get",
                "head",
                "list",
                "delete",
                "multipart",
                "refused",
            ]
            .map(count),
            dice: Mutex::new(Dice::new(&[now() as u64])),
            fast: AtomicBool::new(false),
            broken: AtomicBool::new(false),
        }))
    }

    pub async fn serve(self: &S3, port: u16) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        let app = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::disable())
            .with_state(self.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(())
    }

    pub fn counts(&self) -> Counts {
        let read = |(kind, count): &(&'static str, Count)| {
            let n = (count.requests.load(Relaxed), count.bytes.load(Relaxed));
            ((*kind).to_owned(), n)
        };
        Counts(self.counts.iter().map(read).collect())
    }

    /// Objects and bytes kept, by the first folder after a person's.
    pub fn holds(&self) -> Value {
        let objects = self.objects.lock().unwrap();
        let mut by: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for (key, object) in objects.iter() {
            let kind = key.split('/').rev().nth(1).unwrap_or_default();
            let sum = by.entry(kind.into()).or_default();
            sum.0 += 1;
            sum.1 += object.size;
        }
        json!({ "objects": objects.len(), "bytes": objects.values().map(|o| o.size).sum::<u64>(), "by": by })
    }

    fn file(&self, key: &str) -> PathBuf {
        self.dir.join(key.replace('/', "+"))
    }

    fn count(&self, kind: &str, bytes: usize) {
        if let Some((_, count)) = self.counts.iter().find(|(k, _)| *k == kind) {
            count.requests.fetch_add(1, Relaxed);
            count.bytes.fetch_add(bytes as u64, Relaxed);
        }
    }

    /// As long as S3 would take: mostly near the median, now and then much
    /// longer.
    async fn wait(&self, median: f64, bytes: usize) {
        if self.fast.load(Relaxed) {
            return;
        }
        let slow = {
            let mut dice = self.dice.lock().unwrap();
            // About log-normal, from two throws.
            let z = (-2.0 * (1.0 - dice.unit()).ln()).sqrt()
                * (dice.unit() * std::f64::consts::TAU).cos();
            (0.35 * z).exp()
        };
        let ms = median * slow + bytes as f64 / BYTES_PER_MS;
        tokio::time::sleep(Duration::from_secs_f64(ms / 1000.0)).await;
    }
}

fn refused(status: StatusCode, code: &str) -> Response {
    let body = format!(
        "<?xml version=\"1.0\"?><Error><Code>{code}</Code><Message>{code}</Message></Error>"
    );
    (status, [(header::CONTENT_TYPE, "application/xml")], body).into_response()
}

fn xml(body: String) -> Response {
    let body = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{body}");
    ([(header::CONTENT_TYPE, "application/xml")], body).into_response()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

/// `2026-12-25T16:51:19.000Z`
fn iso(at: i64) -> String {
    let mail = date(at, false);
    let months = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = months.find(&mail[3..6]).unwrap_or(0) / 3 + 1;
    format!(
        "{}-{month:02}-{}T{}.000Z",
        &mail[7..11],
        &mail[..2],
        &mail[12..20]
    )
}

async fn answer(
    State(store): State<S3>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if store.broken.load(Relaxed) {
        store.count("refused", 0);
        return refused(StatusCode::SERVICE_UNAVAILABLE, "SlowDown");
    }
    let path = decode(uri.path());
    let key = path
        .trim_start_matches('/')
        .split_once('/')
        .map(|(_, key)| key.to_owned())
        .unwrap_or_default();
    let query: BTreeMap<String, String> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .map(|(k, v)| (decode(k), decode(&v.replace('+', " "))))
        .collect();
    let named = |name: &str| query.get(name).map(String::as_str);
    let head = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());

    match method {
        Method::GET if key.is_empty() => {
            store.count("list", 0);
            store.wait(LIST_MS, 0).await;
            list(
                &store,
                named("prefix").unwrap_or(""),
                named("delimiter"),
                named("start-after"),
                named("continuation-token"),
            )
        }
        Method::GET | Method::HEAD => {
            let object = store.objects.lock().unwrap().get(&key).cloned();
            let Some(object) = object else {
                store.count(if method == Method::GET { "get" } else { "head" }, 0);
                store.wait(GET_MS, 0).await;
                return refused(StatusCode::NOT_FOUND, "NoSuchKey");
            };
            let tag = format!("\"{}\"", object.tag);
            let changed = date(object.at, true).replace("+0000", "GMT");
            let common = [(header::ETAG, tag), (header::LAST_MODIFIED, changed)];
            if method == Method::HEAD {
                store.count("head", 0);
                store.wait(GET_MS, 0).await;
                let size = [(header::CONTENT_LENGTH, object.size.to_string())];
                return (common, size).into_response();
            }
            let Ok(data) = tokio::fs::read(store.file(&key)).await else {
                return refused(StatusCode::NOT_FOUND, "NoSuchKey");
            };
            let range = head(header::RANGE).and_then(|r| r.strip_prefix("bytes=")?.split_once('-'));
            let size = data.len();
            let (from, to) = match range {
                Some(("", last)) => (size - last.parse().unwrap_or(0).min(size), size),
                Some((from, to)) => {
                    let to = to.parse::<usize>().map_or(size, |to| (to + 1).min(size));
                    (from.parse().unwrap_or(0), to)
                }
                None => (0, size),
            };
            if from > to || (range.is_some() && from >= size) {
                return refused(StatusCode::RANGE_NOT_SATISFIABLE, "InvalidRange");
            }
            store.count("get", to - from);
            store.wait(GET_MS, to - from).await;
            let data = Bytes::from(data).slice(from..to);
            if range.is_none() {
                return (common, data).into_response();
            }
            let range = [(
                header::CONTENT_RANGE,
                format!("bytes {from}-{}/{size}", to.max(1) - 1),
            )];
            (StatusCode::PARTIAL_CONTENT, common, range, data).into_response()
        }
        Method::POST if query.contains_key("delete") => {
            let text = String::from_utf8_lossy(&body);
            let mut out = String::from("<DeleteResult>");
            for part in text.split("<Key>").skip(1) {
                let key = part.split("</Key>").next().unwrap_or_default();
                store
                    .objects
                    .lock()
                    .unwrap()
                    .remove(&key.replace("&amp;", "&"));
                let _ = tokio::fs::remove_file(store.file(key)).await;
                let _ = write!(out, "<Deleted><Key>{key}</Key></Deleted>");
            }
            store.count("delete", 0);
            store.wait(PUT_MS, 0).await;
            xml(out + "</DeleteResult>")
        }
        Method::DELETE => {
            store.count("delete", 0);
            store.wait(GET_MS, 0).await;
            store.objects.lock().unwrap().remove(&key);
            let _ = tokio::fs::remove_file(store.file(&key)).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Method::POST if query.contains_key("uploads") => {
            store.count("multipart", 0);
            store.wait(PUT_MS, 0).await;
            xml(format!(
                "<InitiateMultipartUploadResult><UploadId>{:x}</UploadId></InitiateMultipartUploadResult>",
                micros()
            ))
        }
        Method::PUT if query.contains_key("uploadId") => {
            store.count("put", body.len());
            store.wait(PUT_MS, body.len()).await;
            let part = format!(
                "part~{}~{:0>5}",
                named("uploadId").unwrap_or(""),
                named("partNumber").unwrap_or("")
            );
            if tokio::fs::write(store.file(&part), &body).await.is_err() {
                return refused(StatusCode::INTERNAL_SERVER_ERROR, "InternalError");
            }
            [(header::ETAG, format!("\"{part}\""))].into_response()
        }
        Method::POST if query.contains_key("uploadId") => {
            store.count("multipart", 0);
            store.wait(PUT_MS, 0).await;
            let text = String::from_utf8_lossy(&body).replace("&quot;", "");
            let mut whole = Vec::new();
            for part in text.split("<ETag>").skip(1) {
                let part = store.file(
                    part.split("</ETag>")
                        .next()
                        .unwrap_or_default()
                        .trim_matches('"'),
                );
                whole.extend(tokio::fs::read(&part).await.unwrap_or_default());
                let _ = tokio::fs::remove_file(&part).await;
            }
            match keep(&store, &key, &whole, head(header::IF_NONE_MATCH)).await {
                Ok(tag) => xml(format!(
                    "<CompleteMultipartUploadResult><ETag>\"{tag}\"</ETag></CompleteMultipartUploadResult>"
                )),
                Err(refused) => refused,
            }
        }
        Method::PUT => {
            store.count("put", body.len());
            store.wait(PUT_MS, body.len()).await;
            match keep(&store, &key, &body, head(header::IF_NONE_MATCH)).await {
                Ok(tag) => [(header::ETAG, format!("\"{tag}\""))].into_response(),
                Err(refused) => refused,
            }
        }
        _ => refused(StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed"),
    }
}

/// Keeps an object, unless it must not be there yet and is.
async fn keep(
    store: &Store,
    key: &str,
    data: &[u8],
    if_none_match: Option<&str>,
) -> Result<String, Response> {
    let temporary = store.dir.join(format!("new~{:x}~{:p}", micros(), data));
    if tokio::fs::write(&temporary, data).await.is_err() {
        return Err(refused(StatusCode::INTERNAL_SERVER_ERROR, "InternalError"));
    }
    let tag = format!("{:x}", micros());
    let mut objects = store.objects.lock().unwrap();
    if if_none_match == Some("*") && objects.contains_key(key) {
        let _ = std::fs::remove_file(&temporary);
        return Err(refused(
            StatusCode::PRECONDITION_FAILED,
            "PreconditionFailed",
        ));
    }
    if std::fs::rename(&temporary, store.file(key)).is_err() {
        return Err(refused(StatusCode::INTERNAL_SERVER_ERROR, "InternalError"));
    }
    let object = Object {
        size: data.len() as u64,
        tag: tag.clone(),
        at: now(),
    };
    objects.insert(key.into(), object);
    Ok(tag)
}

fn list(
    store: &Store,
    prefix: &str,
    delimiter: Option<&str>,
    after: Option<&str>,
    token: Option<&str>,
) -> Response {
    const PAGE: usize = 1000;
    let after = token.or(after).unwrap_or("").to_owned();
    let objects = store.objects.lock().unwrap();
    let mut out = String::from("<ListBucketResult>");
    let (mut n, mut folders, mut last) = (0, Vec::<String>::new(), None);
    for (key, object) in objects.range(prefix.to_owned()..) {
        if !key.starts_with(prefix) {
            break;
        }
        if *key <= after {
            continue;
        }
        if n == PAGE {
            let _ = write!(
                out,
                "<NextContinuationToken>{}</NextContinuationToken>",
                escape(last.unwrap_or(""))
            );
            break;
        }
        last = Some(key.as_str());
        if let Some(end) = delimiter
            .filter(|d| !d.is_empty())
            .and_then(|d| key[prefix.len()..].find(d))
        {
            let folder = &key[..prefix.len() + end + 1];
            if folders.last().is_none_or(|f| f != folder) {
                folders.push(folder.into());
                n += 1;
            }
            continue;
        }
        n += 1;
        let _ = write!(
            out,
            "<Contents><Key>{}</Key><Size>{}</Size><LastModified>{}</LastModified><ETag>&quot;{}&quot;</ETag></Contents>",
            escape(key),
            object.size,
            iso(object.at),
            object.tag
        );
    }
    for folder in folders {
        let _ = write!(
            out,
            "<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>",
            escape(&folder)
        );
    }
    let more = out.contains("<NextContinuationToken>");
    let _ = write!(
        out,
        "<IsTruncated>{more}</IsTruncated><KeyCount>{n}</KeyCount></ListBucketResult>"
    );
    xml(out)
}
