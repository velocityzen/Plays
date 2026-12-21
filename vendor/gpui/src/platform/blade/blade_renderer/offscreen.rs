//! Plays: scenes drawn with blade into a texture of its own, with no
//! window, and read back, for `OffscreenRenderer`.

use std::sync::Arc;

use blade_graphics as gpu;

use super::{BladeContext, BladeRenderer, RenderingParameters};
use crate::{DevicePixels, PlatformAtlas, Scene, Size};

/// Draws scenes into a texture of its own, with no window, and
/// reads them back, for `OffscreenRenderer`.
pub(crate) struct BladeOffscreen {
    /// Read by the tests of what it draws with.
    pub(super) renderer: BladeRenderer,
    target: Option<OffscreenTarget>,
}

/// What a `BladeOffscreen` draws into, and where it's read back to.
struct OffscreenTarget {
    texture: gpu::Texture,
    view: gpu::TextureView,
    readback: gpu::Buffer,
    size: gpu::Extent,
}

impl BladeOffscreen {
    const FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;
    const PIXEL_BYTES: u32 = 8;

    pub(crate) fn new() -> anyhow::Result<Self> {
        let context = BladeContext::offscreen()?;
        let surface_config = gpu::SurfaceConfig {
            size: gpu::Extent {
                width: 1,
                height: 1,
                depth: 1,
            },
            usage: gpu::TextureUsage::TARGET | gpu::TextureUsage::COPY,
            display_sync: gpu::DisplaySync::Recent,
            color_space: gpu::ColorSpace::Srgb,
            allow_exclusive_full_screen: false,
            transparent: true,
        };
        let target_info = gpu::SurfaceInfo {
            format: Self::FORMAT,
            alpha: gpu::AlphaMode::PreMultiplied,
        };
        let mut renderer = BladeRenderer::with_target(&context, None, surface_config, target_info);
        // Plays: glyphs as they're rasterized, not corrected for gamma and
        // contrast as a window's text is for the screen: what's drawn off
        // screen is laid over video, as the CPU's raster lays text.
        renderer.rendering_parameters.gamma_ratios = RenderingParameters::get_gamma_ratios(1.0);
        renderer.rendering_parameters.grayscale_enhanced_contrast = 0.0;
        Ok(Self {
            renderer,
            target: None,
        })
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.atlas.clone()
    }

    /// Draw `scene` into a texture `size` big, cleared first, and copy it
    /// back, waiting till it's done.
    pub(crate) fn render(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        anyhow::ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "nothing to draw into at {size:?}"
        );
        let extent = gpu::Extent {
            width: size.width.0 as u32,
            height: size.height.0 as u32,
            depth: 1,
        };
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.size != extent)
        {
            self.renderer.update_drawable_size(size);
            self.renderer.wait_for_gpu();
            self.destroy_target();
            self.target = Some(self.create_target(extent));
        }
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let (texture, view, readback) = (target.texture, target.view, target.readback);

        let renderer = &mut self.renderer;
        renderer.start_frame(scene);
        renderer.command_encoder.init_texture(texture);
        renderer.encode(scene, texture, view);
        {
            let mut transfer = renderer.command_encoder.transfer("offscreen readback");
            transfer.copy_texture_to_buffer(
                gpu::TexturePiece {
                    texture,
                    mip_level: 0,
                    array_layer: 0,
                    origin: [0; 3],
                },
                readback.into(),
                extent.width * Self::PIXEL_BYTES,
                extent,
            );
        }
        renderer.finish_frame();
        renderer.wait_for_gpu();
        Ok(())
    }

    /// The pixels it last drew, row by row, as half floats: red, green,
    /// blue and alpha.
    pub(crate) fn read(&self, halves: &mut Vec<u16>) {
        halves.clear();
        let Some(target) = &self.target else {
            return;
        };
        let count = (target.size.width * target.size.height * 4) as usize;
        // SAFETY: the readback buffer is mapped, holds `count` halves, and
        // the GPU is done writing it: `render` waits for it.
        let drawn =
            unsafe { std::slice::from_raw_parts(target.readback.data() as *const u16, count) };
        halves.extend_from_slice(drawn);
    }

    /// The context it draws with.
    pub(crate) fn context(&self) -> &Arc<gpu::Context> {
        &self.renderer.gpu
    }

    /// What it last drew, if it has.
    pub(crate) fn target(&self) -> Option<gpu::TextureView> {
        self.target.as_ref().map(|target| target.view)
    }

    fn create_target(&self, size: gpu::Extent) -> OffscreenTarget {
        let gpu = &self.renderer.gpu;
        let texture = gpu.create_texture(gpu::TextureDesc {
            name: "offscreen",
            format: Self::FORMAT,
            size,
            array_layer_count: 1,
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            // Plays: read by passes of one's own too (`target`).
            usage: gpu::TextureUsage::TARGET
                | gpu::TextureUsage::COPY
                | gpu::TextureUsage::RESOURCE,
            external: None,
        });
        let view = gpu.create_texture_view(
            texture,
            gpu::TextureViewDesc {
                name: "offscreen view",
                format: Self::FORMAT,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        let readback = gpu.create_buffer(gpu::BufferDesc {
            name: "offscreen readback",
            size: u64::from(size.width * size.height * Self::PIXEL_BYTES),
            memory: gpu::Memory::Shared,
        });
        OffscreenTarget {
            texture,
            view,
            readback,
            size,
        }
    }

    fn destroy_target(&mut self) {
        if let Some(target) = self.target.take() {
            let gpu = &self.renderer.gpu;
            gpu.destroy_texture_view(target.view);
            gpu.destroy_texture(target.texture);
            gpu.destroy_buffer(target.readback);
        }
    }
}

impl Drop for BladeOffscreen {
    fn drop(&mut self) {
        self.renderer.destroy();
        self.destroy_target();
    }
}

#[cfg(test)]
#[path = "tests/offscreen.rs"]
mod tests;
