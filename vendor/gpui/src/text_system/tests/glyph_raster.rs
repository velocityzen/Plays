//! Plays: glyphs of a line rasterized into memory, with the machine's own
//! text system and fonts.
#![cfg(any(
    target_os = "macos",
    all(
        any(target_os = "linux", target_os = "freebsd"),
        any(feature = "wayland", feature = "x11")
    )
))]

use super::*;
use crate::{Pixels, TestAppContext, TextAlign, TextRun, WindowTextSystem, black, font, point, px};

/// The glyphs of `text` at a size of 20, on a row 30 high at 10 along, in
/// a font the machine has.
fn glyphs(cx: &TestAppContext, text: &str) -> Vec<LineGlyph> {
    let text_system = cx.text_system();
    let family = ["Helvetica", "DejaVu Sans"]
        .into_iter()
        .find(|family| text_system.font_id(&font(*family)).is_ok())
        .expect("a font");
    let run = TextRun {
        len: text.len(),
        font: font(family),
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let window_text = WindowTextSystem::new(text_system.clone());
    let lines = window_text.shape_text(text.to_owned().into(), px(20.), &[run], None, None);
    let line = lines.expect("shaped").remove(0);
    line.glyphs(point(px(10.), px(0.)), px(30.), TextAlign::Left, None)
}

fn rasterized(cx: &TestAppContext, glyph: &LineGlyph, scale_factor: f32) -> GlyphRaster {
    let raster = cx.text_system().rasterize_line_glyph(glyph, scale_factor);
    let raster = raster.expect("rasterized").expect("pixels");
    let [width, height] = [raster.size.width.0, raster.size.height.0];
    assert!(width > 0 && height > 0, "{raster:?}");
    assert_eq!(raster.bytes.len(), (width * height) as usize);
    assert!(raster.bytes.iter().any(|coverage| *coverage > 128));
    raster
}

fn near(a: i32, b: i32) -> bool {
    (a - b).abs() <= 2
}

/// A glyph's rasterized as coverage where it's drawn: an "H" stands on its
/// baseline, its left side at about where it starts. At twice the scale,
/// it's about twice as big and twice as far along and down.
#[test]
fn a_glyph_is_rasterized_where_its_drawn_at_the_scale_its_drawn_at() {
    let cx = TestAppContext::with_native_text();
    let glyph = glyphs(&cx, "H").remove(0);
    let at_one = rasterized(&cx, &glyph, 1.);
    let (x, baseline) = (glyph.origin.x.0 as i32, glyph.origin.y.0 as i32);
    assert!((x - 1..=x + 4).contains(&at_one.origin.x.0), "{at_one:?}");
    let bottom = at_one.origin.y.0 + at_one.size.height.0;
    assert!(at_one.origin.y.0 < baseline - 8, "{at_one:?} {baseline}");
    assert!(near(bottom, baseline), "{at_one:?} {baseline}");
    let at_two = rasterized(&cx, &glyph, 2.);
    for (one, two) in [
        (at_one.size.width.0, at_two.size.width.0),
        (at_one.size.height.0, at_two.size.height.0),
        (at_one.origin.x.0, at_two.origin.x.0),
        (at_one.origin.y.0, at_two.origin.y.0),
    ] {
        assert!(near(one * 2, two), "{at_one:?} {at_two:?}");
    }
}

/// A glyph half a pixel along is rasterized for where it is in its pixel,
/// not as one at its start.
#[test]
fn a_glyph_part_of_a_pixel_along_is_rasterized_for_it() {
    let cx = TestAppContext::with_native_text();
    let glyph = glyphs(&cx, "H").remove(0);
    let along = |x: f32| {
        let mut glyph = glyph.clone();
        glyph.origin.x = Pixels(x);
        rasterized(&cx, &glyph, 1.).bytes
    };
    assert_ne!(along(10.), along(10.5));
}

/// A glyph without pixels, such as a space, has no raster.
#[test]
fn a_glyph_without_pixels_has_no_raster() {
    let cx = TestAppContext::with_native_text();
    let glyphs = glyphs(&cx, "H H");
    let raster = cx.text_system().rasterize_line_glyph(&glyphs[1], 2.);
    assert!(raster.expect("rasterized").is_none());
}
