//! A test's hooks into a palette's view: how many times it's rendered, and
//! what it shows.

use super::{Hooks, Palette, PaletteView};

/// A test's hooks: what it counts.
#[derive(Default)]
pub(crate) struct Hooked {
    pub renders: usize,
}

impl Hooks for Hooked {
    /// Counted.
    fn rendering(&mut self) {
        self.renders += 1;
    }
}

impl PaletteView {
    /// What it shows and where it is.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }
}
