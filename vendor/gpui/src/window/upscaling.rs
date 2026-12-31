//! Plays: an image painted scaled up as an `Upscaling` says, and how the
//! window last scaled up what it drew, for tests.

use std::sync::Arc;

use anyhow::Result;

use crate::{Bounds, Content, Corners, Pixels, RenderImage, Upscaling, Window};

impl Window {
    /// Plays: like `paint_image_with_content`, scaled up as `upscaling`
    /// says where `bounds` are bigger than the image. A `Content` with a
    /// `SphereView` shows that view of it, filling `bounds`.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_image_upscaled(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        data: Arc<RenderImage>,
        frame_index: usize,
        grayscale: bool,
        content: impl Into<Content>,
        upscaling: Upscaling,
    ) -> Result<()> {
        self.invalidator.debug_assert_paint();
        self.brush().image(
            bounds,
            corner_radii,
            corner_smoothing,
            data,
            frame_index,
            grayscale,
            content.into(),
            upscaling,
        )
    }

    /// Plays: how the window last scaled up the video frames it drew, and
    /// then the images, for tests, each as it drew them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_upscalings(&self) -> (Vec<Upscaling>, Vec<Upscaling>) {
        let scene = &self.rendered_frame.scene;
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let surfaces = scene
            .surfaces
            .iter()
            .map(|surface| surface.upscaling)
            .collect();
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "freebsd")))]
        let surfaces = Vec::new();
        let images = scene
            .polychrome_sprites
            .iter()
            .map(|sprite| match sprite.upscaling {
                1 => Upscaling::Sharp,
                2 => Upscaling::Nearest,
                _ => Upscaling::Smooth,
            })
            .collect();
        (surfaces, images)
    }
}

#[cfg(test)]
#[path = "tests/upscaling.rs"]
mod tests;
