//! A Cast device's certificate, signed by its own key, as every device's
//! is: what a sender knows it by after the first time.

use std::fmt;
use std::io;
use std::sync::Arc;

use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::channel::{Fingerprint, provider};

/// A certificate and its key, to be kept: a device that shows another is
/// taken for something posing as it.
#[derive(Clone, PartialEq, Eq)]
pub struct Certificate {
    certificate: Vec<u8>,
    key: Vec<u8>,
}

impl Certificate {
    /// A new one, its key made at random.
    pub fn new() -> io::Result<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .map_err(io::Error::other)?;
        Ok(Self {
            certificate: made.cert.der().to_vec(),
            key: made.signing_key.serialize_der(),
        })
    }

    /// One kept: the certificate as DER, and its key as PKCS #8's DER. An
    /// error where they aren't a pair.
    pub fn of(certificate: Vec<u8>, key: Vec<u8>) -> io::Result<Self> {
        let kept = Self { certificate, key };
        kept.config()?;
        Ok(kept)
    }

    /// The certificate, as DER.
    pub fn der(&self) -> &[u8] {
        &self.certificate
    }

    /// Its key, as PKCS #8's DER.
    pub fn key(&self) -> &[u8] {
        &self.key
    }

    /// What senders know it by.
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.certificate)
    }

    /// TLS that shows it.
    pub(crate) fn config(&self) -> io::Result<Arc<ServerConfig>> {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone()));
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(self.certificate.clone())], key)
            .map_err(io::Error::other)?;
        Ok(Arc::new(config))
    }
}

/// Its fingerprint alone: the key isn't to be logged.
impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Certificate({})", self.fingerprint())
    }
}

#[cfg(test)]
#[path = "tests/certificate.rs"]
mod tests;
