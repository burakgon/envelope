//! A made-up Microsoft 365 with one shared mailbox. All that Envelope asks it
//! about that mailbox has to be about that mailbox, and never about the one of
//! whoever signs in.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::*;
use crate::engine::{AccountPatch, EventSink, Paths};
use crate::model::{Address, SyncState};
use crate::oauth::{Provider, TokenSet};

const INFO: &str = "/v1.0/users/info@contoso.com";
const OPENS: &str = "User.Read Mail.ReadWrite Mail.Send Mail.ReadWrite.Shared Mail.Send.Shared";

struct World {
    server: MockServer,
    engine: Engine,
    /// The person's own account.
    megan: i64,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        self.engine.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Nobody;

impl EventSink for Nobody {
    fn emit(&self, _: EngineEvent) {}
}

fn info() -> SharedMailbox {
    SharedMailbox {
        email: " Info@contoso.com ".into(),
        name: "Contoso".into(),
    }
}

fn authorized(email: &str, scope: &str) -> Authorized {
    Authorized {
        tokens: TokenSet {
            provider: Provider::Microsoft,
            access_token: "a token".into(),
            refresh_token: None,
            expires_at: 4_000_000_000,
            scope: Some(scope.into()),
            client: Default::default(),
        },
        email: email.into(),
        name: Some("Megan Bowen".into()),
    }
}

impl World {
    async fn new() -> World {
        let server = MockServer::start().await;
        let id = uuid::Uuid::new_v4().simple();
        let dir = std::env::temp_dir().join(format!("envelope-shared-{id}"));
        let options = crate::Options::local(Paths {
            data: dir.join("data"),
            cache: dir.join("cache"),
        });
        let engine = Engine::start_with(options, Nobody).expect("engine");
        *engine.api_base.lock() = Some(format!("{}/v1.0", server.uri()));
        let config = AccountConfig {
            auth: AuthMethod::OAuthMicrosoft,
            ..AccountConfig::default()
        };
        let megan = engine
            .db
            .write(|tx| {
                let kind = AccountKind::Microsoft;
                let email = "megan@contoso.com";
                let id =
                    mail::insert_account(tx, kind, "outlook", email, "Megan", "#000", &config)?;
                // Nothing of hers is looked at here.
                tx.execute("UPDATE accounts SET enabled = 0", [])?;
                Ok(id)
            })
            .expect("account");
        World {
            server,
            engine,
            megan,
            dir,
        }
    }

    async fn grant(&self, scope: &str) {
        let tokens = authorized("", scope).tokens;
        let tokens = self.engine.tokens.store(self.megan, &tokens);
        tokens.await.expect("tokens");
    }

    async fn answers(&self, verb: &str, at: &str, status: u16, body: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    /// The shared mailbox, with one message in its inbox.
    async fn is_open(&self) {
        let folder = |id: &str, name: &str| {
            json!({ "id": id, "displayName": name, "parentFolderId": "f-root", "childFolderCount": 0,
                    "unreadItemCount": 0, "totalItemCount": 0, "isHidden": false })
        };
        let inbox = folder("f-inbox", "Inbox");
        self.answers(
            "GET",
            &format!("{INFO}/mailFolders/inbox"),
            200,
            inbox.clone(),
        )
        .await;
        let all = json!({ "value": [inbox, folder("f-sent", "Sent Items"), folder("f-archive", "Archive")] });
        self.answers("GET", &format!("{INFO}/mailFolders"), 200, all)
            .await;
        let found =
            |role: &str, id: &str| json!({ "id": role, "status": 200, "body": { "id": id } });
        let roles = [
            ("inbox", "f-inbox"),
            ("sentitems", "f-sent"),
            ("archive", "f-archive"),
        ];
        let roles = json!({ "responses": roles.map(|(role, id)| found(role, id)) });
        Mock::given(method("POST"))
            .and(path("/v1.0/$batch"))
            .and(body_string_contains(
                "/users/info@contoso.com/mailFolders/inbox",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(roles))
            .mount(&self.server)
            .await;
        let base = self.server.uri();
        Mock::given(method("GET"))
            .and(path_regex(format!(
                "^{INFO}/mailFolders/[^/]+/messages/delta$"
            )))
            .respond_with(move |request: &Request| {
                let at = request.url.path();
                let first = !request
                    .url
                    .query()
                    .unwrap_or_default()
                    .contains("deltatoken");
                let message = json!({
                    "id": "m1", "internetMessageId": "<order@shop.example>", "conversationId": "c1",
                    "subject": "Order 12", "bodyPreview": "Where is it?",
                    "from": { "emailAddress": { "name": "Dana", "address": "dana@shop.example" } },
                    "toRecipients": [{ "emailAddress": { "address": "info@contoso.com" } }],
                    "receivedDateTime": "2026-10-01T09:00:00Z", "isRead": false, "isDraft": false,
                    "hasAttachments": false, "categories": ["Late"], "parentFolderId": "f-inbox"
                });
                let messages = if first && at.contains("f-inbox") {
                    json!([message])
                } else {
                    json!([])
                };
                let link = format!("{base}{at}?$deltatoken=d1");
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "value": messages, "@odata.deltaLink": link }))
            })
            .mount(&self.server)
            .await;
        // Exchange keeps the list of categories to whoever the mailbox is of.
        let denied =
            json!({ "error": { "code": "ErrorAccessDenied", "message": "Access is denied." } });
        self.answers(
            "GET",
            &format!("{INFO}/outlook/masterCategories"),
            403,
            denied,
        )
        .await;
        self.answers("POST", &format!("{INFO}/sendMail"), 202, json!({}))
            .await;
    }

    /// What Microsoft was asked after the first `before` requests.
    async fn asked_since(&self, before: usize) -> Vec<(String, Vec<u8>)> {
        let all = self.server.received_requests().await.unwrap_or_default();
        all.into_iter()
            .skip(before)
            .map(|r| (format!("{} {}", r.method, r.url.path()), r.body))
            .collect()
    }

    /// What there is of its mail.
    fn subjects(&self, id: i64) -> Vec<String> {
        let of = "SELECT subject FROM messages WHERE account_id = ?";
        self.engine
            .db
            .read(|c| {
                let mut query = c.prepare(of)?;
                let all = query.query_map([id], |r| r.get(0))?;
                Ok(all.collect::<rusqlite::Result<_>>()?)
            })
            .expect("messages")
    }

    /// Waits until its mail is here and nothing goes on.
    async fn is_synced(&self, id: i64) {
        self.until(|e| !self.subjects(id).is_empty() && e.sync_state(id) == SyncState::Idle)
            .await;
    }

    async fn until(&self, what: impl Fn(&Engine) -> bool) {
        for _ in 0..500 {
            if what(&self.engine) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it did not come to that");
    }
}

#[tokio::test]
async fn a_shared_mailbox_is_an_account_with_mail_alone() {
    let w = World::new().await;
    let add = async || w.engine.add_shared_mailbox(w.megan, &info()).await;
    // Microsoft has not been asked about shared mailboxes.
    assert_eq!(add().await.expect("asked").map(|a| a.id), None);
    w.grant("User.Read Mail.ReadWrite Mail.Send").await;
    assert_eq!(add().await.expect("asked").map(|a| a.id), None);
    let asked = w.server.received_requests().await.unwrap_or_default();
    assert!(asked.is_empty());

    w.grant(OPENS).await;
    w.is_open().await;
    let account = add().await.expect("added").expect("an account");
    assert_eq!(account.email, "info@contoso.com");
    assert_eq!(account.name, "Contoso");
    assert_eq!(account.kind, AccountKind::Microsoft);
    assert_eq!(account.config.shared_through, Some(w.megan));
    assert!(!account.has_calendar && !account.has_contacts);
    let own = w.engine.identities().unwrap();
    let own = own.iter().find(|i| i.account_id == account.id).unwrap();
    assert_eq!((&*own.name, &*own.email), ("Contoso", "info@contoso.com"));

    // Its mail comes, whatever is not to be seen of it.
    let id = account.id;
    w.is_synced(id).await;
    assert_eq!(w.subjects(id), ["Order 12"]);
    let mime = b"From: info@contoso.com\r\nTo: dana@shop.example\r\nSubject: Soon\r\n\r\nSoon\r\n";
    crate::sync::graph::send(&w.engine, id, mime, &["dana@shop.example".into()])
        .await
        .expect("sent");
    // A category is a name on its messages, and made here.
    let late = w.engine.create_folder(id, None, "Late", true, None).await;
    assert_eq!(late.expect("a category").name, "Late");
    let reply = w.engine.auto_reply(id).await;
    assert!(matches!(reply, Err(Error::Invalid(_))), "{reply:?}");
    w.engine
        .refresh_addresses(id)
        .await
        .expect("none to ask for");

    // None of it was about the mailbox of whoever signed in.
    for request in w.server.received_requests().await.unwrap_or_default() {
        let at = request.url.path().to_owned();
        if at == "/v1.0/$batch" {
            let asked: Value = serde_json::from_slice(&request.body).unwrap();
            for one in asked["requests"].as_array().unwrap() {
                let url = one["url"].as_str().unwrap();
                assert!(url.starts_with("/users/info@contoso.com/"), "{url}");
            }
        } else {
            assert!(at.starts_with(INFO), "{at}");
        }
    }

    let twice = add().await;
    assert!(matches!(twice, Err(Error::Invalid(_))), "{twice:?}");
    // One shared mailbox does not open another.
    let next = SharedMailbox {
        email: "jobs@contoso.com".into(),
        name: String::new(),
    };
    let next = w.engine.add_shared_mailbox(id, &next).await;
    assert!(matches!(next, Err(Error::Invalid(_))), "{next:?}");
    // Whoever changes its settings can't change whose it is.
    let patch = AccountPatch {
        config: Some(AccountConfig {
            body_sync_days: Some(30),
            shared_through: None,
            ..account.config.clone()
        }),
        ..AccountPatch::default()
    };
    let changed = w.engine.update_account(id, patch).await.expect("changed");
    assert_eq!(changed.config.body_sync_days, Some(30));
    assert_eq!(changed.config.shared_through, Some(w.megan));

    // It goes with the account that opens it.
    w.engine.remove_account(w.megan).await.expect("removed");
    assert!(w.engine.accounts().unwrap().is_empty());
}

/// Exchange gives nobody an upload session in a mailbox that is not theirs.
#[tokio::test]
async fn a_large_file_goes_out_of_the_mailbox_of_whoever_signed_in() {
    let w = World::new().await;
    w.grant(OPENS).await;
    w.is_open().await;
    let account = w.engine.add_shared_mailbox(w.megan, &info()).await;
    let id = account.expect("added").expect("an account").id;
    w.is_synced(id).await;

    let own = "/v1.0/me/messages";
    let upload = json!({ "uploadUrl": format!("{}/upload", w.server.uri()) });
    for (at, draft) in [(own, "own"), (&*format!("{INFO}/messages"), "shared")] {
        w.answers("POST", at, 201, json!({ "id": draft })).await;
        for (what, status) in [("attachments", 201), ("send", 202)] {
            let at = format!("{at}/{draft}/{what}");
            w.answers("POST", &at, status, json!({})).await;
        }
    }
    w.answers("PATCH", &format!("{own}/own"), 200, json!({}))
        .await;
    let session = format!("{own}/own/attachments/createUploadSession");
    w.answers("POST", &session, 201, upload).await;
    w.answers("PUT", "/upload", 201, json!({})).await;

    let send = async |subject: &str, sizes: &[usize]| {
        let before = w.asked_since(0).await.len();
        let file = |size: &usize| crate::compose::FilePart {
            filename: format!("{size}.bin"),
            mime_type: "application/octet-stream".into(),
            data: vec![7; *size],
            content_id: None,
        };
        let message = crate::compose::Outgoing {
            from: Address::new(Some("Contoso".into()), "info@contoso.com"),
            to: vec![Address::new(None, "dana@shop.example")],
            subject: subject.into(),
            html: "<p>Here it is.</p>".into(),
            attachments: sizes.iter().map(file).collect(),
            ..Default::default()
        };
        let message = crate::compose::render(&message).expect("a message");
        crate::sync::graph::send(&w.engine, id, &message.mime, &message.recipients)
            .await
            .expect("sent");
        w.asked_since(before).await
    };

    let asked = send("One large file", &[3_200_000, 1_000]).await;
    let paths: Vec<_> = asked.iter().map(|(what, _)| what.as_str()).collect();
    assert_eq!(
        paths,
        [
            "POST /v1.0/me/messages",
            "PATCH /v1.0/me/messages/own",
            "POST /v1.0/me/messages/own/attachments/createUploadSession",
            "PUT /upload",
            "POST /v1.0/me/messages/own/attachments",
            "POST /v1.0/me/messages/own/send",
        ]
    );
    // It is from the shared mailbox, whoever it goes through.
    let change: Value = serde_json::from_slice(&asked[1].1).expect("a change");
    let sender = json!({ "name": "Contoso", "address": "info@contoso.com" });
    assert_eq!(change, json!({ "from": { "emailAddress": sender } }));

    // Any number of smaller ones stay where they belong.
    let asked = send("Two files", &[2_000_000, 2_000_000]).await;
    assert_eq!(asked.len(), 4);
    for (what, _) in &asked {
        let begins = format!("POST {INFO}/messages");
        assert!(what.starts_with(&begins), "{what}");
    }
}

/// The copy of such a message is in the Sent folder of the other account.
#[tokio::test]
async fn a_message_with_a_lost_answer_is_found_where_it_was_filed() {
    let w = World::new().await;
    w.grant(OPENS).await;
    w.is_open().await;
    let account = w.engine.add_shared_mailbox(w.megan, &info()).await;
    let id = account.expect("added").expect("an account").id;
    w.is_synced(id).await;
    // Nothing goes on but what is done here.
    w.engine.shutdown();
    let arrived = || {
        let unclear = w.engine.db.read(crate::db::misc::outbox_unclear);
        let unclear = unclear.expect("outbox");
        unclear.iter().map(|u| u.arrived).collect::<Vec<_>>()
    };
    let filed_with = |account: i64| {
        let run = |tx: &rusqlite::Transaction<'_>| {
            tx.execute("INSERT INTO folders (account_id, remote_id, name, path, role) VALUES (?, 'own-sent', 'Sent', 'Sent', 'sent')", [account])?;
            let folder = tx.last_insert_rowid();
            tx.execute("INSERT INTO messages (account_id, thread_id, message_id, date) VALUES (?, 0, 'large@contoso.com', 0)", [account])?;
            let filed = [folder, tx.last_insert_rowid()];
            tx.execute(
                "INSERT INTO message_folders (folder_id, message_id, uid) VALUES (?, ?, 1)",
                filed,
            )?;
            Ok(())
        };
        w.engine.db.write(run).expect("a sent message");
    };
    let another = w.engine.db.write(|tx| {
        let meta = json!({ "messageId": "<large@contoso.com>" }).to_string();
        tx.execute("INSERT INTO outbox (account_id, mime, meta, send_at, state, created_at) VALUES (?, x'', ?, 0, 'unsure', 0)", rusqlite::params![id, meta])?;
        let (kind, config) = (AccountKind::Microsoft, AccountConfig::default());
        mail::insert_account(tx, kind, "outlook", "alex@fabrikam.com", "Alex", "#000", &config)
    });
    assert_eq!(arrived(), [false]);
    filed_with(another.expect("an account"));
    assert_eq!(arrived(), [false]);
    filed_with(w.megan);
    assert_eq!(arrived(), [true]);
}

/// Somebody shared their inbox from Outlook, and no more than that.
#[tokio::test]
async fn a_folder_alone_is_not_a_mailbox() {
    let w = World::new().await;
    w.grant(OPENS).await;
    let inbox = format!("{INFO}/mailFolders/inbox");
    w.answers("GET", &inbox, 200, json!({ "id": "f-inbox" }))
        .await;
    let next = format!("{}{inbox}/messages/delta?$deltatoken=d1", w.server.uri());
    let denied = json!({ "error": { "code": "ErrorAccessDenied", "message": "No." } });
    Mock::given(method("GET"))
        .and(path(format!("{inbox}/messages/delta")))
        .respond_with(move |request: &Request| {
            let goes_on = request.url.query().unwrap_or_default().contains("token");
            let (status, body) = match goes_on {
                true => (403, denied.clone()),
                false => (200, json!({ "value": [], "@odata.deltaLink": next })),
            };
            ResponseTemplate::new(status).set_body_json(body)
        })
        .mount(&w.server)
        .await;
    let e = w.engine.add_shared_mailbox(w.megan, &info()).await;
    assert!(matches!(e, Err(Error::NotShared(_))), "{e:?}");
    assert_eq!(w.engine.accounts().unwrap().len(), 1);
}

#[tokio::test]
async fn a_mailbox_that_does_not_open_is_not_added() {
    let w = World::new().await;
    w.grant(OPENS).await;
    let error = |code: &str| json!({ "error": { "code": code, "message": "No." } });
    let cases = [
        ("closed", 403, "ErrorAccessDenied", "notShared"),
        // What Exchange says of a folder that is not for them.
        ("hidden", 404, "ErrorItemNotFound", "notShared"),
        ("nobody", 404, "ErrorInvalidUser", "notFound"),
        ("list", 404, "MailboxNotEnabledForRESTAPI", "notFound"),
    ];
    for (user, status, code, kind) in cases {
        let email = format!("{user}@contoso.com");
        let at = format!("/v1.0/users/{email}/mailFolders/inbox");
        w.answers("GET", &at, status, error(code)).await;
        let mailbox = SharedMailbox {
            email: email.clone(),
            name: String::new(),
        };
        let e = w.engine.add_shared_mailbox(w.megan, &mailbox).await;
        let e = envelope_model::CallError::from(e.expect_err("closed"));
        assert_eq!(e.kind, kind, "{user}: {e:?}");
        for who in [&*email, "megan@contoso.com"] {
            assert!(e.message.contains(who), "{e:?}");
        }
    }
    for email in [
        "",
        "info",
        "@contoso.com",
        "in fo@contoso.com",
        "info@contoso",
    ] {
        let mailbox = SharedMailbox {
            email: email.into(),
            name: String::new(),
        };
        let e = w.engine.add_shared_mailbox(w.megan, &mailbox).await;
        assert!(matches!(e, Err(Error::Invalid(_))), "{email}: {e:?}");
    }
    assert_eq!(w.engine.accounts().unwrap().len(), 1);
}

#[tokio::test]
async fn a_sign_in_for_a_shared_mailbox_adds_it() {
    let w = World::new().await;
    w.is_open().await;
    let end = async |email: &str, scope: &str| {
        let auth = authorized(email, scope);
        w.engine.add_authorized_mailbox(auth, &info()).await
    };
    // Somebody else is signed in at Microsoft in this browser.
    let other = end("alex@contoso.com", OPENS).await;
    assert!(matches!(other, Err(Error::Invalid(_))), "{other:?}");
    // Not agreed to.
    let refused = end("megan@contoso.com", "User.Read Mail.ReadWrite").await;
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    assert_eq!(w.engine.accounts().unwrap().len(), 1);

    let account = end("Megan@contoso.com", OPENS).await.expect("added");
    assert_eq!(account.config.shared_through, Some(w.megan));
    let id = account.id;
    w.is_synced(id).await;

    // She signs in again, and Microsoft says nothing of shared mailboxes.
    let again = authorized("megan@contoso.com", "User.Read Mail.ReadWrite");
    w.engine.add_authorized(again).await.expect("signed in");
    let asks = |e: &Engine| matches!(e.sync_state(id), SyncState::AuthError { .. });
    w.until(asks).await;
    let again = authorized("megan@contoso.com", OPENS);
    w.engine.add_authorized(again).await.expect("signed in");
    w.until(|e| e.sync_state(id) == SyncState::Idle).await;
    assert_eq!(w.engine.tokens.opens_shared(w.megan).await, Some(true));

    // Somebody signs in to the mailbox itself, which has a password.
    let own = authorized("info@contoso.com", "User.Read Mail.ReadWrite");
    let own = w.engine.add_authorized(own).await.expect("signed in");
    assert_eq!((own.id, own.config.shared_through), (id, None));
    assert!(own.has_calendar && own.has_contacts);
    w.engine.remove_account(w.megan).await.expect("removed");
    assert_eq!(w.engine.accounts().unwrap().len(), 1);
}
