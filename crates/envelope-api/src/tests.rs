use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::thread::ThreadId;
use std::time::Duration;

use envelope_core::ai::AiTask;
use envelope_core::model::EngineEvent;
use envelope_core::{Durable, Engine, EventSink, Options, Paths, SecretsKey};
use serde_json::{Map, Value, json};

use crate::args::camel_case;
use crate::commands::{COMMANDS, Command, find};
use crate::{
    CallError, FILES, Reply, Steps, ai_run, call, check_new_account, ends_when_dropped,
    files_taken, is_quick, only_reads,
};

// Several of these run with a few threads, as the app and the server do; the
// others with one, where anything that holds it up holds up the test.

/// The threads that told of changed accounts.
type Told = Arc<Mutex<Vec<ThreadId>>>;

struct Events(Told);

impl EventSink for Events {
    fn emit(&self, event: EngineEvent) {
        if matches!(event, EngineEvent::AccountsChanged) {
            self.0.lock().unwrap().push(std::thread::current().id());
        }
    }
}

/// An engine with an account that never connects, in a folder that goes with it.
struct Mailbox {
    engine: Engine,
    dir: PathBuf,
    told: Told,
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl std::ops::Deref for Mailbox {
    type Target = Engine;
    fn deref(&self) -> &Engine {
        &self.engine
    }
}

fn mailbox(hosted: bool) -> Mailbox {
    mailbox_in(hosted, Durable::new(|| async { Ok(()) }))
}

/// One that is copied to a store.
fn mailbox_in(hosted: bool, store: Durable) -> Mailbox {
    let dir = std::env::temp_dir().join(format!("envelope-api-{}", uuid::Uuid::new_v4()));
    let options = Options {
        secrets: SecretsKey::new([7; 32]),
        hosted,
        ..Options::local(Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        })
    };
    let told = Told::default();
    // As on a server for everybody. What one at home may do besides is in
    // tests/at_home.rs: this holds for the whole process.
    envelope_net::set_reach(envelope_net::Reach::Public);
    let engine = Engine::start_durable(options, store, Events(told.clone())).expect("an engine");
    engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO accounts (id, kind, provider, email, name, color, enabled, config, created_at)
                   VALUES (1, 'imap', 'generic', 'me@example.org', 'Me', '#3e72d8', 0, '{}', 0);
                 INSERT INTO folders (id, account_id, remote_id, name, path, role)
                   VALUES (1, 1, 'INBOX', 'INBOX', 'INBOX', 'inbox');
                 INSERT INTO threads (id, account_id, subject, last_date) VALUES (1, 1, 'Plans', 1000);
                 INSERT INTO thread_folders (folder_id, thread_id, last_date) VALUES (1, 1, 1000);
                 INSERT INTO messages (id, account_id, thread_id, message_id, subject, date)
                   VALUES (1, 1, 1, 'a@example.org', 'Plans', 1000);
                 INSERT INTO message_folders (folder_id, message_id, uid, date) VALUES (1, 1, 1, 1000);",
            )?;
            Ok(())
        })
        .expect("an account");
    Mailbox { engine, dir, told }
}

async fn ask(engine: &Engine, command: &str, args: Value) -> Result<Value, CallError> {
    let reply = call(engine, command, &args.to_string()).await?;
    Ok(serde_json::from_str(&reply.json).expect("JSON"))
}

async fn kind_of(engine: &Engine, command: &str, args: &str) -> String {
    call(engine, command, args).await.expect_err(command).kind
}

/// Everything in the folder of files of a hosted engine.
fn files(engine: &Engine) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            out.push(entry.path());
            walk(&entry.path(), out);
        }
    }
    let mut out = Vec::new();
    walk(&engine.files_dir(), &mut out);
    out.sort();
    out
}

/// A file sent to a hosted engine, as the server keeps it.
fn upload(engine: &Engine, name: &str, content: &[u8]) -> String {
    let id = uuid::Uuid::new_v4();
    let dir = engine.files_dir().join(id.simple().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), content).unwrap();
    format!("upload:{id}/{name}")
}

/// An attachment of the only message, downloaded before so that no server is
/// asked. `size`: of nothing, which takes no room on the disk of whoever tests.
fn attachment(mailbox: &Mailbox, id: i64, name: &str, content: &str, size: Option<u64>) {
    let kept = mailbox
        .paths
        .cache
        .join("account-1")
        .join(format!("att-{id}"));
    std::fs::create_dir_all(&kept).unwrap();
    let file = kept.join(name.replace('/', "_"));
    std::fs::write(&file, content).unwrap();
    if let Some(size) = size {
        sparse(&file, size);
    }
    mailbox
        .db
        .write(|tx| {
            tx.execute(
                "INSERT INTO attachments (id, message_id, part_id, filename, mime_type, size)
                 VALUES (?, 1, ?, ?, 'application/pdf', 6)",
                (id, id.to_string(), name),
            )?;
            Ok(())
        })
        .unwrap();
}

/// A file of this size without anything in it.
fn sparse(path: &Path, size: u64) {
    let file = std::fs::File::create(path).unwrap();
    file.set_len(size).unwrap();
}

// ----- the interface and the table -------------------------------------------------

/// The calls in `engine.ts`: each command and the arguments it is sent.
fn calls_in(ts: &str) -> Vec<(String, BTreeSet<String>)> {
    let mut calls = Vec::new();
    for (at, _) in ts.match_indices("call") {
        let before = ts[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            continue;
        }
        // Perhaps with the type it answers with: `call<string | null>(`.
        let mut rest = &ts[at + "call".len()..];
        if rest.starts_with('<') {
            rest = &rest[rest.find('>').expect("a closed type") + 1..];
        }
        let Some(rest) = rest.strip_prefix("('") else {
            continue;
        };
        let (command, rest) = rest.split_once('\'').expect("a closed name");
        let rest = rest.trim_start();
        let args = match rest.strip_prefix(',') {
            Some(object) => keys_of(object.trim_start()),
            None => {
                assert!(rest.starts_with(')'), "{command}: {rest:.40}");
                BTreeSet::new()
            }
        };
        calls.push((command.to_owned(), args));
    }
    calls
}

/// The keys of the object literal `text` starts with.
fn keys_of(text: &str) -> BTreeSet<String> {
    let text = text.strip_prefix('{').expect("an object of arguments");
    let mut keys = BTreeSet::new();
    let mut entry = String::new();
    let mut depth = 0;
    let mut quote = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"' | '`') => quote = Some(c),
            (None, '{' | '[' | '(') => depth += 1,
            (None, '}') if depth == 0 => {
                keys.extend(key_of(&entry));
                return keys;
            }
            (None, '}' | ']' | ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                keys.extend(key_of(&std::mem::take(&mut entry)));
                continue;
            }
            _ => {}
        }
        entry.push(c);
    }
    panic!("the object of arguments does not end");
}

/// `quote` of `quote: quote ?? null`, or of `quote` alone.
fn key_of(entry: &str) -> Option<String> {
    let key = entry.split(':').next().unwrap_or(entry).trim();
    (!key.is_empty()).then(|| key.to_owned())
}

#[test]
fn commands_are_those_the_interface_calls() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/lib/api/engine.ts");
    let ts = std::fs::read_to_string(path).expect("src/lib/api/engine.ts");
    let calls = calls_in(&ts);
    assert!(calls.len() > 140, "only {} calls were found", calls.len());

    let mut wrong = Vec::new();
    for (name, sent) in &calls {
        let Some(command) = find(name) else {
            wrong.push(format!("{name}: no such command"));
            continue;
        };
        let taken: BTreeSet<String> = command.args.iter().map(|a| camel_case(a)).collect();
        if *sent != taken {
            wrong.push(format!("{name}: sent {sent:?}, takes {taken:?}"));
        }
    }
    let called: BTreeSet<&str> = calls.iter().map(|(name, _)| name.as_str()).collect();
    let uncalled: Vec<&str> = COMMANDS
        .iter()
        .map(|c| c.name)
        .filter(|name| !called.contains(name))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // The shells save settings themselves, and tell the other windows.
    assert_eq!(uncalled, ["settings_set"]);
}

#[test]
fn reads_the_calls_of_a_file() {
    let ts = "/** over `call`: here */ export function f(call: Call) { return {
        a: () => call('one'),
        b: (id) => call('two', { id, on: x ?? { y: [1, 2] }, list: a.b(c, 'd,}'), }),
        c: async () => { const p = await call<string | null>('three', { messageId }); recall('no') } } }";
    let set = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(
        calls_in(ts),
        [
            ("one".into(), set(&[])),
            ("two".into(), set(&["id", "on", "list"])),
            ("three".into(), set(&["messageId"])),
        ]
    );
}

#[test]
fn names_are_there_once() {
    let names: BTreeSet<&str> = COMMANDS.iter().map(|c| c.name).collect();
    assert_eq!(names.len(), COMMANDS.len());
}

/// The desktop app has the names without the table.
#[test]
fn what_the_apps_know_of_the_commands_is_so() {
    let names = |which: fn(&&Command) -> bool| -> Vec<&str> {
        let mut names: Vec<&str> = COMMANDS.iter().filter(which).map(|c| c.name).collect();
        names.sort_unstable();
        names
    };
    assert_eq!(names(|c| c.reads), envelope_model::READS);
    assert_eq!(
        names(|c| !c.reads && is_quick(c.name)),
        envelope_model::TAKE_TURNS
    );
}

#[test]
fn knows_what_only_reads() {
    for read in [
        "threads",
        "load_bodies",
        "occurrences",
        "contacts_list",
        "folder_export",
        "crypto_unlock",
    ] {
        assert!(only_reads(read), "{read}");
    }
    for write in [
        "set_flags",
        "save_draft",
        "send",
        "draft_for_message",
        "crypto_open",
        "crypto_lookup",
        "folder_import",
        "settings_set",
        "no_such_command",
    ] {
        assert!(!only_reads(write), "{write}");
    }
}

/// When a connection breaks off, the web app asks for these again without a
/// word: a change among them could be made twice.
#[test]
fn what_the_web_app_asks_again_only_reads() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/lib/cloud/calls.ts");
    let ts = std::fs::read_to_string(path).expect("src/lib/cloud/calls.ts");
    let (_, list) = ts.split_once("READS = new Set([").expect("its READS");
    let (list, _) = list.split_once(']').expect("the end of READS");
    let names: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
    assert!(names.contains(&"threads"), "{names:?}");
    let changes: Vec<&&str> = names.iter().filter(|name| !only_reads(name)).collect();
    assert!(changes.is_empty(), "{changes:?} change something");
}

// ----- arguments and errors ----------------------------------------------------------

#[tokio::test]
async fn says_what_is_wrong_with_a_call() {
    let mailbox = mailbox(false);
    let error = call(&mailbox, "no_such_command", "{}").await.unwrap_err();
    assert_eq!(error.kind, "unknown");

    // Left out, null where something is needed, and of another kind.
    let error = call(&mailbox, "set_label", r#"{"threadIds":[1],"add":true}"#)
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind.as_str(), error.message.as_str()),
        ("invalid", "set_label needs folderId.")
    );
    for args in [
        r#"{"id":null}"#,
        r#"{"id":"1"}"#,
        r#"{"id":1.5}"#,
        "[1]",
        "1",
        "{",
        r#"{"id":1}{"id":2}"#,
    ] {
        assert_eq!(kind_of(&mailbox, "thread", args).await, "invalid", "{args}");
    }
    let error = call(&mailbox, "thread", r#"{"id":"1"}"#).await.unwrap_err();
    assert!(error.message.contains("this id"), "{}", error.message);

    // What the engine says.
    assert_eq!(
        kind_of(&mailbox, "thread", r#"{"id":77}"#).await,
        "notFound"
    );
    let nobody = r#"{"data":{"accountId":1,"subject":"x"},"delayMs":0}"#;
    assert_eq!(kind_of(&mailbox, "send", nobody).await, "invalid");
}

#[test]
fn errors_have_the_kinds_the_interface_knows() {
    use envelope_core::Error as E;
    for (error, kind, message) in [
        (E::Auth("Sign in again.".into()), "auth", "Sign in again."),
        (
            E::NotFound("message 3".into()),
            "notFound",
            "Not found: message 3",
        ),
        (
            E::NotFound("The message is gone.".into()),
            "notFound",
            "The message is gone.",
        ),
        (
            E::Network("timed out".into()),
            "network",
            "Network error: timed out",
        ),
        (E::Invalid("No.".into()), "invalid", "No."),
        (E::BadPassword, "badPassword", "Wrong password"),
        (E::BadPassphrase, "badPassphrase", "Wrong passphrase"),
        (E::Other("broken".into()), "error", "broken"),
    ] {
        assert_eq!(CallError::from(error), CallError::new(kind, message));
    }
    assert_eq!(CallError::from(E::Locked("AB12".into())).kind, "locked");
}

#[tokio::test]
async fn takes_arguments_as_the_interface_sends_them() {
    let mailbox = mailbox(false);
    // None at all, in every way a shell may say so.
    for args in ["", " \n", "{}", "null"] {
        let reply = call(&mailbox, "accounts", args).await.expect(args);
        assert!(reply.json.contains("me@example.org"), "{}", reply.json);
        assert_eq!(reply.download, None);
    }
    // Optional ones may be left out, and others are nobody's business.
    ask(
        &mailbox,
        "sync_now",
        json!({ "sent": "by a newer interface" }),
    )
    .await
    .unwrap();
    ask(&mailbox, "snooze", json!({ "threadIds": [1] }))
        .await
        .unwrap();
    // The last of two wins, as in JavaScript.
    let detail = call(&mailbox, "thread", r#"{"id":99,"id":1}"#)
        .await
        .unwrap();
    assert!(detail.json.contains("Plans"), "{}", detail.json);
}

// ----- the engine --------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runs_commands() {
    let mailbox = mailbox(false);
    let page = ask(
        &mailbox,
        "threads",
        json!({ "query": { "mailbox": { "kind": "folder", "id": 1 }, "offset": 0, "limit": 20 } }),
    )
    .await
    .unwrap();
    assert_eq!(page["items"][0]["subject"], "Plans");

    let data = json!({ "accountId": 1, "subject": "Grüße", "html": "<p>Hi</p>" });
    let id = ask(
        &mailbox,
        "save_draft",
        json!({ "id": null, "data": data, "upload": false }),
    )
    .await
    .unwrap();
    let draft = ask(&mailbox, "draft", json!({ "id": id })).await.unwrap();
    assert_eq!(draft["data"]["subject"], "Grüße");
    // Nothing to say is null.
    assert_eq!(
        call(&mailbox, "delete_draft", &json!({ "id": id }).to_string())
            .await
            .unwrap(),
        Reply {
            json: "null".into(),
            download: None
        }
    );
    assert_eq!(
        kind_of(&mailbox, "draft", &json!({ "id": id }).to_string()).await,
        "notFound"
    );

    ask(
        &mailbox,
        "settings_set",
        json!({ "key": "theme", "value": { "dark": true } }),
    )
    .await
    .unwrap();
    let settings = ask(&mailbox, "settings_get", json!({})).await.unwrap();
    assert_eq!(settings["theme"], json!({ "dark": true }));

    let list = task_list(&mailbox);
    let input = json!({ "listId": list, "title": "Water the plants" });
    let task = ask(&mailbox, "task_create", json!({ "input": input }))
        .await
        .unwrap();
    let task = ask(
        &mailbox,
        "task_complete",
        json!({ "id": task["id"], "completed": true }),
    )
    .await
    .unwrap();
    assert_eq!(task["title"], "Water the plants");
    let seen = ask(&mailbox, "occurrences", json!({ "from": 0, "to": 1 })).await;
    assert_eq!(seen.unwrap(), json!([]));
}

/// A list of tasks on this computer.
fn task_list(mailbox: &Mailbox) -> i64 {
    mailbox.ensure_local_task_list().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_is_made_though_nobody_waits_for_it() {
    let mailbox = mailbox(false);
    let task = json!({ "listId": task_list(&mailbox), "title": "Kept" });
    // Another change is being made, so neither of these is done too soon.
    let (writes, written) = std::sync::mpsc::channel();
    let (free, wait) = std::sync::mpsc::channel::<()>();
    let engine = mailbox.engine.clone();
    let other = std::thread::spawn(move || {
        engine.db.write(|_| {
            writes.send(()).unwrap();
            wait.recv().unwrap();
            Ok(())
        })
    });
    written.recv().unwrap();
    for (command, args) in [
        // On the blocking pool, and as a task of its own.
        (
            "vip_set",
            json!({ "email": "ada@example.org", "vip": true }),
        ),
        ("task_create", json!({ "input": task })),
    ] {
        let args = args.to_string();
        let mut asked = Box::pin(call(&mailbox, command, &args));
        // Begun, then given up: the connection broke off.
        let begun = std::future::poll_fn(|cx| Poll::Ready(asked.as_mut().poll(cx))).await;
        assert!(begun.is_pending(), "{command}");
    }
    free.send(()).unwrap();
    other.join().unwrap().unwrap();
    for _ in 0..500 {
        let vips = ask(&mailbox, "vips", json!({})).await.unwrap();
        let tasks = ask(
            &mailbox,
            "tasks_query",
            json!({ "view": "all", "includeCompleted": false }),
        )
        .await
        .unwrap();
        if vips.to_string().contains("ada@") && tasks.to_string().contains("Kept") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("a change was lost");
}

#[tokio::test]
async fn the_storage_is_asked_off_the_async_threads() {
    let mailbox = mailbox(false);
    // The engine tells of the change on the thread that made it, and this
    // test has one thread for everything async.
    ask(&mailbox, "accounts_reorder", json!({ "ids": [1] }))
        .await
        .unwrap();
    let threads = mailbox.told.lock().unwrap().clone();
    assert!(
        !threads.is_empty() && !threads.contains(&std::thread::current().id()),
        "{threads:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_step_that_blocks_holds_up_nobody_else() {
    let (free, wait) = std::sync::mpsc::channel();
    let blocks = tokio::spawn(Steps::of(Box::pin(async move { wait.recv() })));
    // For this the only thread for tasks is needed, on which the other is.
    tokio::spawn(async move { free.send(()) });
    let answer = tokio::time::timeout(Duration::from_secs(20), blocks).await;
    assert_eq!(answer.expect("not held up").unwrap(), Ok(()));
}

/// They are cancelled by letting go of them, so they are polled where they
/// are asked for: in a task of the server's, and among other things there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ai_run_says_why_it_cannot() {
    let mailbox = mailbox(false);
    let engine = mailbox.engine.clone();
    let run = tokio::spawn(async move {
        let task = AiTask::Compose {
            instruction: "Say hello".into(),
            recipients: Vec::new(),
        };
        tokio::select! {
            answer = ai_run(&engine, task, |_| ()) => answer,
            () = tokio::time::sleep(Duration::from_secs(20)) => panic!("no answer"),
        }
    });
    // It is off in a new mailbox.
    assert_eq!(run.await.unwrap().unwrap_err().kind, "invalid");
}

/// Whoever stopped a message counts on it, also when the mailbox is opened on
/// another machine next.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_is_stopped_for_certain_or_it_says_so() {
    let data = json!({ "accountId": 1, "subject": "Oops", "html": "<p>Hi</p>", "to": [{ "email": "ada@example.org" }] });
    let send = json!({ "data": data, "delayMs": 3_600_000 });
    let away = Durable::new(|| async { Err(envelope_core::Error::Network("away".into())) });
    for (mailbox, stored) in [
        (mailbox(true), true),
        (mailbox(false), true),
        (mailbox_in(true, away), false),
    ] {
        let id = ask(&mailbox, "send", send.clone()).await.unwrap();
        let stop = json!({ "outboxId": id });
        let stopped = ask(&mailbox, "cancel_send", stop.clone()).await;
        if stored {
            let draft = ask(&mailbox, "draft", json!({ "id": stopped.unwrap() })).await;
            assert_eq!(draft.unwrap()["data"]["subject"], "Oops");
            // Once more, or once it was sent: there is nothing to stop.
            let again = ask(&mailbox, "cancel_send", stop).await;
            assert_eq!(again.unwrap(), Value::Null);
        } else {
            let error = stopped.unwrap_err();
            assert_eq!(error.kind, "network", "{}", error.message);
        }
        assert_eq!(ask(&mailbox, "outbox", json!({})).await.unwrap(), json!([]));
    }
}

// ----- what a hosted engine refuses ----------------------------------------------------

#[tokio::test]
async fn a_server_refuses_what_is_about_a_computer() {
    let server = mailbox(true);
    // What the app does on a computer itself is no command of an engine.
    for command in [
        "account_add_oauth",
        "accounts_elsewhere",
        "app_info",
        "attachment_open",
        "autostart_get",
        "autostart_set",
        "file_part_open",
        "newer_release",
        "open_url",
        "reveal_path",
        "set_native_strings",
        "stash_file",
        "window_open",
    ] {
        assert_eq!(kind_of(&server, command, "{}").await, "unknown");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_asks_no_ai_near_it() {
    let (server, computer) = (mailbox(true), mailbox(false));
    let settings = |provider: &str, url: &str| json!({ "enabled": true, "provider": provider, "baseUrl": url, "model": "m" });
    let near = "http://localhost:11434/v1";
    for (provider, url) in [
        ("ollama", near),
        // Left to the provider, which means the same.
        ("ollama", ""),
        ("openrouter", near),
        ("custom", "https://127.0.0.1/v1"),
        ("custom", "https://192.168.1.20:1234/v1"),
        ("custom", "https://[::1]/v1"),
        ("custom", "https://nas.local/v1"),
        ("custom", "localhost:11434"),
        // Mail in the clear, or no address at all.
        ("custom", "http://llm.example.com/v1"),
        ("custom", "llm.example.com/v1"),
        ("custom", "file:///etc/passwd"),
        ("custom", ""),
    ] {
        for command in ["ai_set_config", "ai_models", "ai_test"] {
            let args = json!({ "settings": settings(provider, url), "apiKey": "key" });
            let error = ask(&server, command, args).await.expect_err(command);
            assert_eq!(
                error.kind, "invalid",
                "{command} {provider} {url}: {}",
                error.message
            );
        }
    }
    assert_eq!(server.ai_settings().unwrap().provider, "openrouter");
    let set = |engine: &Mailbox, settings: Value| {
        let (engine, args) = (engine.engine.clone(), json!({ "settings": settings }));
        async move { ask(&engine, "ai_set_config", args).await }
    };
    set(&server, settings("litellm", "https://llm.example.com/v1"))
        .await
        .expect("a server of the person's own, on the internet");
    set(&computer, settings("ollama", near))
        .await
        .expect("on a computer");

    // A mailbox that came from a computer goes by what was set there.
    let there = computer.ai_settings().unwrap();
    server.set_ai_config(there, None).await.unwrap();
    let task = AiTask::Compose {
        instruction: "Say hello".into(),
        recipients: Vec::new(),
    };
    let error = ai_run(&server, task, |_| ()).await.unwrap_err();
    assert_eq!(error.kind, "invalid");
    assert!(error.message.contains("your network"), "{}", error.message);
    let stored = json!({ "settings": null, "apiKey": null });
    assert_eq!(
        kind_of(&server, "ai_models", &stored.to_string()).await,
        "invalid"
    );
    // It can be turned off there.
    let mut off = settings("ollama", near);
    off["enabled"] = json!(false);
    set(&server, off).await.unwrap();
    assert!(!server.ai_settings().unwrap().enabled);

    for (engine, offered) in [(&server, false), (&computer, true)] {
        let presets = ask(engine, "ai_presets", json!({})).await.unwrap();
        let presets = presets.as_array().unwrap();
        let has = |id: &str| presets.iter().any(|p| p["id"] == id);
        assert!(has("openrouter") && has("custom"));
        assert_eq!(has("ollama"), offered);
        assert_eq!(presets.iter().any(|p| p["local"] == true), offered);
    }
}

#[tokio::test]
async fn a_server_sends_no_password_in_the_clear() {
    let (server, computer) = (mailbox(true), mailbox(false));
    // Names that lead nowhere: what gets past the check fails at once.
    let at = |security: &str| json!({ "host": "mail.invalid", "port": 143, "security": security });
    let config = |imap: &str, smtp: &str, dav: &str| json!({ "auth": "password", "imap": at(imap), "smtp": at(smtp), "caldavUrl": dav, "carddavUrl": dav });
    let dav = "https://dav.invalid/";
    for config in [
        config("none", "tls", dav),
        config("startTls", "none", dav),
        config("tls", "tls", " HTTP://dav.invalid/"),
    ] {
        for (command, args) in [
            (
                "account_add_password",
                json!({ "input": { "email": "a@mail.invalid", "name": "A", "provider": "generic", "password": "p", "config": config } }),
            ),
            (
                "account_verify",
                json!({ "id": 1, "config": config, "password": "p" }),
            ),
            (
                "account_update",
                json!({ "id": 1, "patch": { "config": config } }),
            ),
        ] {
            let error = ask(&server, command, args.clone())
                .await
                .expect_err(command);
            assert!(
                error.message.contains("with encryption"),
                "{command}: {}",
                error.message
            );
            assert_eq!(error.kind, "invalid", "{command}");
            // On a computer it is the person's own network, and own business.
            if let Err(error) = ask(&computer, command, args).await {
                assert!(
                    !error.message.contains("with encryption"),
                    "{command}: {}",
                    error.message
                );
            }
        }
    }
    let exchange = |url: &str| json!({ "email": "a@mail.invalid", "name": "A", "password": "p", "ewsUrl": url });
    let error = ask(
        &server,
        "account_add_exchange",
        exchange("http://mail.invalid/EWS/Exchange.asmx"),
    )
    .await
    .unwrap_err();
    assert!(error.message.contains("https://"), "{}", error.message);

    // With encryption it is asked, and what is not about servers is changed.
    let args = json!({ "id": 1, "config": config("tls", "startTls", dav), "password": "p" });
    let error = ask(&server, "account_verify", args).await.unwrap_err();
    assert!(
        !error.message.contains("with encryption"),
        "{}",
        error.message
    );
    ask(
        &server,
        "account_update",
        json!({ "id": 1, "patch": { "name": "Me too" } }),
    )
    .await
    .unwrap();
}

/// The memory, the threads and the connections of a server are everybody's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_does_only_so_much_for_one_call() {
    let (server, computer) = (mailbox(true), mailbox(false));
    // Not addresses, so nobody is asked about them.
    let names = |n: usize| (0..n).map(|i| format!("p{i}")).collect::<Vec<_>>();
    let ids = |n: usize| (0..n).collect::<Vec<_>>();
    let group = |ids: Vec<usize>, emails: Vec<String>| json!({ "id": 1, "contactIds": ids, "emails": emails });
    let lookup =
        |emails: Vec<String>| json!({ "emails": emails, "keyserver": false, "explicit": false });
    for (command, args) in [
        ("crypto_lookup", lookup(names(501))),
        (
            "free_busy",
            json!({ "calendarId": 1, "emails": names(501), "from": 0, "to": 1 }),
        ),
        ("contact_group_add", group(ids(5_001), vec![])),
        ("contact_group_add", group(vec![], names(5_001))),
        (
            "contact_group_create",
            json!({ "bookId": 1, "name": "All", "contactIds": ids(5_001) }),
        ),
        (
            "attachments_save_all",
            json!({ "ids": ids(1_001), "dir": "download:" }),
        ),
    ] {
        let error = ask(&server, command, args).await.expect_err(command);
        assert_eq!(error.kind, "invalid", "{command}");
        assert!(
            error.message.contains(" at a time"),
            "{command}: {}",
            error.message
        );
    }
    // The same one again and again is one.
    let again = vec!["ada".to_string(); 5_000];
    for args in [lookup(names(500)), lookup(again)] {
        ask(&server, "crypto_lookup", args).await.unwrap();
    }
    ask(&computer, "crypto_lookup", lookup(names(501)))
        .await
        .unwrap();

    // Little text that takes much memory, and comes back with every list.
    let draft = |to: Vec<Value>, html: String| {
        let data = json!({ "accountId": 1, "subject": "x", "to": to, "html": html });
        json!({ "data": data, "upload": false })
    };
    let nobody = vec![json!({ "email": "" }); 100_000];
    let error = ask(&server, "save_draft", draft(nobody, String::new()))
        .await
        .unwrap_err();
    assert_eq!(error.kind, "invalid");
    assert!(error.message.contains("too much"), "{}", error.message);
    let picture = format!(
        "<img src=\"data:image/png;base64,{}\">",
        "A,[{".repeat(500_000)
    );
    ask(&server, "save_draft", draft(vec![], picture))
        .await
        .expect("a draft with a picture");
}

/// What is kept comes back with every list that it is in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_takes_no_text_without_an_end() {
    let (server, computer) = (mailbox(true), mailbox(false));
    let named = |length: usize| json!({ "accountId": null, "name": "n".repeat(length) });
    let list = ask(&server, "task_list_create", named(60_000))
        .await
        .unwrap();
    ask(&computer, "task_list_create", named(70_000))
        .await
        .expect("a computer is the person's own");
    let task = |notes: usize| {
        let input = json!({ "listId": list["id"], "title": "Read", "notes": "x".repeat(notes) });
        json!({ "input": input })
    };
    ask(&server, "task_create", task(900_000)).await.unwrap();

    // Pictures are part of the text they were pasted into.
    let pictures = "x".repeat(5 << 20);
    let template = json!({ "key": "templates", "value": [{ "html": pictures }] });
    ask(&server, "settings_set", template)
        .await
        .expect("a template with a picture");
    let identity = json!({
        "id": 0, "accountId": 1, "name": "Me", "email": "me@example.org",
        "replyTo": null, "signature": pictures, "isDefault": true,
    });
    ask(&server, "identity_save", json!({ "identity": identity }))
        .await
        .expect("a signature with a picture");
    let draft = json!({ "accountId": 1, "subject": "Plans", "html": pictures });
    let draft = json!({ "id": null, "data": draft, "upload": false });
    ask(&server, "save_draft", draft)
        .await
        .expect("a draft with a picture");

    for (command, args) in [
        ("task_list_create", named(70_000)),
        ("task_create", task(1_100_000)),
    ] {
        let error = ask(&server, command, args).await.expect_err(command);
        assert_eq!(error.kind, "invalid", "{command}");
        assert_eq!(error.message, "This text is too long.", "{command}");
    }
}

/// Each account keeps connections, and each subscription is fetched for good.
#[tokio::test]
async fn a_server_keeps_only_so_many_accounts_and_subscriptions() {
    let (server, computer) = (mailbox(true), mailbox(false));
    let add = |accounts: std::ops::RangeInclusive<i64>,
               calendars: std::ops::RangeInclusive<i64>| {
        for mailbox in [&server, &computer] {
            mailbox
                .db
                .write(|tx| {
                    for n in accounts.clone() {
                        tx.execute(
                            "INSERT INTO accounts (id, kind, provider, email, name, color, enabled, config, created_at)
                               VALUES (?1, 'imap', 'generic', 'me' || ?1 || '@example.org', 'Me', '#3e72d8', 0, '{}', 0)",
                            [n],
                        )?;
                    }
                    for n in calendars.clone() {
                        tx.execute(
                            "INSERT INTO calendars (kind, remote_id, name, color)
                               VALUES ('subscription', 'https://calendars.invalid/' || ?1, 'One', '#3e72d8')",
                            [n],
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
        }
    };
    // Names that lead nowhere: what gets past the check fails at once.
    let at = json!({ "host": "mail.invalid", "port": 993, "security": "tls" });
    let config = json!({ "auth": "password", "imap": at, "smtp": at });
    let asked = [
        (
            "account_add_password",
            json!({ "input": { "email": "a@mail.invalid", "name": "A", "provider": "generic", "password": "p", "config": config } }),
        ),
        (
            "account_add_exchange",
            json!({ "email": "a@mail.invalid", "name": "A", "password": "p", "ewsUrl": "https://mail.invalid/EWS/Exchange.asmx" }),
        ),
        (
            "account_add_shared",
            json!({ "id": 1, "mailbox": { "email": "info@mail.invalid" } }),
        ),
        (
            "calendar_subscribe",
            json!({ "url": "https://calendars.invalid/new" }),
        ),
    ];
    let refused = async |mailbox: &Mailbox| {
        let mut refused = 0;
        for (command, args) in &asked {
            let error = ask(mailbox, command, args.clone())
                .await
                .expect_err(command);
            if error.message.contains(" up to ") {
                assert_eq!(error.kind, "invalid", "{command}");
                refused += 1;
            }
        }
        refused
    };
    // Those of a computer do not count.
    server.calendars().unwrap();
    add(2..=29, 1..=49);
    assert_eq!(refused(&server).await, 0);
    assert_eq!(check_new_account(&server, None), Ok(()));
    add(30..=30, 50..=50);
    assert_eq!(refused(&server).await, 4);
    assert_eq!(refused(&computer).await, 0);
    assert_eq!(check_new_account(&computer, None), Ok(()));
    // Signing in again is always possible.
    assert_eq!(check_new_account(&server, Some(" ME7@example.org")), Ok(()));
    for new in [None, Some("new@example.org"), Some("")] {
        assert_eq!(check_new_account(&server, new).unwrap_err().kind, "invalid");
    }
}

/// Every command with a path, one that is added later too.
#[tokio::test]
async fn a_server_takes_no_path_on_its_disk() {
    let server = mailbox(true);
    let secret = server.dir.join("secret.eml");
    std::fs::write(&secret, "secret").unwrap();
    let own = secret.to_string_lossy();
    let is_path = |arg: &&str| matches!(*arg, "path" | "paths" | "dir" | "target");
    let mut asked = 0;
    for command in COMMANDS {
        // The target of these is a folder of mail.
        if !command.args.iter().any(is_path)
            || matches!(command.name, "move_threads" | "move_messages")
        {
            continue;
        }
        for path in [
            &*own,
            "/etc/passwd",
            "../../secret.eml",
            "file:///etc/passwd",
            "",
        ] {
            let mut args = Map::new();
            for arg in command.args {
                let value = match *arg {
                    "path" | "dir" | "target" => json!(path),
                    "paths" => json!([path]),
                    "id" | "calendar_id" | "book_id" => json!(1),
                    "ids" => json!([1]),
                    "part_id" | "fingerprint" => json!("1"),
                    "secret" => json!(true),
                    _ => Value::Null,
                };
                args.insert(camel_case(arg), value);
            }
            let error = ask(&server, command.name, args.into())
                .await
                .expect_err(command.name);
            assert!(
                error.kind == "invalid" && !error.message.contains(" needs "),
                "{} {path}: {}: {}",
                command.name,
                error.kind,
                error.message
            );
            asked += 1;
        }
    }
    assert!(asked >= 15 * 5, "{asked}");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret");
    assert_eq!(files(&server), Vec::<PathBuf>::new());
}

// ----- files of a hosted engine --------------------------------------------------------

/// Paths that are not files sent to this mailbox.
fn elsewhere(mailbox: &Mailbox) -> Vec<String> {
    let secret = mailbox.dir.join("secret.eml");
    std::fs::write(&secret, "Subject: secret\r\n\r\nx").unwrap();
    let id = uuid::Uuid::new_v4();
    std::fs::create_dir_all(mailbox.files_dir().join(id.simple().to_string())).unwrap();
    vec![
        secret.to_string_lossy().into_owned(),
        "/etc/passwd".into(),
        String::new(),
        "upload:".into(),
        "upload:/etc/passwd".into(),
        "upload:../../secret.eml".into(),
        format!("upload:{id}/../../../../secret.eml"),
        format!("upload:{id}/.."),
        format!("upload:{id}/..\\secret.eml"),
        format!("upload:{id}/"),
        format!("upload:{id}/gone.eml"),
        format!("download:{id}/secret.eml"),
        format!("file://{}", secret.display()),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hosted_engine_reads_only_what_was_sent_to_it() {
    let mailbox = mailbox(true);
    let here = mailbox.dir.to_string_lossy().into_owned();
    for path in elsewhere(&mailbox) {
        let attached =
            json!([{ "filename": "x", "mimeType": "text/plain", "size": 1, "path": path }]);
        let data = json!({ "accountId": 1, "subject": "x", "to": [{ "email": "a@example.org" }], "attachments": attached });
        let mut calls = vec![
            ("file_info", json!({ "paths": [path] })),
            ("file_open", json!({ "path": path })),
            (
                "file_import_events",
                json!({ "path": path, "calendarId": 1 }),
            ),
            ("file_import_contacts", json!({ "path": path, "bookId": 1 })),
            (
                "file_part_save",
                json!({ "path": path, "partId": "1", "target": "download:x" }),
            ),
            ("folder_import", json!({ "id": 1, "paths": [path] })),
            ("crypto_import_file", json!({ "path": path })),
            ("smime_import_file", json!({ "path": path })),
        ];
        // A draft may name a file that is gone; that shows as it is sent.
        if !path.ends_with("gone.eml") {
            calls.push(("save_draft", json!({ "data": data, "upload": false })));
            calls.push(("send", json!({ "data": data, "delayMs": 0 })));
        }
        for (command, args) in calls {
            let error = ask(&mailbox, command, args).await.expect_err(command);
            assert_eq!(error.kind, "invalid", "{command} {path}: {}", error.message);
            assert!(
                !error.message.contains("envelope-api-") || path.contains(&here),
                "{command} told where the server keeps its files: {}",
                error.message
            );
        }
    }
    assert_eq!(ask(&mailbox, "drafts", json!({})).await.unwrap(), json!([]));
    assert_eq!(ask(&mailbox, "outbox", json!({})).await.unwrap(), json!([]));
}

/// The server gives files the names `file_name` makes, and finds them again
/// through the engine, which is particular about names.
#[tokio::test]
async fn the_engine_opens_files_by_the_names_they_get() {
    let mailbox = mailbox(true);
    let odd: Vec<char> = ('\0'..='\u{ffff}')
        .filter(|c| !c.is_alphanumeric())
        .collect();
    for some in odd.chunks(40) {
        let name = crate::file_name(&format!("a{}.txt", String::from_iter(some)));
        let path = upload(&mailbox, &name, b"x");
        let file = mailbox.local_file(&path);
        assert!(file.is_ok_and(|f| f.is_file()), "{name:?} of {some:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hosted_engine_opens_what_was_sent_to_it() {
    let mailbox = mailbox(true);
    let path = upload(
        &mailbox,
        "Größe & so.eml",
        b"From: ada@example.org\r\nSubject: Saved\r\nMIME-Version: 1.0\r\n\
          Content-Type: multipart/mixed; boundary=b\r\n\r\n\
          --b\r\nContent-Type: text/plain\r\n\r\nHi\r\n\
          --b\r\nContent-Type: text/plain; name=\"../notes.txt\"\r\n\
          Content-Disposition: attachment; filename=\"../notes.txt\"\r\n\r\nA note\r\n--b--\r\n",
    );
    let info = ask(&mailbox, "file_info", json!({ "paths": [path] }))
        .await
        .unwrap();
    assert_eq!(info[0]["path"], json!(path));
    assert_eq!(info[0]["filename"], "Größe & so.eml");
    assert_eq!(info[0]["mimeType"], "message/rfc822");

    let opened = ask(&mailbox, "file_open", json!({ "path": path }))
        .await
        .unwrap();
    assert_eq!(opened["subject"], "Saved");
    // Its own name for the file, never the server's.
    assert_eq!(opened["path"], json!(path));

    let part = &opened["attachments"][0]["partId"];
    let args = json!({ "path": path, "partId": part, "target": "download:notes.txt" });
    let reply = call(&mailbox, "file_part_save", &args.to_string())
        .await
        .unwrap();
    let file = mailbox.files_dir().join(reply.download.expect("a file"));
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), "A note");
    // It and what was sent, each in its folder: nothing stays from in between.
    assert_eq!(files(&mailbox).len(), 4, "{:?}", files(&mailbox));
}

#[tokio::test]
async fn a_hosted_engine_writes_only_among_its_files() {
    let mailbox = mailbox(true);
    mailbox.ensure_local_book().unwrap();
    let books = ask(&mailbox, "contact_books", json!({})).await.unwrap();
    let ada = json!({ "bookId": books[0]["id"], "name": "Ada", "emails": [{ "value": "ada@example.org" }] });
    ask(&mailbox, "contact_save", json!({ "contact": ada }))
        .await
        .unwrap();
    for target in [
        "download:people.vcf",
        "download:../../../people.vcf",
        "download:/etc/people.vcf",
        "download:..",
        "download:",
    ] {
        let args = json!({ "bookId": null, "path": target }).to_string();
        let reply = call(&mailbox, "contacts_export", &args)
            .await
            .expect(target);
        assert_eq!(reply.json, "1");
        let name = reply.download.expect("a file");
        let (id, file) = name.split_once('/').expect("<id>/<name>");
        assert!(
            uuid::Uuid::parse_str(id).is_ok() && !file.contains('/'),
            "{name}"
        );
        // The server can hand it out by the same rule it reads uploads by.
        let written = mailbox.local_file(&format!("upload:{name}")).unwrap();
        assert!(written.starts_with(mailbox.files_dir()));
        assert!(
            std::fs::read_to_string(written)
                .unwrap()
                .contains("ada@example.org")
        );
    }
    let before = files(&mailbox).len();
    // Anywhere else is refused, and what fails leaves nothing behind.
    for target in ["/tmp/people.vcf", "people.vcf", "upload:x/people.vcf"] {
        let args = json!({ "bookId": null, "path": target }).to_string();
        assert_eq!(kind_of(&mailbox, "contacts_export", &args).await, "invalid");
    }
    for (command, args) in [
        (
            "message_save",
            json!({ "id": 404, "path": "download:x.eml" }),
        ),
        (
            "attachment_save",
            json!({ "id": 404, "target": "download:x" }),
        ),
        (
            "attachments_save_all",
            json!({ "ids": [404], "dir": "download:x" }),
        ),
        (
            "folder_export",
            json!({ "id": 404, "path": "download:x.mbox" }),
        ),
        (
            "smime_export_file",
            json!({ "fingerprint": "00", "path": "download:x.cer" }),
        ),
        (
            "crypto_export_file",
            json!({ "fingerprint": "00", "secret": false, "passphrase": null, "path": "download:x.asc" }),
        ),
    ] {
        ask(&mailbox, command, args).await.expect_err(command);
    }
    assert_eq!(files(&mailbox).len(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_attachments_come_as_one_zip() {
    let mailbox = mailbox(true);
    let names = ["plan.pdf", "Plan.pdf", "../Übersicht: 1.txt", "plan.pdf"];
    for (i, name) in names.iter().enumerate() {
        attachment(
            &mailbox,
            i as i64 + 1,
            name,
            &format!("file {}", i + 1),
            None,
        );
    }
    // Each is there once, however often it is asked for.
    let args = json!({ "ids": [1, 2, 1, 1, 3, 2, 4, 4], "dir": "download:Plans" }).to_string();
    let reply = call(&mailbox, "attachments_save_all", &args).await.unwrap();
    let inside: Vec<String> = serde_json::from_str(&reply.json).unwrap();
    assert_eq!(
        inside,
        [
            "plan.pdf",
            "Plan (2).pdf",
            "_Übersicht_ 1.txt",
            "plan (3).pdf"
        ]
    );
    let name = reply.download.expect("a file");
    assert!(name.ends_with("/Plans.zip"), "{name}");
    let zip = std::fs::read(mailbox.files_dir().join(name)).unwrap();
    let read: Vec<(String, Vec<u8>)> = crate::zip::tests::read(&zip);
    assert_eq!(read.len(), 4);
    for (i, (name, content)) in read.iter().enumerate() {
        assert_eq!(*name, inside[i]);
        assert_eq!(content, format!("file {}", i + 1).as_bytes());
    }
}

/// The disk is everybody's too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mailbox_has_only_so_much_room_for_files() {
    let mailbox = mailbox(true);
    let message = upload(
        &mailbox,
        "Saved.eml",
        b"Subject: Saved\r\nContent-Type: text/plain; name=a.txt\r\nContent-Disposition: attachment\r\n\r\nHi",
    );
    attachment(&mailbox, 1, "small.pdf", "a plan", None);
    attachment(&mailbox, 2, "film.mp4", "", Some(200 << 20));
    let sent = mailbox.files_dir().join("sent.part");
    let refused = async |command: &str, args: Value| {
        let before = files(&mailbox);
        let error = ask(&mailbox, command, args).await.expect_err(command);
        assert_eq!(error.kind, "invalid", "{command}: {}", error.message);
        assert!(
            error.message.contains("500 MB"),
            "{command}: {}",
            error.message
        );
        assert_eq!(files(&mailbox), before, "{command}");
    };

    // Nothing fits any more.
    sparse(&sent, FILES);
    let to = "download:x";
    let mut asked = BTreeSet::new();
    for (command, args) in [
        ("message_save", json!({ "id": 1, "path": to })),
        ("folder_export", json!({ "id": 1, "path": to })),
        ("attachment_save", json!({ "id": 1, "target": to })),
        ("attachments_save_all", json!({ "ids": [1], "dir": to })),
        (
            "file_part_save",
            json!({ "path": message, "partId": "1", "target": to }),
        ),
        (
            "crypto_export_file",
            json!({ "fingerprint": "00", "secret": false, "path": to }),
        ),
        (
            "smime_export_file",
            json!({ "fingerprint": "00", "path": to }),
        ),
        ("contacts_export", json!({ "bookId": null, "path": to })),
    ] {
        refused(command, args).await;
        asked.insert(command);
    }
    // One that is added later belongs here too.
    let reads = [
        "folder_import",
        "file_info",
        "file_open",
        "file_import_events",
        "file_import_contacts",
        "crypto_import_file",
        "smime_import_file",
        "move_threads",
        "move_messages",
    ];
    for command in COMMANDS {
        let path = |arg: &&str| matches!(*arg, "path" | "paths" | "dir" | "target");
        assert!(
            !command.args.iter().any(path)
                || asked.contains(command.name)
                || reads.contains(&command.name),
            "does {} write a file?",
            command.name
        );
    }

    // Small ones do, a large one and all together do not.
    sparse(&sent, FILES - (100 << 20));
    refused("attachment_save", json!({ "id": 2, "target": to })).await;
    refused("attachments_save_all", json!({ "ids": [1, 2], "dir": to })).await;
    let taken = files_taken(&mailbox).unwrap();
    for (command, args) in [
        ("attachment_save", json!({ "id": 1, "target": to })),
        ("attachments_save_all", json!({ "ids": [1, 1], "dir": to })),
    ] {
        ask(&mailbox, command, args).await.expect(command);
    }
    let two = files_taken(&mailbox).unwrap() - taken;
    assert!((1..1 << 20).contains(&two), "{two}");
}

/// Starts a zip of one large file, and returns once it is being written.
async fn zip_on_its_way(
    mailbox: &Mailbox,
    size: u64,
) -> (tokio::task::JoinHandle<Result<Reply, CallError>>, PathBuf) {
    attachment(mailbox, 1, "film.mp4", "", Some(size));
    let engine = mailbox.engine.clone();
    let asked = tokio::spawn(async move {
        call(
            &engine,
            "attachments_save_all",
            r#"{"ids":[1],"dir":"download:"}"#,
        )
        .await
    });
    loop {
        // It has this thread for one piece at a time, as this test does.
        tokio::task::yield_now().await;
        let written = files(mailbox);
        if let Some(zip) = written.into_iter().find(|f| f.is_file()) {
            return (asked, zip);
        }
        assert!(!asked.is_finished(), "{:?}", asked.await);
    }
}

#[tokio::test]
async fn a_zip_ends_when_nobody_waits_for_it() {
    let mailbox = mailbox(true);
    let (asked, _) = zip_on_its_way(&mailbox, 200 << 20).await;
    asked.abort();
    for _ in 0..500 {
        if files(&mailbox).is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("it goes on: {:?}", files(&mailbox));
}

#[tokio::test]
async fn a_zip_ends_when_others_take_the_room() {
    let mailbox = mailbox(true);
    let (asked, zip) = zip_on_its_way(&mailbox, 200 << 20).await;
    let sent = mailbox.files_dir().join("sent.part");
    sparse(&sent, FILES);
    let mut size = 0;
    while !asked.is_finished() {
        size = size.max(std::fs::metadata(&zip).map_or(0, |m| m.len()));
        tokio::task::yield_now().await;
    }
    let error = asked.await.unwrap().unwrap_err();
    assert!(error.message.contains("500 MB"), "{}", error.message);
    // Soon, and not once it was complete.
    assert!(size < 20 << 20, "{size}");
    assert_eq!(files(&mailbox), [sent]);
}

#[test]
fn what_ends_when_dropped_only_reads() {
    let end: Vec<&str> = COMMANDS
        .iter()
        .map(|c| c.name)
        .filter(|name| ends_when_dropped(name))
        .collect();
    assert_eq!(end, ["folder_export", "attachments_save_all"]);
    // Any other is carried out whether or not somebody waits.
    assert!(end.into_iter().all(only_reads));
}

#[tokio::test]
async fn on_a_computer_files_are_where_the_person_says() {
    let mailbox = mailbox(false);
    attachment(&mailbox, 1, "plan.pdf", "a plan", None);
    let folder = mailbox.dir.join("picked");
    std::fs::create_dir_all(&folder).unwrap();
    let args = json!({ "ids": [1, 1], "dir": folder }).to_string();
    let reply = call(&mailbox, "attachments_save_all", &args).await.unwrap();
    assert_eq!(reply.download, None);
    let written: Vec<PathBuf> = serde_json::from_str(&reply.json).unwrap();
    assert_eq!(
        written,
        [folder.join("plan.pdf"), folder.join("plan (2).pdf")]
    );

    // `download:` means nothing special here.
    let odd = folder.join("download:x.pdf");
    ask(
        &mailbox,
        "attachment_save",
        json!({ "id": 1, "target": odd }),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&odd).unwrap(), "a plan");
    // Folders dropped on a message are left out, as before.
    let infos = ask(&mailbox, "file_info", json!({ "paths": [folder, odd] }))
        .await
        .unwrap();
    assert_eq!(infos.as_array().map(Vec::len), Some(1));
    assert_eq!(infos[0]["filename"], "download:x.pdf");
    assert_eq!(
        kind_of(&mailbox, "file_info", r#"{"paths":["/nowhere/at/all"]}"#).await,
        "error"
    );
}
