//! A test's helpers for Chromecast casting: fake devices, as if found.

use std::sync::Arc;

use super::{ChromecastTarget, Listed};
use crate::cast::Certificates;

impl ChromecastTarget {
    /// These fake devices, as if found, known by the certificates
    /// `certificates` keep.
    pub fn with(fakes: Vec<::chromecast::Device>, certificates: Arc<Certificates>) -> Self {
        Self {
            _browser: None,
            found: Listed::of(fakes),
            certificates,
        }
    }
}
