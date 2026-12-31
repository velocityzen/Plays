//! Plays: two fingers on a touchpad that go apart or together. Wayland and
//! X11 say how far apart they are against where they started; gpui's events
//! say how much that changed.

use crate::TouchPhase;

/// How far apart the fingers of a pinch are, against where they started.
#[derive(Default)]
pub(crate) enum Pinch {
    /// No fingers pinch.
    #[default]
    None,
    /// They are `0` times as far apart.
    At(f32),
}

impl Pinch {
    /// The fingers are down.
    pub(crate) fn begin(&mut self) -> (TouchPhase, f32) {
        *self = Self::At(1.);
        (TouchPhase::Started, 0.)
    }

    /// They are now `scale` times as far apart as they were at the start:
    /// by how much that changed. Nothing, if no pinch started here, or for
    /// a scale that can't be.
    pub(crate) fn update(&mut self, scale: f32) -> Option<(TouchPhase, f32)> {
        let Self::At(last) = self else {
            return None;
        };
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let delta = scale / std::mem::replace(last, scale) - 1.;
        Some((TouchPhase::Moved, delta))
    }

    /// They lifted, or the system took the pinch for itself.
    pub(crate) fn end(&mut self) -> Option<(TouchPhase, f32)> {
        match std::mem::take(self) {
            Self::None => None,
            Self::At(_) => Some((TouchPhase::Ended, 0.)),
        }
    }
}

#[cfg(test)]
#[path = "tests/pinch.rs"]
mod tests;
