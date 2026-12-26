//! How often an address may try: signing in, recovery codes, registering
//! clients, asking for tokens; how often a grant may ask for new ones, and how
//! much a session or an app may change. Counted in this process.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::extract::{ConnectInfo, FromRequestParts};
use envelope_cloud::{Error, Result};
use http::HeaderMap;
use http::request::Parts;
use moka::policy::EvictionPolicy;
use moka::sync::Cache;
use uuid::Uuid;

use crate::{Accounts, Config, now};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Starting or finishing a sign-in or a sign-up.
    SignIn,
    /// Recovery codes, which are guessed without a second factor.
    Recovery,
    /// Clients that register themselves.
    Register,
    /// Codes and refresh tokens that turned out wrong; good ones are given
    /// back, since a big client asks for thousands of people from one address.
    Token,
    /// New tokens for one grant, which are kept for a while each.
    Refresh,
    /// Consent pages, each of which may fetch a client's description, and what
    /// is decided there.
    Consent,
    /// What one session or app changes about its person. Of two that write the
    /// same row the database lets one try again, and not for ever: whoever has
    /// a stolen token and writes all the time would keep the person from ending
    /// it, from signing in and from leaving. Enough to sign out every device
    /// at once.
    Change,
}

impl Kind {
    /// How many at once, and after how many milliseconds one more.
    fn rate(self) -> (i64, i64) {
        match self {
            Kind::SignIn => (60, 1_000),
            Kind::Recovery => (6, 60_000),
            Kind::Register => (20, 60_000),
            Kind::Token => (60, 1_000),
            Kind::Refresh => (60, 60_000),
            Kind::Consent => (60, 1_000),
            Kind::Change => (120, 1_000),
        }
    }
}

/// For each of them the time at which it has used up nothing any more (GCRA):
/// one number, no timers.
pub struct Limits {
    even_at: Cache<(Kind, u128), Arc<AtomicI64>>,
}

impl Limits {
    pub fn new() -> Limits {
        Limits {
            even_at: Cache::builder()
                .max_capacity(100_000)
                // The default policy may refuse a new entry, which would then
                // be free of limits.
                .eviction_policy(EvictionPolicy::lru())
                // The longest it takes to be even again (Refresh).
                .time_to_idle(Duration::from_secs(60 * 60))
                .build(),
        }
    }

    pub fn take(&self, kind: Kind, client: Client) -> Result<()> {
        self.take_at(kind, client, now())
    }

    fn take_at(&self, kind: Kind, client: Client, now: i64) -> Result<()> {
        let (burst, every) = kind.rate();
        let even_at = self
            .even_at
            .get_with((kind, client.0), || Arc::new(AtomicI64::new(0)));
        let taken = even_at.try_update(Ordering::Relaxed, Ordering::Relaxed, |even| {
            let next = even.max(now) + every;
            (next - now <= burst * every).then_some(next)
        });
        if taken.is_err() {
            tracing::warn!(?kind, "too many attempts");
            return Err(Error::TooMany);
        }
        Ok(())
    }

    /// Gives one back that was not an attempt after all.
    pub fn give_back(&self, kind: Kind, client: Client) {
        if let Some(even_at) = self.even_at.get(&(kind, client.0)) {
            even_at.fetch_sub(kind.rate().1, Ordering::Relaxed);
        }
    }
}

/// Whose attempts are counted: the address a request is from, where an IPv6
/// network of one home counts as one, or a session or a grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Client(u128);

impl Client {
    pub fn new(address: IpAddr) -> Client {
        Client(match address.to_canonical() {
            IpAddr::V6(ip) => ip.to_bits() >> 64 << 64,
            IpAddr::V4(ip) => ip.to_ipv6_mapped().to_bits(),
        })
    }

    pub fn known(id: Uuid) -> Client {
        Client(id.as_u128())
    }

    pub fn from(config: &Config, headers: &HeaderMap, peer: Option<IpAddr>) -> Client {
        let address = if config.cloudflare {
            // Cloudflare writes this header itself, whatever the client sent.
            headers
                .get("cf-connecting-ip")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok())
        } else {
            // Without Cloudflare that header is anybody's word.
            peer
        };
        // Those without an address share one allowance: refusing too much is
        // better than counting nothing.
        Client::new(address.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED)))
    }
}

impl FromRequestParts<Accounts> for Client {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        accounts: &Accounts,
    ) -> Result<Client, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        let peer = peer.map(|info| info.0.ip());
        Ok(Client::from(&accounts.config, &parts.headers, peer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(address: &str) -> Client {
        Client::new(address.parse().unwrap())
    }

    #[test]
    fn an_address_runs_out_and_recovers_and_others_do_not_notice() {
        let limits = Limits::new();
        let (a, b) = (client("192.0.2.1"), client("192.0.2.2"));
        for _ in 0..6 {
            limits.take_at(Kind::Recovery, a, 1_000).unwrap();
        }
        assert!(limits.take_at(Kind::Recovery, a, 1_000).is_err());
        limits.take_at(Kind::Recovery, b, 1_000).unwrap();
        limits.take_at(Kind::SignIn, a, 1_000).unwrap();
        limits
            .take_at(Kind::Recovery, Client::known(Uuid::nil()), 1_000)
            .unwrap();
        // One a minute after that, not all of them again.
        limits.take_at(Kind::Recovery, a, 61_000).unwrap();
        assert!(limits.take_at(Kind::Recovery, a, 61_000).is_err());
        limits.give_back(Kind::Recovery, a);
        limits.take_at(Kind::Recovery, a, 61_000).unwrap();
        assert!(limits.take_at(Kind::Recovery, a, 61_000).is_err());
    }

    #[test]
    fn what_a_client_says_about_its_address_counts_behind_cloudflare_only() {
        let mut config = Config {
            public_url: "https://envelope.example".parse().unwrap(),
            database: String::new(),
            keys: String::new(),
            cell: String::new(),
            sign_ups: crate::SignUps::Closed,
            google: None,
            microsoft: None,
            cloudflare: false,
            version: String::new(),
        };
        let peer = Some("192.0.2.1".parse().unwrap());
        let says = |address: &str| {
            HeaderMap::from_iter([(
                http::HeaderName::from_static("cf-connecting-ip"),
                address.parse().unwrap(),
            )])
        };
        let from = |config: &Config, address: &str| Client::from(config, &says(address), peer);
        assert_eq!(from(&config, "192.0.2.9"), client("192.0.2.1"));
        config.cloudflare = true;
        assert_eq!(from(&config, "192.0.2.9"), client("192.0.2.9"));
        // Not through Cloudflare after all: all of those together are one.
        assert_eq!(from(&config, "x"), client("0.0.0.0"));
        assert_eq!(
            Client::from(&config, &HeaderMap::new(), peer),
            client("0.0.0.0")
        );
    }

    #[test]
    fn a_home_with_ipv6_is_one_address() {
        assert_eq!(client("2001:db8:1:2::1"), client("2001:db8:1:2:ffff::9"));
        assert_ne!(client("2001:db8:1:2::1"), client("2001:db8:1:3::1"));
        assert_eq!(client("::ffff:192.0.2.1"), client("192.0.2.1"));
    }
}
