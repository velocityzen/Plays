//! Plays: the glyphs a line of text paints, and where, laid out by the
//! no-op text system: a letter 0.6 of the size wide, an emoji twice that,
//! an ascent 1.025 of the size and a descent of -0.275.

use super::*;
use crate::{TestAppContext, TestDispatcher, TextRun, WindowTextSystem, blue, font, red, size};
use rand::prelude::*;

/// `text` shaped at a size of 10, in `runs` of a length and a color,
/// wrapped to `wrap_width`.
fn shaped(text: &str, runs: &[(usize, Hsla)], wrap_width: Option<Pixels>) -> WrappedLine {
    let cx = TestAppContext::build(TestDispatcher::new(StdRng::seed_from_u64(0)), None);
    let text_system = WindowTextSystem::new(cx.text_system().clone());
    let runs: Vec<_> = runs
        .iter()
        .map(|&(len, color)| TextRun {
            len,
            font: font("Helvetica"),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let lines = text_system.shape_text(text.to_owned().into(), px(10.), &runs, wrap_width, None);
    let mut lines = lines.expect("shaped");
    assert_eq!(lines.len(), 1);
    lines.remove(0)
}

fn xs(glyphs: &[LineGlyph]) -> Vec<f32> {
    glyphs.iter().map(|glyph| glyph.origin.x.0).collect()
}

/// Each glyph sits on the baseline where `paint` puts it, half of what
/// the row leaves around the font's ascent and descent below its top, then
/// the ascent: 6.25 and 10.25 in a row 20 high. Each is as far along as it
/// is laid out, of its run's color, at the size it's drawn at; an emoji is
/// drawn in its own colors.
#[test]
fn each_glyph_sits_on_its_baseline_where_paint_puts_it_in_its_runs_color() {
    let line = shaped("Ab😀c", &[(2, red()), (5, blue())], None);
    let glyphs = line.glyphs(point(px(100.), px(50.)), px(20.), TextAlign::Left, None);
    assert_eq!(xs(&glyphs), [100., 106., 112., 124.]);
    for glyph in &glyphs {
        assert_eq!(glyph.origin.y, px(50. + 6.25 + 10.25));
        assert_eq!(glyph.font_size, px(10.));
    }
    let colors: Vec<_> = glyphs.iter().map(|glyph| glyph.color).collect();
    assert_eq!(colors, [red(), red(), blue(), blue()]);
    let emoji: Vec<_> = glyphs.iter().map(|glyph| glyph.is_emoji).collect();
    assert_eq!(emoji, [false, false, true, false]);
}

/// A line is aligned within the width of its bounds: 18 pixels of text
/// start 82 along in 100 aligned right, 41 centered. Without bounds, it's
/// aligned within its own width.
#[test]
fn a_line_is_aligned_within_its_bounds() {
    let line = shaped("Abc", &[(3, red())], None);
    let origin = point(px(100.), px(0.));
    let bounds = Some(Bounds::new(origin, size(px(100.), px(20.))));
    let at = |align, bounds| xs(&line.glyphs(origin, px(20.), align, bounds))[0];
    assert_eq!(at(TextAlign::Right, bounds), 182.);
    assert_eq!(at(TextAlign::Center, bounds), 141.);
    assert_eq!(at(TextAlign::Left, bounds), 100.);
    assert_eq!(at(TextAlign::Right, None), 100.);
}

/// A line wrapped onto a second row draws it a row lower, each row
/// aligned on its own: "one " is 24 pixels wide aligned right in 60, and
/// "two" 18.
#[test]
fn a_wrapped_lines_rows_are_a_row_apart_each_aligned_on_its_own() {
    let line = shaped("one two", &[(7, red())], Some(px(30.)));
    let origin = point(px(100.), px(50.));
    let bounds = Some(Bounds::new(origin, size(px(60.), px(40.))));
    let glyphs = line.glyphs(origin, px(20.), TextAlign::Right, bounds);
    assert_eq!(xs(&glyphs), [136., 142., 148., 154., 142., 148., 154.]);
    let rows: Vec<_> = glyphs.iter().map(|glyph| glyph.origin.y.0).collect();
    assert_eq!(rows, [66.5, 66.5, 66.5, 66.5, 86.5, 86.5, 86.5]);
}

/// A line of no text has no glyphs.
#[test]
fn a_line_of_no_text_has_no_glyphs() {
    let line = shaped("", &[], None);
    let glyphs = line.glyphs(point(px(0.), px(0.)), px(20.), TextAlign::Left, None);
    assert!(glyphs.is_empty(), "{glyphs:?}");
}
