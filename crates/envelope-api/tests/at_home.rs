//! A server that somebody runs at home for themselves and lets reach their own
//! network (`ENVELOPE_REACH_ANYWHERE`). In a process of its own, because where
//! a process may connect to is settled once.

use envelope_api::{CallError, call};
use envelope_core::model::EngineEvent;
use envelope_core::{Engine, EventSink, Options, Paths, SecretsAt};
use serde_json::{Value, json};

struct Nobody;

impl EventSink for Nobody {
    fn emit(&self, _: EngineEvent) {}
}

async fn ask(engine: &Engine, command: &str, args: Value) -> Result<Value, CallError> {
    let reply = call(engine, command, &args.to_string()).await?;
    Ok(serde_json::from_str(&reply.json).expect("JSON"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uses_what_runs_in_its_own_network() {
    envelope_net::set_reach(envelope_net::Reach::Anywhere);
    let dir = std::env::temp_dir().join(format!("envelope-api-{}", uuid::Uuid::new_v4()));
    let options = Options {
        secrets: SecretsAt::Sealed([7; 32]),
        hosted: true,
        ..Options::local(Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        })
    };
    let engine = Engine::start_with(options, Nobody).expect("an engine");

    let presets = ask(&engine, "ai_presets", json!({})).await.unwrap();
    assert!(
        presets
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "ollama")
    );
    let settings = json!({ "enabled": true, "provider": "ollama", "baseUrl": "http://localhost:11434/v1", "model": "m" });
    ask(&engine, "ai_set_config", json!({ "settings": settings }))
        .await
        .expect("an AI at home");

    // Port 9 answers nobody: the server was asked, and not refused before.
    let server = json!({ "host": "127.0.0.1", "port": 9, "security": "none" });
    let config = json!({ "auth": "password", "imap": server, "smtp": server });
    let input = json!({ "email": "a@home.arpa", "name": "A", "provider": "generic", "password": "p", "config": config });
    let error = ask(&engine, "account_add_password", json!({ "input": input }))
        .await
        .unwrap_err();
    assert!(
        !error.message.contains("with encryption"),
        "{}",
        error.message
    );

    // It stays a server: the files on its disk are not the person's.
    let error = ask(&engine, "file_info", json!({ "path": "/etc/passwd" }))
        .await
        .unwrap_err();
    assert_eq!(error.kind, "invalid");

    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
