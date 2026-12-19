//! Plays: holes painted in a window, which clear what's drawn under them
//! to see through, and the holes the window last drew, for tests.

use crate::{Bounds, Corners, Pixels, Window};
#[cfg(any(test, feature = "test-support"))]
use crate::{point, px, size};

impl Window {
    /// Plays: clear `bounds`, rounded by `corner_radii`, to see through:
    /// what's drawn under it is taken away, as much as it covers each pixel
    /// (and the element's opacity), leaving it clear. In a window whose
    /// background isn't opaque (`set_background_appearance`), what's behind
    /// the window shows there, and through what's drawn on it as much as
    /// that is see-through.
    ///
    /// This method should only be called as part of the paint phase of element drawing.
    pub fn paint_hole(&mut self, bounds: Bounds<Pixels>, corner_radii: Corners<Pixels>) {
        self.invalidator.debug_assert_paint();
        self.brush().hole(bounds, corner_radii);
    }

    /// Plays: the holes the window drew last, for tests: each one's
    /// bounds.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_holes(&self) -> Vec<Bounds<Pixels>> {
        let scale_factor = self.scale_factor();
        self.rendered_frame
            .scene
            .holes
            .iter()
            .map(|hole| {
                let bounds = hole.bounds;
                Bounds::new(
                    point(
                        px(bounds.origin.x.0 / scale_factor),
                        px(bounds.origin.y.0 / scale_factor),
                    ),
                    size(
                        px(bounds.size.width.0 / scale_factor),
                        px(bounds.size.height.0 / scale_factor),
                    ),
                )
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/hole.rs"]
mod tests;
