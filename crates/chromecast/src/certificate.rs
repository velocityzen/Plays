//! The certificate of a Cast device.
//!
//! Each device signs its own certificate. A sender recognizes the device by it
//! after the first connection.

use std::fmt;
use std::io;
use std::sync::Arc;

use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::channel::{Fingerprint, provider};

/// A certificate and its private key.
///
/// Store both. Senders do not trust a device that suddenly has a different
/// certificate.
#[derive(Clone, PartialEq, Eq)]
pub struct Certificate {
    certificate: Vec<u8>,
    key: Vec<u8>,
}

impl Certificate {
    /// Creates a certificate with a new random key.
    ///
    /// # Errors
    ///
    /// Returns an error if the key or the certificate cannot be created.
    pub fn new() -> io::Result<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .map_err(io::Error::other)?;
        Ok(Self {
            certificate: made.cert.der().to_vec(),
            key: made.signing_key.serialize_der(),
        })
    }

    /// Restores a stored certificate.
    ///
    /// The `certificate` is in DER format, and the `key` is in PKCS #8 DER
    /// format.
    ///
    /// # Errors
    ///
    /// Returns an error if the key does not belong to the certificate, or if
    /// one of them cannot be read.
    pub fn of(certificate: Vec<u8>, key: Vec<u8>) -> io::Result<Self> {
        let kept = Self { certificate, key };
        kept.config()?;
        Ok(kept)
    }

    /// Returns the certificate in DER format.
    pub fn der(&self) -> &[u8] {
        &self.certificate
    }

    /// Returns the private key in PKCS #8 DER format. Store it in a safe
    /// place.
    pub fn key(&self) -> &[u8] {
        &self.key
    }

    /// Returns the fingerprint that senders recognize the certificate by.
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
