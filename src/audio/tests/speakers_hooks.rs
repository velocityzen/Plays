//! A test's hooks into the speakers: fake receivers, as if found.

use std::sync::Arc;

use parking_lot::Mutex;

use super::{Hooks, Speakers};
use crate::cast::Pairings;

/// A test's hooks: its fakes, which it may change.
#[derive(Default)]
pub(crate) struct Hooked {
    fakes: Mutex<Vec<airplay::Device>>,
}

impl Hooks for Hooked {
    /// The test's fakes, as they are now.
    fn found(&self) -> Vec<airplay::Device> {
        self.fakes.lock().clone()
    }
}

impl Speakers {
    /// These fake receivers, as if found.
    pub fn with(fakes: Vec<airplay::Device>, pairings: Arc<Pairings>) -> Self {
        Self {
            browser: None,
            found: Mutex::default(),
            pairings,
            held: Mutex::default(),
            hooks: Hooked {
                fakes: Mutex::new(fakes),
            },
        }
    }

    /// These are found now instead.
    pub fn set_fakes(&self, fakes: Vec<airplay::Device>) {
        *self.hooks.fakes.lock() = fakes;
    }
}
