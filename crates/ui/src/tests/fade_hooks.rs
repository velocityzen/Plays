//! A test's hooks into fades: those it sets are kept, and none are taken
//! till it does.

use gpui::{App, Global};

use super::{Fades, Hooks};

impl Global for Fades {}

/// A test's hooks.
pub struct Hooked;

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
