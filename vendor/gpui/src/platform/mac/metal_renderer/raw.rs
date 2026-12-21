//! Plays: ProRes RAW on Metal. A surface that is ProRes RAW's mosaic is
//! developed once a frame, by the `raw_develop` kernel, into a texture of
//! its picture's light, which `surface_raw_fragment` then draws.

use core_foundation::base::TCFType;
use core_foundation::data::CFData;
use core_video::{
    metal_texture::CVMetalTextureGetTexture,
    pixel_buffer::{CVPixelBuffer, kCVPixelFormatType_OneComponent16},
};
use foreign_types::ForeignTypeRef;
use metal::MTLPixelFormat;

use super::MetalRenderer;
use super::hdr_video::attached_data;
use crate::Scene;

/// Plays: the pixel buffer attachment (`CFData`) that makes a 16-bit
/// one-plane buffer ProRes RAW's mosaic, with how to develop it, as
/// `RawParams` in `shaders/raw.metal`. Plays sets it.
const RAW_ATTACHMENT: &str = "PlaysRaw";

/// Plays: how to develop a surface that's ProRes RAW's mosaic, which
/// `raw_develop` takes as it is: one plane of 16-bit samples, and
/// parameters of `RawParams`' size, the things that can be checked here.
pub(super) fn params(buffer: &CVPixelBuffer) -> Option<CFData> {
    if buffer.get_pixel_format() != kCVPixelFormatType_OneComponent16 || buffer.is_planar() {
        return None;
    }
    attached_data(buffer, RAW_ATTACHMENT)
        .filter(|data| data.len() == crate::RAW_PARAMS_SIZE as isize)
}

/// What develops ProRes RAW's mosaics, from the kernel in `library`.
pub(super) fn develop_pipeline_state(
    device: &metal::DeviceRef,
    library: &metal::LibraryRef,
) -> metal::ComputePipelineState {
    device
        .new_compute_pipeline_state_with_function(
            &library
                .get_function("raw_develop", None)
                .expect("error locating raw_develop"),
        )
        .expect("could not create raw_develop's pipeline state")
}

/// Plays: a ProRes RAW frame, developed into a texture of its picture's
/// linear light, relative to SDR white.
pub(super) struct Developed {
    /// The frame's, as its parameters say.
    id: u64,
    size: (u32, u32),
    texture: metal::Texture,
    /// Whether the frame being drawn draws it.
    drawn: bool,
}

/// Plays: a texture for a ProRes RAW picture of `size` to develop into.
fn developed_texture(device: &metal::Device, size: (u32, u32)) -> metal::Texture {
    let descriptor = metal::TextureDescriptor::new();
    descriptor.set_width(u64::from(size.0));
    descriptor.set_height(u64::from(size.1));
    descriptor.set_pixel_format(MTLPixelFormat::RGBA16Float);
    descriptor.set_storage_mode(metal::MTLStorageMode::Private);
    descriptor.set_usage(metal::MTLTextureUsage::ShaderRead | metal::MTLTextureUsage::ShaderWrite);
    device.new_texture(&descriptor)
}

impl MetalRenderer {
    /// Plays: develop the ProRes RAW frames `scene` draws that aren't yet,
    /// each into a texture, in a command buffer of their own ahead of the
    /// frame's, and forget those it doesn't, their textures used again.
    pub(super) fn develop_mosaics(&mut self, scene: &Scene) {
        for developed in &mut self.developed {
            developed.drawn = false;
        }
        let mut developing: Vec<(u64, (u32, u32), CFData, &CVPixelBuffer)> = Vec::new();
        // Plays: a video a layer of its own draws is drawn here only under
        // backdrops.
        let backdrops = !scene.backdrops.is_empty();
        for surface in &scene.surfaces {
            if self.layered(surface) && !backdrops {
                continue;
            }
            let Some(raw) = params(&surface.image_buffer) else {
                continue;
            };
            let (id, size) = crate::yuv_frame::raw_frame(raw.bytes());
            if let Some(developed) = self.developed.iter_mut().find(|d| d.id == id) {
                developed.drawn = true;
            } else if size.0 > 0 && size.1 > 0 && !developing.iter().any(|(other, ..)| *other == id)
            {
                developing.push((id, size, raw, &surface.image_buffer));
            }
        }
        if !developing.is_empty() {
            let command_buffer = self.command_queue.new_command_buffer();
            let encoder = command_buffer.new_compute_command_encoder();
            encoder.set_compute_pipeline_state(&self.raw_develop_pipeline_state);
            let mut mosaics = Vec::new();
            for (id, size, raw, buffer) in developing {
                // The texture of a frame no longer drawn, or a new one.
                let index = match (self.developed.iter())
                    .position(|developed| !developed.drawn && developed.size == size)
                {
                    Some(index) => index,
                    None => {
                        let texture = developed_texture(&self.device, size);
                        self.developed.push(Developed {
                            id,
                            size,
                            texture,
                            drawn: true,
                        });
                        self.developed.len() - 1
                    }
                };
                let developed = &mut self.developed[index];
                developed.id = id;
                developed.drawn = true;
                let mosaic = self
                    .core_video_texture_cache
                    .create_texture_from_image(
                        buffer.as_concrete_TypeRef(),
                        None,
                        MTLPixelFormat::R16Unorm,
                        buffer.get_width(),
                        buffer.get_height(),
                        0,
                    )
                    .unwrap();
                encoder.set_texture(0, unsafe {
                    let texture = CVMetalTextureGetTexture(mosaic.as_concrete_TypeRef());
                    Some(metal::TextureRef::from_ptr(texture as *mut _))
                });
                encoder.set_texture(1, Some(&developed.texture));
                let bytes = raw.bytes();
                encoder.set_bytes(0, bytes.len() as u64, bytes.as_ptr() as *const _);
                let each = metal::MTLSize::new(16, 16, 1);
                let groups = metal::MTLSize::new(
                    u64::from(size.0.div_ceil(16)),
                    u64::from(size.1.div_ceil(16)),
                    1,
                );
                encoder.dispatch_thread_groups(groups, each);
                mosaics.push(mosaic);
                self.mosaics_developed += 1;
            }
            encoder.end_encoding();
            command_buffer.commit();
        }
        self.developed.retain(|developed| developed.drawn);
    }

    /// Plays: the picture of the ProRes RAW frame that `raw` says how to
    /// develop, as `develop_mosaics` developed it this frame, if it did.
    pub(super) fn developed_picture(&self, raw: &CFData) -> Option<metal::Texture> {
        let (id, _) = crate::yuv_frame::raw_frame(raw.bytes());
        (self.developed.iter())
            .find(|developed| developed.id == id)
            .map(|developed| developed.texture.clone())
    }
}
