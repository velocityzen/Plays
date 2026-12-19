//! Plays: what a window paints clipped to a shape (see `ClipShape`), and
//! the shapes it last drew, for tests.

use crate::{Pixels, Point, Window};
#[cfg(any(test, feature = "test-support"))]
use crate::{ScaledPixels, px};

impl Window {
    /// Invoke `f`, whose quads, glyphs, emoji, SVGs and images show
    /// only within a shape, or (`inverse`) only outside it: closed contours
    /// of straight `edges`, in window coordinates, filled as libass fills a
    /// drawing (see `ClipShape`). Within another, it's clipped to both.
    /// Underlines, shadows, paths and surfaces aren't clipped to it.
    /// This method should only be called as part of the paint phase of
    /// element drawing.
    pub fn with_clip_shape<R>(
        &mut self,
        edges: impl IntoIterator<Item = [Point<Pixels>; 2]>,
        inverse: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let scale_factor = self.scale_factor();
        let shape = crate::painter::push_clip_shape(
            &mut self.next_frame.scene,
            edges,
            inverse,
            self.clip_shape,
            scale_factor,
        );
        let outer = std::mem::replace(&mut self.clip_shape, shape);
        let result = f(self);
        self.clip_shape = outer;
        result
    }

    /// The clip shapes the window drew last, for tests: each one's
    /// edges, whether it's inverse, how many quads and sprites were clipped
    /// to it, and which of them it's within, if it is.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_clip_shapes(
        &self,
    ) -> Vec<(Vec<[Point<Pixels>; 2]>, bool, usize, Option<usize>)> {
        let scale_factor = self.scale_factor();
        let scene = &self.rendered_frame.scene;
        let glyphs = scene
            .monochrome_sprites
            .iter()
            .map(|sprite| sprite.clip_shape);
        let images = scene
            .polychrome_sprites
            .iter()
            .map(|sprite| sprite.clip_shape);
        let quads = scene.quads.iter().map(|quad| quad.clip_shape);
        let shapes = quads.chain(glyphs).chain(images);
        let mut clipped = vec![0; scene.clip_shapes.len()];
        for shape in shapes.filter(|shape| *shape != 0) {
            clipped[shape as usize - 1] += 1;
        }
        let unscale = |point: Point<ScaledPixels>| {
            crate::point(px(point.x.0 / scale_factor), px(point.y.0 / scale_factor))
        };
        scene
            .clip_shapes
            .iter()
            .zip(clipped)
            .map(|(shape, clipped)| {
                let edges = &scene.clip_edges[shape.start as usize..][..shape.count as usize];
                let edges = edges
                    .iter()
                    .map(|edge| [unscale(edge.from), unscale(edge.to)])
                    .collect();
                let within = (shape.outer as usize).checked_sub(1);
                (edges, shape.inverse != 0, clipped, within)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/clip_shape.rs"]
mod tests;
