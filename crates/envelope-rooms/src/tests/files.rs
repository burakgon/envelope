//! Bytes in and out. What is in mail is written by strangers.

use std::collections::BTreeSet;

use super::*;
use bytes::Bytes;
use envelope_core::db::mail::{self, FolderUpsert};
use envelope_core::model::{AccountConfig, AccountKind, FolderRole};
use futures::StreamExt;
use http::header;

/// An account with an inbox, without a server.
pub(super) fn seed_account(engine: &Engine) -> i64 {
    engine
        .db
        .write(|tx| {
            let account = mail::insert_account(
                tx,
                AccountKind::Imap,
                "generic",
                "alex@example.com",
                "Alex Morgan",
                "#000",
                &AccountConfig::default(),
            )?;
            let inbox = FolderUpsert {
                remote_id: "INBOX".into(),
                name: "INBOX".into(),
                path: "INBOX".into(),
                parent_remote_id: None,
                role: Some(FolderRole::Inbox),
                kind: "folder".into(),
                delimiter: None,
                selectable: true,
                sort_order: 0,
                color: None,
            };
            mail::sync_folders(tx, account, &[inbox])?;
            Ok(account)
        })
        .unwrap()
}

/// Stores a message as sync would; its number.
pub(super) fn seed_message(engine: &Engine, account: i64, uid: u32, raw: &str) -> i64 {
    engine
        .db
        .write(|tx| {
            let folder = tx.query_row(
                "SELECT id FROM folders WHERE account_id = ? AND remote_id = 'INBOX'",
                [account],
                |r| r.get(0),
            )?;
            let (meta, body) = envelope_core::mime::parse_full(raw.as_bytes()).unwrap();
            let stored = mail::upsert_message(tx, account, folder, Some(uid), &meta)?;
            mail::store_body(
                tx,
                stored.message_id,
                body.html.as_deref(),
                body.text.as_deref(),
                &body.snippet,
                Some(&body.attachments),
            )?;
            mail::refresh_threads(tx, &BTreeSet::from([stored.thread_id]))?;
            Ok(stored.message_id)
        })
        .unwrap()
}

/// A message with an attachment, as it lies on this machine once it was
/// fetched. Gives the message and the attachment.
fn with_attachment(engine: &Engine, uid: u32, name: &str, mime: &str, data: &[u8]) -> (i64, i64) {
    let accounts = engine.db.read(mail::list_accounts).unwrap();
    let account = accounts
        .first()
        .map_or_else(|| seed_account(engine), |a| a.id);
    let raw = format!(
        "From: Mallory <mallory@example.net>\r\nTo: alex@example.com\r\nSubject: File {uid}\r\n\
         Message-ID: <{uid}@example.net>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=b\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\nSee this\r\n\
         --b\r\nContent-Type: {mime}\r\nContent-ID: <pic{uid}@example.net>\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\n\r\nx\r\n--b--\r\n"
    );
    let message = seed_message(engine, account, uid, &raw);
    let id = engine
        .db
        .read(|c| {
            Ok(c.query_row(
                "SELECT id FROM attachments WHERE message_id = ?",
                [message],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    // Where a download leaves it.
    let dir = engine
        .paths
        .cache
        .join(format!("account-{account}"))
        .join(format!("att-{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), data).unwrap();
    (message, id)
}

fn header<'a>(response: &'a Response, name: &str) -> &'a str {
    response
        .headers()
        .get(name)
        .map_or("", |v| v.to_str().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_from_mail_runs_on_our_origin() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let script = b"<script>fetch('/api/call/accounts')</script>";
    for (uid, (name, mime)) in [
        ("page.html", "text/html"),
        ("page.html", "image/png"),
        ("logo.svg", "image/svg+xml"),
        ("feed.xml", "text/xml"),
        ("noname", "text/html"),
        ("code.js", "text/javascript"),
        ("mail.eml", "message/rfc822"),
    ]
    .into_iter()
    .enumerate()
    {
        let (_, id) = with_attachment(&room.engine, uid as u32 + 1, name, mime, script);
        let got = server.get(&who, &format!("/api/attachments/{id}")).await;
        assert_eq!(got.status(), StatusCode::OK, "{name}");
        assert_eq!(header(&got, "content-type"), "application/octet-stream");
        let disposition = header(&got, "content-disposition");
        assert!(disposition.starts_with("attachment;"), "{disposition}");
        assert_eq!(header(&got, "x-content-type-options"), "nosniff");
        assert_eq!(
            header(&got, "content-security-policy"),
            "sandbox; default-src 'none'"
        );
        assert_eq!(header(&got, "cross-origin-resource-policy"), "same-origin");
        assert_eq!(bytes_of(got).await, script);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_shown_and_kept_only_when_it_can_be() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let data: Vec<u8> = (0..=255).collect();
    let (message, id) = with_attachment(&room.engine, 1, "photo.png", "image/png", &data);

    for path in [
        format!("/api/attachments/{id}"),
        format!("/api/inline/{message}/pic1%40example.net"),
    ] {
        let got = server.get(&who, &path).await;
        assert_eq!(got.status(), StatusCode::OK, "{path}");
        assert_eq!(header(&got, "content-type"), "image/png");
        assert_eq!(
            header(&got, "content-disposition"),
            "inline; filename=\"photo.png\""
        );
        // Numbers are used again, and others sign in in this browser.
        assert_eq!(header(&got, "cache-control"), "private, no-cache");
        assert_eq!(header(&got, "content-length"), "256");
        let tag = header(&got, "etag").to_owned();
        assert_eq!(bytes_of(got).await, data);

        let mut again = ask(&who, "GET", &path, "");
        again.headers_mut().insert(
            header::IF_NONE_MATCH,
            format!("\"x\", W/{tag}").parse().unwrap(),
        );
        let again = server.send(again).await;
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
        assert!(bytes_of(again).await.is_empty());

        let for_good = server.get(&who, &format!("{path}?v=1-2")).await;
        assert_eq!(
            header(&for_good, "cache-control"),
            "private, max-age=31536000, immutable"
        );
        // On somebody else's computer nothing stays, whatever else is asked.
        for asked in ["keep=0", "keep=0&v=1-2"] {
            let got = server.get(&who, &format!("{path}?{asked}")).await;
            assert_eq!(header(&got, "cache-control"), "no-store");
        }
        let saved = server.get(&who, &format!("{path}?download=1")).await;
        assert_eq!(header(&saved, "content-type"), "application/octet-stream");
        assert!(header(&saved, "content-disposition").starts_with("attachment;"));
    }

    let part = |range: &'static str, if_range: Option<&'static str>| {
        let mut request = ask(&who, "GET", &format!("/api/attachments/{id}"), "");
        let headers = request.headers_mut();
        headers.insert(header::RANGE, range.parse().unwrap());
        if let Some(tag) = if_range {
            headers.insert(header::IF_RANGE, tag.parse().unwrap());
        }
        server.send(request)
    };
    let got = part("bytes=10-19", None).await;
    assert_eq!(got.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(header(&got, "content-range"), "bytes 10-19/256");
    assert_eq!(header(&got, "content-length"), "10");
    assert_eq!(bytes_of(got).await, &data[10..20]);
    let got = part("bytes=-6", None).await;
    assert_eq!(bytes_of(got).await, &data[250..]);
    let got = part("bytes=256-", None).await;
    assert_eq!(got.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(header(&got, "content-range"), "bytes */256");
    // Of another file than the one it has begun with: all of this one.
    let got = part("bytes=10-19", Some("\"other\"")).await;
    assert_eq!(got.status(), StatusCode::OK);
    assert_eq!(bytes_of(got).await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_sent_can_be_attached_whatever_it_is_called() {
    let server = Server::new();
    let who = server.people.join();
    let room = server.room(&who).await;
    let files = room.engine.files_dir();
    for name in [
        "plan.pdf",
        "../../../../etc/passwd",
        "..",
        "/etc/passwd",
        "C:\\Windows\\system32\\evil.dll",
        "a/b/c.txt",
        "nul\0byte.txt",
        "line\r\nbreak.txt",
        "",
        "   ",
        ".hidden",
        "exe\u{202e}fdp.txt",
        "Report\u{2026}.pdf",
        "a\u{ff0f}b.txt",
        "e\u{301}te\u{301}.jpg",
        "Übersicht 50% #1?.pdf",
        &"long ".repeat(100),
        &format!("{}.docx", "ü".repeat(300)),
    ] {
        let path = format!("/api/files?name={}", crate::content::segment(name));
        let sent = json_of(server.post(&who, &path, "content").await).await;
        assert_eq!(sent["size"], 7, "{name:?}: {sent}");
        let path = sent["path"].as_str().unwrap();
        let there = room.engine.local_file(path).unwrap();
        assert!(there.starts_with(&files), "{name:?} went to {there:?}");
        assert_eq!(there.components().count(), files.components().count() + 2);
        assert_eq!(std::fs::read(&there).unwrap(), b"content", "{name:?}");
        assert_eq!(
            there.file_name().unwrap().to_str(),
            sent["filename"].as_str(),
            "{name:?}"
        );
        // Commands take it, and it can be fetched again.
        let info = server
            .ok(&who, "file_info", json!({ "paths": [path] }))
            .await;
        assert_eq!(info[0]["path"], path);
        let (id, name) = path
            .strip_prefix("upload:")
            .unwrap()
            .split_once('/')
            .unwrap();
        let address = format!("/api/files/{id}/{}", crate::content::segment(name));
        let got = server.get(&who, &address).await;
        assert_eq!(got.status(), StatusCode::OK, "{address}");
        assert!(header(&got, "content-disposition").starts_with("attachment;"));
        assert_eq!(header(&got, "cache-control"), "no-store");
        assert_eq!(bytes_of(got).await, b"content");
    }
    // Names that are not ones it gave out lead nowhere.
    let id = Uuid::new_v4().simple();
    for path in [
        format!("/api/files/{id}/plan.pdf"),
        format!("/api/files/{id}/..%2F..%2F..%2Fdata%2Fenvelope.db"),
        "/api/files/..%2F..%2Fdata/envelope.db".into(),
        "/api/files/%2e%2e/envelope.db".into(),
        "/api/files/x/y".into(),
        format!("/api/files/{id}/%00"),
        "/api/attachments/99999".into(),
        "/api/attachments/-1".into(),
        "/api/attachments/99999999999999999999".into(),
        "/api/attachments/x".into(),
        "/api/inline/1/nothing".into(),
        "/api/inline/x/nothing".into(),
    ] {
        let got = server.get(&who, &path).await;
        assert_eq!(got.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(json_of(got).await["kind"], "notFound", "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn files_have_limits_and_leave_nothing_behind() {
    let server = Server::new();
    let who = server.people.join();
    let engine = server.room(&who).await.engine.clone();
    let files = engine.files_dir();
    let left = || envelope_api::files_taken(&engine).unwrap();
    const MB: usize = 1024 * 1024;
    let piece = Bytes::from(vec![7; MB]);
    let sending = |mb: usize| {
        let pieces = std::iter::repeat_n(piece.clone(), mb).map(Ok::<_, std::io::Error>);
        Body::from_stream(futures::stream::iter(pieces))
    };

    // Too large, said beforehand and found out on the way.
    let mut request = ask(&who, "POST", "/api/files?name=a", sending(1));
    let said = (51 * MB).to_string();
    request
        .headers_mut()
        .insert(header::CONTENT_LENGTH, said.parse().unwrap());
    let got = server.send(request).await;
    assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let got = server.post(&who, "/api/files?name=a", sending(51)).await;
    assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(got).await["kind"], "tooLarge");
    assert_eq!(left(), 0);

    // One that breaks off.
    let broken = futures::stream::iter([
        Ok(piece.clone()),
        Err(std::io::Error::other("the line is dead")),
    ]);
    let got = server
        .post(&who, "/api/files?name=a", Body::from_stream(broken))
        .await;
    assert_eq!(got.status(), StatusCode::BAD_REQUEST);
    assert_eq!(left(), 0);

    // Exactly the limit is fine; too many together are not. What waits already
    // is a file of nothing, which takes no room on the disk.
    let got = server.post(&who, "/api/files?name=a", sending(50)).await;
    assert_eq!(got.status(), StatusCode::OK);
    std::fs::create_dir(files.join("waiting")).unwrap();
    let waiting = std::fs::File::create(files.join("waiting/a")).unwrap();
    waiting.set_len(449 * MB as u64).unwrap();
    let got = server.post(&who, "/api/files?name=a", sending(1)).await;
    assert_eq!(got.status(), StatusCode::OK);
    // Files with nothing in them are files as well.
    for text in ["x", ""] {
        let got = server.post(&who, "/api/files?name=a", text).await;
        assert_eq!(got.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
    assert_eq!(left(), 500 * MB as u64);

    // Four at a time.
    let mut waiting = Vec::new();
    std::fs::remove_dir_all(&files).unwrap();
    for _ in 0..4 {
        let slow = futures::stream::pending::<std::io::Result<Bytes>>();
        let request = ask(
            &who,
            "POST",
            "/api/files?name=slow",
            Body::from_stream(slow),
        );
        let router = server.router.clone();
        waiting.push(tokio::spawn(router.oneshot(request)));
    }
    until("four are on their way", || {
        std::fs::read_dir(&files).is_ok_and(|d| d.count() == 4)
    })
    .await;
    let got = server.post(&who, "/api/files?name=a", "x").await;
    assert_eq!(got.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(got.headers().contains_key("retry-after"));
    for upload in waiting {
        upload.abort();
    }
    until("what never arrived is deleted", || {
        std::fs::read_dir(&files).is_ok_and(|d| d.count() == 0)
    })
    .await;
    let got = server.post(&who, "/api/files?name=a", "x").await;
    assert_eq!(got.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_stops_coming_is_given_up() {
    let server = Server::with(Setup {
        timing: Timing {
            stalls: Duration::from_millis(50),
            ..Timing::default()
        },
        ..Setup::default()
    });
    let who = server.people.join();
    let files = server.room(&who).await.engine.files_dir();
    for path in ["/api/files?name=a", "/api/call/settings_set", "/api/call"] {
        let begins = futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from("{"))]);
        let body = Body::from_stream(begins.chain(futures::stream::pending()));
        let got = server.post(&who, path, body).await;
        assert_eq!(got.status(), StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(json_of(got).await["kind"], "invalid", "{path}");
    }
    assert_eq!(std::fs::read_dir(&files).unwrap().count(), 0);
}
