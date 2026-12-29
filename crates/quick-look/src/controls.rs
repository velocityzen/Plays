//! When a preview plays by itself, and when its controls show.

use std::time::{Duration, Instant};

/// How long the controls stay after the pointer rests or leaves.
pub const LINGER: Duration = Duration::from_secs(2);

/// The modes of a preview in the panel, which the space key opens: in its
/// window, and on the full screen. A view in the window of an app has mode 0,
/// and a small view, as in the columns of Finder, has mode 1.
const PANEL: i32 = 5;
const FULL_SCREEN: i32 = 3;
/// The width that the panel gives a preview at least.
const PANEL_WIDTH: f64 = 360.0;

/// Returns `true` if a preview plays as soon as it shows, in Quick Look's mode
/// `mode`, and `width` points wide.
///
/// Only the panel plays, also on the full screen. In the columns of a Finder
/// window, a file would play each time that the user selects it. If the mode
/// is not known, the width decides.
pub fn plays_by_itself(mode: Option<i32>, width: f64) -> bool {
    mode.map_or(width >= PANEL_WIDTH, |mode| {
        matches!(mode, PANEL | FULL_SCREEN)
    })
}

/// Decides when the controls over a video show.
///
/// They show while the video is paused, while the pointer is over them, and
/// for a short time after the pointer moved.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    /// When the pointer last moved over the preview.
    moved: Instant,
    pointer: Pointer,
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// Over the controls.
    Controls,
    /// Over the picture, or outside the preview.
    Elsewhere,
}

impl Fade {
    /// Creates the state for a preview that opens at `now`. The controls show
    /// for a short time first.
    pub fn new(now: Instant) -> Self {
        Self {
            moved: now,
            pointer: Pointer::Elsewhere,
        }
    }

    /// Reports that the pointer moved at `now`, and where it is.
    pub fn pointer_moved(&mut self, pointer: Pointer, now: Instant) {
        self.moved = now;
        self.pointer = pointer;
    }

    /// Reports that the pointer left the preview.
    pub fn pointer_left(&mut self) {
        self.pointer = Pointer::Elsewhere;
    }

    /// Returns `true` if the controls show at `now`.
    pub fn is_shown(&self, playing: bool, now: Instant) -> bool {
        !playing
            || self.pointer == Pointer::Controls
            || now.saturating_duration_since(self.moved) < LINGER
    }
}

#[cfg(test)]
#[path = "tests/controls.rs"]
mod tests;
