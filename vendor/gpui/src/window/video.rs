//! Plays: videos painted in a window, which it draws in layers of their
//! own where it can (see PLAYS.md), and the videos it last painted, for
//! tests.

use core_video::pixel_buffer::CVPixelBuffer;

#[cfg(any(test, feature = "test-support"))]
use crate::{Background, point, px, size};
use crate::{Bounds, Content, Pixels, Upscaling, Window};

impl Window {
    /// Plays: like `paint_surface_with_content`, `image_buffer` being the
    /// frame of `video` showing now, drawn as `look` says. Where the window
    /// can, it draws the video's frames in a layer of its own under what it
    /// draws, off the main thread, each as it's due, `video.under` under
    /// them, and leaves a hole here for it; where it can't, it draws
    /// `image_buffer` here, as a surface (see PLAYS.md). A `Content` with a
    /// `SphereView` shows that view of it, filling `bounds`.
    pub fn paint_video(
        &mut self,
        bounds: Bounds<Pixels>,
        image_buffer: CVPixelBuffer,
        look: crate::SurfaceLook,
        content: impl Into<Content>,
        upscaling: Upscaling,
        video: crate::Video,
    ) {
        use crate::PaintSurface;

        self.invalidator.debug_assert_paint();

        let scale_factor = self.scale_factor();
        let opacity = self.element_opacity();
        let bounds = bounds.scale(scale_factor);
        let content_mask = self.content_mask().scale(scale_factor);
        let video = crate::Video {
            under: (video.under).map(|under| under.opacity(opacity).scale(scale_factor)),
            ..video
        };
        self.next_frame.scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask,
            image_buffer,
            look,
            content: content.into(),
            upscaling,
            video: Some(video),
        });
    }

    /// Plays: the videos the window painted last, for tests: each one's
    /// bounds, its feed's key and what it's drawn over.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_videos(&self) -> Vec<(Bounds<Pixels>, usize, Option<Background>)> {
        let scale_factor = self.scale_factor();
        self.rendered_frame
            .scene
            .surfaces
            .iter()
            .filter_map(|surface| {
                let video = surface.video.as_ref()?;
                let bounds = surface.bounds;
                let bounds = Bounds::new(
                    point(
                        px(bounds.origin.x.0 / scale_factor),
                        px(bounds.origin.y.0 / scale_factor),
                    ),
                    size(
                        px(bounds.size.width.0 / scale_factor),
                        px(bounds.size.height.0 / scale_factor),
                    ),
                );
                Some((bounds, video.key(), video.under))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
