//! The certificates of servers that no certificate authority has signed.

use std::collections::HashMap;
use std::sync::Arc;

/// The certificates of servers, each for one URL.
///
/// A connection to such a URL accepts only the certificate that belongs to it.
/// Connections to other URLs do not change. A clone shares the certificates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Certificates(Arc<HashMap<String, String>>);

impl Certificates {
    /// Returns the certificate for `url`, in PEM format.
    ///
    /// `url` must be exactly the same text as the URL that the certificate was
    /// given with.
    pub fn of(&self, url: &str) -> Option<&str> {
        self.0.get(url).map(String::as_str)
    }
}

/// Collects URLs with their certificates in PEM format. If a URL comes twice,
/// its last certificate counts.
impl FromIterator<(String, String)> for Certificates {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(certificates: I) -> Self {
        Self(Arc::new(certificates.into_iter().collect()))
    }
}

#[cfg(test)]
#[path = "tests/certificates.rs"]
mod tests;
