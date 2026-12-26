//! The desktop: people have servers at home, some with certificates of their
//! own making.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use envelope_net::testing::{Trap, certificate, redirect, run_alone};
use envelope_net::{HttpOptions, Reach, http, http_with};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use wiremock::MockServer;

#[tokio::test]
async fn this_machine_is_within_reach() {
    assert_eq!(envelope_net::reach(), Reach::Anywhere);
    assert!(!envelope_net::reach_is_set());
    let server = MockServer::start().await;
    let port = server.address().port();
    let client = http().build().unwrap();
    for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]"] {
        let url = format!("http://{host}:{port}/");
        assert!(envelope_net::check(&url.parse().unwrap()).is_ok());
        let first = redirect(302, url.clone()).await;
        for url in [url, first] {
            let answer = client.get(&url).send().await.unwrap();
            assert_eq!(answer.status(), 404, "{url}");
        }
        envelope_net::connect(host.trim_matches(['[', ']']), port)
            .await
            .unwrap();
    }
}

#[test]
fn a_proxy_from_the_environment_is_used() {
    let trap = Trap::set();
    let proxy = format!("http://127.0.0.1:{}", trap.port());
    run_alone("with_a_proxy", &[("http_proxy", &proxy), ("NO_PROXY", "")]);
    let asked = std::panic::catch_unwind(|| trap.assert_untouched()).is_err();
    assert!(asked, "the proxy was not asked");
}

#[tokio::test]
#[ignore = "run by a_proxy_from_the_environment_is_used"]
async fn with_a_proxy() {
    // Nobody answers for the proxy; that it was asked is enough.
    let client = http().build().unwrap();
    let asking = client.get("http://example.com/").send();
    let answer = tokio::time::timeout(Duration::from_secs(1), asking).await;
    assert!(answer.is_err(), "{answer:?}");
}

/// A server with a certificate for `localhost`; says which protocol was
/// agreed on for each connection.
async fn secure_server(protocols: &[&[u8]]) -> (SocketAddr, String, mpsc::Receiver<Vec<u8>>) {
    let certificate = certificate("localhost");
    let mut config = (*certificate.config).clone();
    config.alpn_protocols = protocols.iter().map(|p| p.to_vec()).collect();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (agreed, protocol) = mpsc::channel(8);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(mut stream) = acceptor.accept(stream).await else {
                continue;
            };
            let alpn = stream.get_ref().1.alpn_protocol().unwrap_or_default();
            let _ = agreed.send(alpn.to_vec()).await;
            let _ = stream.read(&mut [0; 1024]).await;
            let _ = stream
                .write_all(b"HTTP/1.1 204 Fine\r\nConnection: close\r\n\r\n")
                .await;
            let _ = stream.shutdown().await;
        }
    });
    (addr, certificate.authority, protocol)
}

#[tokio::test]
async fn invalid_certificates_only_when_told() {
    let (addr, _, mut protocol) = secure_server(&[b"h2", b"http/1.1"]).await;
    let url = format!("https://localhost:{}/", addr.port());
    let error = http().build().unwrap().get(&url).send().await.unwrap_err();
    assert!(format!("{error:?}").contains("UnknownIssuer"), "{error:?}");
    let careless = HttpOptions {
        accept_invalid_certs: true,
        http1_only: true,
    };
    let client = http_with(careless).build().unwrap();
    assert_eq!(client.get(&url).send().await.unwrap().status(), 204);
    assert_eq!(protocol.recv().await.unwrap(), b"http/1.1");
    // Having been there once does not make it trusted.
    assert!(http().build().unwrap().get(&url).send().await.is_err());
    // Without the option HTTP/2 is asked for, which this server only claims.
    let careless = HttpOptions {
        accept_invalid_certs: true,
        ..HttpOptions::default()
    };
    let client = http_with(careless).build().unwrap();
    assert!(client.get(&url).send().await.is_err());
    assert_eq!(protocol.recv().await.unwrap(), b"h2");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_systems_certificates_count() {
    let (addr, authority, _protocol) = secure_server(&[b"http/1.1"]).await;
    let port = addr.port().to_string();
    let file = std::env::temp_dir().join(format!("envelope-net-{port}.pem"));
    std::fs::write(&file, authority).unwrap();
    let run = tokio::task::spawn_blocking({
        let file = file.clone();
        move || {
            let variables = [
                ("SSL_CERT_FILE", file.to_str().unwrap()),
                ("TEST_PORT", &port),
            ];
            run_alone("with_the_authority_installed", &variables);
        }
    });
    let run = run.await;
    std::fs::remove_file(&file).unwrap();
    run.unwrap();
}

#[tokio::test]
#[ignore = "run by the_systems_certificates_count"]
async fn with_the_authority_installed() {
    let port = std::env::var("TEST_PORT").unwrap();
    let client = http().build().unwrap();
    let fine = client
        .get(format!("https://localhost:{port}/"))
        .send()
        .await;
    assert_eq!(fine.unwrap().status(), 204);
    // The same server by another name than its certificate's.
    let error = client
        .get(format!("https://127.0.0.1:{port}/"))
        .send()
        .await
        .unwrap_err();
    assert!(
        format!("{error:?}").contains("NotValidForName"),
        "{error:?}"
    );
}
