//! Plays: a window whose decorations the app draws, rounded within its
//! inset (see `Window::set_client_corner_radius`): what blade draws on it
//! is clipped to its shape.

use super::BladeRenderer;
use crate::{Bounds, Corners, ScaledPixels};

impl BladeRenderer {
    /// Clip what's drawn on the window to `shape` with `radii`, in
    /// device pixels, where the app draws its own decorations with rounded
    /// corners; zero radii clip nothing. Shadows aren't clipped, so the
    /// window's own shows under its corners.
    pub fn set_window_shape(&mut self, shape: Bounds<ScaledPixels>, radii: Corners<ScaledPixels>) {
        self.window_shape = [
            shape.origin.x.0,
            shape.origin.y.0,
            shape.size.width.0,
            shape.size.height.0,
        ];
        self.window_radii = [
            radii.top_left.0,
            radii.top_right.0,
            radii.bottom_right.0,
            radii.bottom_left.0,
        ];
    }
}

#[cfg(test)]
#[path = "tests/window_shape.rs"]
mod tests;
