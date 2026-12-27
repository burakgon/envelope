//! Sending over connections Envelope makes itself: plain, TLS from the start
//! and STARTTLS, and what is refused before anything secret is said.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use envelope_core::Error;
use envelope_core::model::{Security, ServerConfig};
use envelope_core::smtp::{self, SmtpAuth};
use envelope_net::testing::{certificate, run_alone};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// How the server behaves, beyond doing what it is asked to.
#[derive(Clone, Copy, Default, PartialEq)]
enum Quirk {
    #[default]
    None,
    NoStartTls,
    /// Says more in the clear, for the client to take for a private answer.
    Injects,
    Greets(&'static str),
    Rejects(&'static str),
    /// Closes the connection when the message is to come.
    Leaves,
    /// Says this to the message, all of which it has, and closes the
    /// connection.
    Ends(&'static str),
}

struct Server {
    config: ServerConfig,
    authority: String,
    /// What it was told, commands said in the clear after a `!`.
    heard: Arc<Mutex<Vec<String>>>,
}

impl Server {
    async fn start(security: Security, quirk: Quirk) -> Server {
        let certificate = certificate("localhost");
        let acceptor = TlsAcceptor::from(certificate.config);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        tokio::spawn({
            let heard = heard.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let (acceptor, heard) = (acceptor.clone(), heard.clone());
                    tokio::spawn(async move {
                        if security == Security::Tls {
                            if let Ok(stream) = acceptor.accept(stream).await {
                                serve(Box::new(stream), None, true, &heard, quirk).await;
                            }
                        } else {
                            serve(Box::new(stream), Some(acceptor), true, &heard, quirk).await;
                        }
                    });
                }
            }
        });
        Server {
            config: ServerConfig {
                host: "localhost".into(),
                port,
                security,
                username: String::new(),
            },
            authority: certificate.authority,
            heard,
        }
    }

    fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }

    /// Whether it learned the password or the token.
    fn knows(&self) -> bool {
        self.heard().iter().any(|line| line.contains("AUTH"))
    }
}

/// Speaks SMTP until the client leaves; `tls` is there while it could still
/// be switched on.
async fn serve(
    stream: Box<dyn Io>,
    mut tls: Option<TlsAcceptor>,
    greet: bool,
    heard: &Mutex<Vec<String>>,
    quirk: Quirk,
) {
    let mut io = BufReader::new(stream);
    if greet {
        let greeting = match quirk {
            Quirk::Greets(text) => text,
            _ => "220-mail.example.com\r\n220 ready\r\n",
        };
        io.write_all(greeting.as_bytes()).await.unwrap();
    }
    loop {
        let mut line = String::new();
        if io.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        let clear = if tls.is_some() { "!" } else { "" };
        heard.lock().unwrap().push(format!("{clear}{line}"));
        let verb = line.split([' ', ':']).next().unwrap().to_uppercase();
        let answer = match verb.as_str() {
            "EHLO" => {
                let more = if tls.is_some() && quirk != Quirk::NoStartTls {
                    "250-starttls\r\n"
                } else {
                    ""
                };
                format!("250-mail.example.com\r\n{more}250-AUTH PLAIN XOAUTH2\r\n250 8BITMIME\r\n")
            }
            "STARTTLS" => {
                let more = if quirk == Quirk::Injects {
                    "250 AUTH PLAIN\r\n"
                } else {
                    ""
                };
                let answer = format!("220 go ahead\r\n{more}");
                io.write_all(answer.as_bytes()).await.unwrap();
                let acceptor = tls.take().unwrap();
                let Ok(stream) = acceptor.accept(io.into_inner()).await else {
                    return;
                };
                return Box::pin(serve(Box::new(stream), None, false, heard, quirk)).await;
            }
            "AUTH" => {
                let secret = line.rsplit(' ').next().unwrap();
                let secret = STANDARD.decode(secret).unwrap();
                match secret.as_slice() {
                    b"\0alex\0password" | b"user=alex\x01auth=Bearer token\x01\x01" => {
                        "235 fine\r\n"
                    }
                    _ => "535 5.7.8 bad credentials\r\n",
                }
                .into()
            }
            "DATA" if quirk == Quirk::Leaves => return,
            "DATA" => {
                io.write_all(b"354 go on\r\n").await.unwrap();
                let mut message = Vec::new();
                while !message.ends_with(b"\r\n.\r\n") {
                    assert_ne!(io.read_until(b'\n', &mut message).await.unwrap(), 0);
                }
                let message = String::from_utf8(message).unwrap();
                heard.lock().unwrap().push(message);
                if let Quirk::Ends(text) = quirk {
                    let _ = io.write_all(text.as_bytes()).await;
                    let _ = io.shutdown().await;
                    return;
                }
                "250 queued\r\n".into()
            }
            "RCPT" => match quirk {
                Quirk::Rejects(text) => text.into(),
                _ => "250 fine\r\n".into(),
            },
            "QUIT" => {
                let _ = io.write_all(b"221 bye\r\n").await;
                return;
            }
            _ => "250 fine\r\n".to_string(),
        };
        if io.write_all(answer.as_bytes()).await.is_err() {
            return;
        }
    }
}

fn password() -> SmtpAuth {
    SmtpAuth::Password {
        user: "alex".into(),
        password: "password".into(),
    }
}

async fn send(server: &Server, auth: &SmtpAuth) -> Result<(), Error> {
    let to = ["sam@example.com".into(), "kim@example.com".into()];
    let mime = b"Subject: Hi\r\n\r\n.hidden\r\nCaf\xc3\xa9\r\n";
    let sending = smtp::send(&server.config, auth, true, "alex@example.com", &to, mime);
    tokio::time::timeout(Duration::from_secs(20), sending)
        .await
        .expect("an end to it")
}

#[tokio::test]
async fn sends_in_every_mode() {
    let token = || SmtpAuth::XOAuth2 {
        user: "alex".into(),
        token: "token".into(),
    };
    for security in [Security::Tls, Security::StartTls, Security::None] {
        for auth in [password(), token()] {
            let server = Server::start(security, Quirk::None).await;
            smtp::test(&server.config, &auth, true).await.unwrap();
            assert!(server.knows());
            send(&server, &auth).await.unwrap();
            let heard = server.heard();
            let said = |what: &str| {
                heard
                    .iter()
                    .any(|line| line.trim_start_matches('!') == what)
            };
            assert!(
                said("MAIL FROM:<alex@example.com> BODY=8BITMIME"),
                "{heard:?}"
            );
            assert!(said("RCPT TO:<sam@example.com>"), "{heard:?}");
            assert!(said("RCPT TO:<kim@example.com>"), "{heard:?}");
            // A dot at the start of a line is doubled on the way (RFC 5321).
            assert!(
                said("Subject: Hi\r\n\r\n..hidden\r\nCafé\r\n.\r\n"),
                "{heard:?}"
            );
            // In the clear only what has to be.
            let clear: Vec<_> = heard.iter().filter(|line| line.starts_with('!')).collect();
            match security {
                Security::Tls => assert!(clear.is_empty(), "{clear:?}"),
                Security::StartTls => assert!(
                    clear
                        .iter()
                        .all(|line| line.starts_with("!EHLO") || *line == "!STARTTLS"),
                    "{clear:?}"
                ),
                // All but the message itself, which the server notes as it is.
                Security::None => assert_eq!(clear.len(), heard.len() - 1),
            }
        }
    }
}

#[tokio::test]
async fn nothing_secret_is_said_without_tls() {
    for (quirk, why) in [
        (Quirk::NoStartTls, "STARTTLS is not supported"),
        (Quirk::Injects, "unexpected data before TLS"),
        (Quirk::Greets("554 no service here\r\n"), "554"),
    ] {
        let server = Server::start(Security::StartTls, quirk).await;
        let error = send(&server, &password()).await.unwrap_err();
        assert!(
            matches!(&error, Error::Smtp(text) if text.contains(why)),
            "{error:?}"
        );
        assert!(!server.knows(), "{:?}", server.heard());
    }
    // A certificate nobody vouches for.
    for security in [Security::Tls, Security::StartTls] {
        let server = Server::start(security, Quirk::None).await;
        let error = smtp::test(&server.config, &password(), false).await;
        let error = error.unwrap_err();
        assert!(
            matches!(&error, Error::Network(text) if text.contains("UnknownIssuer")),
            "{error:?}"
        );
        assert!(!server.knows(), "{:?}", server.heard());
    }
}

#[tokio::test]
async fn failures_say_whether_to_try_again() {
    let server = Server::start(Security::StartTls, Quirk::None).await;
    let wrong = SmtpAuth::Password {
        user: "alex".into(),
        password: "wrong".into(),
    };
    let error = send(&server, &wrong).await.unwrap_err();
    assert!(error.is_auth(), "{error:?}");

    for security in [Security::Tls, Security::StartTls, Security::None] {
        for (quirk, again) in [
            (Quirk::Greets("421 too busy\r\n"), true),
            (Quirk::Rejects("450 greylisted\r\n"), true),
            (Quirk::Rejects("550 nobody of that name\r\n"), false),
        ] {
            let server = Server::start(security, quirk).await;
            let error = send(&server, &password()).await.unwrap_err();
            assert_eq!(matches!(error, Error::Network(_)), again, "{error:?}");
        }
    }
    // Nobody there.
    let mut server = server;
    server.config.port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let error = send(&server, &password()).await.unwrap_err();
    assert!(
        matches!(&error, Error::Network(text) if text.contains("refused")),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_lost_answer_is_neither_a_refusal_nor_a_reason_to_send_again() {
    for security in [Security::Tls, Security::StartTls, Security::None] {
        // The server has the message, and may have passed it on.
        for text in ["", "25", "250-taken\r\n", "what?\r\n"] {
            let server = Server::start(security, Quirk::Ends(text)).await;
            let error = send(&server, &password()).await.unwrap_err();
            assert!(matches!(error, Error::MaybeSent(_)), "{text:?}: {error:?}");
            assert!(!error.is_transient() && !error.is_auth());
        }
        // It says no.
        for (text, again) in [
            ("451 4.3.0 later\r\n", true),
            ("554 5.7.1 not this one\r\n", false),
        ] {
            let server = Server::start(security, Quirk::Ends(text)).await;
            let error = send(&server, &password()).await.unwrap_err();
            assert_eq!(matches!(error, Error::Network(_)), again, "{error:?}");
            assert_eq!(matches!(error, Error::Smtp(_)), !again, "{error:?}");
        }
        // It was gone before it had anything.
        let server = Server::start(security, Quirk::Leaves).await;
        let error = send(&server, &password()).await.unwrap_err();
        assert!(matches!(error, Error::Network(_)), "{error:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_name_on_the_certificate_counts() {
    let server = Server::start(Security::Tls, Quirk::None).await;
    let port = server.config.port.to_string();
    let file = std::env::temp_dir().join(format!("envelope-smtp-{port}.pem"));
    std::fs::write(&file, &server.authority).unwrap();
    let path = file.to_str().unwrap().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let variables = [("SSL_CERT_FILE", path.as_str()), ("TEST_PORT", &port)];
        run_alone("with_the_authority_installed", &variables);
    });
    let run = run.await;
    std::fs::remove_file(&file).unwrap();
    run.unwrap();
}

#[tokio::test]
#[ignore = "run by the_name_on_the_certificate_counts"]
async fn with_the_authority_installed() {
    let mut config = ServerConfig {
        host: "localhost".into(),
        port: std::env::var("TEST_PORT").unwrap().parse().unwrap(),
        security: Security::Tls,
        username: String::new(),
    };
    smtp::test(&config, &password(), false).await.unwrap();
    // The same server by another name than its certificate's.
    config.host = "127.0.0.1".into();
    let error = smtp::test(&config, &password(), false).await.unwrap_err();
    assert!(
        matches!(&error, Error::Network(text) if text.contains("not valid for name")),
        "{error:?}"
    );
}
