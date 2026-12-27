//! Fades between hidden and visible.
//!
//! A [`Fade`] calculates the opacity of one element, from 0 (hidden) to 1. A
//! [`Crossfade`] replaces the content of one place step by step. [`Fades`] has
//! the durations for the panels, menus and tooltips of the app.
//!
//! These types only calculate. The caller draws the element with the opacity,
//! and requests new frames while the fade runs.

use std::time::{Duration, Instant};

use gpui::App;

use super::motion;
use super::theme::motion::{FADE_IN, FADE_OUT};
use test_hooks::Unhooked;

/// The durations of a full fade in each direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fades {
    /// The time from hidden to fully visible.
    pub fade_in: Duration,
    /// The time from fully visible to hidden.
    pub fade_out: Duration,
}

impl Fades {
    /// The durations for panels, menus and tooltips: 100 ms in and 200 ms out.
    pub const UI: Self = Self {
        fade_in: FADE_IN,
        fade_out: FADE_OUT,
    };
    /// No fades: everything changes immediately. This applies if motion is
    /// reduced, and is the default in tests.
    pub const NONE: Self = Self::both(Duration::ZERO);

    /// Creates fades with the same duration in both directions.
    pub const fn both(over: Duration) -> Self {
        Self {
            fade_in: over,
            fade_out: over,
        }
    }

    /// Sets the durations for the panels, menus and tooltips of the app.
    ///
    /// Call this once when the app starts, with [`Fades::UI`]. Without it,
    /// gpui shows and hides tooltips immediately. Only tests can set other
    /// values.
    pub fn set(self, cx: &mut App) {
        Hooked::set(self, cx);
        Self::get(cx).fade_tooltips(cx);
    }

    /// Returns the durations for the panels, menus and tooltips of the app.
    ///
    /// Returns [`Fades::NONE`] if motion is reduced (see [`motion::reduced`]).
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

/// The fade of one element, which can change direction at any time.
///
/// A fade keeps the speed that it had when it started. The default is a hidden
/// element.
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
    /// Creates a fade that is already complete: fully visible if `shown` is
    /// `true`, otherwise hidden.
    pub const fn new(shown: bool) -> Self {
        Self {
            shown,
            from: 0.,
            since: None,
            over: Duration::ZERO,
        }
    }

    /// Returns `true` if the element is visible or fades in. Returns `false`
    /// if it is hidden or fades out.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Returns the opacity at the time `now`, from 0 (hidden) to 1.
    pub fn at(&self, now: Instant) -> f32 {
        let since = self
            .since
            .map_or(Duration::MAX, |since| now.saturating_duration_since(since));
        faded(self.from, self.shown, since, self.over)
    }

    /// Starts to fade in or out from the current opacity.
    ///
    /// `fades` gives the duration of a full fade. A fade from a point in
    /// between takes only a part of it. The call has no effect if the fade
    /// already goes in this direction.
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

    /// Returns `true` if the fade is not complete at the time `now`.
    pub fn is_fading(&self, now: Instant) -> bool {
        self.at(now) != if self.shown { 1. } else { 0. }
    }
}

/// A place that shows one item after another.
///
/// Each new item fades in over the item before it. After the new item is fully
/// visible, the items under it are covered, and the caller can remove them
/// with [`take_covered`](Self::take_covered).
#[derive(Debug)]
pub struct Crossfade<T> {
    /// From the bottom up, the last the one that shows from now on.
    layers: Vec<(T, Fade)>,
}

impl<T> Default for Crossfade<T> {
    /// Nothing shows.
    fn default() -> Self {
        Self { layers: Vec::new() }
    }
}

impl<T> Crossfade<T> {
    /// Shows a new item, which fades in during `over`. The first item shows
    /// immediately.
    pub fn show(&mut self, next: T, now: Instant, over: Duration) {
        let mut fade = Fade::new(self.layers.is_empty());
        fade.show(true, now, Fades::both(over));
        self.layers.push((next, fade));
    }

    /// Returns the newest item, or `None` if nothing shows.
    pub fn last(&self) -> Option<&T> {
        self.layers.last().map(|(last, _)| last)
    }

    /// Returns the items with their opacity at the time `now`, from the bottom
    /// to the top.
    pub fn at(&self, now: Instant) -> impl DoubleEndedIterator<Item = (&T, f32)> {
        self.layers
            .iter()
            .map(move |(shown, fade)| (shown, fade.at(now)))
    }

    /// Returns `true` if the newest item still fades in at the time `now`.
    pub fn is_fading(&self, now: Instant) -> bool {
        self.layers
            .last()
            .is_some_and(|(_, fade)| fade.is_fading(now))
    }

    /// Removes and returns the items that a fully visible item covers at the
    /// time `now`.
    pub fn take_covered(&mut self, now: Instant) -> Vec<T> {
        let covered = (self.layers.iter()).rposition(|(_, fade)| !fade.is_fading(now));
        let gone = self.layers.drain(..covered.unwrap_or(0));
        gone.map(|(gone, _)| gone).collect()
    }

    /// Removes and returns all items, so that nothing shows.
    pub fn take(&mut self) -> Vec<T> {
        self.layers.drain(..).map(|(gone, _)| gone).collect()
    }
}

/// Returns the opacity of an element some time after its fade started.
///
/// - `from` is the opacity at the start, from 0 to 1.
/// - `shown` is `true` to fade in, and `false` to fade out.
/// - `elapsed` is the time since the start.
/// - `over` is the duration of a full fade. If it is zero, the fade is
///   complete immediately.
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
