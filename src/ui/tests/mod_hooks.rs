//! A test's hooks into the UI: the time it goes by.

use std::time::Instant;

use gpui::App;

use super::Hooks;

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// The executor's clock, which moves on only as far as the test moves
    /// it.
    fn now(cx: &App) -> Instant {
        cx.background_executor().now()
    }
}
