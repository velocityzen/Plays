use std::sync::Arc;

use gpui::{SharedString, TestAppContext};
use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::ass::{Dialogue, Script, parse};
use crate::style::{SubtitleArea, SubtitleWeight};

/// Lines of a script whose styles are any sizes, outlines, shadows and
/// boxes, and whose text is any words and drawings in override tags that
/// place, size, outline, clip, move, fade, lower, turn, slant and stretch
/// it, and set its fonts.
#[hegel::composite]
fn lines(tc: &TestCase) -> Vec<Text> {
    let number = || gs::integers::<i32>().min_value(-50).max_value(2000);
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: {}\nPlayResY: {}\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, BorderStyle, Outline, Shadow, Alignment, \
         MarginL, MarginR, MarginV\n\
         Style: Default,Helvetica,{},{},{},{},{},{},{},{}\n",
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(gs::sampled_from(vec![1, 3])),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(gs::integers::<i32>().min_value(-1).max_value(11)),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(number()),
    ));
    let piece = || {
        hegel::one_of!(
            gs::from_regex(r"[A-Za-z ]{1,12}"),
            gs::sampled_from(vec![r"\N", " "]).map(str::to_owned),
            gs::from_regex(r"m( [-0-9]{1,4}){2}( [lbsnmpc]( [-0-9]{1,4}){0,6}){0,4}"),
            gs::from_regex(concat!(
                r"\{(\\an[1-9]|\\pos\([-0-9]{1,4},[-0-9]{1,4}\)|\\fs[0-9]{1,4}|\\bord[0-9]{1,3}",
                r"|\\shad[0-9]{1,3}|\\i?clip\(([-0-9]{1,4},){3}[-0-9]{1,4}\)|\\[us]1|\\b1|\\i1",
                r"|\\i?clip\(([1-4],)?m( [-0-9]{1,4}){2}( [lbs]( [-0-9]{1,4}){2,6}){0,3}\)",
                r"|\\move\(([-0-9]{1,4},){3}[-0-9]{1,4}\)|\\fad\([0-9]{1,4},[0-9]{1,4}\)",
                r"|\\p-?[0-4]|\\pbo-?[0-9]{1,3}(\.[0-9])?|\\fr[xyz]?-?[0-9]{1,3}(\.[0-9])?",
                r"|\\fa[xy]-?[0-9](\.[0-9]{1,2})?|\\fsc[xy][0-9]{1,4}|\\fs[-+][0-9]{1,2}",
                r"|\\fn(Courier|Georgia|No Such Font)?",
                r"|\\org\([-0-9]{1,4},[-0-9]{1,4}\))*\}"
            )),
        )
    };
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(3));
    (0..count)
        .filter_map(|_| {
            let source = format!(
                "0,0,Default,,0,0,0,,{}",
                tc.draw(gs::vecs(piece()).max_size(6)).concat()
            );
            let line = Dialogue::parse(&source);
            parse(line.text, Some((&script, &line)))
        })
        .collect()
}

/// Any style: sizes, positions and opacities past their ranges too.
#[hegel::composite]
fn style(tc: &TestCase) -> SubtitleStyle {
    let any = || gs::floats::<f32>().min_value(-10.0).max_value(10.0);
    SubtitleStyle {
        file_styles: tc.draw(gs::booleans()),
        weight: tc.draw(gs::sampled_from(vec![
            SubtitleWeight::Regular,
            SubtitleWeight::Bold,
        ])),
        size: tc.draw(any()),
        edge: tc.draw(gs::sampled_from(vec![
            SubtitleEdge::None,
            SubtitleEdge::Outline,
            SubtitleEdge::Shadow,
        ])),
        background_opacity: tc.draw(any()),
        area: tc.draw(gs::sampled_from(vec![
            SubtitleArea::Picture,
            SubtitleArea::Block,
        ])),
        position: tc.draw(any()),
        ..SubtitleStyle::default()
    }
    .clamped()
}

fn finite(bounds: &Bounds<Pixels>) -> bool {
    [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    ]
    .iter()
    .all(|v| f32::from(*v).is_finite())
        && bounds.size.width >= px(0.)
        && bounds.size.height >= px(0.)
}

/// Every mark, those clipped too, has finite bounds.
fn assert_finite(marks: &[TextMark]) {
    for mark in marks {
        match mark {
            TextMark::Background { bounds, radius, .. } => {
                assert!(finite(bounds), "{bounds:?}");
                assert!(f32::from(*radius).is_finite() && *radius >= px(0.));
            }
            TextMark::Line {
                area, line_height, ..
            } => {
                assert!(finite(area), "{area:?}");
                assert!(f32::from(*line_height) > 0.0);
            }
            TextMark::Clipped { bounds, marks, .. } => {
                assert!(finite(bounds), "{bounds:?}");
                assert_finite(marks);
            }
            TextMark::Shaped { edges, marks, .. } => {
                let ends = edges.iter().flatten().flatten();
                assert!(ends.into_iter().all(|at| at.is_finite()), "{edges:?}");
                assert_finite(marks);
            }
            TextMark::Shape { marks, grown, cut } => {
                assert!(
                    grown.iter().all(|w| w.is_finite() && *w >= 0.0),
                    "{grown:?}"
                );
                assert_finite(marks);
                assert_finite(cut);
            }
            TextMark::Transformed { projection, marks } => {
                let numbers = projection.matrix.iter().flatten();
                assert!(numbers.into_iter().all(|v| v.is_finite()), "{projection:?}");
                assert!(projection.floor > 0.0 && projection.floor.is_finite());
                assert!(projection.stretch > 0.0 && projection.stretch.is_finite());
                assert_finite(marks);
            }
            TextMark::Blurred { blur, marks } => {
                let sigma = blur.sigma;
                assert!(sigma.iter().all(|s| s.is_finite() && *s >= 0.0), "{blur:?}");
                assert!(blur.passes <= 127, "{blur:?}");
                assert_finite(marks);
            }
        }
    }
}

#[hegel::test(test_cases = 40)]
fn any_lines_in_any_style_lay_out_where_they_can_be_drawn(tc: TestCase) {
    let texts = tc.draw(lines());
    let style = tc.draw(style());
    let (width, height) = (
        f32::from(tc.draw(gs::integers::<u16>().min_value(1).max_value(4000))),
        f32::from(tc.draw(gs::integers::<u16>().min_value(1).max_value(4000))),
    );
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(width), px(height)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: tc.draw(gs::booleans()).then(|| px(height * 0.8)),
        as_shapes: tc.draw(gs::booleans()),
    };
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &style,
            &family,
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    assert_finite(&marks);
}

/// Every line's height, however deep its mark.
fn line_heights(marks: &[TextMark], heights: &mut Vec<f32>) {
    for mark in marks {
        match mark {
            TextMark::Line { line_height, .. } => heights.push(f32::from(*line_height)),
            TextMark::Clipped { marks, .. }
            | TextMark::Shaped { marks, .. }
            | TextMark::Transformed { marks, .. }
            | TextMark::Blurred { marks, .. } => line_heights(marks, heights),
            TextMark::Shape { marks, cut, .. } => {
                line_heights(marks, heights);
                line_heights(cut, heights);
            }
            TextMark::Background { .. } => {}
        }
    }
}

#[hegel::test(test_cases = 40)]
fn a_plain_line_of_any_size_is_no_taller_than_the_picture(tc: TestCase) {
    let scale = tc.draw(hegel::one_of!(
        gs::floats::<f32>().min_value(0.5).max_value(100.0),
        gs::floats::<f32>().min_value(100.0).max_value(f32::MAX),
        gs::just(f32::MAX),
    ));
    let words = tc.draw(gs::from_regex("[A-Za-z]{1,8}( [A-Za-z]{1,8}){0,3}"));
    let text = Text {
        text: words.clone(),
        spans: vec![crate::cue::Span {
            len: words.len(),
            ..crate::cue::Span::default()
        }],
        placement: Placement::Bottom,
        align: Align::Center,
        cue_box: None,
        text_box: None,
        styled: None,
        timed: None,
        size: scale,
        fonts: Vec::new(),
    };
    let style = SubtitleStyle {
        file_styles: true,
        size: tc.draw(gs::floats::<f32>().min_value(0.0).max_value(10.0)),
        ..SubtitleStyle::default()
    }
    .clamped();
    let (width, height) = (
        f32::from(tc.draw(gs::integers::<u16>().min_value(1).max_value(4000))),
        f32::from(tc.draw(gs::integers::<u16>().min_value(1).max_value(4000))),
    );
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(width), px(height)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: tc.draw(gs::booleans()),
    };
    let cue = Arc::new(CueContent {
        texts: vec![text],
        bitmaps: Vec::new(),
    });
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &style,
            &family,
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    assert_finite(&marks);
    let mut heights = Vec::new();
    line_heights(&marks, &mut heights);
    for line_height in heights {
        assert!(line_height <= height * 1.001, "{line_height} on {height}");
    }
}
