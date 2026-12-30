//! Plays: Dolby Vision's colors squeezed from the gamut of the display they
//! were mastered on (its level 9) into the screen's, on Metal: each
//! squeeze's table in a texture, which `hdr_output` reads by the prelude's
//! `gamut_squeezed`.

use std::sync::Arc;

use hdr::{GamutSqueeze, HUES, INTENSITIES, Primaries, Squeezes};
use metal::MTLPixelFormat;

/// The most squeezes whose textures are kept: one for each video on
/// screen, mastered on displays of different gamuts.
const KEPT: usize = 4;

/// Plays: the textures of the squeezes drawn lately, and one fragments read
/// where there is none, whose screen's white is then 0.
pub(super) struct Gamuts {
    none: metal::Texture,
    /// This renderer's own squeezes, found by their gamuts.
    squeezes: Squeezes,
    kept: Vec<(Arc<GamutSqueeze>, metal::Texture)>,
}

impl Gamuts {
    pub(super) fn new(device: &metal::DeviceRef) -> Self {
        Self {
            none: table_texture(device, &[[0.; 2]], (1, 1)),
            squeezes: Squeezes::default(),
            kept: Vec::new(),
        }
    }

    /// How a surface's Dolby Vision shot squeezes its colors from the gamut
    /// of the display it was mastered on into a screen's of
    /// `screen_primaries`, if it does.
    pub(super) fn squeeze(
        &mut self,
        look: &crate::SurfaceLook,
        screen_primaries: Primaries,
    ) -> Option<Arc<GamutSqueeze>> {
        look.shot_curve?
            .squeeze(screen_primaries, &mut self.squeezes)
    }

    /// The texture of `squeeze`'s table, made once for each squeeze, or
    /// `none`'s.
    pub(super) fn texture(
        &mut self,
        device: &metal::DeviceRef,
        squeeze: Option<&Arc<GamutSqueeze>>,
    ) -> metal::Texture {
        let Some(squeeze) = squeeze else {
            return self.none.clone();
        };
        if let Some((_, texture)) = (self.kept.iter()).find(|(kept, _)| Arc::ptr_eq(kept, squeeze))
        {
            return texture.clone();
        }
        let texture = table_texture(device, squeeze.table(), (HUES, INTENSITIES));
        if self.kept.len() == KEPT {
            self.kept.remove(0);
        }
        self.kept.push((squeeze.clone(), texture.clone()));
        texture
    }
}

/// A texture of `table`, `size` texels of two floats each, by rows.
fn table_texture(
    device: &metal::DeviceRef,
    table: &[[f32; 2]],
    (width, height): (usize, usize),
) -> metal::Texture {
    assert_eq!(table.len(), width * height);
    let descriptor = metal::TextureDescriptor::new();
    descriptor.set_width(width as u64);
    descriptor.set_height(height as u64);
    descriptor.set_pixel_format(MTLPixelFormat::RG32Float);
    descriptor.set_storage_mode(metal::MTLStorageMode::Shared);
    descriptor.set_usage(metal::MTLTextureUsage::ShaderRead);
    let texture = device.new_texture(&descriptor);
    texture.replace_region(
        metal::MTLRegion::new_2d(0, 0, width as u64, height as u64),
        0,
        table.as_ptr().cast(),
        (width * size_of::<[f32; 2]>()) as u64,
    );
    texture
}

#[cfg(test)]
#[path = "tests/gamut.rs"]
mod tests;
