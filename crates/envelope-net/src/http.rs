//! HTTP clients that stay within the process's [`Reach`].

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use hyper_util::client::legacy::connect::{Connection, HttpInfo};
use reqwest::ClientBuilder;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::CONTENT_TYPE;
use tower_layer::Layer;
use tower_service::Service;

use crate::{Reach, Room, check_addr, check_made, reach, resolve, tls_for};

/// How long connecting may take, unless a caller sets another limit.
const CONNECT: Duration = Duration::from_secs(15);

/// What a client can be asked for beyond [`http`]. reqwest's own switches
/// for these do nothing on a builder that brings its TLS setup with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HttpOptions {
    /// Take any certificate: for a server its owner said to trust.
    pub accept_invalid_certs: bool,
    /// Speak HTTP/1.1 only, for sign-ins that belong to a connection (NTLM).
    pub http1_only: bool,
}

/// A client builder with the shared TLS setup and, on a server, the guard:
/// on every name looked up, on addresses in URLs, and on every redirect.
///
/// The guard asks for the reach at each connection and cannot be taken out
/// by what is set on the builder afterwards. If building fails, that is an
/// error to pass on: `Client::default()` is a client without it.
pub fn http() -> ClientBuilder {
    http_with(HttpOptions::default())
}

/// [`http`] with options.
pub fn http_with(options: HttpOptions) -> ClientBuilder {
    // A copy of the setup, but of pointers: the certificates stay shared.
    let mut tls = (*tls_for(options.accept_invalid_certs)).clone();
    tls.alpn_protocols = if options.http1_only {
        vec![b"http/1.1".to_vec()]
    } else {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    };
    let builder = ClientBuilder::new()
        .tls_backend_preconfigured(tls)
        .connect_timeout(CONNECT)
        .dns_resolver(Names)
        .connector_layer(Guard);
    let builder = if options.http1_only {
        builder.http1_only()
    } else {
        builder
    };
    match reach() {
        Reach::Anywhere => builder,
        // A proxy would do the connecting, and look names up by itself.
        Reach::Public => builder.no_proxy(),
    }
}

/// Looks names up for reqwest, which connects to exactly these addresses.
struct Names;

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            // Port 0: reqwest puts in the URL's.
            let addrs = resolve(name.as_str(), 0).await?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Stands around the making of every connection. [`Names`] is not asked
/// about hosts that are addresses already, so those are stopped here.
#[derive(Clone)]
struct Guard;

#[derive(Clone)]
struct Guarded<S>(S);

impl<S> Layer<S> for Guard {
    type Service = Guarded<S>;

    fn layer(&self, inner: S) -> Guarded<S> {
        Guarded(inner)
    }
}

impl<S, R> Service<R> for Guarded<S>
where
    R: fmt::Debug,
    S: Service<R, Error = BoxError>,
    S::Response: Connection + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, to: R) -> Self::Future {
        if reach() == Reach::Anywhere {
            return Box::pin(self.0.call(to));
        }
        if let Err(e) = check_destination(&format!("{to:?}")) {
            return Box::pin(std::future::ready(Err(e.into())));
        }
        let connecting = self.0.call(to);
        Box::pin(async move {
            let connection = connecting.await?;
            check_peer(&connection)?;
            Ok(connection)
        })
    }
}

/// Checks where a connection is about to go. reqwest does not let a layer
/// see that, but prints it: `Unnameable(https://host:port/)`. If it ever
/// prints something else, nothing gets through, which the tests notice.
fn check_destination(printed: &str) -> io::Result<()> {
    let uri: Option<http::Uri> = printed
        .strip_suffix(')')
        .and_then(|p| p.split_once('('))
        .and_then(|(_, uri)| uri.parse().ok());
    let Some((scheme, host)) = uri
        .as_ref()
        .and_then(|u| Some((u.scheme_str()?, u.host()?)))
    else {
        return Err(io::Error::other(
            "the network guard could not tell where a connection goes",
        ));
    };
    let port = match (uri.as_ref().and_then(http::Uri::port_u16), scheme) {
        (Some(port), "http" | "https") => port,
        (None, "http") => 80,
        (None, "https") => 443,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{scheme}: is not an address on the web"),
            ));
        }
    };
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    match host.parse::<IpAddr>() {
        Ok(ip) => check_addr(SocketAddr::new(ip, port)),
        // A name: `Names` judges what it resolves to.
        Err(_) => Ok(()),
    }
}

/// Checks where a connection went, before the request is sent: not to this
/// machine itself, and nowhere else than what was checked before, should
/// somebody have given the builder a resolver, a proxy or a socket of theirs.
fn check_peer(connection: &impl Connection) -> io::Result<()> {
    let mut extensions = http::Extensions::new();
    connection.connected().get_extras(&mut extensions);
    match extensions.get::<HttpInfo>() {
        Some(info) => check_made(info.local_addr(), info.remote_addr()),
        None => Err(io::Error::other(
            "the network guard could not tell where a connection went",
        )),
    }
}

/// Why an answer could not be read.
#[derive(Debug)]
pub enum BodyError {
    /// It is larger than the caller is ready to hold (so many bytes).
    TooLarge(usize),
    Http(reqwest::Error),
}

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BodyError::TooLarge(limit) => write!(f, "the answer is larger than {limit} bytes"),
            BodyError::Http(e) => fmt::Display::fmt(e, f),
        }
    }
}

impl std::error::Error for BodyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BodyError::TooLarge(_) => None,
            BodyError::Http(e) => std::error::Error::source(e),
        }
    }
}

impl From<reqwest::Error> for BodyError {
    fn from(e: reqwest::Error) -> Self {
        BodyError::Http(e)
    }
}

/// Reads a whole answer, but gives up on one of more than `limit` bytes
/// (unpacked): a server could send without end, or a few kilobytes that
/// unpack to gigabytes. So it does on one for which there is no room among
/// the others ([`Room`]). Keep the answer until you are done with it: the
/// room it takes is free again when it is dropped.
pub async fn read_limited(response: reqwest::Response, limit: usize) -> Result<Bytes, BodyError> {
    let (body, room) = read_whole(response, limit).await?;
    Ok(match room {
        Some(room) => Bytes::from_owner(Whole { body, _room: room }),
        None => body,
    })
}

/// An answer and the room it takes.
struct Whole {
    body: Bytes,
    _room: Room,
}

impl AsRef<[u8]> for Whole {
    fn as_ref(&self) -> &[u8] {
        &self.body
    }
}

async fn read_whole(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<(Bytes, Option<Room>), BodyError> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(BodyError::TooLarge(limit));
    }
    // Many answers come in one piece, which needs no copying.
    let first = response.chunk().await?.unwrap_or_default();
    if first.len() > limit {
        return Err(BodyError::TooLarge(limit));
    }
    let Some(second) = response.chunk().await? else {
        return Ok((first, None));
    };
    let no_room = |_| BodyError::TooLarge(limit);
    let mut room = Room::new();
    let mut body = BytesMut::from(first);
    let mut next = Some(second);
    while let Some(chunk) = next {
        if chunk.len() > limit - body.len() {
            return Err(BodyError::TooLarge(limit));
        }
        room.grow(body.len() + chunk.len()).await.map_err(no_room)?;
        room.came(chunk.len());
        body.extend_from_slice(&chunk);
        next = room.wait(response.chunk()).await.map_err(no_room)??;
    }
    Ok((body.freeze(), Some(room)))
}

/// The text of an answer. Like [`read_limited`]'s, it takes room until it is
/// dropped.
#[derive(Debug, Default)]
pub struct Text {
    text: String,
    _room: Option<Room>,
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<Text> for String {
    fn from(text: Text) -> String {
        text.text
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        Text { text, _room: None }
    }
}

/// [`read_limited`] as text, in the character set the answer says it is in.
pub async fn read_text(response: reqwest::Response, limit: usize) -> Result<Text, BodyError> {
    let kind = response.headers().get(CONTENT_TYPE).cloned();
    let (body, room) = read_whole(response, limit).await?;
    let mut whole = http::Response::new(body);
    if let Some(kind) = kind {
        whole.headers_mut().insert(CONTENT_TYPE, kind);
    }
    // reqwest knows how to read it; now there is no more of it to come.
    let text = reqwest::Response::from(whole).text().await?;
    Ok(Text { text, _room: room })
}

/// Reads and drops what is left of an answer nobody wants, so that its
/// connection can be used again; one with much more to say is closed.
pub async fn drain(mut response: reqwest::Response) {
    let mut left: usize = 64 * 1024;
    let rest = async {
        while let Ok(Some(chunk)) = response.chunk().await {
            left = match left.checked_sub(chunk.len()) {
                Some(left) => left,
                None => return,
            };
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), rest).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_that_cannot_be_read_is_refused() {
        crate::set_reach(Reach::Public);
        for fine in [
            "Unnameable(https://example.com/)",
            "Unnameable(http://example.com:8080/)",
            "Unnameable(https://1.1.1.1/)",
            "Unnameable(https://[2606:4700::1111]:8443/)",
        ] {
            assert!(check_destination(fine).is_ok(), "{fine}");
        }
        for not in [
            "Unnameable(http://127.0.0.1:80/)",
            "Unnameable(https://[::1]/)",
            "Unnameable(https://[::ffff:10.0.0.1]:443/)",
            "Unnameable(ftp://example.com/)",
            "Unnameable(/path)",
            "Unnameable(example.com:443)",
            "Unnameable",
            "Uri",
            "https://example.com/",
            "",
        ] {
            assert!(check_destination(not).is_err(), "{not}");
        }
    }
}
