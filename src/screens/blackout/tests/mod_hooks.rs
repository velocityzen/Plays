//! A test's reads of the screens blacked out: whether something looks at
//! what to cover, and what is covered.

use gpui::App;

use super::{Area, Blackout};

/// Whether something looks at what to cover.
pub fn watching(cx: &App) -> bool {
    cx.try_global::<Blackout>()
        .is_some_and(|blackout| blackout.watching)
}

/// The screens covered now.
pub fn covered(cx: &App) -> Vec<Area> {
    cx.try_global::<Blackout>()
        .map(|blackout| blackout.covered.clone())
        .unwrap_or_default()
}
