//! On a server, addresses come from strangers and from mail itself: none may
//! lead back into the server's own network.

use envelope_core::db::mail::{self, FolderUpsert, MessageMeta};
use envelope_core::model::{
    AccountConfig, AccountKind, EngineEvent, NewAccount, NewExchangeAccount, Security, ServerConfig,
};
use envelope_core::sieve::{self, Login};
use envelope_core::smtp::{self, SmtpAuth};
use envelope_core::{Engine, EventSink, Options, Paths, SecretsKey};
use envelope_net::testing::{Trap, redirect, run_alone};
use envelope_net::{NOT_PUBLIC, Reach, set_reach};

struct Quiet;
impl EventSink for Quiet {
    fn emit(&self, _: EngineEvent) {}
}

const HOSTS: [&str; 6] = [
    "127.0.0.1",
    "::1",
    "::ffff:127.0.0.1",
    "0.0.0.0",
    "localhost",
    "localhost.",
];

#[test]
fn a_server_says_where_it_may_connect_to_first() {
    run_alone("before_the_reach_is_said", &[]);
}

#[tokio::test]
#[ignore = "run by a_server_says_where_it_may_connect_to_first"]
async fn before_the_reach_is_said() {
    let dir = std::env::temp_dir().join(format!("envelope-unsaid-{}", std::process::id()));
    let options = |hosted| Options {
        hosted,
        secrets: SecretsKey::new([7; 32]),
        ..Options::local(Paths {
            data: dir.join("d"),
            cache: dir.join("c"),
        })
    };
    let refused = Engine::start_with(options(true), Quiet).err();
    assert!(refused.unwrap().to_string().contains("set_reach"));
    assert!(!dir.exists(), "nothing is written before");
    // The desktop need not say it, and a server may say either.
    Engine::start_with(options(false), Quiet)
        .unwrap()
        .close()
        .await;
    for reach in [Reach::Anywhere, Reach::Public] {
        set_reach(reach);
        Engine::start_with(options(true), Quiet)
            .unwrap()
            .close()
            .await;
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn stopped<T: std::fmt::Debug>(what: &str, answer: Result<T, envelope_core::Error>) {
    let error = answer.expect_err(what).to_string();
    assert!(error.contains(NOT_PUBLIC), "{what}: {error}");
}

#[tokio::test]
async fn sending_and_automatic_replies() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    let auth = SmtpAuth::Password {
        user: "alex".into(),
        password: "password".into(),
    };
    for host in HOSTS {
        for careless in [false, true] {
            for security in [Security::Tls, Security::StartTls, Security::None] {
                let server = ServerConfig {
                    host: host.into(),
                    port: trap.port(),
                    security,
                    username: String::new(),
                };
                stopped(host, smtp::test(&server, &auth, careless).await);
                let to = ["sam@example.com".to_string()];
                let sent = smtp::send(&server, &auth, careless, "a@example.com", &to, b"Hi");
                stopped(host, sent.await);
            }
            let login = Login {
                host,
                port: trap.port(),
                user: "alex",
                password: "password",
                accept_invalid_certs: careless,
                allow_plain: true,
            };
            stopped(host, sieve::load(&login).await);
        }
    }
    trap.assert_untouched();
}

#[tokio::test]
async fn accounts_calendars_and_unsubscribing() {
    set_reach(Reach::Public);
    let dir = std::env::temp_dir().join(format!("envelope-reach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let options = Options {
        hosted: true,
        secrets: SecretsKey::new([7; 32]),
        ..Options::local(Paths {
            data: dir.join("d"),
            cache: dir.join("c"),
        })
    };
    let engine = Engine::start_with(options, Quiet).unwrap();
    let trap = Trap::set();

    for host in HOSTS {
        let server = ServerConfig {
            host: host.into(),
            port: trap.port(),
            security: Security::Tls,
            username: String::new(),
        };
        let account = NewAccount {
            email: "alex@example.com".into(),
            name: String::new(),
            provider: String::new(),
            password: "password".into(),
            dav_password: None,
            config: AccountConfig {
                imap: Some(server.clone()),
                smtp: Some(server),
                ..AccountConfig::default()
            },
        };
        stopped(host, engine.add_password_account(account).await);
    }

    // Unsubscribing asks the address in the mail, whoever wrote it.
    let (account, folder) = engine
        .db
        .write(|tx| {
            let account = mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "alex@example.com",
                "Alex",
                "#3b82f6",
                &AccountConfig::default(),
            )?;
            let inbox = FolderUpsert {
                remote_id: "INBOX".into(),
                name: "Inbox".into(),
                path: "INBOX".into(),
                parent_remote_id: None,
                role: None,
                kind: "folder".into(),
                delimiter: None,
                selectable: true,
                sort_order: 0,
                color: None,
            };
            Ok((account, mail::upsert_folder(tx, account, &inbox, None)?))
        })
        .unwrap();
    let message = |uid: u32, url: String| {
        let meta = MessageMeta {
            message_id: Some(format!("{uid}@example.com")),
            list_unsubscribe: Some(format!("<{url}>")),
            unsubscribe_post: true,
            ..MessageMeta::default()
        };
        let stored = engine
            .db
            .write(|tx| mail::upsert_message(tx, account, folder, Some(uid), &meta));
        stored.unwrap().message_id
    };

    let origins = [trap.origins("http"), trap.origins("https")].concat();
    for (uid, origin) in (1..).zip(origins) {
        let elsewhere = redirect(307, format!("{origin}/x")).await;
        for origin in [&origin, &elsewhere] {
            let feed = engine
                .subscribe_calendar(&format!("{origin}/feed.ics"))
                .await;
            assert!(feed.is_err(), "{origin}: {feed:?}");
            let exchange = NewExchangeAccount {
                email: "alex@example.com".into(),
                password: "password".into(),
                ews_url: Some(format!("{origin}/EWS/Exchange.asmx")),
                ..NewExchangeAccount::default()
            };
            let added = engine.add_exchange_account(exchange).await;
            assert!(added.is_err(), "{origin}: {added:?}");
        }
        if origin.starts_with("https") {
            let id = message(uid, format!("{origin}/unsubscribe"));
            let answer = engine.unsubscribe(id).await;
            assert!(answer.is_err(), "{origin}: {answer:?}");
        }
    }
    trap.assert_untouched();
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
