//! Outgoing connections, for every crate that makes them.
//!
//! On a computer Envelope may connect anywhere: people have mail servers at
//! home. On a server the addresses of mail, calendar and feed servers are
//! typed by people the server does not know, or come from mail (unsubscribe
//! links), so there every connection is held to the public internet.
//!
//! The guard sits where connections are made, not where addresses come in:
//! in the client [`http`] builds, where no later setting takes it out and
//! every redirect passes it again, and in [`connect`]. A name is judged by
//! the very addresses that are then connected to. Nothing else in the
//! workspace may open connections; `clippy.toml` sees to that.

// The one place that may.
#![allow(clippy::disallowed_methods)]

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use tokio::net::TcpStream;
use url::{Host, Url};

mod address;
mod dns;
mod http;
#[cfg(feature = "look-up")]
mod look_up;
mod room;
#[cfg(feature = "testing")]
pub mod testing;
mod tls;

pub use address::is_public;
pub use dns::resolve;
pub use http::{BodyError, HttpOptions, Text, drain, http, http_with, read_limited, read_text};
#[cfg(feature = "look-up")]
pub use look_up::dns;
pub use room::{NoRoom, Owner, Room};
pub use tls::{tls, tls_for};

/// Where this process may connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Anywhere (the desktop app).
    Anywhere,
    /// Public addresses only (a server): never loopback, private, link-local,
    /// shared or otherwise special ones, whatever a name resolves to.
    Public,
}

/// What [`set_reach`] was told, from the widest to the narrowest.
static REACH: AtomicU8 = AtomicU8::new(UNSAID);
const UNSAID: u8 = 0;
const ANYWHERE: u8 = 1;
const PUBLIC: u8 = 2;

/// Says where this process may connect to, once, before any connection.
/// Without it, anywhere. Once it is [`Reach::Public`] it stays so.
pub fn set_reach(reach: Reach) {
    let said = match reach {
        Reach::Anywhere => ANYWHERE,
        Reach::Public => PUBLIC,
    };
    if REACH.fetch_max(said, Ordering::SeqCst) > said {
        tracing::error!("this process stays held to the public internet");
    }
}

pub fn reach() -> Reach {
    if REACH.load(Ordering::SeqCst) == PUBLIC {
        Reach::Public
    } else {
        Reach::Anywhere
    }
}

/// Whether [`set_reach`] was called. The desktop has no need to; a server
/// that forgot it would let strangers into its own network.
pub fn reach_is_set() -> bool {
    REACH.load(Ordering::SeqCst) != UNSAID
}

/// The most to hold in memory of one answer from somebody's mail, calendar
/// or contacts server, in bytes. On a computer that is between a person and
/// their server. On a server a stranger's could fill the memory that
/// everybody's mailboxes share; what mail providers let through fits.
pub fn answer_limit() -> usize {
    if is_limited() {
        64 * 1024 * 1024
    } else {
        usize::MAX
    }
}

/// Whether other servers' answers are limited in what they hold: on a server
/// of ours.
fn is_limited() -> bool {
    #[cfg(feature = "testing")]
    if testing::ANSWERS_LIMITED.load(Ordering::SeqCst) {
        return true;
    }
    reach() == Reach::Public
}

/// Whether the guard lets `url` be asked for (its scheme and host; names are
/// checked again as they resolve).
pub fn check(url: &Url) -> io::Result<()> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: is not an address on the web", url.scheme()),
        ));
    }
    let port = url.port_or_known_default().unwrap_or(0);
    match url.host() {
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the address names no server",
        )),
        Some(Host::Domain(_)) => Ok(()),
        Some(Host::Ipv4(ip)) => check_addr(SocketAddr::new(ip.into(), port)),
        Some(Host::Ipv6(ip)) => check_addr(SocketAddr::new(ip.into(), port)),
    }
}

/// How long one address may take to answer before the next is tried.
const CONNECT: Duration = Duration::from_secs(20);

/// Connects to a host, trying its addresses in turn.
pub async fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = None;
    for addr in resolve(host, port).await? {
        match tokio::time::timeout(CONNECT, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                if reach() == Reach::Public {
                    check_made(stream.local_addr()?, stream.peer_addr()?)?;
                }
                // Mail protocols send short lines and wait for the answer.
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Ok(Err(e)) => last = Some(e),
            Err(_) => {
                last = Some(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{host} does not answer"),
                ));
            }
        }
    }
    Err(last.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{host} could not be found"),
        )
    }))
}

/// Whether the guard lets this address be connected to.
fn allowed(addr: SocketAddr) -> bool {
    reach() == Reach::Anywhere || is_public(addr.ip()) || exempted(addr)
}

fn check_addr(addr: SocketAddr) -> io::Result<()> {
    if allowed(addr) {
        Ok(())
    } else {
        Err(refused(&addr.ip().to_string()))
    }
}

/// Checks a connection a server made: that it went where it may, and that it
/// did not come back to this machine by a public address of its own, like the
/// IPv6 address a server has in a cloud. Then both ends have the same one.
fn check_made(local: SocketAddr, peer: SocketAddr) -> io::Result<()> {
    check_addr(peer)?;
    if local.ip() == peer.ip() && !exempted(peer) {
        return Err(refused(&peer.ip().to_string()));
    }
    Ok(())
}

/// What the guard says of an address or a name that is out of bounds.
pub const NOT_PUBLIC: &str = "is not on the public internet";

/// Says that `host` is out of bounds. Not where it leads: the names inside
/// the server's own network are nobody's business.
fn refused(host: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{host} {NOT_PUBLIC}"),
    )
}

#[cfg(feature = "testing")]
static EXEMPT: parking_lot::Mutex<Vec<SocketAddr>> = parking_lot::Mutex::new(Vec::new());

fn exempted(_addr: SocketAddr) -> bool {
    #[cfg(feature = "testing")]
    return EXEMPT.lock().contains(&_addr);
    #[cfg(not(feature = "testing"))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machines_public_addresses_are_out_of_bounds() {
        set_reach(Reach::Public);
        let made = |local: &str, peer: &str| {
            check_made(local.parse().unwrap(), peer.parse().unwrap()).is_ok()
        };
        assert!(made("[2600:1f14::1]:50000", "[2600:1f14::2]:993"));
        assert!(!made("[2600:1f14::1]:50000", "[2600:1f14::1]:22"));
        assert!(made("10.0.0.5:50000", "8.8.8.8:993"));
        assert!(!made("8.8.8.8:50000", "8.8.8.8:22"));
        assert!(!made("10.0.0.5:50000", "10.0.0.6:22"));
    }
}
