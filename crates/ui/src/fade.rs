//! Fading in and out: how far in something is, from 0 (gone) to 1, as it
//! fades in or out from wherever it has got to, and how long the app's
//! panels, menus and tooltips take to as they show and hide (`Fades`),
//! gpui fading its tooltips as set.

use std::time::{Duration, Instant};

use gpui::App;

use super::motion;
use super::theme::motion::{FADE_IN, FADE_OUT};
use test_hooks::Unhooked;

/// How long something takes to fade all the way in, and out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fades {
    pub fade_in: Duration,
    pub fade_out: Duration,
}

impl Fades {
    /// The app's panels, menus and tooltips: quicker in than out, so they
    /// come at once but go gently.
    pub const UI: Self = Self {
        fade_in: FADE_IN,
        fade_out: FADE_OUT,
    };
    /// At once: where motion is reduced (`motion`), and in tests, but for
    /// those of fading.
    pub const NONE: Self = Self::both(Duration::ZERO);

    /// As long each way.
    pub const fn both(over: Duration) -> Self {
        Self {
            fade_in: over,
            fade_out: over,
        }
    }

    /// Make these the app's panels, menus and tooltips'. Only tests set
    /// any but `UI`, so only they keep what's set for `get`.
    pub fn set(self, cx: &mut App) {
        Hooked::set(self, cx);
        Self::get(cx).fade_tooltips(cx);
    }

    /// The app's panels, menus and tooltips', as set; `NONE` where motion
    /// is reduced.
    pub fn get(cx: &App) -> Self {
        if motion::reduced(cx) {
            Self::NONE
        } else {
            Hooked::get(cx)
        }
    }

    /// Have gpui fade its tooltips so.
    pub(crate) fn fade_tooltips(self, cx: &mut App) {
        cx.set_tooltip_fades(self.fade_in, self.fade_out);
    }
}

/// How far something is in, from 0 (gone) to 1, as it fades in or out,
/// at the pace it set off at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fade {
    /// Whether it's fading in, or out.
    shown: bool,
    /// How far in it was as it set off that way, and when, and how long
    /// all the way would take; none before it first does.
    from: f32,
    since: Option<Instant>,
    over: Duration,
}

impl Fade {
    /// All the way in (`shown`) or out, not fading: never having set off,
    /// it's all the way.
    pub const fn new(shown: bool) -> Self {
        Self {
            shown,
            from: 0.,
            since: None,
            over: Duration::ZERO,
        }
    }

    /// Whether it's on its way in, or in.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// How far in it is at `now`.
    pub fn at(&self, now: Instant) -> f32 {
        let since = self
            .since
            .map_or(Duration::MAX, |since| now.saturating_duration_since(since));
        faded(self.from, self.shown, since, self.over)
    }

    /// Fade in, or out, from as far as it's got at `now`, taking `fades`'
    /// time that way all the way.
    pub fn show(&mut self, shown: bool, now: Instant, fades: Fades) {
        if shown != self.shown {
            *self = Self {
                shown,
                from: self.at(now),
                since: Some(now),
                over: if shown { fades.fade_in } else { fades.fade_out },
            };
        }
    }

    /// Whether it's still on its way in or out at `now`.
    pub fn fading(&self, now: Instant) -> bool {
        self.at(now) != if self.shown { 1. } else { 0. }
    }
}

/// How far in something is that set off from `from` toward in (`shown`)
/// or out `elapsed` ago: the whole way takes `over`, and part of it that
/// part; none, at once.
pub fn faded(from: f32, shown: bool, elapsed: Duration, over: Duration) -> f32 {
    let step = if over.is_zero() {
        1.
    } else {
        elapsed.as_secs_f32() / over.as_secs_f32()
    };
    if shown {
        (from + step).min(1.)
    } else {
        (from - step).max(0.)
    }
}

/// The hooks fades call: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// Where the app's fades are kept, for a test to set others.
trait Hooks {
    /// `fades` are set: `UI`, the only fades the app sets.
    fn set(fades: Fades, _cx: &mut App) {
        debug_assert_eq!(fades, Fades::UI, "only tests fade otherwise");
    }

    /// The app's fades: `UI`, which it sets before it opens a window.
    fn get(_cx: &App) -> Fades {
        Fades::UI
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/fade_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/fade.rs"]
mod tests;
