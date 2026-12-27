//! Somebody who uses Envelope from outside: signs up with a passkey made in
//! code, calls commands as the web app does, and listens to events.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use futures::StreamExt;
use reqwest::{Method, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::micros;

/// How long an answer may take before a person would have given up.
const PATIENCE: Duration = Duration::from_secs(120);

/// Why something did not work: `429 tooMany`, `timeout`, `err network`…
pub type Trouble = String;

/// How long everything took, by name, and what went wrong.
#[derive(Default)]
pub struct Times {
    all: Mutex<BTreeMap<&'static str, Vec<f32>>>,
    troubles: Mutex<BTreeMap<String, u64>>,
}

impl Times {
    pub fn add(&self, what: &'static str, ms: f64) {
        self.all
            .lock()
            .unwrap()
            .entry(what)
            .or_default()
            .push(ms as f32);
    }

    pub fn trouble(&self, what: &str, why: &str) {
        let name = format!("{what}: {why}");
        *self.troubles.lock().unwrap().entry(name).or_default() += 1;
    }

    pub fn count(&self) -> usize {
        self.all.lock().unwrap().values().map(Vec::len).sum()
    }

    /// Everything measured, by name: how many, median, p95, p99, longest.
    pub fn table(&self) -> Vec<(String, usize, [f32; 4])> {
        let all = self.all.lock().unwrap();
        let rows = all.iter().map(|(name, times)| {
            let mut times = times.clone();
            times.sort_unstable_by(f32::total_cmp);
            let at = |p: f64| times[((times.len() - 1) as f64 * p).round() as usize];
            (
                (*name).to_owned(),
                times.len(),
                [at(0.5), at(0.95), at(0.99), at(1.0)],
            )
        });
        rows.collect()
    }

    pub fn print(&self) {
        println!(
            "  {:<18}{:>8}{:>10}{:>10}{:>10}{:>10}  ms",
            "", "times", "median", "p95", "p99", "longest"
        );
        for (name, n, [p50, p95, p99, max]) in self.table() {
            println!("  {name:<18}{n:>8}{p50:>10.2}{p95:>10.2}{p99:>10.2}{max:>10.1}");
        }
        for (what, n) in self.troubles.lock().unwrap().iter() {
            println!("  TROUBLE {n:>6} × {what}");
        }
    }
}

/// The service as it is reached.
pub struct Site {
    pub base: String,
    pub invite: String,
    http: reqwest::Client,
    pub times: Times,
    /// Bytes the server sent, as they were on the way.
    pub received: AtomicU64,
    /// Mail from before has waited for its mailbox, not for the server.
    since: i64,
}

impl Site {
    pub fn new(port: u16) -> Arc<Site> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(1000)
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("an HTTP client");
        Arc::new(Site {
            base: format!("http://localhost:{port}"),
            invite: "load".into(),
            http,
            times: Times::default(),
            received: AtomicU64::new(0),
            since: micros(),
        })
    }

    /// A request as it reaches the server through Cloudflare from a browser
    /// that somebody has the page open in.
    fn request(&self, method: Method, path: &str, n: usize, cookie: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header("origin", &self.base)
            .header("sec-fetch-site", "same-origin")
            .header("accept-encoding", "gzip, br")
            .header("cf-connecting-ip", address(n))
            .header(
                "user-agent",
                "Mozilla/5.0 (X11; Linux x86_64; rv:150.0) Gecko/20100101 Firefox/150.0",
            )
            .header("cookie", cookie)
    }

    /// The whole answer, unpacked; its size is counted as it was.
    async fn read(&self, answer: Response) -> Result<Vec<u8>, Trouble> {
        let packed = answer
            .headers()
            .get("content-encoding")
            .map(|v| v.as_bytes().to_vec());
        let head: usize = answer
            .headers()
            .iter()
            .map(|(name, value)| name.as_str().len() + value.len() + 4)
            .sum();
        let body = answer.bytes().await.map_err(trouble)?;
        self.received.fetch_add((head + body.len()) as u64, Relaxed);
        let mut out = Vec::new();
        let read = match packed.as_deref() {
            None => return Ok(body.into()),
            Some(b"br") => brotli::Decompressor::new(&body[..], 4096).read_to_end(&mut out),
            Some(b"gzip") => flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut out),
            Some(other) => return Err(format!("packed as {}", String::from_utf8_lossy(other))),
        };
        read.map_err(|e| e.to_string())?;
        Ok(out)
    }

    pub async fn up(&self, path: &str) -> bool {
        let ask = self.http.get(format!("{}{path}", self.base));
        matches!(ask.timeout(Duration::from_secs(2)).send().await, Ok(r) if r.status().is_success())
    }
}

/// Somebody, with what their passkey keeps. Written to a file, so that one
/// run can go on with the people of another.
#[derive(Clone, Serialize, Deserialize)]
pub struct Person {
    pub n: usize,
    pub mail: String,
    pub user: String,
    pub account: i64,
    key: Vec<u8>,
    credential: String,
    pub cookie: String,
}

/// Where the person is, as Cloudflare would say: everybody somewhere else.
fn address(n: usize) -> String {
    format!("10.{}.{}.{}", n >> 16 & 255, n >> 8 & 255, n & 255)
}

fn trouble(e: reqwest::Error) -> Trouble {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        "connection lost".into()
    }
}

/// CBOR: a byte string.
fn cbor_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = match data.len() {
        n @ 0..24 => vec![0x40 | n as u8],
        n @ 24..256 => vec![0x58, n as u8],
        n => vec![0x59, (n >> 8) as u8, n as u8],
    };
    out.extend(data);
    out
}

impl Person {
    /// A new account of Envelope for person `n`.
    pub async fn sign_up(site: &Arc<Site>, n: usize, mail: &str) -> Result<Device, Trouble> {
        let start = json!({ "name": format!("Person {n}"), "invite": site.invite });
        let (started, _) = post(site, n, "", "/api/passkeys/sign-up/start", &start).await?;
        let key =
            EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).map_err(|e| e.to_string())?;
        let mut id = [0u8; 16];
        aws_lc_rs::rand::fill(&mut id).map_err(|e| e.to_string())?;

        // What an authenticator answers: who it is for, that the person was
        // there and verified, and the new public key (COSE).
        let public = key.public_key().as_ref();
        let mut cose = vec![0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 0x20];
        cose.extend(&public[1..33]);
        cose.extend([0x22, 0x58, 0x20]);
        cose.extend(&public[33..65]);
        let mut data = authenticator_data(&started, 0x45);
        data.extend([0; 16]);
        data.extend([0, id.len() as u8]);
        data.extend(id);
        data.extend(cose);
        let mut attestation = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData".to_vec();
        attestation.extend(cbor_bytes(&data));

        let credential = B64.encode(id);
        let answer = json!({
            "id": started["id"],
            "credential": {
                "id": credential, "rawId": credential, "type": "public-key",
                "authenticatorAttachment": "platform",
                "response": {
                    "clientDataJSON": B64.encode(client_data(site, "webauthn.create", &started)),
                    "attestationObject": B64.encode(attestation),
                    "transports": ["internal"],
                },
                "clientExtensionResults": {},
            }
        });
        let (session, cookie) = post(site, n, "", "/api/passkeys/sign-up/finish", &answer).await?;
        let key = key
            .to_pkcs8v1()
            .map_err(|e| e.to_string())?
            .as_ref()
            .to_vec();
        let person = Person {
            n,
            mail: mail.into(),
            user: session["user"]["id"].as_str().unwrap_or_default().into(),
            account: 0,
            key,
            credential,
            cookie,
        };
        Ok(Device {
            site: site.clone(),
            cookie: person.cookie.clone(),
            person,
        })
    }

    /// Signs in with the passkey, on another device.
    pub async fn sign_in(&self, site: &Arc<Site>) -> Result<Device, Trouble> {
        let (started, _) =
            post(site, self.n, "", "/api/passkeys/sign-in/start", &json!({})).await?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &self.key)
            .map_err(|e| e.to_string())?;
        let data = authenticator_data(&started, 0x05);
        let client = client_data(site, "webauthn.get", &started);
        let mut signed = data.clone();
        signed.extend(Sha256::digest(&client));
        let signature = key
            .sign(&SystemRandom::new(), &signed)
            .map_err(|e| e.to_string())?;
        // The passkey remembers the 16 bytes of the person's id.
        let handle: Vec<u8> = self
            .user
            .replace('-', "")
            .as_bytes()
            .chunks(2)
            .filter_map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())
            .collect();
        let answer = json!({
            "id": started["id"],
            "credential": {
                "id": self.credential, "rawId": self.credential, "type": "public-key",
                "authenticatorAttachment": "platform",
                "response": {
                    "clientDataJSON": B64.encode(client),
                    "authenticatorData": B64.encode(data),
                    "signature": B64.encode(signature.as_ref()),
                    "userHandle": B64.encode(handle),
                },
                "clientExtensionResults": {},
            }
        });
        let (_, cookie) = post(site, self.n, "", "/api/passkeys/sign-in/finish", &answer).await?;
        Ok(Device {
            site: site.clone(),
            person: self.clone(),
            cookie,
        })
    }

    /// The device that signed up.
    pub fn device(&self, site: &Arc<Site>) -> Device {
        Device {
            site: site.clone(),
            person: self.clone(),
            cookie: self.cookie.clone(),
        }
    }
}

fn authenticator_data(started: &Value, flags: u8) -> Vec<u8> {
    let options = &started["options"]["publicKey"];
    let site = options["rp"]["id"].as_str().or(options["rpId"].as_str());
    let mut data = Sha256::digest(site.unwrap_or("localhost")).to_vec();
    data.push(flags);
    data.extend([0; 4]);
    data
}

fn client_data(site: &Site, kind: &str, started: &Value) -> Vec<u8> {
    let challenge = &started["options"]["publicKey"]["challenge"];
    json!({ "type": kind, "challenge": challenge, "origin": site.base, "crossOrigin": false })
        .to_string()
        .into_bytes()
}

/// Posts JSON; gives the answer, and the cookie when one was set.
async fn post(
    site: &Site,
    n: usize,
    cookie: &str,
    path: &str,
    body: &Value,
) -> Result<(Value, String), Trouble> {
    let ask = site
        .request(Method::POST, path, n, cookie)
        .timeout(PATIENCE)
        .json(body);
    let answer = ask.send().await.map_err(trouble)?;
    let status = answer.status();
    let set = answer
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok());
    let cookie = set
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .to_owned();
    let body = site.read(answer).await?;
    let json: Value = serde_json::from_slice(&body).unwrap_or_default();
    if !status.is_success() {
        let kind = json["kind"].as_str().unwrap_or("?").to_owned();
        return Err(format!(
            "{} {kind} {}",
            status.as_u16(),
            json["message"].as_str().unwrap_or("")
        ));
    }
    Ok((json, cookie))
}

/// A browser or an app somebody is signed in with.
#[derive(Clone)]
pub struct Device {
    pub site: Arc<Site>,
    pub person: Person,
    pub cookie: String,
}

/// What a listening device heard.
#[derive(Default)]
pub struct Heard {
    pub events: AtomicU64,
    pub mail_changed: AtomicU64,
    pub ended: AtomicU64,
    pub connected: AtomicBool,
}

impl Device {
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.site.request(method, path, self.person.n, &self.cookie)
    }

    /// Runs a command, and remembers under its name how long it took.
    pub async fn call(&self, command: &'static str, args: Value) -> Result<Value, Trouble> {
        self.call_as(command, command, args).await
    }

    pub async fn call_as(
        &self,
        name: &'static str,
        command: &str,
        args: Value,
    ) -> Result<Value, Trouble> {
        let start = Instant::now();
        let result = post(
            &self.site,
            self.person.n,
            &self.cookie,
            &format!("/api/call/{command}"),
            &args,
        )
        .await;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let result = result.and_then(|(mut answer, _)| match answer.get("err") {
            Some(e) => Err(format!(
                "err {} {}",
                e["kind"].as_str().unwrap_or("?"),
                e["message"].as_str().unwrap_or("")
            )),
            None => Ok(answer["ok"].take()),
        });
        match &result {
            Ok(_) => self.site.times.add(name, ms),
            Err(why) => self.site.times.trouble(name, why),
        }
        result
    }

    /// Several commands in one request, as the app does when it opens.
    pub async fn calls(
        &self,
        name: &'static str,
        calls: &[(&str, Value)],
    ) -> Result<Vec<Value>, Trouble> {
        let start = Instant::now();
        let list: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(id, (command, args))| json!({ "id": id, "command": command, "args": args }))
            .collect();
        let ask = self
            .request(Method::POST, "/api/call")
            .timeout(PATIENCE)
            .json(&json!({ "calls": list }));
        let result = async {
            let answer = ask.send().await.map_err(trouble)?;
            if !answer.status().is_success() {
                return Err(format!("{}", answer.status().as_u16()));
            }
            let body = self.site.read(answer).await?;
            String::from_utf8(body).map_err(|e| e.to_string())
        }
        .await;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let text = result.inspect_err(|why| self.site.times.trouble(name, why))?;
        let mut out = vec![Value::Null; calls.len()];
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut line: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
            if let Some(e) = line.get("err") {
                let why = format!("err {}", e["kind"].as_str().unwrap_or("?"));
                self.site.times.trouble(name, &why);
                return Err(why);
            }
            if let Some(slot) = line["id"].as_u64().and_then(|id| out.get_mut(id as usize)) {
                *slot = line["ok"].take();
            }
        }
        self.site.times.add(name, ms);
        Ok(out)
    }

    /// Sends a file for a command to use.
    pub async fn send_file(&self, name: &str, data: Vec<u8>) -> Result<Value, Trouble> {
        let ask = self
            .request(Method::POST, &format!("/api/files?name={name}"))
            .body(data);
        let answer = ask.send().await.map_err(trouble)?;
        if !answer.status().is_success() {
            return Err(format!("{}", answer.status().as_u16()));
        }
        serde_json::from_slice(&self.site.read(answer).await?).map_err(|e| e.to_string())
    }

    /// Listens to events until it is dropped, and comes back when the stream
    /// ends. `looks`: the app is open, and reads its list again as things
    /// change.
    pub async fn listen(&self, looks: bool, heard: Arc<Heard>) {
        let mut last = String::new();
        loop {
            if let Err(why) = self.listen_once(looks, &heard, &mut last).await {
                self.site.times.trouble("events", &why);
            }
            if heard.connected.swap(false, Relaxed) {
                heard.ended.fetch_add(1, Relaxed);
            }
            tokio::time::sleep(Duration::from_millis(1000 + micros() as u64 % 2000)).await;
        }
    }

    async fn listen_once(
        &self,
        looks: bool,
        heard: &Heard,
        last: &mut String,
    ) -> Result<(), Trouble> {
        let start = Instant::now();
        let ask = self
            .request(Method::GET, "/api/events?tz=Europe/Istanbul")
            .header("last-event-id", last.as_str());
        let answer = ask.send().await.map_err(trouble)?;
        if !answer.status().is_success() {
            return Err(format!("{}", answer.status().as_u16()));
        }
        let mut stream = answer.bytes_stream();
        let mut text: Vec<u8> = Vec::new();
        let mut look_at: Option<tokio::time::Instant> = None;
        loop {
            let soon = async {
                match look_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            let piece = tokio::select! {
                piece = tokio::time::timeout(Duration::from_secs(45), stream.next()) => piece,
                () = soon => {
                    look_at = None;
                    let _ = self.calls("after a change", &[("threads", inbox(0, 50)), ("folders", json!({}))]).await;
                    continue;
                }
            };
            match piece {
                Err(_) => return Err("silent for 45 s".into()),
                Ok(None) => return Ok(()),
                Ok(Some(piece)) => {
                    let piece = piece.map_err(trouble)?;
                    self.site.received.fetch_add(piece.len() as u64, Relaxed);
                    text.extend(piece);
                }
            }
            let arrived = micros();
            while let Some(end) = text.windows(2).position(|w| w == b"\n\n") {
                let event: Vec<u8> = text.drain(..end + 2).collect();
                let event = String::from_utf8_lossy(&event);
                let field = |name: &str| {
                    event
                        .lines()
                        .find_map(|l| l.strip_prefix(name))
                        .unwrap_or("")
                };
                let id = field("id: ");
                if !id.is_empty() {
                    *last = id.into();
                }
                match field("event: ") {
                    "hello" => {
                        heard.connected.store(true, Relaxed);
                        self.site
                            .times
                            .add("events: hello", start.elapsed().as_secs_f64() * 1000.0);
                    }
                    "engine" => {
                        heard.events.fetch_add(1, Relaxed);
                        let data: Value = serde_json::from_str(field("data: ")).unwrap_or_default();
                        match data["type"].as_str() {
                            Some("newMail") => {
                                for thread in data["threads"].as_array().into_iter().flatten() {
                                    let subject = thread["subject"].as_str().unwrap_or("");
                                    // The mail server wrote into it when it came.
                                    if let Some(at) = subject
                                        .strip_prefix("Load ")
                                        .and_then(|s| s.parse::<i64>().ok())
                                        .filter(|at| *at >= self.site.since)
                                    {
                                        self.site
                                            .times
                                            .add("mail → device", (arrived - at) as f64 / 1000.0);
                                    }
                                }
                            }
                            Some("mailChanged") => {
                                heard.mail_changed.fetch_add(1, Relaxed);
                                if looks && look_at.is_none() {
                                    look_at = Some(
                                        tokio::time::Instant::now() + Duration::from_millis(250),
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    "bye" => return Err("signed out".into()),
                    _ => {}
                }
            }
        }
    }

    /// Adds the mail account, and waits for its first mail.
    pub async fn add_account(&mut self, imap: u16, smtp: u16) -> Result<(), Trouble> {
        let server = |port: u16| json!({ "host": "localhost", "port": port, "security": "tls", "username": "" });
        let input = json!({
            "email": self.person.mail, "name": format!("Person {}", self.person.n), "provider": "generic", "password": "password",
            "config": {
                "auth": "password", "imap": server(imap), "smtp": server(smtp), "caldavUrl": null, "carddavUrl": null,
                "acceptInvalidCerts": true, "saveSentCopy": null, "bodySyncDays": null,
            },
        });
        let start = Instant::now();
        let account = self
            .call("account_add_password", json!({ "input": input }))
            .await?;
        self.person.account = account["id"].as_i64().unwrap_or_default();
        while start.elapsed() < Duration::from_secs(120) {
            let page = self
                .call_as("threads (new)", "threads", inbox(0, 50))
                .await?;
            if page["items"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
            {
                self.site
                    .times
                    .add("first mail", start.elapsed().as_secs_f64() * 1000.0);
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err("no mail in two minutes".into())
    }
}

/// The arguments for the inbox's list.
pub fn inbox(offset: i64, limit: i64) -> Value {
    json!({ "query": { "mailbox": { "kind": "unified", "role": "inbox" }, "offset": offset, "limit": limit } })
}

/// Everybody made so far.
pub fn load(path: &std::path::Path) -> Vec<Person> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn save(path: &std::path::Path, people: &[Person]) -> std::io::Result<()> {
    let lines: Vec<String> = people
        .iter()
        .filter_map(|p| serde_json::to_string(p).ok())
        .collect();
    std::fs::write(path, lines.join("\n") + "\n")
}
