//! Plays: superellipse corners (see `Styled::superellipse`) for a quad
//! or an image painted directly.

use std::sync::Arc;

use anyhow::Result;

use crate::{Bounds, ContentTransform, Corners, PaintQuad, Pixels, RenderImage, Window};

impl PaintQuad {
    /// Plays: sets how far the rounded corners are superellipses rather than
    /// circular arcs, from 0 (circular) to 1.
    pub fn corner_smoothing(self, corner_smoothing: f32) -> Self {
        PaintQuad {
            corner_smoothing: corner_smoothing.clamp(0., 1.),
            ..self
        }
    }

    /// Plays: sets the corner radii, with the corners drawn as superellipses
    /// the way `Styled::superellipse` draws them.
    pub fn superellipse(self, corner_radii: impl Into<Corners<Pixels>>) -> Self {
        self.corner_radii(corner_radii)
            .corner_smoothing(crate::styled::SUPERELLIPSE_SMOOTHING)
    }
}

impl Window {
    /// Plays: like `paint_image`, with the rounded corners as far
    /// superellipses rather than circular arcs as `corner_smoothing` says,
    /// from 0 (circular) to 1, the way `PaintQuad::corner_smoothing` draws
    /// them.
    pub fn paint_image_with_smoothing(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
    ) -> Result<()> {
        self.paint_image_with_content(
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            ContentTransform::IDENTITY,
        )
    }
}

#[cfg(test)]
#[path = "tests/superellipse.rs"]
mod tests;
