//! Plays: backdrops on Metal: what's drawn so far, copied and halved into
//! levels around each batch of backdrops, and the backdrops drawn from
//! those (see `Backdrop`).

use std::{mem, ptr};

use metal::MTLPixelFormat;

use super::{DRAWABLE_FORMAT, InstanceBuffer, MetalRenderer, align_offset};
use crate::{
    BACKDROP_LEVELS, Backdrop, DevicePixels, ScaledPixels, Size, backdrop_level_region,
    backdrop_level_size,
};

/// Plays: what's under backdrops is kept in half floats, as the drawable is.
const BACKDROP_LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA16Float;

impl MetalRenderer {
    /// Plays: the levels of what's under backdrops, then the frame's copy,
    /// made for the viewport.
    fn backdrop_levels(
        &mut self,
        viewport_size: Size<DevicePixels>,
    ) -> Option<Vec<metal::Texture>> {
        if viewport_size.width.0 <= 0 || viewport_size.height.0 <= 0 {
            return None;
        }
        if let Some((made_for, levels)) = &self.backdrop_levels
            && *made_for == viewport_size
        {
            return Some(levels.clone());
        }
        let texture = |width: u32, height: u32, format, usage| {
            let descriptor = metal::TextureDescriptor::new();
            descriptor.set_width(width as u64);
            descriptor.set_height(height as u64);
            descriptor.set_pixel_format(format);
            descriptor.set_storage_mode(metal::MTLStorageMode::Private);
            descriptor.set_usage(usage);
            self.device.new_texture(&descriptor)
        };
        let mut levels: Vec<metal::Texture> = (0..BACKDROP_LEVELS)
            .map(|level| {
                let (width, height) = backdrop_level_size(
                    viewport_size.width.0 as u32,
                    viewport_size.height.0 as u32,
                    level,
                );
                texture(
                    width,
                    height,
                    BACKDROP_LEVEL_FORMAT,
                    metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead,
                )
            })
            .collect();
        levels.push(texture(
            viewport_size.width.0 as u32,
            viewport_size.height.0 as u32,
            DRAWABLE_FORMAT,
            metal::MTLTextureUsage::ShaderRead,
        ));
        self.backdrop_levels = Some((viewport_size, levels.clone()));
        Some(levels)
    }

    /// Plays: copy what `target` has under `backdrops`, and halve it into
    /// the levels, each from the one before; hand them back, the copy last.
    pub(super) fn halve_under_backdrops(
        &mut self,
        backdrops: &[Backdrop],
        target: &metal::TextureRef,
        viewport_size: Size<DevicePixels>,
        command_buffer: &metal::CommandBufferRef,
    ) -> Option<Vec<metal::Texture>> {
        let (width, height) = (viewport_size.width.0 as f32, viewport_size.height.0 as f32);
        let region = Backdrop::region(backdrops)?;
        let levels = self.backdrop_levels(viewport_size)?;

        // Backdrops read the copy where they draw, between its pixels.
        let copied = region.dilate(ScaledPixels(1.));
        let (left, top) = (
            copied.left().0.max(0.).floor(),
            copied.top().0.max(0.).floor(),
        );
        let (right, bottom) = (
            copied.right().0.min(width).ceil(),
            copied.bottom().0.min(height).ceil(),
        );
        if right > left && bottom > top {
            let origin = metal::MTLOrigin {
                x: left as u64,
                y: top as u64,
                z: 0,
            };
            let blit = command_buffer.new_blit_command_encoder();
            blit.copy_from_texture(
                target,
                0,
                0,
                origin,
                metal::MTLSize {
                    width: (right - left) as u64,
                    height: (bottom - top) as u64,
                    depth: 1,
                },
                &levels[BACKDROP_LEVELS],
                0,
                0,
                origin,
            );
            blit.end_encoding();
        }

        for (level, texture) in levels[..BACKDROP_LEVELS].iter().enumerate() {
            let region = backdrop_level_region(region, level, width, height);
            let (source, source_texel): (&metal::TextureRef, f32) = match level {
                0 => (target, 1.),
                _ => (&levels[level - 1], (1u32 << level) as f32),
            };
            let params = BackdropPassParams {
                region,
                texels: [
                    source_texel,
                    (2u32 << level) as f32,
                    texture.width() as f32,
                    texture.height() as f32,
                ],
            };

            let render_pass_descriptor = metal::RenderPassDescriptor::new();
            let color_attachment = render_pass_descriptor
                .color_attachments()
                .object_at(0)
                .unwrap();
            color_attachment.set_texture(Some(texture));
            color_attachment.set_load_action(metal::MTLLoadAction::Load);
            color_attachment.set_store_action(metal::MTLStoreAction::Store);
            let command_encoder = command_buffer.new_render_command_encoder(render_pass_descriptor);
            command_encoder.set_render_pipeline_state(&self.backdrop_pass_pipeline_state);
            command_encoder.set_vertex_buffer(
                BackdropPassInputIndex::Vertices as u64,
                Some(&self.unit_vertices),
                0,
            );
            command_encoder.set_vertex_bytes(
                BackdropPassInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BackdropPassParams as *const _,
            );
            command_encoder.set_fragment_bytes(
                BackdropPassInputIndex::Params as u64,
                mem::size_of_val(&params) as u64,
                &params as *const BackdropPassParams as *const _,
            );
            command_encoder
                .set_fragment_texture(BackdropPassInputIndex::Source as u64, Some(source));
            command_encoder.draw_primitives(metal::MTLPrimitiveType::Triangle, 0, 6);
            command_encoder.end_encoding();
        }
        Some(levels)
    }

    /// Plays: draw `backdrops` from the levels of what's under them, and
    /// its copy.
    pub(super) fn draw_backdrops(
        &self,
        backdrops: &[Backdrop],
        levels: &[metal::Texture],
        instance_buffer: &mut InstanceBuffer,
        instance_offset: &mut usize,
        viewport_size: Size<DevicePixels>,
        command_encoder: &metal::RenderCommandEncoderRef,
    ) -> bool {
        if backdrops.is_empty() {
            return true;
        }
        align_offset(instance_offset);

        command_encoder.set_render_pipeline_state(&self.backdrops_pipeline_state);
        command_encoder.set_vertex_buffer(
            BackdropInputIndex::Vertices as u64,
            Some(&self.unit_vertices),
            0,
        );
        command_encoder.set_vertex_buffer(
            BackdropInputIndex::Backdrops as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_fragment_buffer(
            BackdropInputIndex::Backdrops as u64,
            Some(&instance_buffer.metal_buffer),
            *instance_offset as u64,
        );
        command_encoder.set_vertex_bytes(
            BackdropInputIndex::ViewportSize as u64,
            mem::size_of_val(&viewport_size) as u64,
            &viewport_size as *const Size<DevicePixels> as *const _,
        );
        for (index, level) in levels.iter().enumerate() {
            command_encoder.set_fragment_texture(index as u64, Some(level));
        }

        let backdrop_bytes_len = mem::size_of_val(backdrops);
        let next_offset = *instance_offset + backdrop_bytes_len;
        if next_offset > instance_buffer.size {
            return false;
        }
        unsafe {
            let buffer_contents =
                (instance_buffer.metal_buffer.contents() as *mut u8).add(*instance_offset);
            ptr::copy_nonoverlapping(
                backdrops.as_ptr() as *const u8,
                buffer_contents,
                backdrop_bytes_len,
            );
        }

        command_encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::Triangle,
            0,
            6,
            backdrops.len() as u64,
        );
        *instance_offset = next_offset;
        true
    }
}

/// Plays: the pipeline that halves what's under backdrops into a level,
/// replacing what was there.
pub(super) fn build_backdrop_pass_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::RenderPipelineState {
    let vertex_fn = library
        .get_function("backdrop_pass_vertex", None)
        .expect("error locating vertex function");
    let fragment_fn = library
        .get_function("backdrop_pass_fragment", None)
        .expect("error locating fragment function");

    let descriptor = metal::RenderPipelineDescriptor::new();
    descriptor.set_label("backdrop_pass");
    descriptor.set_vertex_function(Some(vertex_fn.as_ref()));
    descriptor.set_fragment_function(Some(fragment_fn.as_ref()));
    let color_attachment = descriptor.color_attachments().object_at(0).unwrap();
    color_attachment.set_pixel_format(BACKDROP_LEVEL_FORMAT);
    color_attachment.set_blending_enabled(false);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("could not create render pipeline state")
}

#[repr(C)]
enum BackdropInputIndex {
    Vertices = 0,
    Backdrops = 1,
    ViewportSize = 2,
}

#[repr(C)]
enum BackdropPassInputIndex {
    Vertices = 0,
    Params = 1,
    Source = 2,
}

/// Plays: what a pass halving what's under backdrops makes, in the
/// viewport's pixels: `region` (origin and size), and `texels`, a texel of
/// the source and of the level it makes, then that level's size in texels.
#[repr(C)]
struct BackdropPassParams {
    region: [f32; 4],
    texels: [f32; 4],
}

#[cfg(test)]
#[path = "tests/backdrop.rs"]
mod tests;
