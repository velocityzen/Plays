//! Plays: an image or a surface painted turned, mirrored or cropped, as a
//! `ContentTransform` says.

use std::sync::Arc;

use anyhow::Result;
#[cfg(target_os = "macos")]
use core_video::pixel_buffer::CVPixelBuffer;

use crate::{Bounds, ContentTransform, Corners, Pixels, RenderImage, Upscaling, Window};

impl Window {
    /// Plays: like `paint_image_with_smoothing`, showing the part of the
    /// image `content` picks, turned or mirrored as it says, in `bounds`.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_image_with_content(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: ContentTransform,
    ) -> Result<()> {
        self.paint_image_upscaled(
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            content,
            Upscaling::Smooth,
        )
    }

    /// Plays: like `paint_surface`, showing the part of the surface
    /// `content` picks, turned or mirrored as it says, in `bounds`, scaled
    /// up as `upscaling` says where they're bigger than it.
    #[cfg(target_os = "macos")]
    pub fn paint_surface_with_content(
        &mut self,
        bounds: Bounds<Pixels>,
        image_buffer: CVPixelBuffer,
        content: ContentTransform,
        upscaling: Upscaling,
    ) {
        use crate::PaintSurface;

        self.invalidator.debug_assert_paint();

        let scale_factor = self.scale_factor();
        let bounds = bounds.scale(scale_factor);
        let content_mask = self.content_mask().scale(scale_factor);
        self.next_frame.scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask,
            image_buffer,
            look: crate::SurfaceLook::default(),
            content: content.into(),
            upscaling,
            video: None,
        });
    }
}

#[cfg(test)]
#[path = "tests/content_transform.rs"]
mod tests;
