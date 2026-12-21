//! Plays: scenes drawn with Metal into a texture, with no window, and read
//! back, for `OffscreenRenderer`.

use std::{ffi::c_void, sync::Arc};

use anyhow::Result;
use parking_lot::Mutex;

use super::{DRAWABLE_FORMAT, InstanceBufferPool, MetalRenderer, default_device};
use crate::{DevicePixels, PlatformAtlas, Scene, Size};

/// Draws scenes into a texture, with no window: what an
/// `OffscreenRenderer` draws with on macOS.
pub(crate) struct MetalOffscreen {
    renderer: MetalRenderer,
    /// What it draws into, made again for each size.
    target: Option<metal::Texture>,
}

// SAFETY: the renderer's Metal objects are Send; its CoreVideo texture
// cache, the one part that isn't, is a CoreFoundation object, which may be
// released on any thread, and which it uses only to draw surfaces, which a
// `ScenePainter` doesn't paint.
unsafe impl Send for MetalOffscreen {}

impl MetalOffscreen {
    pub(crate) fn new() -> Result<Self> {
        let device = default_device().ok_or_else(|| anyhow::anyhow!("no graphics device"))?;
        let pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        Ok(Self {
            renderer: MetalRenderer::with_device(pool, device, None),
            target: None,
        })
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.sprite_atlas.clone()
    }

    pub(crate) fn device(&self) -> &metal::DeviceRef {
        &self.renderer.device
    }

    /// What it last drew into, if it has.
    pub(crate) fn target(&self) -> Option<&metal::TextureRef> {
        self.target.as_deref()
    }

    /// Draw `scene` into a texture `size` big, cleared first.
    pub(crate) fn render(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        let (width, height) = (size.width.0, size.height.0);
        anyhow::ensure!(width > 0 && height > 0, "nothing to draw into");
        let target = match &self.target {
            Some(target) if (target.width(), target.height()) == (width as u64, height as u64) => {
                target.clone()
            }
            _ => {
                let descriptor = metal::TextureDescriptor::new();
                descriptor.set_width(width as u64);
                descriptor.set_height(height as u64);
                descriptor.set_pixel_format(DRAWABLE_FORMAT);
                descriptor.set_storage_mode(metal::MTLStorageMode::Managed);
                descriptor.set_usage(
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                );
                let target = self.renderer.device.new_texture(&descriptor);
                self.renderer.update_path_intermediate_textures(size);
                self.target = Some(target.clone());
                target
            }
        };
        let pool = self.renderer.instance_buffer_pool.clone();
        loop {
            let mut instance_buffer = pool.lock().acquire(&self.renderer.device);
            match self
                .renderer
                .draw_primitives(scene, &mut instance_buffer, &target, size)
            {
                Ok(command_buffer) => {
                    let blit = command_buffer.new_blit_command_encoder();
                    blit.synchronize_resource(&target);
                    blit.end_encoding();
                    command_buffer.commit();
                    command_buffer.wait_until_completed();
                    pool.lock().release(instance_buffer);
                    return Ok(());
                }
                Err(err) => {
                    let mut pool = pool.lock();
                    let buffer_size = pool.buffer_size;
                    anyhow::ensure!(
                        buffer_size < 256 * 1024 * 1024,
                        "instance buffer size grew too large: {buffer_size} ({err})"
                    );
                    pool.reset(buffer_size * 2);
                }
            }
        }
    }

    /// What it last drew, row by row, each pixel's channels as half floats.
    pub(crate) fn read(&self, halves: &mut Vec<u16>) {
        halves.clear();
        let Some(target) = &self.target else {
            return;
        };
        let (width, height) = (target.width() as usize, target.height() as usize);
        halves.resize(width * height * 4, 0);
        target.get_bytes(
            halves.as_mut_ptr() as *mut c_void,
            (width * 8) as u64,
            metal::MTLRegion::new_2d(0, 0, width as u64, height as u64),
            0,
        );
    }
}

#[cfg(test)]
#[path = "tests/offscreen.rs"]
mod tests;
