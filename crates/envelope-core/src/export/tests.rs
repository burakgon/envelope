use chrono::TimeZone;

use super::*;
use crate::import::mailbox::Messages;

#[test]
fn the_from_line_has_the_sender_and_the_time_as_asctime_writes_it() {
    let at = Utc.with_ymd_and_hms(2026, 10, 5, 9, 3, 7).unwrap();
    assert_eq!(
        separator(Some("ada@example.com"), at),
        "From ada@example.com Mon Oct  5 09:03:07 2026\n"
    );
    // No sender, or one that would break the line apart.
    for sender in [None, Some(""), Some("ada lovelace@example.com")] {
        assert_eq!(
            separator(sender, at),
            "From MAILER-DAEMON Mon Oct  5 09:03:07 2026\n"
        );
    }
}

#[test]
fn quotes_lines_that_start_with_from_and_ends_lines_the_unix_way() {
    let raw = b"From: Ada <ada@example.com>\r\n\
Date: Mon, 05 Oct 2026 11:03:07 +0200\r\n\
Subject: Hi\r\n\
\r\n\
From the start.\r\n\
>From quoted once.\r\n\
>>From quoted twice.\r\n\
Fromage, not a From line.\r\n\
\r\n\
From after an empty line.\r\n\
The last line, without a line end";
    let entry = mbox_entry(raw, None);
    assert_eq!(
        String::from_utf8(entry).unwrap(),
        "From ada@example.com Mon Oct  5 09:03:07 2026\n\
From: Ada <ada@example.com>\n\
Date: Mon, 05 Oct 2026 11:03:07 +0200\n\
Subject: Hi\n\
\n\
>From the start.\n\
>>From quoted once.\n\
>>>From quoted twice.\n\
Fromage, not a From line.\n\
\n\
>From after an empty line.\n\
The last line, without a line end\n\
\n"
    );
    // When the server says it arrived, that is the time on the line.
    let arrived = Utc.with_ymd_and_hms(2026, 10, 6, 7, 0, 0).unwrap();
    assert!(
        mbox_entry(raw, Some(arrived))
            .starts_with(b"From ada@example.com Tue Oct  6 07:00:00 2026\n")
    );
}

#[tokio::test]
async fn import_reads_back_what_export_wrote() {
    let messages: [&[u8]; 3] = [
        b"From: Ada <ada@example.com>\r\nSubject: One\r\n\r\nFrom here on.\r\n\r\nFrom a new paragraph.\r\n",
        b"From: Grace <grace@example.com>\r\nSubject: Two\r\n\r\n>From the archive.\r\n>>From deeper in it.\r\n",
        b"Subject: Three\r\nContent-Type: text/plain; charset=iso-8859-1\r\n\r\nGr\xfc\xdfe aus K\xf6ln.\r\n",
    ];
    let path = std::env::temp_dir().join(format!(
        "envelope-export-{}.mbox",
        uuid::Uuid::new_v4().simple()
    ));
    let mut file = Vec::new();
    for raw in messages {
        file.extend(mbox_entry(raw, None));
    }
    std::fs::write(&path, &file).unwrap();
    let mut read = Messages::open(&path, &path).await.unwrap();
    let mut back = Vec::new();
    while let Some(m) = read.next().await.unwrap() {
        back.push(m);
    }
    let _ = std::fs::remove_file(&path);
    assert_eq!(back, messages.map(<[u8]>::to_vec));
}

#[test]
fn the_file_is_written_hidden_beside_where_it_goes() {
    assert_eq!(
        partial_path(Path::new("/home/ada/Inbox.mbox")).unwrap(),
        Path::new("/home/ada/.Inbox.mbox.part")
    );
    assert!(partial_path(Path::new("/")).is_err());
}
