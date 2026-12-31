//! Names into addresses.

use std::io;
use std::net::{IpAddr, SocketAddr};

#[cfg(feature = "look-up")]
use crate::look_up::look_up;
use crate::{Reach, reach, refused};

/// Addresses tried per name: whoever owns a name could otherwise have a
/// server knock on hundreds of doors.
const MAX_ADDRESSES: usize = 8;

/// The addresses of a host, without those the guard refuses.
///
/// What this returns is what may be connected to: looking the name up again
/// may lead elsewhere.
pub async fn resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    match reach() {
        // The system's own way: hosts file, mDNS names, a VPN's servers.
        Reach::Anywhere => Ok(tokio::net::lookup_host((host, port)).await?.collect()),
        Reach::Public => {
            let ips = match host.parse::<IpAddr>() {
                Ok(ip) => vec![ip],
                #[cfg(feature = "look-up")]
                Err(_) => look_up(host).await?,
                #[cfg(not(feature = "look-up"))]
                Err(_) => return Err(refused(host)),
            };
            let public: Vec<SocketAddr> = ips
                .into_iter()
                .map(|ip| SocketAddr::new(ip, port))
                .filter(|addr| crate::allowed(*addr))
                .take(MAX_ADDRESSES)
                .collect();
            if public.is_empty() {
                return Err(refused(host));
            }
            Ok(public)
        }
    }
}
