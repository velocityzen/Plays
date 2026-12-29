//! Plays: scenes drawn into a texture with the renderer windows draw with,
//! Metal on macOS and Blade elsewhere, but with no window: what's painted
//! into a `ScenePainter`, as a window's elements paint, for pictures of
//! what Plays shows on screen, laid over video frames, say.

use std::sync::Arc;

use anyhow::Result;

use crate::{
    DevicePixels, PlatformAtlas, PlatformOffscreen, RenderImage, RenderImageParams, ScenePainter,
    Size, TextSystem,
};

/// Draws what a `ScenePainter` paints into a texture, with the renderer a
/// window draws with but no window. It's made and used on any thread, and
/// kept to draw again: its pipelines are made once, its glyphs and images
/// kept in its atlas from one render to the next.
pub struct OffscreenRenderer {
    platform: PlatformOffscreen,
    /// What it last drew, read back as half floats.
    halves: Vec<u16>,
}

impl OffscreenRenderer {
    /// One drawing with the GPU windows draw with, or why there's none.
    pub fn new() -> Result<Self> {
        Ok(Self {
            platform: PlatformOffscreen::new()?,
            halves: Vec::new(),
        })
    }

    /// A painter for a scene `size` device pixels big, each pixel
    /// `scale_factor` of them, its glyphs laid out by `text_system` and
    /// rasterized into this renderer's atlas.
    pub fn painter(
        &self,
        text_system: Arc<TextSystem>,
        size: Size<DevicePixels>,
        scale_factor: f32,
    ) -> ScenePainter {
        ScenePainter::new(
            self.platform.sprite_atlas(),
            text_system,
            size,
            scale_factor,
        )
    }

    /// Draw what `painter` painted into a texture its size, cleared first:
    /// each pixel's color in extended sRGB, as a window shows it,
    /// premultiplied by its alpha, how much of what it's laid over it
    /// covers.
    pub fn render(&mut self, mut painter: ScenePainter) -> Result<()> {
        painter.scene.finish();
        self.platform.render(&painter.scene, painter.size)
    }

    /// The pixels it last drew, row by row: red, green, blue and alpha.
    pub fn read(&mut self, pixels: &mut Vec<[f32; 4]>) {
        self.platform.read(&mut self.halves);
        pixels.clear();
        pixels.extend(
            self.halves
                .chunks_exact(4)
                .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(half_to_f32)),
        );
    }

    /// Let go of `image`'s frames, kept from one render to the next while
    /// they're painted.
    pub fn drop_image(&self, image: &RenderImage) {
        drop_frames(&*self.platform.sprite_atlas(), image);
    }
}

/// Remove `image`'s frames from `atlas`.
pub(crate) fn drop_frames(atlas: &dyn PlatformAtlas, image: &RenderImage) {
    for frame_index in 0..image.frame_count() {
        atlas.remove(
            &RenderImageParams {
                image_id: image.id,
                frame_index,
            }
            .into(),
        );
    }
}

#[cfg(target_os = "macos")]
impl OffscreenRenderer {
    /// The Metal device it draws with, for passes of one's own over what
    /// it draws.
    pub fn metal_device(&self) -> &metal::DeviceRef {
        self.platform.device()
    }

    /// What it last drew, on its device: each pixel's color in extended
    /// sRGB, premultiplied by its alpha, in half floats; `None` before it
    /// has drawn. It's drawn into again by the next render.
    pub fn metal_texture(&self) -> Option<&metal::TextureRef> {
        self.platform.target()
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
impl OffscreenRenderer {
    /// The Blade context it draws with, for passes of one's own over what
    /// it draws.
    pub fn blade_context(&self) -> &Arc<blade_graphics::Context> {
        self.platform.context()
    }

    /// What it last drew, on its context, to be read: each pixel's color in
    /// extended sRGB, premultiplied by its alpha, in half floats; `None`
    /// before it has drawn. It's drawn into again by the next render.
    pub fn blade_texture(&self) -> Option<blade_graphics::TextureView> {
        self.platform.target()
    }
}

/// It's made and used off the main thread.
const _: fn() = sendable::<OffscreenRenderer>;
fn sendable<T: Send>() {}

/// An IEEE half float as an f32.
pub(crate) fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = ((bits >> 10) & 0x1f) as i32;
    let mantissa = (bits & 0x3ff) as f32;
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}
