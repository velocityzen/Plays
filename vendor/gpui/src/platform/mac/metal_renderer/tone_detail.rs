//! Plays: Dolby Vision's tone detail on Metal. Before a frame is drawn,
//! each HDR surface whose shot keeps tone detail gets the differences tone
//! detail blurs (`surface_hdr_differences`, `surface_dovi_differences`) at
//! its video's size, blurred across then down (`shot_detail_blur`), for its
//! fragment to read.

use std::sync::Arc;

use core_foundation::base::TCFType;
use core_video::metal_texture::CVMetalTextureGetTexture;
use foreign_types::ForeignTypeRef;
use hdr::SHOT_PARAMS;
use metal::MTLPixelFormat;

use super::hdr_video::{HdrSurfaceParams, is_hdr};
use super::{MetalRenderer, raw};
use crate::{DOVI_PARAMS_SIZE, PaintSurface, Scene};

/// Plays: what works out and blurs tone detail's differences, from the
/// kernels in `library`, and what fragments read where there is none.
pub(super) struct Pipelines {
    hdr: metal::ComputePipelineState,
    dovi: metal::ComputePipelineState,
    blur: metal::ComputePipelineState,
    /// A texel, for surfaces without tone detail, which then take none.
    none: metal::Texture,
}

impl Pipelines {
    pub(super) fn new(device: &metal::DeviceRef, library: &metal::LibraryRef) -> Self {
        let pipeline = |name: &str| {
            let function = library
                .get_function(name, None)
                .unwrap_or_else(|err| panic!("error locating {name}: {err}"));
            device
                .new_compute_pipeline_state_with_function(&function)
                .unwrap_or_else(|err| panic!("could not create {name}'s pipeline state: {err}"))
        };
        let none = detail_texture(device, (1, 1), metal::MTLStorageMode::Shared);
        let zero = [0u16; 1];
        none.replace_region(
            metal::MTLRegion::new_2d(0, 0, 1, 1),
            0,
            zero.as_ptr().cast(),
            2,
        );
        Self {
            hdr: pipeline("surface_hdr_differences"),
            dovi: pipeline("surface_dovi_differences"),
            blur: pipeline("shot_detail_blur"),
            none,
        }
    }
}

/// Plays: an HDR surface's tone detail, readied for the frame being drawn.
pub(super) struct Readied {
    /// Its surface's: its pixel buffer, shot and reshaping.
    key: Key,
    size: (u64, u64),
    /// Its differences, then their blur.
    blurred: metal::Texture,
    /// Its differences blurred across.
    across: metal::Texture,
    /// Whether the frame being drawn draws it.
    drawn: bool,
}

/// Plays: a surface's pixel buffer, its shot's fitted parameters and its
/// reshaping, which its differences depend on.
type Key = (usize, [u32; SHOT_PARAMS], Option<Arc<[u8; DOVI_PARAMS_SIZE]>>);

fn key(surface: &PaintSurface, params: &HdrSurfaceParams) -> Key {
    let shot = params.shot_curve().map(f32::to_bits);
    let buffer = surface.image_buffer.as_concrete_TypeRef();
    (buffer as usize, shot, surface.look.reshaping.clone())
}

/// Plays: a half float texture of `size` for tone detail.
fn detail_texture(
    device: &metal::DeviceRef,
    size: (u64, u64),
    storage: metal::MTLStorageMode,
) -> metal::Texture {
    let descriptor = metal::TextureDescriptor::new();
    descriptor.set_width(size.0);
    descriptor.set_height(size.1);
    descriptor.set_pixel_format(MTLPixelFormat::R16Float);
    descriptor.set_storage_mode(storage);
    descriptor.set_usage(metal::MTLTextureUsage::ShaderRead | metal::MTLTextureUsage::ShaderWrite);
    device.new_texture(&descriptor)
}

impl MetalRenderer {
    /// Plays: ready the tone detail of each HDR surface `scene` draws
    /// whose shot keeps some, in textures of its video's size, before the
    /// frame is drawn. A video a layer of its own draws is drawn here only
    /// under backdrops.
    pub(super) fn ready_tone_detail(&mut self, scene: &Scene) {
        for readied in &mut self.tone_detail {
            readied.drawn = false;
        }
        let backdrops = !scene.backdrops.is_empty();
        let mut readying: Vec<(Key, HdrSurfaceParams, &PaintSurface)> = Vec::new();
        for surface in &scene.surfaces {
            let buffer = &surface.image_buffer;
            if (self.layered(surface) && !backdrops)
                || !is_hdr(buffer)
                || raw::params(buffer).is_some()
            {
                continue;
            }
            let params = HdrSurfaceParams::new(
                buffer,
                &surface.look,
                self.edr_headroom,
                self.screen_primaries,
                // Read before its colors are squeezed.
                false,
            );
            if params.tone_detail() <= 0. {
                continue;
            }
            let key = key(surface, &params);
            if !readying.iter().any(|(other, ..)| *other == key) {
                readying.push((key, params, surface));
            }
        }
        if !readying.is_empty() {
            let command_buffer = self.command_queue.new_command_buffer();
            let encoder = command_buffer.new_compute_command_encoder();
            let mut planes = Vec::new();
            for (key, params, surface) in readying {
                let buffer = &surface.image_buffer;
                let size = (buffer.get_width() as u64, buffer.get_height() as u64);
                // The textures of a surface no longer drawn, or new ones.
                let index = match (self.tone_detail.iter())
                    .position(|readied| !readied.drawn && readied.size == size)
                {
                    Some(index) => index,
                    None => {
                        let texture =
                            || detail_texture(&self.device, size, metal::MTLStorageMode::Private);
                        self.tone_detail.push(Readied {
                            key: key.clone(),
                            size,
                            blurred: texture(),
                            across: texture(),
                            drawn: true,
                        });
                        self.tone_detail.len() - 1
                    }
                };
                let readied = &mut self.tone_detail[index];
                readied.key = key;
                readied.drawn = true;
                let plane = |plane, format, width, height| {
                    self.core_video_texture_cache
                        .create_texture_from_image(
                            buffer.as_concrete_TypeRef(),
                            None,
                            format,
                            width,
                            height,
                            plane,
                        )
                        .unwrap()
                };
                let y = plane(
                    0,
                    MTLPixelFormat::R16Unorm,
                    buffer.get_width_of_plane(0),
                    buffer.get_height_of_plane(0),
                );
                let cb_cr = plane(
                    1,
                    MTLPixelFormat::RG16Unorm,
                    buffer.get_width_of_plane(1),
                    buffer.get_height_of_plane(1),
                );
                let dovi = surface.look.reshaping.as_deref();
                encoder.set_compute_pipeline_state(if dovi.is_some() {
                    &self.tone_detail_pipelines.dovi
                } else {
                    &self.tone_detail_pipelines.hdr
                });
                for (index, texture) in [&y, &cb_cr].into_iter().enumerate() {
                    encoder.set_texture(index as u64, unsafe {
                        let texture = CVMetalTextureGetTexture(texture.as_concrete_TypeRef());
                        Some(metal::TextureRef::from_ptr(texture as *mut _))
                    });
                }
                encoder.set_texture(2, Some(&readied.blurred));
                encoder.set_bytes(
                    0,
                    size_of::<HdrSurfaceParams>() as u64,
                    &params as *const HdrSurfaceParams as *const _,
                );
                if let Some(dovi) = dovi {
                    encoder.set_bytes(1, dovi.len() as u64, dovi.as_ptr() as *const _);
                }
                let each = metal::MTLSize::new(16, 16, 1);
                let groups = metal::MTLSize::new(size.0.div_ceil(16), size.1.div_ceil(16), 1);
                encoder.dispatch_thread_groups(groups, each);
                // Across, then down, back into the differences' texture.
                encoder.set_compute_pipeline_state(&self.tone_detail_pipelines.blur);
                for (down, from, to) in [
                    (0u32, &readied.blurred, &readied.across),
                    (1, &readied.across, &readied.blurred),
                ] {
                    encoder.set_texture(0, Some(from));
                    encoder.set_texture(1, Some(to));
                    encoder.set_bytes(0, size_of::<u32>() as u64, &down as *const u32 as *const _);
                    encoder.dispatch_thread_groups(groups, each);
                }
                planes.push((y, cb_cr));
            }
            encoder.end_encoding();
            command_buffer.commit();
        }
        self.tone_detail.retain(|readied| readied.drawn);
    }

    /// Plays: what the fragment of `surface`, an HDR one drawn with
    /// `params`, reads its tone detail from: as `ready_tone_detail` readied
    /// it this frame, or a texel of none, its params then keeping none.
    pub(super) fn tone_detail_of(
        &self,
        surface: &PaintSurface,
        params: &mut HdrSurfaceParams,
    ) -> metal::Texture {
        let key = key(surface, params);
        let readied = (self.tone_detail.iter()).find(|readied| readied.drawn && readied.key == key);
        match readied {
            Some(readied) => readied.blurred.clone(),
            None => {
                params.without_tone_detail();
                self.tone_detail_pipelines.none.clone()
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/tone_detail.rs"]
mod tests;
