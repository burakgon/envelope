//! What every request here shares.

use std::sync::atomic::AtomicI64;
use std::time::Duration;

use envelope_cloud::{Error, Result};
use tokio::sync::Notify;
use url::{Host, Url};
use uuid::Uuid;
use webauthn_rs::{Webauthn, WebauthnBuilder};

use crate::Config;
use crate::directory::Targets;
use crate::keys::{self, Keys};
use crate::limit::Limits;
use crate::oauth::Documents;
use crate::oidc::{self, Provider, Providers, Visits};
use crate::secret::Mark;
use crate::session::{self, Known};
use crate::store::{Aws, Store};

pub struct Inner {
    pub(crate) config: Config,
    pub(crate) store: Store,
    pub(crate) keys: Box<dyn Keys>,
    /// `None` where browsers have no passkeys: at an address without a name.
    pub(crate) webauthn: Option<Webauthn>,
    pub(crate) http: reqwest::Client,
    pub(crate) providers: Providers,
    pub(crate) visits: Visits,
    pub(crate) documents: Documents,
    /// Of session cookies, access and refresh tokens.
    pub(crate) mark: Mark,
    pub(crate) known: Known,
    /// Where people's notifications go, for as long as a session is good for
    /// without asking again ([`Known`]).
    pub(crate) targets: moka::future::Cache<Uuid, Targets>,
    pub(crate) limits: Limits,
    /// Told when [`crate::Accounts::stop_ended`] has something to do.
    pub(crate) agent_ended: Notify,
    /// When the database last said that it is there ([`crate::Accounts::ready`]).
    pub(crate) ready_at: AtomicI64,
    /// `https://envelope.example.com`: also the authorization server's name.
    pub(crate) origin: String,
    /// What access tokens are for: `<origin>/mcp`.
    pub(crate) resource: String,
}

/// What is reached over the network, so that tests can put something else
/// there.
pub struct Outside {
    pub http: reqwest::Client,
    pub google: oidc::Endpoints,
    pub microsoft: oidc::Endpoints,
    /// Where the descriptions of clients are asked for instead of at the host
    /// they name.
    pub documents: Option<Url>,
}

impl Outside {
    pub fn new(version: &str) -> Result<Outside> {
        let http = envelope_net::http()
            // What we ask has one address; a redirect would be somebody
            // else's idea of it.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .user_agent(format!("Envelope/{version}"))
            .build()
            .map_err(Error::internal)?;
        Ok(Outside {
            http,
            google: Provider::Google.endpoints(),
            microsoft: Provider::Microsoft.endpoints(),
            documents: None,
        })
    }
}

impl Inner {
    pub(crate) async fn new(config: Config, outside: Outside) -> Result<Inner> {
        let aws = Aws::default();
        let origin = config.public_url.origin().ascii_serialization();
        let store = Store::connect(&config.database, &aws).await?;
        Ok(Inner {
            mark: Mark::new(&store.in_common("mark").await?),
            store,
            keys: keys::from_config(&config.keys, &aws).await?,
            webauthn: webauthn(&config.public_url)?,
            providers: Providers::new(&config, outside.google, outside.microsoft),
            visits: oidc::visits(),
            documents: Documents::new(outside.http.clone(), outside.documents),
            http: outside.http,
            known: Known::new(),
            targets: moka::future::Cache::builder()
                .max_capacity(20_000)
                .time_to_live(session::GOOD_FOR)
                .build(),
            limits: Limits::new(),
            agent_ended: Notify::new(),
            ready_at: AtomicI64::new(0),
            resource: format!("{origin}/mcp"),
            origin,
            config,
        })
    }

    /// Whether cookies can be held to https: everywhere but on a developer's
    /// own computer.
    pub(crate) fn secure(&self) -> bool {
        self.config.public_url.scheme() == "https"
    }
}

fn webauthn(public_url: &Url) -> Result<Option<Webauthn>> {
    let Some(Host::Domain(name)) = public_url.host() else {
        return Ok(None);
    };
    let build = || {
        WebauthnBuilder::new(name, public_url)?
            .rp_name("Envelope")
            .timeout(Duration::from_secs(5 * 60))
            // In development the page comes from another port than the server.
            .allow_any_port(name == "localhost")
            .build()
    };
    build()
        .map(Some)
        .map_err(|e| Error::Internal(format!("passkeys for {public_url}: {e}")))
}
