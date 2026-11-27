use std::sync::Arc;

use gpui::{SharedString, TestAppContext};

use super::*;
use crate::cue::Span;
use crate::render::raster;
use crate::render::testing::{Canvas, GREY, canvas, extent};

/// A font every test machine has.
const FONT: &str = "Helvetica";

/// Text subtitles laid out and drawn as a screenshot draws them, with
/// the system's own text system, over a grey picture `width` × `height`.
fn subtitled(width: usize, height: usize, text: &str, style: &SubtitleStyle) -> Canvas {
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let font = SharedString::from(FONT);
    let cue = Arc::new(CueContent {
        texts: vec![Text {
            text: text.into(),
            spans: vec![Span {
                len: text.len(),
                ..Span::default()
            }],
            placement: Placement::Bottom,
            styled: None,
            timed: None,
        }],
        bitmaps: Vec::new(),
    });
    let paints = cx.add_empty_window().update(|window, _| {
        raster::text_overlay(
            &[cue],
            style,
            &font,
            (width as f32, height as f32),
            None,
            &mut Places::default(),
            window,
        )
    });
    let mut picture = canvas(width, height, |_, _| [GREY; 3]);
    raster::draw_text(&mut picture, &paints, &text_system);
    cx.quit();
    picture
}

/// The white text, at least two thirds in.
fn ink(canvas: &Canvas) -> Option<[f32; 4]> {
    extent(canvas, |pixel| pixel[0] > 54000)
}

/// Black outline or box, at least two thirds over the grey.
fn shade(canvas: &Canvas) -> Option<[f32; 4]> {
    extent(canvas, |pixel| pixel[0] < 11000)
}

fn plain() -> SubtitleStyle {
    SubtitleStyle {
        edge: SubtitleEdge::None,
        ..SubtitleStyle::default()
    }
}

#[test]
fn draws_text_subtitles_at_the_size_and_height_settings_give() {
    let (width, height) = (640.0, 360.0);
    let style = plain();
    let shot = subtitled(640, 360, "HHHH", &style);
    let [left, top, right, bottom] = ink(&shot).expect("the cue is drawn");
    assert!(
        ((left + right) / 2.0 - (width - 1.0) / 2.0).abs() <= 2.0,
        "centered: {left}..{right}"
    );
    // Capitals are about 0.7 em, and the font 5% of the picture.
    let font = height * FONT_SIZE;
    let capitals = bottom - top + 1.0;
    assert!(
        (0.6 * font..=0.8 * font).contains(&capitals),
        "{capitals}px capitals in an {font}px font"
    );
    // In its line, which sits `position` of the picture above the bottom.
    let line_bottom = height * (1.0 - style.position);
    let line_top = line_bottom - font * LINE_HEIGHT;
    assert!(
        top >= line_top - 1.0 && bottom <= line_bottom + 1.0,
        "rows {top}..{bottom} in a line at {line_top}..{line_bottom}"
    );
    assert_eq!(shade(&shot), None, "no outline or box");

    let big = SubtitleStyle {
        size: 2.0,
        ..plain()
    };
    let [_, big_top, _, big_bottom] = ink(&subtitled(640, 360, "HHHH", &big)).unwrap();
    let grown = (big_bottom - big_top + 1.0) / capitals;
    assert!((1.8..=2.2).contains(&grown), "twice the size: {grown}×");

    let high = SubtitleStyle {
        position: 0.4,
        ..plain()
    };
    let [_, _, _, high_bottom] = ink(&subtitled(640, 360, "HHHH", &high)).unwrap();
    let raised = bottom - high_bottom;
    let expected = (high.position - style.position) * height;
    assert!(
        (raised - expected).abs() <= 1.0,
        "raised {raised}px, not {expected}px"
    );
}

#[test]
fn text_subtitles_scale_with_the_picture() {
    let small = ink(&subtitled(640, 360, "HHHH", &plain())).unwrap();
    let large = ink(&subtitled(1280, 720, "HHHH", &plain())).unwrap();
    let size = |[left, top, right, bottom]: [f32; 4]| (right - left + 1.0, bottom - top + 1.0);
    let ((small_width, small_height), (large_width, large_height)) = (size(small), size(large));
    // Twice as big, give or take the pixels edges round to.
    for (small, large, what) in [
        (small_width, large_width, "wide"),
        (small_height, large_height, "tall"),
    ] {
        assert!(
            (large - 2.0 * small).abs() <= 2.0,
            "{large}px {what} at twice the size, {small}px at once"
        );
    }
}

#[test]
fn long_text_subtitles_wrap_inside_the_picture() {
    let (width, height) = (180.0, 320.0);
    let text = "A subtitle far too long to fit on one row of a narrow picture";
    let [left, top, right, bottom] = ink(&subtitled(180, 320, text, &plain())).unwrap();
    let margin = width * (1.0 - WRAP_WIDTH) / 2.0;
    assert!(
        left >= margin - 2.0 && right <= width - margin + 2.0,
        "{left}..{right} inside {margin}..{}",
        width - margin
    );
    let line = height * FONT_SIZE * LINE_HEIGHT;
    assert!(
        bottom - top > 1.5 * line,
        "wrapped into rows: {top}..{bottom}"
    );
}

#[test]
fn draws_the_outline_or_box_settings_give() {
    let font = 360.0 * FONT_SIZE;

    let outlined = subtitled(640, 360, "HHHH", &SubtitleStyle::default());
    let text = ink(&outlined).unwrap();
    let outline = shade(&outlined).expect("an outline");
    let width = (font * EDGE_WIDTH).max(1.0);
    for (beyond, side) in [
        (text[0] - outline[0], "left"),
        (text[1] - outline[1], "top"),
        (outline[2] - text[2], "right"),
        (outline[3] - text[3], "bottom"),
    ] {
        assert!(
            (0.5..=width + 1.5).contains(&beyond),
            "the outline goes {beyond}px beyond the text on the {side}"
        );
    }

    let boxed = SubtitleStyle {
        background_opacity: 1.0,
        ..plain()
    };
    let shot = subtitled(640, 360, "HHHH", &boxed);
    let text = ink(&shot).unwrap();
    let back = shade(&shot).expect("a box");
    // Padded either side, past the capitals' own sides, and a line tall.
    let padding = font * BACKGROUND_PADDING;
    for (beyond, side) in [(text[0] - back[0], "left"), (back[2] - text[2], "right")] {
        assert!(
            (padding - 1.0..=padding + 4.0).contains(&beyond),
            "the box is {beyond}px wider than the text on the {side}"
        );
    }
    let tall = back[3] - back[1] + 1.0;
    assert!(
        (tall - font * LINE_HEIGHT).abs() <= 1.5,
        "a {tall}px box for a {}px line",
        font * LINE_HEIGHT
    );
    assert!(back[1] < text[1] && back[3] > text[3]);
}

#[test]
fn an_empty_row_has_no_box() {
    let boxed = SubtitleStyle {
        background_opacity: 1.0,
        ..plain()
    };
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts: vec![crate::ass::parse_ass(r"HH\N\NHH").unwrap()],
        bitmaps: Vec::new(),
    });
    let font = SharedString::from(FONT);
    let bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let place = TextPlace {
        picture: bounds,
        framing: None,
        visible: bounds,
        area: bounds,
        controls_top: None,
    };
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &boxed,
            &font,
            &place,
            &mut Places::default(),
            window,
        )
    });
    cx.quit();
    let boxes = marks
        .iter()
        .filter(|mark| matches!(mark, TextMark::Background { .. }))
        .count();
    assert_eq!(boxes, 2);
}
