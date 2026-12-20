//! Plays: where a line is cut short to fit a width.

use super::*;
use crate::{FontId, GlyphId, ShapedGlyph, ShapedRun, point};
use std::cell::Cell;

/// A layout of glyphs, each its character's start and how far along the
/// line it is, `width` wide in all.
fn layout_of(glyphs: &[(usize, f32)], width: f32) -> LineLayout {
    LineLayout {
        font_size: px(16.),
        width: px(width),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: glyphs
                .iter()
                .map(|&(index, x)| ShapedGlyph {
                    id: GlyphId(0),
                    position: point(px(x), px(0.)),
                    index,
                    is_emoji: false,
                })
                .collect(),
        }],
        len: glyphs
            .iter()
            .map(|&(index, _)| index + 1)
            .max()
            .unwrap_or(0),
    }
}

/// `text` laid out left to right, a glyph to each character, a combining
/// mark none wide, `…` 10 wide and any other 10 wide but for what `wider`
/// adds to the text as a whole.
fn laid_out(text: &str, wider: &impl Fn(&str) -> f32) -> LineLayout {
    let mut x = 0.;
    let mut glyphs = Vec::new();
    for (index, c) in text.char_indices() {
        glyphs.push((index, x));
        x += if ('\u{300}'..='\u{36f}').contains(&c) {
            0.
        } else {
            10.
        };
    }
    layout_of(&glyphs, x + wider(text))
}

fn plain(text: &str) -> LineLayout {
    laid_out(text, &|_| 0.)
}

fn starts(line: &str, layout: &LineLayout) -> Vec<(usize, f32)> {
    cluster_starts(line, layout)
        .map(|(start, width)| (start, f32::from(width)))
        .collect()
}

/// A line can be cut where each cluster of characters starts, as wide as
/// its glyphs up to there.
#[test]
fn a_line_can_be_cut_where_each_cluster_starts() {
    assert_eq!(starts("abc", &plain("abc")), [(0, 0.), (1, 10.), (2, 20.)]);
}

/// A letter and its mark are one cluster, and the line is not cut between
/// them.
#[test]
fn a_letter_and_its_mark_are_not_cut_apart() {
    let line = "e\u{301}x";
    assert_eq!(starts(line, &plain(line)), [(0, 0.), (3, 10.)]);
}

/// Letters drawn as one glyph, as joined letters are, count the whole
/// glyph's width once the first of them is in.
#[test]
fn letters_drawn_as_one_glyph_count_it_once_the_first_is_in() {
    let joined = layout_of(&[(0, 0.), (2, 25.)], 35.);
    assert_eq!(starts("ffx", &joined), [(0, 0.), (1, 25.), (2, 25.)]);
}

/// A line read right to left, its glyphs given in reading order, is as
/// wide up to each cluster as its glyphs are along the line.
#[test]
fn a_line_read_right_to_left_is_as_wide_as_its_glyphs() {
    let backwards = layout_of(&[(0, 20.), (1, 10.), (2, 0.)], 30.);
    assert_eq!(starts("abc", &backwards), [(0, 0.), (1, 10.), (2, 20.)]);
}

/// The longest cut that fits with its suffix, at a cluster's start.
fn cut(line: &str, width: f32, wider: impl Fn(&str) -> f32) -> usize {
    let layout = |text: &str| laid_out(text, &wider);
    let mut kept = HashMap::default();
    let line = SharedString::from(line.to_owned());
    Cuts::of(&mut kept, &line, "…", &layout).longest_fitting(&line, px(width), &layout)
}

/// A line is cut as far along as fits with its suffix, and only where a
/// cluster starts.
#[test]
fn a_line_is_cut_as_far_as_fits_with_its_suffix() {
    assert_eq!(cut("abcdef", 45., |_| 0.), 3, "abc… is 40 wide");
    assert_eq!(cut("abcdef", 40., |_| 0.), 3, "just as wide fits");
    assert_eq!(cut("e\u{301}e\u{301}e\u{301}", 25., |_| 0.), 3);
}

/// A cut that fits as its clusters are in the whole line, but not as it
/// is drawn with its suffix, is moved back.
#[test]
fn a_cut_too_wide_as_drawn_is_moved_back() {
    let c_wider_before_the_suffix = |text: &str| if text.ends_with("c…") { 8. } else { 0. };
    assert_eq!(cut("abcdef", 45., c_wider_before_the_suffix), 2);
    let all_wider_before_the_suffix = |text: &str| if text.ends_with('…') { 30. } else { 0. };
    assert_eq!(cut("abcdef", 45., all_wider_before_the_suffix), 0);
}

/// A cut whose next one fits as drawn with its suffix, though not as its
/// clusters are in the whole line, is moved on.
#[test]
fn a_cut_whose_next_fits_as_drawn_is_moved_on() {
    let d_narrower_before_the_suffix = |text: &str| if text.ends_with("d…") { -15. } else { 0. };
    assert_eq!(cut("abcdef", 45., d_narrower_before_the_suffix), 4);
}

/// Where not even the suffix fits, the line is cut to nothing.
#[test]
fn a_line_is_cut_to_nothing_where_its_suffix_does_not_fit() {
    assert_eq!(cut("abcdef", 5., |_| 0.), 0);
}

/// A whole line fits a width it is less than a pixel wider than, as
/// boxes are whole pixels, and not one it is a pixel wider than.
#[test]
fn a_whole_line_fits_where_it_is_less_than_a_pixel_wider() {
    let layout = |text: &str| laid_out(text, &|_| 0.5);
    let mut kept = HashMap::default();
    let line = SharedString::from("abcdef");
    let cuts = Cuts::of(&mut kept, &line, "…", &layout);
    assert!(cuts.fit_whole(px(60.)));
    assert!(!cuts.fit_whole(px(59.)));
}

/// A line's widths are kept: it is laid out again only for a cut not yet
/// tried, or for another suffix.
#[test]
fn a_lines_widths_are_kept() {
    let laid = Cell::new(0);
    let layout = |text: &str| {
        laid.set(laid.get() + 1);
        plain(text)
    };
    let mut kept = HashMap::default();
    let line = SharedString::from("abcdef");
    Cuts::of(&mut kept, &line, "…", &layout);
    assert_eq!(laid.get(), 2, "the line and its suffix");
    Cuts::of(&mut kept, &line, "…", &layout).longest_fitting(&line, px(45.), &layout);
    let tried = laid.get();
    Cuts::of(&mut kept, &line, "…", &layout).longest_fitting(&line, px(45.), &layout);
    assert_eq!(laid.get(), tried, "nothing again for a cut tried");
    Cuts::of(&mut kept, &line, "...", &layout);
    assert_eq!(laid.get(), tried + 2, "again for another suffix");
}

/// A cut is laid out with its suffix only around where it fits, its
/// suffix counted in where it is guessed to fit.
#[test]
fn a_cut_is_laid_out_only_around_where_it_fits() {
    let laid = Cell::new(0);
    let layout = |text: &str| {
        laid.set(laid.get() + 1);
        plain(text)
    };
    let mut kept = HashMap::default();
    let line = SharedString::from("abcdef");
    let cuts = Cuts::of(&mut kept, &line, "...", &layout);
    laid.set(0);
    assert_eq!(
        cuts.longest_fitting(&line, px(45.), &layout),
        1,
        "a... is 40 wide"
    );
    assert_eq!(laid.get(), 2, "a... and ab...");
}

/// Once as many lines as can be are kept, another lets them all go, but
/// one already kept is kept with them.
#[test]
fn lines_kept_are_let_go_once_there_are_too_many() {
    let mut kept = HashMap::default();
    let lines: Vec<SharedString> = (0..MAX_CUT_LINES)
        .map(|n| SharedString::from(format!("line {n}")))
        .collect();
    for line in &lines {
        Cuts::of(&mut kept, line, "…", &plain);
    }
    assert_eq!(kept.len(), MAX_CUT_LINES);
    Cuts::of(&mut kept, &lines[7], "…", &plain);
    assert_eq!(kept.len(), MAX_CUT_LINES, "one kept is kept");
    Cuts::of(&mut kept, &SharedString::from("another"), "…", &plain);
    assert_eq!(kept.len(), 1, "another lets them all go");
}
