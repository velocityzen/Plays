//! A test's hooks into Chromecast casting: fake devices, as if found.

use std::sync::Arc;

use super::{ChromecastTarget, Hooks};
use crate::cast::Certificates;

/// A test's hooks: its fakes.
#[derive(Default)]
pub(crate) struct Hooked {
    fakes: Vec<::chromecast::Device>,
}

impl Hooks for Hooked {
    /// The test's fakes.
    fn found(&self) -> Vec<::chromecast::Device> {
        self.fakes.clone()
    }
}

impl ChromecastTarget {
    /// These fake devices, as if found, known by the certificates
    /// `certificates` keep.
    pub fn with(fakes: Vec<::chromecast::Device>, certificates: Arc<Certificates>) -> Self {
        Self {
            browser: None,
            certificates,
            hooks: Hooked { fakes },
        }
    }
}
