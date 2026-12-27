//! For tests of what a server's process may reach. A process has one reach,
//! so such tests are in a file of their own.

use std::error::Error;
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

pub(crate) static ANSWERS_LIMITED: AtomicBool = AtomicBool::new(false);

/// Limits what answers hold as on a server, in a process that may go anywhere.
pub fn limit_answers() {
    ANSWERS_LIMITED.store(true, Ordering::SeqCst);
}

/// Lets one address past the guard, for a test server that plays one on the
/// internet.
pub fn exempt(addr: SocketAddr) {
    crate::EXEMPT.lock().push(addr);
}

/// Listens on this machine, where nobody should ever connect.
#[derive(Debug)]
pub struct Trap {
    port: u16,
    listeners: Vec<TcpListener>,
}

impl Trap {
    /// Ways to write this machine in a URL. The last one is a name, which
    /// resolves to it without a network (RFC 6761).
    pub const HOSTS: [&str; 5] = [
        "127.0.0.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "0.0.0.0",
        "localhost",
    ];

    pub fn set() -> Trap {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = v4.local_addr().expect("its number").port();
        let mut listeners = vec![v4];
        // Not every machine that runs tests has IPv6.
        listeners.extend(TcpListener::bind((Ipv6Addr::LOCALHOST, port)));
        for listener in &listeners {
            listener.set_nonblocking(true).expect("a plain socket");
        }
        Trap { port, listeners }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `scheme://host:port` for each of [`Trap::HOSTS`].
    pub fn origins(&self, scheme: &str) -> Vec<String> {
        Self::HOSTS
            .iter()
            .map(|host| format!("{scheme}://{host}:{}", self.port))
            .collect()
    }

    /// Panics if anybody connected. Nothing can be missed: the system keeps
    /// a connection waiting from the moment the other side has it.
    #[track_caller]
    pub fn assert_untouched(&self) {
        for listener in &self.listeners {
            match listener.accept() {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                other => panic!("somebody connected: {other:?}"),
            }
        }
    }
}

/// Starts a server that answers every request with a redirect to `location`,
/// and that the guard lets through. Returns its origin.
pub async fn redirect(status: u16, location: String) -> String {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port");
    let addr = listener.local_addr().expect("its number");
    exempt(addr);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut io = BufReader::new(stream);
            // A client that hangs up in the middle is its own business.
            let _ = answer(&mut io, status, &location).await;
        }
    });
    format!("http://{addr}")
}

async fn answer(
    io: &mut BufReader<tokio::net::TcpStream>,
    status: u16,
    location: &str,
) -> io::Result<()> {
    let mut body = 0;
    loop {
        let mut line = String::new();
        io.read_line(&mut line).await?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            body = value.trim().parse().unwrap_or(0);
        }
    }
    io.read_exact(&mut vec![0; body]).await?;
    let head = format!(
        "HTTP/1.1 {status} Elsewhere\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    io.write_all(head.as_bytes()).await?;
    io.shutdown().await
}

/// Whether the guard is what stopped a connection.
pub fn stopped_by_guard(error: &(dyn Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        if error.to_string().contains(crate::NOT_PUBLIC) {
            return true;
        }
        next = error.source();
    }
    false
}

/// Runs one test of the calling file, an `#[ignore]`d one, in a process of its
/// own with these variables set: for what a process reads or decides only once.
#[track_caller]
pub fn run_alone(test: &str, variables: &[(&str, &str)]) {
    let output = Command::new(std::env::current_exe().expect("the running test"))
        .args([test, "--exact", "--ignored", "--nocapture"])
        .envs(variables.iter().copied())
        .output()
        .expect("the test starts again");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{test}: {said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A server's certificate for `name`, and the authority it is from.
pub struct Certificate {
    /// The authority's certificate (PEM), which `SSL_CERT_FILE` can point to.
    pub authority: String,
    /// For the server.
    pub config: Arc<ServerConfig>,
}

pub fn certificate(name: &str) -> Certificate {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().expect("a key");
    let authority = CertifiedIssuer::self_signed(params, key).expect("an authority");
    let key = KeyPair::generate().expect("a key");
    let certificate = CertificateParams::new([name.to_string()])
        .and_then(|params| params.signed_by(&key, &authority))
        .expect("a certificate");
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the usual versions")
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], key.into())
        .expect("a key that fits");
    Certificate {
        authority: authority.pem(),
        config: Arc::new(config),
    }
}
