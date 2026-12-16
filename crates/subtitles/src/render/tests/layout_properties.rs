use std::sync::Arc;

use gpui::{SharedString, TestAppContext};
use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::ass::{Dialogue, Script, parse};
use crate::render::testing::Turned;
use crate::style::{SubtitleArea, SubtitleWeight};

/// Any number a script can write: whole or not, with an exponent or
/// not, as far as f32 goes and past it.
const NUMBER: &str = r"-?[0-9]{1,6}(\.[0-9]{1,3})?(e[0-9]{1,2})?";

/// Lines of a script whose styles are any sizes, outlines, shadows and
/// boxes, and whose text is any words and drawings in override tags that
/// place, size, outline, blur, clip, move, fade, lower, turn, slant and
/// stretch it, space its letters, set its fonts and sing it.
#[hegel::composite]
fn lines(tc: &TestCase) -> Vec<Text> {
    let number = || gs::from_regex(NUMBER).fullmatch(true);
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: {}\nPlayResY: {}\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, BorderStyle, Outline, Shadow, Alignment, \
         MarginL, MarginR, MarginV\n\
         Style: Default,Helvetica,{},{},{},{},{},{},{},{}\n",
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(gs::sampled_from(vec![0, 1, 3, 4])),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(gs::integers::<i32>().min_value(-1).max_value(11)),
        tc.draw(number()),
        tc.draw(number()),
        tc.draw(number()),
    ));
    // Each `#` any number.
    let drawing = r"m( #){2}( [lbsnmpc]( #){0,6}){0,4}".replace('#', NUMBER);
    let tags = concat!(
        r"\{(\\an[1-9]|\\pos\(#,#\)|\\fs#|\\bord#|\\shad#|\\i?clip\((#,){3}#\)",
        r"|\\[us]1|\\b1|\\i1|\\i?clip\(([1-4],)?m( #){2}( [lbs]( #){2,6}){0,3}\)",
        r"|\\move\((#,){3}#\)|\\fad\(#,#\)|\\p-?[0-4]|\\pbo#|\\fr[xyz]?#",
        r"|\\fa[xy]#|\\fsc[xy]#|\\fs[-+]#|\\fsp#|\\blur#|\\be#|\\k[fo]?#",
        r"|\\fn(Courier|Georgia|No Such Font)?|\\org\(#,#\))*\}"
    )
    .replace('#', NUMBER);
    // A karaoke syllable less than a second long, its letters set apart
    // or not.
    let syllable = r"\{(\\fsp#)?\\k[fo]?[0-9]{1,2}\}".replace('#', NUMBER);
    let piece = || {
        hegel::one_of!(
            gs::from_regex(r"[A-Za-z ]{1,12}"),
            gs::sampled_from(vec![r"\N", " "]).map(str::to_owned),
            gs::from_regex(&drawing),
            gs::from_regex(&tags),
            gs::from_regex(&syllable),
        )
    };
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(3));
    (0..count)
        .filter_map(|_| {
            // Blurred from its start half the time, as one tag among the
            // others seldom is.
            let blurred = tc.draw(gs::booleans());
            let blur = if blurred {
                format!(r"{{\blur{}}}", tc.draw(number()))
            } else {
                String::new()
            };
            let source = format!(
                "0,0,Default,,0,0,0,,{blur}{}",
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
    let side = || f32::from(tc.draw(gs::integers::<u16>().min_value(1).max_value(4000)));
    let (width, height) = (side(), side());
    let block = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(width), px(height)),
    };
    // A picture of any size, turned or not, fitted in the block or
    // covering it; or the block itself. Text goes on what of it is in the
    // block, or anywhere in the block, as the style says.
    let framing = tc.draw(gs::booleans()).then(|| Turned {
        size: (side(), side()),
        turned: tc.draw(gs::booleans()),
    });
    let cover = tc.draw(gs::booleans());
    let picture = framing.map_or(block, |framing| framing.fit(block, cover));
    let visible = picture.intersect(&block);
    let place = TextPlace {
        picture,
        framing: framing.as_ref().map(|framing| framing as &dyn Framing),
        visible,
        area: match style.area {
            SubtitleArea::Picture => visible,
            SubtitleArea::Block => block,
        },
        controls_top: tc.draw(gs::booleans()).then(|| px(height * 0.8)),
        as_shapes: tc.draw(gs::booleans()),
    };
    // Sung any time from before it starts to a while after.
    let mut cue = CueContent {
        texts,
        bitmaps: Vec::new(),
    };
    cue.sing(tc.draw(gs::floats::<f64>().min_value(-1.0).max_value(5.0)));
    let cue = Arc::new(cue);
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
        gs::floats::<f32>()
            .min_value_exclusive(0.0)
            .max_value(100.0),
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
    // As tall as the picture at most, which a size worked out from its
    // height and back can be past by an ulp or two.
    for line_height in heights {
        assert!(
            line_height <= height * (1.0 + 4.0 * f32::EPSILON),
            "{line_height} on {height}"
        );
    }
}
