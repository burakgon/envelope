//! SMTP submission.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use lettre::address::Envelope;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, AsyncTokioStream};
use lettre::transport::smtp::extension::ClientId;
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::error::{Error, Result};
use crate::model::{Security, ServerConfig};

/// How long each step of getting ready to send may take.
const STEP: Duration = Duration::from_secs(60);
/// How long a server may take over a message, beside the time the message
/// itself needs. It has ten minutes to answer to the end of one (RFC 5321,
/// 4.5.3.2.6); giving up sooner could mean sending it twice.
const ANSWER: Duration = Duration::from_secs(20 * 60);
/// How long a server may take to say goodbye once it has taken a message:
/// what comes next is to write down that it is sent.
const GOODBYE: Duration = Duration::from_secs(2);
/// The slowest upload waited for, in bytes per second.
const SLOWEST: usize = 4 * 1024;
/// The longest reply taken before TLS, in bytes.
const MAX_REPLY: u64 = 64 * 1024;

/// SMTP credentials.
pub enum SmtpAuth {
    Password { user: String, password: String },
    XOAuth2 { user: String, token: String },
}

/// Connects and signs in. The connection and TLS are Envelope's own, not
/// lettre's: they stay where this process may connect to, and share the
/// certificates. The server is verified by its name, whatever its address.
/// The second is set once the end of a message goes out: from then on the
/// server may have taken it.
async fn connect(
    server: &ServerConfig,
    auth: &SmtpAuth,
    accept_invalid_certs: bool,
) -> Result<(AsyncSmtpConnection, Arc<AtomicBool>)> {
    let ended = Arc::new(AtomicBool::new(false));
    let host = server.host.as_str();
    let network = |e: io::Error| Error::Network(format!("Connection error: {e}"));
    let timed_out = |_| Error::Network(format!("Connection error: {host} timed out"));
    let hello = ClientId::default();
    let opening = async {
        let tcp = envelope_net::connect(host, server.port)
            .await
            .map_err(network)?;
        let peer = tcp.peer_addr().map_err(network)?;
        let (io, greeting): (Box<dyn Io>, Vec<u8>) = match server.security {
            Security::Tls => {
                let tls = encrypt(host, tcp, accept_invalid_certs).await;
                (Box::new(tls.map_err(network)?), Vec::new())
            }
            Security::StartTls => {
                let (tls, greeting) = start_tls(host, tcp, &hello, accept_invalid_certs).await?;
                (Box::new(tls), greeting)
            }
            Security::None => (Box::new(tcp), Vec::new()),
        };
        let wire = Wire {
            heard: io::Cursor::new(greeting),
            io,
            peer,
            ended: ended.clone(),
        };
        AsyncSmtpConnection::connect_with_transport(Box::new(wire), &hello)
            .await
            .map_err(map_err)
    };
    let mut connection = timeout(STEP, opening).await.map_err(timed_out)??;
    let (credentials, mechanisms) = match auth {
        SmtpAuth::Password { user, password } => (
            Credentials::new(user.clone(), password.clone()),
            &[Mechanism::Plain, Mechanism::Login][..],
        ),
        SmtpAuth::XOAuth2 { user, token } => (
            Credentials::new(user.clone(), token.clone()),
            &[Mechanism::Xoauth2][..],
        ),
    };
    timeout(STEP, connection.auth(mechanisms, &credentials))
        .await
        .map_err(timed_out)?
        .map_err(map_err)?;
    Ok((connection, ended))
}

async fn encrypt(
    host: &str,
    tcp: TcpStream,
    accept_invalid_certs: bool,
) -> io::Result<TlsStream<TcpStream>> {
    let name =
        rustls_pki_types::ServerName::try_from(host.to_string()).map_err(io::Error::other)?;
    TlsConnector::from(envelope_net::tls_for(accept_invalid_certs))
        .connect(name, tcp)
        .await
}

/// Switches a new connection to TLS (RFC 3207). Without it nothing is sent:
/// it would be readable on the way. Also returns the server's greeting, which
/// comes only once.
async fn start_tls(
    host: &str,
    tcp: TcpStream,
    hello: &ClientId,
    accept_invalid_certs: bool,
) -> Result<(TlsStream<TcpStream>, Vec<u8>)> {
    let network = |e: io::Error| Error::Network(format!("Connection error: {e}"));
    let mut io = BufReader::new(tcp);
    let greeting = reply(&mut io, b"220").await?;
    io.write_all(format!("EHLO {hello}\r\n").as_bytes())
        .await
        .map_err(network)?;
    let offers = reply(&mut io, b"250").await?;
    let offered = offers.split(|b| *b == b'\n').any(|line| {
        line.get(4..)
            .is_some_and(|word| word.trim_ascii().eq_ignore_ascii_case(b"STARTTLS"))
    });
    if !offered {
        return Err(Error::Smtp(
            "STARTTLS is not supported on this server".into(),
        ));
    }
    io.write_all(b"STARTTLS\r\n").await.map_err(network)?;
    reply(&mut io, b"220").await?;
    // Whatever came along in the clear must not pass for something said in
    // private.
    if !io.buffer().is_empty() {
        return Err(Error::Smtp("unexpected data before TLS".into()));
    }
    let tls = encrypt(host, io.into_inner(), accept_invalid_certs)
        .await
        .map_err(network)?;
    Ok((tls, greeting))
}

/// Reads one reply, all its lines, which must have the code `expected`.
async fn reply(io: &mut BufReader<TcpStream>, expected: &[u8; 3]) -> Result<Vec<u8>> {
    let mut io = io.take(MAX_REPLY);
    let mut reply = Vec::new();
    loop {
        let start = reply.len();
        io.read_until(b'\n', &mut reply)
            .await
            .map_err(|e| Error::Network(format!("Connection error: {e}")))?;
        let line = &reply[start..];
        if !line.ends_with(b"\n") {
            return Err(Error::Network(
                "Connection error: the server stopped in the middle of a reply".into(),
            ));
        }
        if line.get(3) == Some(&b'-') {
            continue;
        }
        if !line.starts_with(expected) {
            let text = String::from_utf8_lossy(&reply).trim().to_owned();
            return Err(match line[0] {
                b'4' => Error::Network(text),
                _ => Error::Smtp(text),
            });
        }
        return Ok(reply);
    }
}

trait Io: AsyncRead + AsyncWrite + Send + Sync + Unpin + std::fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Send + Sync + Unpin + std::fmt::Debug> Io for T {}

/// A connection for lettre to speak SMTP on, plain or encrypted.
#[derive(Debug)]
struct Wire {
    /// What was already read off it (the greeting) and lettre has to hear.
    heard: io::Cursor<Vec<u8>>,
    io: Box<dyn Io>,
    peer: SocketAddr,
    /// Set as the end of a message goes by.
    ended: Arc<AtomicBool>,
}

impl AsyncRead for Wire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.heard.position() < self.heard.get_ref().len() as u64 {
            return Pin::new(&mut self.heard).poll_read(cx, buf);
        }
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for Wire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        // A line with nothing but a dot. In the text of a message it has two.
        if buf == b".\r\n" || buf.ends_with(b"\r\n.\r\n") {
            self.ended.store(true, Ordering::Relaxed);
        }
        Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

impl AsyncTokioStream for Wire {
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.peer)
    }
}

fn map_err(e: lettre::transport::smtp::Error) -> Error {
    let text = e.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("authentication") || lower.contains("535") || lower.contains("534") {
        Error::Auth(format!("The SMTP server rejected the login: {text}"))
    } else if e.is_transient()
        || lower.contains("connection")
        || lower.contains("timed out")
        || lower.contains("network")
        // The server closed the connection instead of answering.
        || lower.contains("incomplete response")
    {
        Error::Network(text)
    } else {
        Error::Smtp(text)
    }
}

/// Sends a rendered message. [`Error::MaybeSent`] when the server had all of
/// it, but did not say whether it took it; with any other error it did not.
pub async fn send(
    server: &ServerConfig,
    auth: &SmtpAuth,
    accept_invalid_certs: bool,
    from: &str,
    recipients: &[String],
    mime: &[u8],
) -> Result<()> {
    let from = from
        .parse()
        .map_err(|_| Error::Invalid(format!("invalid sender address {from}")))?;
    let mut to = Vec::with_capacity(recipients.len());
    for r in recipients {
        to.push(
            r.parse()
                .map_err(|_| Error::Invalid(format!("invalid recipient address {r}")))?,
        );
    }
    let envelope = Envelope::new(Some(from), to).map_err(|e| Error::Invalid(e.to_string()))?;
    let (mut connection, ended) = connect(server, auth, accept_invalid_certs).await?;
    let limit = ANSWER + Duration::from_secs((mime.len() / SLOWEST) as u64);
    let failed = match timeout(limit, connection.send(&envelope, mime)).await {
        Ok(Ok(_)) => {
            // It is sent; a server that does not say goodbye changes nothing.
            let _ = timeout(GOODBYE, connection.abort()).await;
            return Ok(());
        }
        // It answered: a refusal, whatever that came after.
        Ok(Err(e)) if e.status().is_some() => return Err(map_err(e)),
        Ok(Err(e)) => map_err(e),
        Err(_) => Error::Network(format!("Connection error: {} timed out", server.host)),
    };
    Err(if ended.load(Ordering::Relaxed) {
        Error::MaybeSent(failed.to_string())
    } else {
        failed
    })
}

/// Connects and authenticates without sending anything.
pub async fn test(
    server: &ServerConfig,
    auth: &SmtpAuth,
    accept_invalid_certs: bool,
) -> Result<()> {
    let (mut connection, _) = connect(server, auth, accept_invalid_certs).await?;
    let answers = timeout(STEP, connection.test_connected()).await == Ok(true);
    let _ = timeout(STEP, connection.abort()).await;
    if answers {
        Ok(())
    } else {
        Err(Error::Network(format!(
            "could not connect to {}",
            server.host
        )))
    }
}
