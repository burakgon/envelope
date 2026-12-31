//! `/api/call`: the engine's commands.
//!
//! What was asked for runs in a task of its own, the opening of the mailbox
//! included: a command that changes something is carried out whether or not
//! somebody still waits for its answer.

use std::borrow::Cow;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::response::Response;
use bytes::Bytes;
use envelope_api::{CallError, Reply};
use envelope_cloud::{Error, Via, Who};
use envelope_core::db::misc;
use futures::{FutureExt, StreamExt, stream};
use http::HeaderMap;
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use super::answer::{self, JSON, LINES, With, Written};
use super::body::{self, Arrived};
use super::{Caller, NO_ROOM, Refused};
use crate::content;
use crate::limits::{self, BODY, LARGE_BODY, Permit, Places};
use crate::repeats::{Asked, LONGEST_KEY, Made, Outcome, went_wrong};
use crate::room::Use;
use crate::rooms::{Inner, Person};

/// Commands that carry pictures pasted into a text: drafts, signatures and
/// templates. The composer takes up to 10 MB each.
const WITH_PICTURES: [&str; 4] = ["save_draft", "send", "identity_save", "settings_set"];
/// Commands that answer with whole messages.
const WITH_MESSAGES: [&str; 2] = ["message_source", "load_bodies"];
/// A list of more than this takes up as much memory as they do.
const LONG: usize = 4 * 1024 * 1024;
/// Commands that write a file for the person to fetch.
const WITH_FILES: [&str; 8] = [
    "attachment_save",
    "attachments_save_all",
    "contacts_export",
    "crypto_export_file",
    "file_part_save",
    "folder_export",
    "message_save",
    "smime_export_file",
];
/// Calls sent together, and of these how many that only read run at once.
const TOGETHER: usize = 100;
const AT_ONCE: usize = 8;
/// A setting larger than this is not sent along with the news of it.
const SETTING: usize = 16 * 1024;

/// A command and who asks for it.
struct Call {
    inner: Arc<Inner>,
    person: Arc<Person>,
    who: Who,
    command: String,
    args: Args,
    /// What tells that it is the same one again.
    key: Option<String>,
    /// For arguments that came as a large body.
    large: Option<Large>,
}

/// What it takes to have a large body in memory. The place of its command
/// comes first: what all people share is taken last, and given back first.
struct Large {
    place: Permit,
    _turn: Permit,
    _own: Permit,
}

#[derive(Clone)]
enum Args {
    Sent(Bytes),
    Part(Option<Box<RawValue>>),
}

impl Args {
    /// A JSON object, or what `envelope-api` will refuse as one.
    fn json(&self) -> Result<&str, CallError> {
        let text = match self {
            Args::Part(None) => "",
            Args::Part(Some(raw)) => raw.get(),
            Args::Sent(body) => std::str::from_utf8(body)
                .map_err(|_| CallError::new("invalid", "The arguments are not text."))?,
        };
        Ok(if text.trim().is_empty() { "{}" } else { text })
    }
}

impl Call {
    /// Runs the command, or finds out what came of it when it was asked for
    /// before. None when `nobody` waits for that any more.
    async fn run(
        self,
        room: &Use,
        id: Option<&RawValue>,
        nobody: impl Future<Output = ()>,
    ) -> Option<Written> {
        let (command, began) = (self.command.clone(), Instant::now());
        let written = self.answer(room, id, nobody).await;
        let ms = began.elapsed().as_millis() as u64;
        if ms > SLOW {
            tracing::warn!(command, ms, "slow call");
        }
        written
    }

    async fn answer(
        mut self,
        room: &Use,
        id: Option<&RawValue>,
        nobody: impl Future<Output = ()>,
    ) -> Option<Written> {
        tokio::pin!(nobody);
        let large = self.large.take();
        let (outcome, places) = match self.args.json() {
            Err(e) => (Err(e), None),
            Ok(args) if self.inner.commands.only_reads(&self.command) => {
                let (outcome, places) = self.read(room, args, nobody.as_mut()).await?;
                (outcome, Some(places))
            }
            Ok(args) => match self.asked(args) {
                Some(Asked::Again(again)) => tokio::select! {
                    outcome = again.outcome() => (outcome, None),
                    () = &mut nobody => return None,
                },
                Some(Asked::Other) => {
                    let e = CallError::new("invalid", "This key was sent with something else.");
                    (Err(e), None)
                }
                first => {
                    let (outcome, place) = self.change(room, args, large).await;
                    if let Some(Asked::First(first)) = first {
                        if is_the_end(room, &outcome) {
                            first.ended(&outcome);
                        } else {
                            first.undone(&outcome);
                        }
                    }
                    (outcome, Some((place, Vec::new())))
                }
            },
        };
        let Call {
            inner,
            person,
            args,
            ..
        } = self;
        // They can be large, too.
        drop(args);
        let written = write(id, outcome);
        // The next one gets this place once there is room for the answer: who
        // asks and never reads waits for themselves.
        let room = person.limits.answer(written.size(), &inner.answers);
        let memory = tokio::select! {
            memory = room => memory,
            () = nobody => return None,
        };
        drop(places);
        Some(written.in_room(memory))
    }

    fn asked(&self, args: &str) -> Option<Asked> {
        let (key, from) = (self.key.as_deref()?, self.who.id());
        Some(self.person.repeats.ask(from, key, &self.command, args))
    }

    /// One that only reads is left out when nobody waits for it any more. Once
    /// it has begun it keeps its place until it ends: what works on a thread
    /// cannot be stopped, and who asks and hangs up, over and over, would soon
    /// have all threads of the server.
    async fn read(
        &self,
        room: &Use,
        args: &str,
        mut nobody: Pin<&mut impl Future<Output = ()>>,
    ) -> Option<(Outcome, Places)> {
        let (limits, command) = (&self.person.limits, self.command.as_str());
        let places = async {
            if !self.is_long(room).await {
                return (limits.place().await, Vec::new());
            }
            // The one of all people last, and not kept from them by somebody
            // who waits for their own.
            let mut more = vec![limits.message().await];
            let place = limits.place().await;
            more.extend(limits::soon(&self.inner.messages).await);
            (place, more)
        };
        let (place, more) = tokio::select! {
            biased;
            () = &mut nobody => return None,
            places = places => places,
        };
        if let Err(e) = self.may(args, !more.is_empty()) {
            return Some((Err(e), (place, more)));
        }
        let thread = self.inner.commands.has_a_thread(command);
        let work = self.inner.commands.call(&room.engine, command, args);
        let work = limits.run(place, !thread, work);
        tokio::pin!(work);
        let (result, place) = tokio::select! {
            done = &mut work => done,
            () = nobody => {
                if thread {
                    let _ = work.await;
                } else if !envelope_api::ends_when_dropped(command) {
                    let _ = tokio::time::timeout(self.inner.timing.goes_on, work).await;
                }
                return None;
            }
        };
        Some((outcome(room, result), (place, more)))
    }

    /// One that changes something goes on to its end, whoever waits for it.
    async fn change(&self, room: &Use, args: &str, large: Option<Large>) -> (Outcome, Permit) {
        let limits = &self.person.limits;
        let (place, _large) = match large {
            Some(Large { place, _turn, _own }) => (place, Some((_turn, _own))),
            None => (limits.place().await, None),
        };
        if let Err(e) = self.may(args, args.len() > BODY) {
            return (Err(e), place);
        }
        let thread = self.inner.commands.has_a_thread(&self.command);
        let work = self.inner.commands.call(&room.engine, &self.command, args);
        let (result, place) = limits.run(place, !thread, work).await;
        let outcome = outcome(room, result);
        // Also after a failure: part of it may have been done.
        room.urgent();
        if room.is_lost() {
            // Another machine has the mailbox: this was done to a copy that
            // nobody will see again.
            return (Err(unreachable()), place);
        }
        if self.command == "settings_set" && outcome.is_ok() {
            self.tell_devices(room).await;
        }
        (outcome, place)
    }

    /// Whether the answer may take up a lot of memory while it is made.
    async fn is_long(&self, room: &Use) -> bool {
        // Drafts have pictures in them, and so have signatures. Nearly always
        // they are small, and how large they are is asked first.
        let size: fn(&Connection) -> envelope_core::Result<usize> = match self.command.as_str() {
            "drafts" => |c| Ok(misc::drafts_size(c, 0)?.0),
            "identities" => misc::identities_size,
            "outbox" => misc::outbox_size,
            command => return WITH_MESSAGES.contains(&command),
        };
        let db = room.engine.db.clone();
        let look = move || db.read(size).map_err(Error::internal);
        let size = self.person.limits.on_a_thread(look).await;
        size.is_ok_and(|size| size > LONG)
    }

    /// Whether this can be done right now, and there is memory when it takes
    /// `much`.
    fn may(&self, args: &str, much: bool) -> Result<(), CallError> {
        if self.too_often(args) {
            let why = "That was too often. Try again in ten minutes.";
            return Err(CallError::new(TOO_MANY, why));
        }
        if WITH_FILES.contains(&self.command.as_str()) && !self.inner.has_room() {
            return Err(CallError::new("noRoom", NO_ROOM));
        }
        // In a moment there is some again, and without this the server goes
        // down for everybody.
        if much && self.inner.has_no_memory() {
            let why = "Envelope has too much to do right now. Try again in a moment.";
            return Err(CallError::new(TOO_MANY, why));
        }
        Ok(())
    }

    /// Whether the person tries passwords at mail servers, or looks addresses
    /// up, more often than anybody would who adds an account.
    fn too_often(&self, args: &str) -> bool {
        #[derive(Deserialize)]
        struct Update {
            patch: Patch,
        }
        #[derive(Deserialize)]
        struct Patch {
            config: Option<IgnoredAny>,
            password: Option<IgnoredAny>,
            #[serde(rename = "davPassword")]
            dav_password: Option<IgnoredAny>,
        }
        impl Patch {
            fn signs_in(&self) -> bool {
                self.config.is_some() || self.password.is_some() || self.dav_password.is_some()
            }
        }
        let limits = &self.person.limits;
        match self.command.as_str() {
            "account_add_password"
            | "account_add_exchange"
            | "account_add_shared"
            | "account_verify"
            | "account_dav_sign_in" => !limits.tries.again(),
            // With these the engine signs in anew.
            "account_update" => {
                let update = serde_json::from_str::<Update>(args);
                update.is_ok_and(|u| u.patch.signs_in()) && !limits.tries.again()
            }
            "discover" => !limits.lookups.again(),
            _ => false,
        }
    }

    /// The person's other devices take the setting over.
    async fn tell_devices(&self, room: &Use) {
        let args = self.args.clone();
        // One with pictures in it takes a while to read, and is not taken apart
        // just to be left out.
        let news = if args.json().is_ok_and(|args| args.len() <= BODY) {
            setting(&args)
        } else {
            let read = tokio::task::spawn_blocking(move || setting(&args));
            read.await.unwrap_or_default()
        };
        if let Some(mut news) = news {
            news["from"] = json!(self.who.id());
            room.hub.publish("setting", &news);
        }
    }
}

/// The key of a setting that was set, and its value unless that is large.
fn setting(args: &Args) -> Option<Value> {
    #[derive(Deserialize)]
    struct Set<'a> {
        #[serde(borrow)]
        key: Cow<'a, str>,
        #[serde(borrow)]
        value: &'a RawValue,
    }
    let Set { key, value } = serde_json::from_str(args.json().ok()?).ok()?;
    let mut news = json!({ "key": (key.len() <= SETTING).then_some(key)? });
    if value.get().len() <= SETTING {
        news["value"] = serde_json::from_str(value.get()).ok()?;
    }
    Some(news)
}

/// Whether this is what came of a change, and asking again changes nothing.
/// Not so when it was not even tried, or went down with the mailbox.
fn is_the_end(room: &Use, outcome: &Outcome) -> bool {
    match outcome {
        Ok(_) => true,
        Err(e) => {
            let untried = [TOO_MANY, "noRoom"].contains(&e.kind.as_str());
            !untried && !room.closing.is_cancelled() && !room.is_lost()
        }
    }
}

fn outcome(room: &Use, result: Result<Reply, CallError>) -> Outcome {
    let made = |reply: Reply| Made {
        json: reply.json.into(),
        download: reply.download,
    };
    or_closing(room, result).map(made)
}

/// An engine refuses everything while its mailbox closes. That is no answer:
/// asked once more, it opens again.
pub(super) fn or_closing<T>(room: &Use, result: Result<T, CallError>) -> Result<T, CallError> {
    result.map_err(|e| match e.kind.as_str() {
        "error" if room.closing.is_cancelled() => unreachable(),
        _ => e,
    })
}

fn unreachable() -> CallError {
    CallError::new("network", Error::Unavailable(String::new()).to_string())
}

const TOO_MANY: &str = "tooMany";
/// How long a call takes, in milliseconds, before the log says which it was.
const SLOW: u64 = 5_000;

/// `{"ok":…}` or `{"err":…}` around what a command answered, which is JSON
/// already; a line of its own with the `id` of a call among several.
fn write(id: Option<&RawValue>, outcome: Outcome) -> Written {
    let (mut head, mut tail) = (String::from("{"), String::new());
    if let Some(id) = id {
        head.push_str("\"id\":");
        head.push_str(id.get());
        head.push(',');
    }
    let json = match outcome {
        Ok(made) => {
            head.push_str("\"ok\":");
            if let Some(file) = &made.download {
                tail.push_str(",\"download\":");
                tail.push_str(&Value::from(address(file)).to_string());
            }
            made.json
        }
        Err(e) => {
            head.push_str("\"err\":");
            let e = json!({ "message": e.message, "kind": e.kind });
            e.to_string().into()
        }
    };
    tail.push('}');
    if id.is_some() {
        tail.push('\n');
    }
    Written::new(head, json, tail)
}

/// `<id>/<name>` as part of an address.
fn address(file: &str) -> String {
    match file.split_once('/') {
        Some((id, name)) => format!("{id}/{}", content::segment(name)),
        None => content::segment(file),
    }
}

/// One that a button of a notification stands for: `user` need not be signed
/// in anywhere for it.
pub(super) async fn by_a_button(
    inner: Arc<Inner>,
    user: Uuid,
    command: &str,
    args: &Value,
) -> Result<(), Refused> {
    let person = inner.person(user);
    let request = person.limits.request()?;
    let (command, args) = (command.to_owned(), args.to_string());
    let done = tokio::spawn(async move {
        let _request = request;
        let room = inner.enter(user).await?;
        let call = Call {
            inner,
            person,
            who: Who {
                user,
                via: Via::App(Uuid::nil()),
            },
            command,
            args: Args::Part(None),
            key: None,
            large: None,
        };
        Ok::<_, Refused>(call.change(&room, &args, None).await.0)
    });
    let outcome = done
        .await
        .map_err(|e| Error::internal(format!("a button broke off: {e}")))??;
    match outcome {
        Ok(_) => Ok(()),
        // The phone tries this again, and nothing else.
        Err(e) if e.kind == "network" => Err(Error::Unavailable(e.message).into()),
        Err(e) if e.kind == TOO_MANY => Err(Error::TooMany.into()),
        Err(e) => Err(Error::Invalid(e.message).into()),
    }
}

fn broke_off() -> Written {
    write(None, Err(went_wrong()))
}

/// `POST /api/call/{command}`
pub(super) async fn one(
    State(inner): State<Arc<Inner>>,
    Caller {
        who,
        person,
        request,
    }: Caller,
    Path(command): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Refused> {
    let key = match headers.get("idempotency-key") {
        Some(key) => Some(good_key(key.to_str().unwrap_or_default())?),
        None => None,
    };
    let most = if WITH_PICTURES.contains(&command.as_str()) {
        LARGE_BODY
    } else {
        BODY
    };
    let arrived = body::read(&inner, &person, body, most).await?;
    let (plain, alive) = (inner.timing.plain, inner.timing.alive);
    // Taken until the work is done and the answer too.
    let request = Arc::new(request);
    let with = With {
        held: request.clone(),
        stalls: inner.timing.stalls,
    };

    let (mut done, mut answer) = oneshot::channel();
    tokio::spawn(async move {
        let _request = request;
        let answered = async {
            let room = inner.enter(who.user).await?;
            // Until here it was on the disk.
            let (args, large) = match arrived {
                Arrived::Here(args) => (args, None),
                Arrived::Large(large) => {
                    let place = person.limits.place().await;
                    let _turn = limits::turn(&inner.large).await;
                    let (args, _own) = large.read().await?;
                    (args, Some(Large { place, _turn, _own }))
                }
            };
            let call = Call {
                inner,
                person,
                who,
                command,
                args: Args::Sent(args),
                key,
                large,
            };
            Ok::<_, Refused>(call.run(&room, None, done.closed()).await)
        }
        .await;
        if let Some(answer) = answered.transpose() {
            let _ = done.send(answer);
        }
    });
    if let Ok(result) = tokio::time::timeout(plain, &mut answer).await {
        let written = result.unwrap_or_else(|_| Ok(broke_off()))?;
        return Ok(answer::whole(JSON, written, with));
    }
    // The headers go out now, with a first sign of life.
    let answer = async move {
        match answer.await {
            Ok(Ok(written)) => written,
            Ok(Err(e)) => {
                tracing::warn!(error = ?e, "a mailbox did not open in time for its answer");
                write(None, Err(unreachable()))
            }
            Err(_) => broke_off(),
        }
    };
    let answer = Box::pin(answer::pieces(stream::once(answer)));
    let first = stream::once(std::future::ready(Bytes::from_static(b" ")));
    let pieces = first.chain(answer::alive(answer, b" ", alive));
    Ok(answer::streamed(JSON, pieces, with))
}

#[derive(Deserialize)]
struct Many {
    calls: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    id: Box<RawValue>,
    command: String,
    #[serde(default)]
    args: Option<Box<RawValue>>,
    #[serde(default)]
    key: Option<String>,
}

/// It is sent back as it came, so it is only what it may be.
fn good_id(id: &RawValue) -> bool {
    match serde_json::from_str(id.get()) {
        Ok(Value::Number(_)) => id.get().len() <= 64,
        Ok(Value::String(s)) => s.len() <= 64,
        _ => false,
    }
}

fn good_key(key: &str) -> Result<String, Error> {
    if key.is_empty() || key.chars().count() > LONGEST_KEY {
        return Err(Error::Invalid(format!(
            "A key is a text of up to {LONGEST_KEY} characters."
        )));
    }
    Ok(key.to_owned())
}

/// `POST /api/call`
pub(super) async fn many(
    State(inner): State<Arc<Inner>>,
    Caller {
        who,
        person,
        request,
    }: Caller,
    body: Body,
) -> Result<Response, Refused> {
    let body = body::text(&inner, &person, body, BODY).await?;
    let Many { calls } = serde_json::from_slice(&body)
        .map_err(|e| Error::Invalid(format!("These are not calls: {e}")))?;
    drop(body);
    if calls.len() > TOGETHER {
        return Err(Error::Invalid(format!("Up to {TOGETHER} calls go together.")).into());
    }
    if !calls.iter().all(|c| good_id(&c.id)) {
        return Err(Error::Invalid("A call's id is a number or a short text.".into()).into());
    }
    for key in calls.iter().filter_map(|c| c.key.as_deref()) {
        good_key(key)?;
    }
    let (plain, alive) = (inner.timing.plain, inner.timing.alive);
    let request = Arc::new(request);
    let with = With {
        held: request.clone(),
        stalls: inner.timing.stalls,
    };

    let (opened, open) = oneshot::channel();
    let (lines, mut answers) = mpsc::channel::<Written>(AT_ONCE);
    tokio::spawn(async move {
        let _request = request;
        let room = match inner.enter(who.user).await {
            Ok(room) => {
                let _ = opened.send(Ok(()));
                room
            }
            Err(e) => {
                // Too late for a status: every call gets its answer.
                if opened.send(Err(e)).is_err() {
                    for call in &calls {
                        let line = write(Some(&call.id), Err(unreachable()));
                        let _ = lines.send(line).await;
                    }
                }
                return;
            }
        };
        let run = |named: Named| {
            let (room, lines) = (&room, &lines);
            let call = Call {
                inner: inner.clone(),
                person: person.clone(),
                who: who.clone(),
                command: named.command,
                args: Args::Part(named.args),
                key: named.key,
                large: None,
            };
            async move {
                let id = Some(&*named.id);
                let run = AssertUnwindSafe(call.run(room, id, lines.closed()));
                // One that panics does not take the others along.
                let line = run
                    .catch_unwind()
                    .await
                    .unwrap_or_else(|_| Some(write(id, Err(went_wrong()))));
                if let Some(line) = line {
                    let _ = lines.send(line).await;
                }
            }
        };
        // A change waits for what was asked before it, and what was asked after
        // it waits for the change: a star that is set and taken away again is
        // gone. What only reads in between runs side by side.
        let reads = |call: &Named| inner.commands.only_reads(&call.command);
        let mut calls = calls.into_iter().peekable();
        while let Some(call) = calls.next() {
            let mut together = vec![call];
            while reads(&together[0])
                && let Some(next) = calls.next_if(reads)
            {
                together.push(next);
            }
            stream::iter(together)
                .for_each_concurrent(AT_ONCE, &run)
                .await;
        }
    });
    if let Ok(result) = tokio::time::timeout(plain, open).await {
        result.unwrap_or_else(|_| Err(Error::Internal("a batch broke off".into())))?;
    }
    let answers = stream::poll_fn(move |cx| answers.poll_recv(cx));
    let answers = Box::pin(answer::pieces(answers));
    Ok(answer::streamed(
        LINES,
        answer::alive(answers, b" ", alive),
        with,
    ))
}
