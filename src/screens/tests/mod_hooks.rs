//! A test's hooks into screens: where it puts the mouse, and the screens
//! it says were looked at.

use std::collections::BTreeSet;

use gpui::{App, Global, Pixels, Point};

use super::{Connected, Hooks, Screen};

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// Where the test put it (`MouseAt`), if it did.
    fn mouse_at(cx: &App) -> Option<(u32, Point<Pixels>)> {
        cx.try_global::<MouseAt>().map(|mouse| (mouse.0, mouse.1))
    }
}

/// Where `with_mouse_at` says the mouse is: on screen `.0`, at `.1` on it.
pub struct MouseAt(pub u32, pub Point<Pixels>);

impl Global for MouseAt {}

/// Take `screens` as the ones last looked at, none showing HDR, as `watch`
/// does.
pub fn remember(screens: Vec<Screen>, cx: &mut App) {
    cx.set_global(Connected {
        screens,
        hdr: BTreeSet::new(),
    });
}
