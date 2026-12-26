//! Streaming notifications against a mock server.

mod common;

use common::{bodies, fixture, on, setup, soap_ok};
use envelope_ews::{
    Auth, DistinguishedFolder, EwsClient, NotificationEventType, StreamingEvents, StreamingMessage,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::ResponseTemplate;

#[tokio::test]
async fn subscribes_and_reads_a_notification_stream() {
    let (server, client) = setup().await;
    on(&server, "<m:Subscribe>", soap_ok("subscribe.xml")).await;
    on(
        &server,
        "<m:GetStreamingEvents>",
        ResponseTemplate::new(200)
            .insert_header("content-type", "text/xml; charset=utf-8")
            .set_body_string(fixture("streaming_events.xml")),
    )
    .await;
    on(
        &server,
        "<m:Unsubscribe>",
        soap_ok("delete_item.xml")
            .set_body_string(fixture("delete_item.xml").replace("DeleteItem", "Unsubscribe")),
    )
    .await;

    let subscription = client
        .subscribe_streaming(
            &[
                DistinguishedFolder::Inbox.into(),
                DistinguishedFolder::Calendar.into(),
            ],
            &[
                NotificationEventType::NewMail,
                NotificationEventType::Modified,
            ],
        )
        .await
        .unwrap();
    assert!(subscription.starts_with("JgBk"));

    let mut stream = client
        .get_streaming_events(std::slice::from_ref(&subscription), 30)
        .await
        .unwrap();
    assert_eq!(
        stream.next().await.unwrap().unwrap(),
        StreamingMessage::KeepAlive
    );
    let StreamingMessage::Notifications(batch) = stream.next().await.unwrap().unwrap() else {
        panic!("expected notifications");
    };
    assert_eq!(batch[0].subscription_id, "sub-1");
    assert_eq!(batch[0].events.len(), 2);
    assert_eq!(
        batch[0].events[0].event_type,
        NotificationEventType::NewMail
    );
    assert_eq!(batch[0].events[1].unread_count, Some(6));
    let folders: Vec<&str> = batch[0].events[0]
        .affected_folders()
        .iter()
        .map(|f| f.id.as_str())
        .collect();
    assert_eq!(folders, ["inbox-id"]);
    assert_eq!(
        stream.next().await.unwrap().unwrap(),
        StreamingMessage::Closed
    );
    assert!(stream.next().await.is_none());
    drop(stream);

    client.unsubscribe(&subscription).await.unwrap();

    let bodies = bodies(&server).await;
    assert!(bodies[0].contains(
        "<t:EventType>NewMailEvent</t:EventType><t:EventType>ModifiedEvent</t:EventType>"
    ));
    assert!(bodies[1].contains("<m:ConnectionTimeout>30</m:ConnectionTimeout>"));
    assert!(bodies[2].contains(&format!(
        "<m:SubscriptionId>{subscription}</m:SubscriptionId>"
    )));
}

#[tokio::test]
async fn streaming_needs_exchange_2010_sp1() {
    let (_server, client) = setup().await;
    client.set_version(envelope_ews::ExchangeVersion::Exchange2010);
    assert!(
        client
            .subscribe_streaming(
                &[DistinguishedFolder::Inbox.into()],
                NotificationEventType::ALL
            )
            .await
            .is_err()
    );
    assert!(client.get_streaming_events(&[], 5).await.is_err());
}

/// The stream of a server that sends `answer` in pieces of a few bytes.
async fn in_pieces(answer: String) -> StreamingEvents {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/EWS/Exchange.asmx",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 64 * 1024];
        let mut read = 0;
        while !String::from_utf8_lossy(&request[..read]).contains("Envelope>") {
            read += stream.read(&mut request[read..]).await.unwrap();
        }
        let head =
            "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nTransfer-Encoding: chunked\r\n\r\n";
        let mut out = head.as_bytes().to_vec();
        for piece in answer.as_bytes().chunks(16) {
            out.extend(format!("{:x}\r\n", piece.len()).as_bytes());
            out.extend(piece);
            out.extend(b"\r\n");
        }
        out.extend(b"0\r\n\r\n");
        stream.write_all(&out).await.unwrap();
    });
    let client = EwsClient::builder(url, Auth::basic("jane", "secret"))
        .build()
        .unwrap();
    client
        .get_streaming_events(&["a".to_owned()], 1)
        .await
        .unwrap()
}

/// Each piece of a notification was searched for its end together with all
/// before it: hours of work on a thread that other mailboxes wait for.
#[tokio::test]
async fn a_notification_may_come_in_many_pieces() {
    let events = fixture("streaming_events.xml");
    let (before, after) = events.split_once("<Envelope").unwrap();
    let padding = " ".repeat(1_600_000);
    let mut stream = in_pieces(format!("{before}<Envelope{padding}{after}")).await;
    let begun = std::time::Instant::now();
    let mut messages = 0;
    while let Some(message) = stream.next().await {
        message.unwrap();
        messages += 1;
    }
    assert_eq!(messages, 3);
    assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
}

#[tokio::test]
async fn a_stream_may_end_in_the_middle() {
    let events = fixture("streaming_events.xml");
    for end in [events.len() - 1, events.len() - 40, 20, 5] {
        let mut stream = in_pieces(events[..end].to_owned()).await;
        let mut broken = 0;
        while let Some(message) = stream.next().await {
            broken += usize::from(message.is_err());
        }
        assert_eq!(broken, 1, "{end}");
        assert!(stream.next().await.is_none());
    }
}
