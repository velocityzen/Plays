//! Plays: checkerboard backgrounds, of two colors, as what's see-through
//! is shown over, and backgrounds scaled to device pixels.

use super::{Background, BackgroundTag, linear_color_stop};
use crate::{Hsla, Pixels};

/// Plays: a checkerboard of squares `square` wide, `even` in its top left
/// corner and every other square from it, `odd` in the rest, as what's
/// see-through is shown over.
pub fn checkerboard(even: impl Into<Hsla>, odd: impl Into<Hsla>, square: Pixels) -> Background {
    Background {
        tag: BackgroundTag::Checkerboard,
        gradient_angle_or_pattern_height: square.0,
        colors: [linear_color_stop(even, 0.), linear_color_stop(odd, 1.)],
        ..Default::default()
    }
}

impl Background {
    /// Plays: the background as it's drawn `scale_factor` device pixels to
    /// a pixel: a checkerboard's squares as wide in device pixels as they
    /// are in pixels.
    pub(crate) fn scale(&self, scale_factor: f32) -> Self {
        let mut background = *self;
        if background.tag == BackgroundTag::Checkerboard {
            background.gradient_angle_or_pattern_height *= scale_factor;
        }
        background
    }
}

#[cfg(test)]
#[path = "tests/checkerboard.rs"]
mod tests;
