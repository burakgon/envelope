//! One person's request must not take a server's memory from everybody else.

use envelope_core::model::EngineEvent;
use envelope_core::{Engine, Error, EventSink, Options, Paths, SecretsAt};
use serde_json::json;
use serde_json::value::RawValue;

struct Nobody;

impl EventSink for Nobody {
    fn emit(&self, _: EngineEvent) {}
}

struct Mailbox {
    engine: Engine,
    dir: std::path::PathBuf,
}

impl Mailbox {
    fn new(hosted: bool) -> Mailbox {
        envelope_core::set_reach(envelope_core::Reach::Anywhere);
        let dir = std::env::temp_dir().join(format!("envelope-limits-{}", uuid::Uuid::new_v4()));
        let options = Options {
            secrets: SecretsAt::Sealed([7; 32]),
            hosted,
            ..Options::local(Paths {
                data: dir.join("data"),
                cache: dir.join("cache"),
            })
        };
        let engine = Engine::start_with(options, Nobody).expect("an engine");
        Mailbox { engine, dir }
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn settings_have_an_end_on_a_server() {
    let Mailbox { engine, .. } = &Mailbox::new(true);
    engine.set_setting("theme", "dark").unwrap();
    // A list of zeros is the worst there is: taken apart, each takes the
    // space of sixteen.
    let list = RawValue::from_string(format!("[0{}]", ",0".repeat(5_000_000))).unwrap();
    engine.set_setting("one", &list).unwrap();
    let error = engine.set_setting("two", &list).unwrap_err();
    assert!(matches!(error, Error::Invalid(_)), "{error}");
    // In its own place there is room, and what is small still goes in.
    engine.set_setting("one", &list).unwrap();
    engine.set_setting("theme", "light").unwrap();

    let all = engine.settings().unwrap();
    assert_eq!(all.keys().collect::<Vec<_>>(), ["one", "theme"]);
    assert_eq!(all["theme"].get(), "\"light\"");
    assert_eq!(all["one"].get(), list.get());
    assert_eq!(engine.get_setting("theme").unwrap(), Some(json!("light")));
    engine.set_setting("one", &()).unwrap();
    engine.set_setting("two", &list).unwrap();

    // On their own computer people keep what they like.
    let Mailbox { engine, .. } = &Mailbox::new(false);
    engine.set_setting("one", &list).unwrap();
    engine.set_setting("two", &list).unwrap();
}

#[tokio::test]
async fn a_message_asked_for_many_times_comes_once() {
    let Mailbox { engine, .. } = &Mailbox::new(true);
    engine
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO accounts (id, kind, provider, email, name, color, enabled, config, created_at)
                   VALUES (1, 'imap', 'generic', 'me@example.org', 'Me', '#3e72d8', 0, '{}', 0);
                 INSERT INTO threads (id, account_id, subject, last_date) VALUES (1, 1, 'Plans', 1000);",
            )?;
            for id in 1..=1001 {
                tx.execute(
                    "INSERT INTO messages (id, account_id, thread_id, message_id, subject, date, body_state)
                       VALUES (?1, 1, 1, ?1 || '@example.org', 'Plans', 1000, 1)",
                    [id],
                )?;
            }
            Ok(())
        })
        .unwrap();

    let many = [[3, 1, 2].repeat(100_000), vec![1, 4]].concat();
    let messages = engine.load_bodies(many).await.unwrap();
    assert_eq!(
        messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [3, 1, 2, 4]
    );

    assert_eq!(
        engine
            .load_bodies((1..=1000).collect())
            .await
            .unwrap()
            .len(),
        1000
    );
    let error = engine.load_bodies((1..=1001).collect()).await.unwrap_err();
    assert!(matches!(error, Error::Invalid(_)), "{error}");
}
