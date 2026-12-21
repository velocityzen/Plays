//! Plays: what a window paints through a projection (see `Projection`),
//! and the projections and sprites it last drew, for tests.

#[cfg(any(test, feature = "test-support"))]
use crate::{Bounds, Pixels, ScaledPixels, point, px, size};
use crate::{Projection, Window};

impl Window {
    /// Invoke `f`, whose glyphs, emoji, SVGs and images are drawn
    /// through `projection`, in window coordinates, and then the one this
    /// is within, if any (see `Projection`). What else it paints is painted
    /// as it is. This method should only be called as part of the paint
    /// phase of element drawing.
    pub fn with_projection<R>(
        &mut self,
        projection: Projection,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let scale_factor = self.scale_factor();
        let within = crate::painter::push_projection(
            &mut self.next_frame.scene,
            self.projection,
            projection,
            scale_factor,
        );
        let outer = std::mem::replace(&mut self.projection, within);
        let result = f(self);
        self.projection = outer;
        result
    }

    /// Glyphs and images painted now are drawn through a
    /// `Projection`, and may show other than where they're painted.
    pub fn projected(&self) -> bool {
        self.projection.0 != 0
    }

    /// The projections the window drew last, for tests: each one's
    /// matrix, in logical pixels, and its floor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_projections(&self) -> Vec<([[f32; 3]; 3], f32)> {
        let scale_factor = self.scale_factor();
        self.rendered_frame
            .scene
            .projections
            .iter()
            .map(|projection| {
                let [[a, b, c, _], [d, e, f, _], [g, h, i, _]] = projection.rows;
                let matrix = [
                    [a, b, c / scale_factor],
                    [d, e, f / scale_factor],
                    [g * scale_factor, h * scale_factor, i],
                ];
                (matrix, projection.least)
            })
            .collect()
    }

    /// The glyphs and images the window drew last, for tests: each
    /// one's bounds, and which of its projections it's drawn through, if
    /// any.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_sprites(&self) -> Vec<(Bounds<Pixels>, Option<usize>)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        let scene = &self.rendered_frame.scene;
        let glyphs = scene
            .monochrome_sprites
            .iter()
            .map(|sprite| (sprite.bounds, sprite.projection));
        let images = scene
            .polychrome_sprites
            .iter()
            .map(|sprite| (sprite.bounds, sprite.projection));
        glyphs
            .chain(images)
            .map(|(bounds, projection)| {
                let bounds = Bounds::new(
                    point(unscale(bounds.origin.x), unscale(bounds.origin.y)),
                    size(unscale(bounds.size.width), unscale(bounds.size.height)),
                );
                (bounds, (projection as usize).checked_sub(1))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/projection.rs"]
mod tests;
