//! Plays: the metrics subtitles draw text by.

use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use super::*;
use crate::{
    Bounds, DevicePixels, Font, FontMetrics, FontRun, GlyphId, LineLayout, RenderGlyphParams, Size,
    platform::{NoopTextSystem, PlatformTextSystem},
    point, px, size,
};

/// An OS/2 table `len` long, its win ascent and descent where they go.
fn os2(len: usize, ascent: i16, descent: i16) -> Vec<u8> {
    let mut table = vec![0; len.max(78)];
    table[74..76].copy_from_slice(&ascent.to_be_bytes());
    table[76..78].copy_from_slice(&descent.to_be_bytes());
    table.truncate(len);
    table
}

/// The win ascent and descent are read from where the OS/2 table has
/// them, in ems of the font's units.
#[test]
fn the_win_ascent_and_descent_are_read_from_the_os2_table_in_ems() {
    assert_eq!(
        win_metrics_from_os2(&os2(78, 1900, 500), 2048),
        Some([1900. / 2048., 500. / 2048.])
    );
    assert_eq!(
        win_metrics_from_os2(&os2(96, 800, 200), 1000),
        Some([0.8, 0.2])
    );
}

/// They are read as signed, as libass reads them, and are none if they
/// add up to none: both none, or one as far below as the other above.
#[test]
fn they_are_read_as_signed_and_none_if_they_add_up_to_none() {
    assert_eq!(
        win_metrics_from_os2(&os2(78, 1000, -200), 1000),
        Some([1., -0.2])
    );
    assert_eq!(win_metrics_from_os2(&os2(78, 0, 0), 1000), None);
    assert_eq!(win_metrics_from_os2(&os2(78, 200, -200), 1000), None);
}

/// A table too short to hold them has none: one cut off in the descent,
/// one with no room for it, and one with neither.
#[test]
fn a_table_too_short_to_hold_them_has_none() {
    assert_eq!(win_metrics_from_os2(&os2(77, 1900, 500), 2048), None);
    assert_eq!(win_metrics_from_os2(&os2(76, 1900, 500), 2048), None);
    assert_eq!(win_metrics_from_os2(&[], 2048), None);
}

/// The test platform's text system, which says each font has the win
/// metrics `metrics` gives it, and counts how often it's asked.
struct Counting {
    metrics: fn(FontId) -> Option<[f32; 2]>,
    asked: AtomicUsize,
}

impl PlatformTextSystem for Counting {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }
    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        NoopTextSystem.font_id(descriptor)
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }
    fn win_metrics(&self, font_id: FontId) -> Option<[f32; 2]> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        (self.metrics)(font_id)
    }
    fn typographic_bounds(
        &self,
        font_id: FontId,
        glyph_id: GlyphId,
    ) -> anyhow::Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font_id, glyph_id)
    }
    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        NoopTextSystem.layout_line(text, font_size, runs)
    }
}

fn counting(metrics: fn(FontId) -> Option<[f32; 2]>) -> (TextSystem, Arc<Counting>) {
    let platform = Arc::new(Counting {
        metrics,
        asked: AtomicUsize::new(0),
    });
    (TextSystem::new(platform.clone()), platform)
}

/// A font's win metrics are those its platform gives, asked for once for
/// each font, whether it has them or not: font 1 has, font 2 hasn't.
#[test]
fn a_fonts_win_metrics_are_asked_for_once_for_each_font() {
    let (text_system, platform) = counting(|font| (font == FontId(1)).then_some([0.9, 0.3]));
    for _ in 0..3 {
        assert_eq!(text_system.win_metrics(FontId(1)), Some([0.9, 0.3]));
        assert_eq!(text_system.win_metrics(FontId(2)), None);
    }
    assert_eq!(platform.asked.load(Ordering::SeqCst), 2);
}

/// The underline is where the font's metrics put it and as thick as they
/// say, at the size it's drawn at: the test platform's fonts have theirs
/// 95 units of 1000 below the baseline, 60 thick.
#[test]
fn the_underline_is_where_the_fonts_metrics_put_it_at_its_size() {
    let (text_system, _) = counting(|_| None);
    let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() < 1e-4;
    assert!(near(
        text_system.underline_position(FontId(1), px(20.)),
        -1.9
    ));
    assert!(near(
        text_system.underline_thickness(FontId(1), px(20.)),
        1.2
    ));
    assert!(near(
        text_system.underline_position(FontId(1), px(40.)),
        -3.8
    ));
    assert!(near(
        text_system.underline_thickness(FontId(1), px(40.)),
        2.4
    ));
}

/// The test platform's text system, where a glyph's ink is `ink`, in its
/// font's units, 1000 an em.
struct Inked(Bounds<f32>);

impl PlatformTextSystem for Inked {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }
    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        NoopTextSystem.font_id(descriptor)
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }
    fn typographic_bounds(&self, _: FontId, glyph_id: GlyphId) -> anyhow::Result<Bounds<f32>> {
        anyhow::ensure!(glyph_id == GlyphId(1), "no such glyph");
        Ok(self.0)
    }
    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        NoopTextSystem.layout_line(text, font_size, runs)
    }
}

/// A glyph's ink is where its font has it, at the size it's drawn at, left
/// of its origin too; one with no ink, or that the font hasn't, has none.
#[test]
fn a_glyphs_ink_is_where_its_font_has_it_at_its_size() {
    let bounds = |ink: [f32; 4], glyph| {
        let [x, y, width, height] = ink;
        let ink = Bounds::new(point(x, y), size(width, height));
        TextSystem::new(Arc::new(Inked(ink))).glyph_bounds(FontId(1), px(20.), GlyphId(glyph))
    };
    let near = |ink, [x, y, width, height]: [f32; 4]| {
        let seen = bounds(ink, 1).unwrap();
        let seen = [seen.left(), seen.top(), seen.size.width, seen.size.height];
        seen.into_iter()
            .zip([x, y, width, height])
            .all(|(seen, expected)| (f32::from(seen) - expected).abs() < 1e-4)
    };
    assert!(near([50., -100., 400., 700.], [1., -2., 8., 14.]));
    assert!(near([-50., 0., 400., 700.], [-1., 0., 8., 14.]));
    assert_eq!(bounds([0., 0., 0., 0.], 1), None);
    assert_eq!(bounds([50., 0., 400., 700.], 2), None);
}

/// A platform's fonts say where their glyphs' ink is: an H's within its
/// advance and on the baseline, and a space has none.
#[test]
fn a_platforms_fonts_say_where_their_glyphs_ink_is() {
    let cx = crate::TestAppContext::with_native_text();
    let text_system = cx.text_system();
    let font_id = text_system.resolve_font(&crate::font("Helvetica"));
    let of = |ch| {
        let glyph = text_system
            .platform_text_system
            .glyph_for_char(font_id, ch)
            .unwrap();
        text_system.glyph_bounds(font_id, px(100.), glyph)
    };
    let h = of('H').expect("an H's ink");
    let advance = text_system.advance(font_id, px(100.), 'H').unwrap().width;
    assert!(h.left() > px(1.) && h.right() < advance - px(1.), "{h:?}");
    assert!(h.top().abs() < px(1.), "{h:?}");
    assert!(h.size.height > px(50.), "{h:?}");
    assert_eq!(of(' '), None);
}

/// On macOS, a font's win metrics are read from its own OS/2 table, in
/// ems of its own units: Helvetica's ascent above the baseline and its
/// descent below it, each a whole number of its units, and as far as a line
/// of it reaches or more.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_a_fonts_win_metrics_are_read_from_its_os2_table() {
    let cx = crate::TestAppContext::with_native_text();
    let text_system = cx.text_system();
    let font_id = text_system.font_id(&crate::font("Helvetica")).unwrap();
    let [ascent, descent] = text_system.win_metrics(font_id).expect("win metrics");
    assert!(ascent > 0. && descent > 0., "{ascent}, {descent}");
    let em = text_system.read_metrics(font_id, |metrics| metrics.units_per_em) as f32;
    for units in [ascent * em, descent * em] {
        assert!((units - units.round()).abs() < 1e-3, "{units} of {em}");
    }
    let size = px(1000.);
    let line = text_system.ascent(font_id, size) - text_system.descent(font_id, size);
    assert!(
        (ascent + descent) * 1000. >= f32::from(line) - 1.,
        "{ascent}, {descent}, {line:?}"
    );
}
