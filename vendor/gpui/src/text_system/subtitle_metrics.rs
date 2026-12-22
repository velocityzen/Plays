//! Plays: the metrics subtitles draw text by that gpui's own don't give:
//! where a font's underline goes and how thick it is, its OS/2 win ascent
//! and descent, which libass sizes subtitles by, and where a glyph's ink
//! is.

use collections::FxHashMap;
use parking_lot::RwLock;

use super::TextSystem;
use crate::{Bounds, FontId, GlyphId, Pixels, px};

/// Each font's win ascent and descent, once read.
#[derive(Default)]
pub(super) struct WinMetrics(RwLock<FxHashMap<FontId, Option<[f32; 2]>>>);

impl TextSystem {
    /// Where the font's underline goes, from the baseline (below it if less
    /// than 0), as subtitles draw underlines.
    pub fn underline_position(&self, font_id: FontId, font_size: Pixels) -> Pixels {
        self.read_metrics(font_id, |metrics| metrics.underline_position(font_size))
    }

    /// How thick the font's underline is.
    pub fn underline_thickness(&self, font_id: FontId, font_size: Pixels) -> Pixels {
        self.read_metrics(font_id, |metrics| metrics.underline_thickness(font_size))
    }

    /// The font's OS/2 win ascent and descent, in ems, if it has them and
    /// they add up to more or less than none, as libass sizes subtitles by
    /// them. Read from the platform once for each font.
    pub fn win_metrics(&self, font_id: FontId) -> Option<[f32; 2]> {
        if let Some(&metrics) = self.win_metrics.0.read().get(&font_id) {
            return metrics;
        }
        *self
            .win_metrics
            .0
            .write()
            .entry(font_id)
            .or_insert_with(|| self.platform_text_system.win_metrics(font_id))
    }

    /// Where the glyph's ink is from its origin, y up as in its font, as
    /// karaoke is swept from there; none if it has none, as a space.
    pub fn glyph_bounds(
        &self,
        font_id: FontId,
        font_size: Pixels,
        glyph_id: GlyphId,
    ) -> Option<Bounds<Pixels>> {
        let bounds = self
            .platform_text_system
            .typographic_bounds(font_id, glyph_id)
            .ok()?;
        let per_unit = f32::from(font_size) / self.units_per_em(font_id) as f32;
        (bounds.size.width > 0. && bounds.size.height > 0.)
            .then(|| bounds.map(|units| px(units * per_unit)))
    }
}

/// A font's win ascent and descent from its OS/2 table, in ems of
/// `units_per_em`, read as libass reads them: as signed, and none if they
/// add up to none or the table is too short to hold them.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn win_metrics_from_os2(os2: &[u8], units_per_em: u32) -> Option<[f32; 2]> {
    let at = |offset: usize| {
        os2.get(offset..offset + 2)
            .map(|bytes| i16::from_be_bytes([bytes[0], bytes[1]]))
    };
    let (ascent, descent) = (at(74)?, at(76)?);
    if i32::from(ascent) + i32::from(descent) == 0 {
        return None;
    }
    let em = units_per_em as f32;
    Some([f32::from(ascent) / em, f32::from(descent) / em])
}

#[cfg(test)]
#[path = "tests/subtitle_metrics.rs"]
mod tests;
