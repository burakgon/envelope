//! A server's process reaches the public internet and nothing else.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use envelope_net::testing::{Trap, certificate, exempt, redirect, run_alone, stopped_by_guard};
use envelope_net::{BodyError, HttpOptions, Reach, http, http_with, read_limited, set_reach};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_rustls::TlsAcceptor;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn this_machine_is_out_of_bounds() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    let port = trap.port();
    let mut urls = trap.origins("http");
    urls.extend(trap.origins("https"));
    // Other ways to write 127.0.0.1, and names that hide it.
    for host in [
        "2130706433",
        "0x7f.1",
        "127.1",
        "0177.0.0.1",
        "127.0.0.1.",
        "%31%32%37.0.0.1",
        "example.com@127.0.0.1",
        "localhost.",
        "mail.localhost",
        "LOCALHOST",
        "[::]",
        "[64:ff9b::7f00:1]",
        "[2002:7f00:1::]",
    ] {
        urls.push(format!("http://{host}:{port}"));
    }
    let careless = HttpOptions {
        accept_invalid_certs: true,
        http1_only: true,
    };
    for options in [HttpOptions::default(), careless] {
        let client = http_with(options).build().unwrap();
        for url in &urls {
            let error = client.get(url).send().await.unwrap_err();
            assert!(stopped_by_guard(&error), "{url}: {error:?}");
        }
    }
    trap.assert_untouched();
}

#[tokio::test]
async fn redirects_pass_the_guard_again() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    let client = http().build().unwrap();
    for origin in [trap.origins("http"), trap.origins("https")].concat() {
        let first = redirect(302, format!("{origin}/latest/meta-data/")).await;
        // And from one that is itself redirected to.
        let second = redirect(307, first.clone()).await;
        for start in [&first, &second] {
            let error = client.get(start).send().await.unwrap_err();
            assert!(stopped_by_guard(&error), "{origin}: {error:?}");
        }
    }
    for elsewhere in [
        "file:///etc/passwd",
        "ftp://example.com/",
        "gopher://127.0.0.1/",
    ] {
        let first = redirect(302, elsewhere.into()).await;
        let answer = client.get(&first).send().await;
        // reqwest does not follow these: it fails, or hands out the redirect.
        assert!(
            answer.as_ref().map_or(true, |a| a.status() == 302),
            "{elsewhere}: {answer:?}"
        );
    }
    trap.assert_untouched();
}

/// The metadata service and private networks, which a test cannot listen on.
#[tokio::test]
async fn private_networks_are_out_of_bounds() {
    set_reach(Reach::Public);
    let client = http().build().unwrap();
    for host in [
        "169.254.169.254",
        "[fd00:ec2::254]",
        "[::ffff:169.254.169.254]",
        "10.0.0.1",
        "172.17.0.1",
        "192.168.1.1",
        "100.64.0.1",
        "[fe80::1]",
        "[fc00::1]",
    ] {
        let url = format!("http://{host}/");
        assert!(envelope_net::check(&url.parse().unwrap()).is_err(), "{url}");
        let error = client.get(&url).send().await.unwrap_err();
        assert!(stopped_by_guard(&error), "{url}: {error:?}");
        let host = host.trim_matches(['[', ']']);
        let error = envelope_net::connect(host, 80).await.unwrap_err();
        assert!(stopped_by_guard(&error), "{host}: {error:?}");
    }
    for (url, fine) in [
        ("https://example.com/", true),
        ("http://[2606:4700::1111]/", true),
        ("file:///etc/passwd", false),
        ("ftp://example.com/", false),
    ] {
        assert_eq!(
            envelope_net::check(&url.parse().unwrap()).is_ok(),
            fine,
            "{url}"
        );
    }
}

#[tokio::test]
async fn plain_connections_pass_the_guard() {
    set_reach(Reach::Public);
    let trap = Trap::set();
    for host in [
        "127.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "0.0.0.0",
        "::",
        "localhost",
        "localhost.",
        "mail.localhost",
    ] {
        let error = envelope_net::connect(host, trap.port()).await.unwrap_err();
        assert!(stopped_by_guard(&error), "{host}: {error:?}");
        assert!(envelope_net::resolve(host, 1).await.is_err(), "{host}");
    }
    for nothing in ["", ".", "..", "a..b"] {
        let answer = envelope_net::connect(nothing, trap.port()).await;
        assert!(answer.is_err(), "{nothing:?}");
    }
    trap.assert_untouched();
}

/// What a caller sets on the builder comes after the guard was put in.
#[tokio::test]
#[allow(clippy::disallowed_methods)]
async fn nothing_set_later_gets_a_request_out() {
    struct Loopback;
    impl reqwest::dns::Resolve for Loopback {
        fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
            let here = SocketAddr::from(([127, 0, 0, 1], 0));
            Box::pin(async move { Ok(Box::new(std::iter::once(here)) as reqwest::dns::Addrs) })
        }
    }

    set_reach(Reach::Public);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let here = listener.local_addr().unwrap();
    let proxy = reqwest::Proxy::all(format!("http://{here}")).unwrap();
    let url = format!("http://example.com:{}/", here.port());
    for builder in [
        http().resolve("example.com", here),
        http().dns_resolver(Loopback),
        http().proxy(proxy),
    ] {
        let client = builder.build().unwrap();
        let error = client.post(&url).body("secret").send().await.unwrap_err();
        assert!(stopped_by_guard(&error), "{error:?}");
        // These do connect, but say nothing.
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut heard = Vec::new();
        stream.read_to_end(&mut heard).unwrap();
        assert!(heard.is_empty(), "{heard:?}");
    }
}

#[test]
fn a_client_made_earlier_is_held_too() {
    run_alone("earlier_client", &[]);
}

#[tokio::test]
#[ignore = "run by a_client_made_earlier_is_held_too"]
async fn earlier_client() {
    let trap = Trap::set();
    let client = http().build().unwrap();
    // Having said this is something else than having said nothing.
    set_reach(Reach::Anywhere);
    assert_eq!(envelope_net::reach(), Reach::Anywhere);
    assert!(envelope_net::reach_is_set());
    set_reach(Reach::Public);
    // There is no way back.
    set_reach(Reach::Anywhere);
    assert_eq!(envelope_net::reach(), Reach::Public);
    for url in trap.origins("http") {
        let error = client.get(&url).send().await.unwrap_err();
        assert!(stopped_by_guard(&error), "{url}: {error:?}");
    }
    trap.assert_untouched();
}

#[test]
fn a_proxy_from_the_environment_is_not_used() {
    let trap = Trap::set();
    let proxy = format!("http://127.0.0.1:{}", trap.port());
    run_alone(
        "with_a_proxy_in_the_environment",
        &[
            ("http_proxy", &proxy),
            ("HTTPS_PROXY", &proxy),
            ("ALL_PROXY", &proxy),
            ("NO_PROXY", ""),
            ("no_proxy", ""),
        ],
    );
    trap.assert_untouched();
}

#[tokio::test]
#[ignore = "run by a_proxy_from_the_environment_is_not_used"]
async fn with_a_proxy_in_the_environment() {
    set_reach(Reach::Public);
    let server = MockServer::start().await;
    exempt(*server.address());
    let answer = http().build().unwrap().get(server.uri()).send().await;
    assert_eq!(answer.unwrap().status(), 404);
}

#[tokio::test]
async fn large_answers_are_refused() {
    set_reach(Reach::Public);
    let server = MockServer::start().await;
    exempt(*server.address());
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(&vec![0; 4 << 20]).unwrap();
    let packed = packed.finish().unwrap();
    assert!(packed.len() < 8 << 10);
    let answer = || ResponseTemplate::new(200);
    for (at, answer) in [
        ("/fits", answer().set_body_bytes([7; 1000])),
        ("/large", answer().set_body_bytes([7; 1001])),
        (
            "/packed",
            answer()
                .insert_header("Content-Encoding", "gzip")
                .set_body_bytes(packed),
        ),
        (
            "/text",
            answer().set_body_raw(*b"caf\xe9", "text/plain; charset=latin1"),
        ),
    ] {
        Mock::given(path(at))
            .respond_with(answer)
            .mount(&server)
            .await;
    }
    let client = http().build().unwrap();
    let get = async |at: &str| {
        let url = format!("{}{at}", server.uri());
        client.get(url).send().await.unwrap()
    };
    let fits = read_limited(get("/fits").await, 1000).await.unwrap();
    assert_eq!(fits.len(), 1000);
    for at in ["/large", "/packed"] {
        let error = read_limited(get(at).await, 1000).await.unwrap_err();
        assert!(matches!(error, BodyError::TooLarge(1000)), "{at}: {error}");
    }
    let whole = read_limited(get("/packed").await, 4 << 20).await.unwrap();
    assert_eq!(whole.len(), 4 << 20);
    let text = envelope_net::read_text(get("/text").await, 9).await;
    assert_eq!(&*text.unwrap(), "café");
}

#[tokio::test]
async fn endless_answers_are_left() {
    set_reach(Reach::Public);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let here = listener.local_addr().unwrap();
    exempt(here);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
            let mut chunk = b"1000\r\n".to_vec();
            chunk.extend([b'x'; 0x1000]);
            chunk.extend(b"\r\n");
            while stream.write_all(&chunk).is_ok() {}
        }
    });
    let client = http().build().unwrap();
    let begun = Instant::now();
    let answer = client.get(format!("http://{here}/")).send().await.unwrap();
    let error = read_limited(answer, 1 << 20).await.unwrap_err();
    assert!(matches!(error, BodyError::TooLarge(_)), "{error}");
    let answer = client.get(format!("http://{here}/")).send().await.unwrap();
    envelope_net::drain(answer).await;
    assert!(begun.elapsed() < Duration::from_secs(4));
}

/// What a server does all day: the guard has to see through TLS where a
/// connection went, and to let those pass that went to the right place.
#[tokio::test]
async fn allowed_servers_are_reached_over_tls() {
    set_reach(Reach::Public);
    for (protocol, start) in [("http/1.1", "GET / HTTP/1.1"), ("h2", "PRI * HTTP/2.0")] {
        let mut config = (*certificate("example.com").config).clone();
        config.alpn_protocols = vec![protocol.into()];
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        exempt(addr);
        let serving = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let acceptor = TlsAcceptor::from(Arc::new(config));
            let mut stream = acceptor.accept(stream).await.unwrap();
            let mut asked = [0; 1024];
            let length = stream.read(&mut asked).await.unwrap();
            let answer = b"HTTP/1.1 204 Fine\r\nConnection: close\r\n\r\n";
            stream.write_all(answer).await.unwrap();
            let _ = stream.shutdown().await;
            String::from_utf8_lossy(&asked[..length]).into_owned()
        });
        let options = HttpOptions {
            accept_invalid_certs: true,
            ..HttpOptions::default()
        };
        let client = http_with(options).build().unwrap();
        let answer = client.get(format!("https://{addr}/")).send().await;
        let asked = serving.await.unwrap();
        assert!(asked.starts_with(start), "{protocol}: {asked:?} {answer:?}");
        // This server only claims to speak HTTP/2.
        assert_eq!(answer.is_ok(), protocol == "http/1.1", "{answer:?}");
    }
}
