//! Plays: fonts added once each, and the fonts found forgotten.

use std::sync::Arc;

use super::*;
use crate::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, Pixels,
    RenderGlyphParams, Size, font,
    platform::{NoopTextSystem, PlatformTextSystem},
};

/// The test platform's text system, which notes the fonts handed to it,
/// and finds the last of them for any font asked for, none before it has
/// one. With `fails`, it won't load what it's handed.
#[derive(Default)]
struct Noting {
    handed: Mutex<Vec<Vec<u8>>>,
    asked: Mutex<usize>,
    fails: bool,
}

impl PlatformTextSystem for Noting {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        if self.fails {
            anyhow::bail!("won't load");
        }
        let mut handed = self.handed.lock();
        handed.extend(fonts.into_iter().map(Cow::into_owned));
        Ok(())
    }
    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }
    fn font_id(&self, _descriptor: &Font) -> Result<FontId> {
        *self.asked.lock() += 1;
        match self.handed.lock().len() {
            0 => anyhow::bail!("no fonts"),
            count => Ok(FontId(count)),
        }
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }
    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font_id, glyph_id)
    }
    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        NoopTextSystem.layout_line(text, font_size, runs)
    }
}

fn noting(fails: bool) -> (TextSystem, Arc<Noting>) {
    let platform = Arc::new(Noting {
        fails,
        ..Noting::default()
    });
    (TextSystem::new(platform.clone()), platform)
}

const ONE: &[u8] = b"one font";
const TWO: &[u8] = b"another font";
const THREE: &[u8] = b"a third font";

/// A font's bytes are handed to the platform once, however often they're
/// handed over, owned or borrowed, and twice in one call: how many were
/// new is said each time, two of four the last time.
#[test]
fn a_fonts_bytes_are_added_once_however_often_handed_over() {
    let (text_system, platform) = noting(false);
    assert_eq!(text_system.add_fonts(vec![Cow::Borrowed(ONE)]).unwrap(), 1);
    assert_eq!(
        text_system
            .add_fonts(vec![Cow::Owned(ONE.to_vec())])
            .unwrap(),
        0
    );
    let four = vec![
        Cow::Borrowed(ONE),
        Cow::Borrowed(TWO),
        Cow::Owned(TWO.to_vec()),
        Cow::Borrowed(THREE),
    ];
    assert_eq!(text_system.add_fonts(four).unwrap(), 2);
    let handed = [ONE.to_vec(), TWO.to_vec(), THREE.to_vec()];
    assert_eq!(*platform.handed.lock(), handed);
}

/// Once fonts are added, the fonts found for those asked for are found
/// again, as those added may now be found for some, and those not found
/// before too. Handed none new, it forgets none.
#[test]
fn once_fonts_are_added_those_found_are_found_again() {
    let (text_system, platform) = noting(false);
    let asked = font("Asked");
    assert!(text_system.font_id(&asked).is_err());
    assert!(text_system.font_id(&asked).is_err());
    assert_eq!(*platform.asked.lock(), 1);
    text_system.add_fonts(vec![Cow::Borrowed(ONE)]).unwrap();
    assert_eq!(text_system.font_id(&asked).unwrap(), FontId(1));
    text_system.add_fonts(vec![Cow::Borrowed(ONE)]).unwrap();
    assert_eq!(text_system.font_id(&asked).unwrap(), FontId(1));
    assert_eq!(*platform.asked.lock(), 2);
    text_system.add_fonts(vec![Cow::Borrowed(TWO)]).unwrap();
    assert_eq!(text_system.font_id(&asked).unwrap(), FontId(2));
    assert_eq!(*platform.asked.lock(), 3);
}

/// A font that won't load says so, and isn't tried again when it's handed
/// over again.
#[test]
fn a_font_that_wont_load_says_so_and_isnt_tried_again() {
    let (text_system, platform) = noting(true);
    let err = text_system.add_fonts(vec![Cow::Borrowed(ONE)]).unwrap_err();
    assert_eq!(err.to_string(), "won't load");
    assert_eq!(text_system.add_fonts(vec![Cow::Borrowed(ONE)]).unwrap(), 0);
    assert!(platform.handed.lock().is_empty());
}
