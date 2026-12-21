//! Plays: a window's frames, for tests: the quads and paths it drew last,
//! in pixels, and what it asked to do next frame, done as the platform
//! would.

use crate::{App, Background, Bounds, Pixels, ScaledPixels, Window, point, px, size};

impl Window {
    /// Does what the window asked to do next frame, as the platform
    /// would, for tests, as the test platform never asks for a frame:
    /// whether it asked anything.
    pub fn run_next_frame(&mut self, cx: &mut App) -> bool {
        let callbacks = self.next_frame_callbacks.take();
        let asked = !callbacks.is_empty();
        for callback in callbacks {
            callback(self, cx);
        }
        asked
    }

    /// The paths the window drew last, for tests: each one's bounds
    /// and color.
    pub fn painted_paths(&self) -> Vec<(Bounds<Pixels>, Background)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        self.rendered_frame
            .scene
            .paths
            .iter()
            .map(|path| {
                let bounds = path.bounds;
                let bounds = Bounds::new(
                    point(unscale(bounds.origin.x), unscale(bounds.origin.y)),
                    size(unscale(bounds.size.width), unscale(bounds.size.height)),
                );
                (bounds, path.color)
            })
            .collect()
    }

    /// The quads the window drew last, for tests: each one's bounds
    /// and background.
    pub fn painted_quads(&self) -> Vec<(Bounds<Pixels>, Background)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        self.rendered_frame
            .scene
            .quads
            .iter()
            .map(|quad| {
                let bounds = quad.bounds;
                let bounds = Bounds::new(
                    point(unscale(bounds.origin.x), unscale(bounds.origin.y)),
                    size(unscale(bounds.size.width), unscale(bounds.size.height)),
                );
                (bounds, quad.background)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/test_frames.rs"]
mod tests;
