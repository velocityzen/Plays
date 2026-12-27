//! The certificate with which the server proves its identity over TLS.
//!
//! Only a complete media player uses it, see `Profile::is_player`. The
//! certificate is for one address of this computer, and the server signs it
//! with its own key. The player gets the certificate before it connects, and
//! trusts no other. The key stays in memory.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair,
    PKCS_ECDSA_P256_SHA256, SanType,
};
use rustls::ServerConfig;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::Error;

/// How long before and after it's made it's taken, as the other computer's
/// clock may be wrong: macOS takes none for longer than 825 days in all.
const TAKEN: Duration = Duration::from_secs(365 * 24 * 60 * 60);
/// How much base64 a line of PEM has.
const LINE: usize = 64;

pub(crate) struct Certificate {
    pem: String,
    config: Arc<ServerConfig>,
}

impl Certificate {
    /// A new one for `address`, its key made at random.
    pub(crate) fn new(address: IpAddr) -> Result<Self, Error> {
        // What macOS takes: it knows no Ed25519.
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(failed)?;
        let now = SystemTime::now();
        let mut asked = CertificateParams::default();
        asked.distinguished_name = DistinguishedName::new();
        asked.distinguished_name.push(DnType::CommonName, "Plays");
        asked.subject_alt_names = vec![SanType::IpAddress(address)];
        asked.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        asked.not_before = (now - TAKEN).into();
        asked.not_after = (now + TAKEN).into();
        let certificate = asked.self_signed(&key).map_err(failed)?;
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let private = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], private)
            .map_err(failed)?;
        Ok(Self {
            pem: pem(certificate.der()),
            config: Arc::new(config),
        })
    }

    /// The certificate as PEM, without its key.
    pub(crate) fn pem(&self) -> &str {
        &self.pem
    }

    /// TLS that shows it.
    pub(crate) fn config(&self) -> Arc<ServerConfig> {
        Arc::clone(&self.config)
    }
}

/// Without its key, which isn't to be logged.
impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Certificate").finish_non_exhaustive()
    }
}

fn failed(err: impl fmt::Display) -> Error {
    Error::Io(std::io::Error::other(format!(
        "can't make a certificate: {err}"
    )))
}

/// The certificate `der` as PEM.
fn pem(der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let (line, after) = rest.split_at(rest.len().min(LINE));
        pem.push_str(line);
        pem.push('\n');
        rest = after;
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

#[cfg(test)]
#[path = "tests/certificate.rs"]
mod tests;
