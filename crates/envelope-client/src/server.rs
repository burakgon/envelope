use url::{Host, Url};

use crate::{Failure, Result};

/// Where an Envelope server is: `https://` and a host. Plain `http://` is for
/// a server on this computer alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    origin: Url,
}

impl Server {
    /// Where everybody's Envelope is.
    pub const STANDARD: &str = "https://envelope.bgnresearch.com";

    /// The server `ENVELOPE_SERVER` names, else the standard one.
    pub fn standard() -> Result<Server> {
        match std::env::var("ENVELOPE_SERVER") {
            Ok(address) if !address.trim().is_empty() => Server::parse(&address),
            _ => Ok(Server::default()),
        }
    }

    /// An address as a person types it: `envelope.example.com` will do.
    pub fn parse(address: &str) -> Result<Server> {
        let address = address.trim();
        let no_address = || Failure::invalid("This is not the address of an Envelope server.");
        let mut url = if address.contains("://") {
            Url::parse(address)
        } else {
            Url::parse(&format!("https://{address}")).map(|mut url| {
                if is_here(&url) {
                    let _ = url.set_scheme("http");
                }
                url
            })
        }
        .map_err(|_| no_address())?;
        if url.host().is_none() || !url.username().is_empty() || url.password().is_some() {
            return Err(no_address());
        }
        match url.scheme() {
            "https" => {}
            "http" if is_here(&url) => {}
            "http" => {
                return Err(Failure::invalid(
                    "Envelope only connects to servers whose address begins with https://.",
                ));
            }
            _ => return Err(no_address()),
        }
        // Copied from the browser, it may show some page.
        url.set_path("/");
        url.set_query(None);
        url.set_fragment(None);
        Ok(Server { origin: url })
    }

    /// `https://envelope.example.com`, without a slash at the end.
    pub fn as_str(&self) -> &str {
        self.origin.as_str().trim_end_matches('/')
    }

    /// The name people know it by: `envelope.example.com`.
    pub fn host(&self) -> &str {
        self.origin.host_str().unwrap_or_default()
    }

    /// On this computer, where a connection needs no encryption.
    pub fn is_here(&self) -> bool {
        is_here(&self.origin)
    }

    /// The address of a path, which begins with `/` and is encoded already.
    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.as_str())
    }
}

impl Default for Server {
    fn default() -> Server {
        Server {
            origin: Url::parse(Server::STANDARD).expect("a constant that is an address"),
        }
    }
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Server({})", self.as_str())
    }
}

impl std::fmt::Display for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

fn is_here(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_people_type_them() {
        for (typed, server) in [
            ("envelope.example.com", "https://envelope.example.com"),
            (
                " https://Envelope.Example.com/ ",
                "https://envelope.example.com",
            ),
            (
                "https://envelope.example.com/settings?a=1#b",
                "https://envelope.example.com",
            ),
            (
                "envelope.example.com:8443",
                "https://envelope.example.com:8443",
            ),
            ("localhost:8080", "http://localhost:8080"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://[::1]:8080", "http://[::1]:8080"),
            ("https://localhost:8443", "https://localhost:8443"),
            ("10.0.0.7", "https://10.0.0.7"),
        ] {
            assert_eq!(Server::parse(typed).unwrap().as_str(), server, "{typed}");
        }
    }

    #[test]
    fn nothing_goes_out_unencrypted() {
        for typed in [
            "",
            "   ",
            "http://envelope.example.com",
            "http://10.0.0.7",
            // Names that only begin like this computer's.
            "http://localhost.example.com",
            "http://127.0.0.1.example.com",
            "https://me:secret@envelope.example.com",
            "ftp://envelope.example.com",
            "file:///etc/passwd",
            "https://",
            "not an address",
        ] {
            assert!(Server::parse(typed).is_err(), "{typed}");
        }
    }
}
