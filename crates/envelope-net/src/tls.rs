//! TLS, set up once for the whole process.
//!
//! Every configuration made from scratch reads and parses the system's
//! certificates and keeps a copy of them, some hundred kilobytes. A server
//! has thousands of connections open, so they share one.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustls_platform_verifier::Verifier;

use crate::{Reach, reach};

/// How long the system's certificates are used before they are read again.
/// On a computer, one that somebody just installed (their company's, their
/// own server's) should work without starting Envelope again; a server only
/// has to notice the system's updates, and every reading is another copy.
fn fresh() -> Duration {
    match reach() {
        Reach::Anywhere => Duration::from_secs(10 * 60),
        Reach::Public => Duration::from_secs(24 * 3600),
    }
}

/// The configurations in use: one that verifies servers, and one that does
/// not. They must stay apart down to their session caches: a session begun
/// without verification must not be resumed where it was asked for.
struct Shared {
    verifying: Option<(Instant, Arc<ClientConfig>)>,
    trusting: Option<Arc<ClientConfig>>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    verifying: None,
    trusting: None,
});

/// The process's TLS client configuration (the system's certificates),
/// shared so that thousands of connections do not each hold a copy.
pub fn tls() -> Arc<ClientConfig> {
    let mut shared = SHARED.lock();
    if let Some((read, config)) = &shared.verifying
        && read.elapsed() < fresh()
    {
        return config.clone();
    }
    let provider = Arc::new(aws_lc_rs::default_provider());
    match Verifier::new(provider.clone()) {
        Ok(verifier) => {
            let config = config(provider, Arc::new(verifier));
            shared.verifying = Some((Instant::now(), config.clone()));
            config
        }
        Err(e) => {
            // The ones read before still say whom to trust. Without any,
            // nobody is trusted, and the next caller looks again.
            tracing::error!("the system's certificates could not be read: {e}");
            match &shared.verifying {
                Some((_, config)) => config.clone(),
                None => config(provider, Arc::new(TrustNobody(e))),
            }
        }
    }
}

/// [`tls`], or with `accept_invalid_certs` a configuration that takes any
/// certificate, for the servers people run themselves and say so.
pub fn tls_for(accept_invalid_certs: bool) -> Arc<ClientConfig> {
    if !accept_invalid_certs {
        return tls();
    }
    SHARED
        .lock()
        .trusting
        .get_or_insert_with(|| {
            config(
                Arc::new(aws_lc_rs::default_provider()),
                Arc::new(TrustAnybody),
            )
        })
        .clone()
}

fn config(
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
) -> Arc<ClientConfig> {
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("aws-lc-rs has cipher suites for TLS 1.2 and 1.3")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Arc::new(config)
}

/// Takes every certificate, like reqwest and curl's `--insecure`: also old
/// signatures, which the servers this is for may have nothing better than.
#[derive(Debug)]
struct TrustAnybody;

impl ServerCertVerifier for TrustAnybody {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        use SignatureScheme::*;
        vec![
            RSA_PKCS1_SHA1,
            ECDSA_SHA1_Legacy,
            RSA_PKCS1_SHA256,
            ECDSA_NISTP256_SHA256,
            RSA_PKCS1_SHA384,
            ECDSA_NISTP384_SHA384,
            RSA_PKCS1_SHA512,
            ECDSA_NISTP521_SHA512,
            RSA_PSS_SHA256,
            RSA_PSS_SHA384,
            RSA_PSS_SHA512,
            ED25519,
            ED448,
        ]
    }
}

/// Refuses every certificate, saying why the system's could not be read.
#[derive(Debug)]
struct TrustNobody(rustls::Error);

impl ServerCertVerifier for TrustNobody {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Err(self.0.clone())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(self.0.clone())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(self.0.clone())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        TrustAnybody.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_configuration_for_everybody() {
        assert!(Arc::ptr_eq(&tls(), &tls()));
        assert!(Arc::ptr_eq(&tls(), &tls_for(false)));
        assert!(Arc::ptr_eq(&tls_for(true), &tls_for(true)));
        assert!(!Arc::ptr_eq(&tls_for(true), &tls_for(false)));
    }
}
