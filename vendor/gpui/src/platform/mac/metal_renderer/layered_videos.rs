//! Plays: videos drawn in layers of their own (`video_layers`): the holes
//! the window's renderer leaves for them, what backdrops over them see, and
//! the renderer that draws them into their layers.

use std::{cell::Cell, mem, sync::Arc};

use anyhow::Result;
use block::ConcreteBlock;
use parking_lot::Mutex;

use super::{
    Blending, ClipShapesAt, DRAWABLE_FORMAT, InstanceBuffer, InstanceBufferPool, MetalRenderer,
    new_command_encoder,
};
use crate::{
    BlurLayer, Bounds, ContentMask, DevicePixels, PaintSurface, Quad, ScaledPixels, Scene, Size,
    point, size,
};

impl MetalRenderer {
    /// Leave holes for the videos with `keys`, which layers of
    /// their own draw (`video_layers`), from the next frame on.
    pub(crate) fn set_layered_videos(&mut self, keys: Vec<usize>) {
        self.layered_videos = keys;
    }

    /// Whether `surface` is a frame of a video a layer of its own
    /// draws.
    pub(super) fn layered(&self, surface: &PaintSurface) -> bool {
        (surface.video.as_ref()).is_some_and(|video| self.layered_videos.contains(&video.key()))
    }

    /// One drawing videos into their own layers' drawables
    /// (`video_layers`), with `device`.
    pub(crate) fn for_videos(device: metal::Device) -> Self {
        Self::with_device(
            Arc::new(Mutex::new(InstanceBufferPool::default())),
            device,
            None,
        )
    }

    /// The device it draws with.
    pub(crate) fn device(&self) -> &metal::Device {
        &self.device
    }

    /// Whether it presents in step with Core Animation's
    /// transaction, as while the window is resized.
    pub(crate) fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
    }

    /// What backdrops see over `videos`, which layers of their own
    /// draw in holes in `target`: each one's frame, over what it's drawn
    /// over, under what `target` has drawn, in a texture of the viewport's
    /// size; none where there's no room for one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn see_videos_under(
        &mut self,
        videos: &[&PaintSurface],
        target: &metal::TextureRef,
        clip_shapes: ClipShapesAt,
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> Option<metal::Texture> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        let seen = match &self.seen {
            Some((made_for, seen)) if *made_for == viewport_size => seen.clone(),
            _ => {
                let descriptor = metal::TextureDescriptor::new();
                descriptor.set_width(viewport_size.width.0 as u64);
                descriptor.set_height(viewport_size.height.0 as u64);
                descriptor.set_pixel_format(DRAWABLE_FORMAT);
                descriptor.set_storage_mode(metal::MTLStorageMode::Private);
                descriptor.set_usage(
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                );
                let seen = self.device.new_texture(&descriptor);
                self.seen = Some((viewport_size, seen.clone()));
                seen
            }
        };
        let encoder = new_command_encoder(command_buffer, &seen, viewport_size, |attachment| {
            attachment.set_load_action(metal::MTLLoadAction::Clear);
            attachment.set_clear_color(metal::MTLClearColor::new(0., 0., 0., 0.));
        });
        let unders: Vec<Quad> = videos
            .iter()
            .filter_map(|video| video_under(video))
            .collect();
        let blending = mem::replace(&mut self.blending, Blending::Over);
        let surfaces: Vec<PaintSurface> = videos.iter().map(|&video| video.clone()).collect();
        let drawn = self.draw_quads(
            &unders,
            clip_shapes,
            instance_buffer,
            instance_offset,
            viewport_size,
            encoder,
        ) && self.draw_surfaces(
            &surfaces,
            instance_buffer,
            instance_offset,
            viewport_size,
            encoder,
        );
        self.blending = blending;
        let viewport = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(
                ScaledPixels(viewport_size.width.0 as f32),
                ScaledPixels(viewport_size.height.0 as f32),
            ),
        );
        let all = BlurLayer {
            order: 0,
            blur: Default::default(),
            grown: None,
            bounds: viewport,
            content_mask: ContentMask { bounds: viewport },
            clip_shape: 0,
        };
        let laid = self.lay_blurred(
            &all,
            target,
            clip_shapes,
            instance_buffer,
            viewport_size,
            encoder,
        );
        encoder.end_encoding();
        (drawn && laid).then_some(seen)
    }

    /// Draw `scene` into `target`, `size` big, cleared first, in a
    /// command buffer handed back uncommitted; its instance buffer goes
    /// back to the pool once the GPU is done with it.
    pub(crate) fn draw_into(
        &mut self,
        scene: &Scene,
        target: &metal::TextureRef,
        size: Size<DevicePixels>,
    ) -> Result<metal::CommandBuffer> {
        loop {
            let pool = self.instance_buffer_pool.clone();
            let mut instance_buffer = pool.lock().acquire(&self.device);
            match self.draw_primitives(scene, &mut instance_buffer, target, size) {
                Ok(command_buffer) => {
                    let instance_buffer = Cell::new(Some(instance_buffer));
                    let block = ConcreteBlock::new(move |_| {
                        if let Some(instance_buffer) = instance_buffer.take() {
                            pool.lock().release(instance_buffer);
                        }
                    });
                    command_buffer.add_completed_handler(&block.copy());
                    return Ok(command_buffer);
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
}

/// The hole a video a layer of its own draws leaves where it shows.
pub(super) fn video_hole(surface: &PaintSurface) -> Quad {
    Quad {
        order: surface.order,
        bounds: surface.bounds,
        content_mask: surface.content_mask.clone(),
        background: crate::black().into(),
        border_color: crate::Hsla::transparent_black(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        border_style: Default::default(),
        corner_smoothing: 0.,
        clip_shape: 0,
    }
}

/// What a video a layer of its own draws is drawn over where it
/// shows, if anything.
fn video_under(surface: &PaintSurface) -> Option<Quad> {
    let under = surface.video.as_ref()?.under?;
    Some(Quad {
        background: under,
        ..video_hole(surface)
    })
}

#[cfg(test)]
#[path = "tests/layered_videos.rs"]
mod tests;
