//! A test's hooks into fades: those it sets are kept, and none are taken
//! till it does.

use std::time::Duration;

use gpui::{App, Global};

use super::{Fades, Hooks};

impl Global for Fades {}

impl Fades {
    /// At once, as tests have them, but for those of fading, and as they
    /// are till set.
    pub const NONE: Self = Self::both(Duration::ZERO);
}

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// Kept, for `get`.
    fn set(fades: Fades, cx: &mut App) {
        cx.set_global(fades);
    }

    /// As set: none till they are.
    fn get(cx: &App) -> Fades {
        cx.try_global::<Fades>().copied().unwrap_or(Fades::NONE)
    }
}
