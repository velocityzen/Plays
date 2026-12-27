//! Metal textures for the planes of pixel buffers.

use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_video::metal_texture::{CVMetalTexture, CVMetalTextureKeys};
use core_video::metal_texture_cache::CVMetalTextureCache;
use core_video::pixel_buffer::CVPixelBuffer;
use core_video::r#return::CVReturn;
use metal::{DeviceRef, MTLPixelFormat, MTLTextureUsage};

/// A cache that makes Metal textures for the planes of pixel buffers.
///
/// A compute shader can read and write the textures.
pub struct Textures {
    cache: CVMetalTextureCache,
    /// Read and written.
    usage: CFDictionary<CFString, CFType>,
}

impl Textures {
    /// Creates a cache for a Metal device.
    ///
    /// # Errors
    ///
    /// Returns an error if Core Video cannot create the cache.
    pub fn new(device: &DeviceRef) -> Result<Self, CVReturn> {
        let cache = CVMetalTextureCache::new(None, device.to_owned(), None)?;
        let usage = (MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite).bits();
        let usage = CFDictionary::from_CFType_pairs(&[(
            CFString::from(CVMetalTextureKeys::Usage),
            CFNumber::from(usage as i64).as_CFType(),
        )]);
        Ok(Self { cache, usage })
    }

    /// Returns a texture for one plane of a pixel buffer.
    ///
    /// `plane` is the index of the plane, or `None` if the buffer has only one
    /// plane. `format` must match the pixels of the plane.
    ///
    /// # Errors
    ///
    /// Returns an error if Core Video cannot create the texture.
    pub fn of(
        &self,
        buffer: &CVPixelBuffer,
        plane: Option<usize>,
        format: MTLPixelFormat,
    ) -> Result<CVMetalTexture, String> {
        let (width, height, index) = match plane {
            Some(index) => (
                buffer.get_width_of_plane(index),
                buffer.get_height_of_plane(index),
                index,
            ),
            None => (buffer.get_width(), buffer.get_height(), 0),
        };
        self.cache
            .create_texture_from_image(
                buffer.as_concrete_TypeRef(),
                Some(&self.usage),
                format,
                width,
                height,
                index,
            )
            .map_err(|status| format!("a frame's plane has no texture (error {status})"))
    }

    /// Releases the textures that nothing uses.
    pub fn flush(&self) {
        self.cache.flush(0);
    }
}

impl Clone for Textures {
    fn clone(&self) -> Self {
        // SAFETY: the dictionary is live, and is retained for the clone.
        let usage = unsafe { CFDictionary::wrap_under_get_rule(self.usage.as_concrete_TypeRef()) };
        Self {
            cache: self.cache.clone(),
            usage,
        }
    }
}
