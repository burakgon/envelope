//! Names into addresses.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use hickory_resolver::TokioResolver;
use hickory_resolver::config::{LookupIpStrategy, ResolverConfig};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::Name;
use hickory_resolver::system_conf::read_system_conf;

use crate::{Reach, reach, refused};

/// How long a server looks for a name, all tries included.
const LOOKUP: Duration = Duration::from_secs(10);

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
                Err(_) => look_up(host).await?,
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

/// A server looks names up itself, not through the system: `getaddrinfo`
/// holds a thread for as long as a name's servers care to be silent, and
/// all mailboxes share those threads. It also remembers answers, which the
/// thousands of connections to the same few providers are glad of.
async fn look_up(host: &str) -> io::Result<Vec<IpAddr>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{host} is not the name of a server"),
        )
    };
    let mut name = Name::from_utf8(host).map_err(|_| invalid())?;
    // The whole name as it is, never one of the server's own network.
    name.set_fqdn(true);
    if name.is_root() {
        return Err(invalid());
    }
    match tokio::time::timeout(LOOKUP, dns()?.lookup_ip(name)).await {
        Ok(Ok(found)) => Ok(found.iter().collect()),
        Ok(Err(e)) => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{host} could not be found: {e}"),
        )),
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{host} could not be found in time"),
        )),
    }
}

/// For questions about names other than their addresses (`MX`, `SRV`,
/// `CNAME`). What the answers name is connected to like everything else.
///
/// On a server one resolver for the process; on a computer a new one each
/// time, because its network may be another by now.
pub fn dns() -> io::Result<TokioResolver> {
    static SHARED: OnceLock<TokioResolver> = OnceLock::new();
    if reach() == Reach::Anywhere {
        return TokioResolver::builder_tokio()
            .and_then(|builder| builder.build())
            .map_err(io::Error::other);
    }
    if let Some(resolver) = SHARED.get() {
        return Ok(resolver.clone());
    }
    let resolver = servers_own()?;
    Ok(SHARED.get_or_init(|| resolver).clone())
}

/// The system's name servers, but not its search domains: a name that
/// somebody typed is never taken for one inside the server's own network.
fn servers_own() -> io::Result<TokioResolver> {
    let (config, options) = read_system_conf().map_err(io::Error::other)?;
    let (_, _, servers) = config.into_parts();
    let config = ResolverConfig::from_parts(None, Vec::new(), servers);
    let mut builder = TokioResolver::builder_with_config(config, TokioRuntimeProvider::default());
    *builder.options_mut() = options;
    builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
    // All mailboxes ask through this one, and all at once when it starts.
    builder.options_mut().max_active_requests = 1024;
    builder.build().map_err(io::Error::other)
}
