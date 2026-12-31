use std::borrow::Cow;
use std::rc::Rc;
use std::slice;
use std::sync::Arc;

use gpui::{Hsla, Point, Projection, ShapedGlyph, TestAppContext, point, rgba, size};

use super::boxes::grow;
use super::shape::FEATURES;
use super::wrap::rows;
use super::*;
use crate::ass::{self as script, Dialogue, Edge, Script};
use crate::cue::{CueContent, FontLoader as _, Fonts};
use crate::render::layout::{row_widths, text_marks};
use crate::render::testing::{Canvas, GREY, Turned, Upright, canvas, extent, installed, near};
use crate::render::{CueLayout, raster};
use crate::style::SubtitleStyle;
use crate::ycbcr::{Matrix, YCbCr};

/// A font every Mac has, which the tests that need it check for.
pub(super) const FONT: &str = "Helvetica";

/// `lines` (each a style's name and text) of a script 640 × 360 whose
/// Default style is in `font`, 36 tall, white with no outline or shadow,
/// its margins 20, 30 and 40; its Box style the same, boxed 6 wide; its
/// Wide style the same, its side margins more than the picture; its Back
/// style the same, of BorderStyle 4, its shadow red and 6 out.
pub(super) fn texts(font: &str, lines: &[(&str, &str)]) -> Vec<Text> {
    let script = script_in(font);
    lines
        .iter()
        .map(|(style, text)| {
            let source = format!("0,0,{style},,0,0,0,,{text}");
            let line = Dialogue::parse(&source);
            script::parse(line.text, Some((&script, &line))).unwrap()
        })
        .collect()
}

/// `lines`, each a ReadOrder, a layer and a text, in the Default style of
/// the script `texts` has, in Helvetica.
fn events(lines: &[(i32, i32, &str)]) -> Vec<Text> {
    let script = script_in(FONT);
    lines
        .iter()
        .map(|(order, layer, text)| {
            let source = format!("{order},{layer},Default,,0,0,0,,{text}");
            let line = Dialogue::parse(&source);
            script::parse(line.text, Some((&script, &line))).unwrap()
        })
        .collect()
}

/// The script `texts` has, its styles in `font`.
fn script_in(font: &str) -> Script {
    script_with(font, "")
}

/// The script `texts` has, its styles in `font`, with more `info`.
fn script_with(font: &str, info: &str) -> Script {
    Script::parse(&format!(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n{info}\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, OutlineColour, BackColour, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV\n\
         Style: Default,{font},36,&H00FFFFFF,&H00000000,&H00000000,1,0,0,2,20,30,40\n\
         Style: Box,{font},36,&H00FFFFFF,&H00000000,&H00000000,3,6,0,2,20,30,40\n\
         Style: Wide,{font},36,&H00FFFFFF,&H00000000,&H00000000,1,0,0,2,400,400,40\n\
         Style: Back,{font},36,&H00FFFFFF,&H00000000,&H000000FF,4,0,6,2,20,30,40\n"
    ))
}

/// A picture `width` × `height`, upright or (`turned`) a quarter turn
/// clockwise, shown at its size at the top left of the block, which it
/// fills.
fn place(width: f32, height: f32, turned: bool) -> TextPlace<'static> {
    let framing = Turned {
        size: (width, height),
        turned,
    };
    let (shown_width, shown_height) = framing.shown();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(shown_width), px(shown_height)),
    };
    TextPlace {
        picture,
        framing: Some(Box::leak(Box::new(framing))),
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    }
}

/// The rows each line of the `texts` wraps into in `place`, where they
/// go and how they line up there.
fn lines_in(
    texts: Vec<Text>,
    style: &SubtitleStyle,
    place: &TextPlace,
) -> Vec<(Rc<WrappedLine>, Bounds<Pixels>, TextAlign)> {
    lines_with(Vec::new(), texts, style, place)
}

/// The lines as `lines_in` has them, once the fonts of `files` are loaded.
fn lines_with(
    files: Vec<Vec<u8>>,
    texts: Vec<Text>,
    style: &SubtitleStyle,
    place: &TextPlace,
) -> Vec<(Rc<WrappedLine>, Bounds<Pixels>, TextAlign)> {
    let mut cx = TestAppContext::with_native_text();
    cx.update(|cx| cx.text_system().load(files));
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            style,
            &family,
            place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    unclipped(marks)
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Line {
                line, area, align, ..
            } => Some((line, area, align)),
            _ => None,
        })
        .collect()
}

/// The words of each line of the `texts` in `place`, in the order they're
/// drawn, and where they go, those that collide where `places` had them
/// if they still can be.
fn placed(texts: Vec<Text>, place: &TextPlace, places: &mut Places) -> Vec<(String, f32, f32)> {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let style = SubtitleStyle::default();
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(&[cue], &style, &family, place, places, window.text_system())
    });
    cx.quit();
    unclipped(marks)
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Line { line, area, .. } => Some((
                line.text.to_string(),
                f32::from(area.top()),
                f32::from(area.bottom()),
            )),
            _ => None,
        })
        .collect()
}

/// The bottom of each line of `texts` placed as `placed` places them,
/// rounded to tenths.
fn bottoms(texts: Vec<Text>, places: &mut Places) -> Vec<(String, f32)> {
    placed(texts, &place(640.0, 360.0, false), places)
        .into_iter()
        .map(|(words, _, bottom)| (words, (bottom * 10.0).round() / 10.0))
        .collect()
}

fn named(lines: &[(&str, f32)]) -> Vec<(String, f32)> {
    lines
        .iter()
        .map(|(words, at)| ((*words).to_owned(), *at))
        .collect()
}

/// `marks`, those clipped or transformed among them as they'd be without.
fn unclipped(marks: Vec<TextMark>) -> Vec<TextMark> {
    marks
        .into_iter()
        .flat_map(|mark| match mark {
            TextMark::Clipped { marks, .. }
            | TextMark::Shaped { marks, .. }
            | TextMark::Transformed { marks, .. } => unclipped(marks),
            mark => vec![mark],
        })
        .collect()
}

/// Where each line of the `texts` that's clipped in `place` shows, or
/// (if inverse) doesn't.
fn clips_in(texts: Vec<Text>, place: &TextPlace) -> Vec<(Bounds<Pixels>, bool)> {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let style = SubtitleStyle::default();
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &style,
            &family,
            place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    marks
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Clipped {
                bounds, inverse, ..
            } => Some((bounds, inverse)),
            _ => None,
        })
        .collect()
}

/// Each line of the `texts` that's clipped to a drawing in `place`: its
/// edges there, whether it's inverse, and whether what it clips is also
/// clipped to a rectangle.
fn shapes_in(texts: Vec<Text>, place: &TextPlace) -> Vec<(Vec<Edge>, bool, bool)> {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let style = SubtitleStyle::default();
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &style,
            &family,
            place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    marks
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Shaped {
                edges,
                inverse,
                marks,
            } => {
                let rect = matches!(marks.as_slice(), [TextMark::Clipped { .. }]);
                Some((edges.to_vec(), inverse, rect))
            }
            _ => None,
        })
        .collect()
}

/// Where each line of the `texts` goes in `place`, and how its rows line
/// up there.
fn laid_out(
    texts: Vec<Text>,
    style: &SubtitleStyle,
    place: &TextPlace,
) -> Vec<(Bounds<Pixels>, TextAlign)> {
    lines_in(texts, style, place)
        .into_iter()
        .map(|(_, area, align)| (area, align))
        .collect()
}

/// `texts` laid out and drawn as a screenshot draws them, over a grey
/// picture 640 × 360.
fn drawn(texts: Vec<Text>, style: &SubtitleStyle) -> Canvas {
    drawn_with(Vec::new(), texts, style)
}

/// The picture `drawn` makes, once the fonts of `files` are loaded.
fn drawn_with(files: Vec<Vec<u8>>, texts: Vec<Text>, style: &SubtitleStyle) -> Canvas {
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    text_system.load(files);
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let framing = Turned {
        size: (640.0, 360.0),
        turned: false,
    };
    let font = SharedString::from(FONT);
    let paints = cx.add_empty_window().update(|window, _| {
        let places = &mut Places::default();
        raster::text_overlay(
            CueLayout {
                cues: &[cue],
                style,
                font: &font,
                framing: Some(&framing),
                places,
                controls_top: None,
                text_system: window.text_system(),
            },
            (640.0, 360.0),
        )
    });
    let mut picture = canvas(640, 360, |_, _| [GREY; 3]);
    raster::draw_text(&mut picture, &paints, &text_system);
    cx.quit();
    picture
}

fn ink(canvas: &Canvas) -> Option<[f32; 4]> {
    extent(canvas, |pixel| pixel.iter().all(|c| *c > 54000))
}

fn shade(canvas: &Canvas) -> Option<[f32; 4]> {
    extent(canvas, |pixel| pixel.iter().all(|c| *c < 11000))
}

#[test]
fn lines_go_where_their_alignments_and_margins_say() {
    let lines = [
        ("Default", r"{\an7}Top left"),
        ("Default", r"{\an3}Bottom right"),
        ("Default", r"{\an5}Middle"),
    ];
    let areas = laid_out(
        texts(FONT, &lines),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let [(top_left, left), (bottom_right, right), (middle, center)] = areas[..] else {
        panic!("{} lines", areas.len());
    };
    // Wrapped within the margins, a line 36 tall.
    for area in [top_left, bottom_right, middle] {
        near(f32::from(area.size.width), 640.0 - 20.0 - 30.0, 0.01);
        near(f32::from(area.size.height), 36.0, 0.01);
        near(f32::from(area.left()), 20.0, 0.01);
    }
    assert_eq!(
        (left, right, center),
        (TextAlign::Left, TextAlign::Right, TextAlign::Center)
    );
    near(f32::from(top_left.top()), 40.0, 0.01);
    near(f32::from(bottom_right.bottom()), 360.0 - 40.0, 0.01);
    near(f32::from(middle.top()) + 18.0, 180.0, 0.01);

    // At twice the size, and as big again as the settings say.
    let style = SubtitleStyle {
        size: 2.0,
        ..SubtitleStyle::default()
    };
    let areas = laid_out(texts(FONT, &lines), &style, &place(1280.0, 720.0, false));
    near(f32::from(areas[0].0.top()), 80.0, 0.01);
    near(f32::from(areas[0].0.size.height), 36.0 * 2.0 * 2.0, 0.01);
    near(f32::from(areas[1].0.size.width), 1280.0 - 100.0, 0.01);

    // Margins with no room between them leave a quarter of the picture,
    // in its middle.
    let areas = laid_out(
        texts(FONT, &[("Wide", "Squeezed")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    near(f32::from(areas[0].0.size.width), 160.0, 0.01);
    near(f32::from(areas[0].0.left()), 240.0, 0.01);
}

#[test]
fn a_scripts_font_size_is_its_lines_height() {
    // Arial's ascent and descent come to more than its em.
    let lines = lines_in(
        texts("Arial", &[("Default", "Hello")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let layout = &lines[0].0.unwrapped_layout;
    let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
    near(ascent + descent, 36.0, 0.5);
    let em = f32::from(layout.font_size);
    assert!(em < 34.0, "an em of {em}px");
}

#[test]
fn lines_along_an_edge_stack_the_first_nearest_it() {
    let lines = [
        ("Default", "First"),
        ("Default", r"{\an8}Top"),
        ("Default", "Second"),
        ("Default", r"{\an8}Under it"),
    ];
    let style = SubtitleStyle::default();
    let areas = laid_out(texts(FONT, &lines), &style, &place(640.0, 360.0, false));
    let bottoms: Vec<f32> = [0, 2].map(|at| f32::from(areas[at].0.bottom())).into();
    assert_eq!(bottoms, [320.0, 284.0]);
    let tops: Vec<f32> = [1, 3].map(|at| f32::from(areas[at].0.top())).into();
    assert_eq!(tops, [40.0, 76.0]);

    // Above the controls while they show.
    let mut lifted = place(640.0, 360.0, false);
    lifted.controls_top = Some(px(300.));
    let areas = laid_out(texts(FONT, &lines), &style, &lifted);
    let bottom = f32::from(areas[0].0.bottom());
    assert!((290.0..300.0).contains(&bottom), "at {bottom}");
    near(f32::from(areas[2].0.bottom()), bottom - 36.0, 0.01);
    near(f32::from(areas[1].0.top()), 40.0, 0.01);

    // Unless the file's styles are off: then they're as the settings say.
    let plain = SubtitleStyle {
        file_styles: false,
        ..style
    };
    let areas = laid_out(texts(FONT, &lines), &plain, &place(640.0, 360.0, false));
    assert!(areas.iter().all(|(_, align)| *align == TextAlign::Center));
    assert!(areas.iter().all(|(area, _)| f32::from(area.left()) != 20.0));
}

/// How far each line of `events` (as `events` has them, then their
/// effects) moves up when the controls show with their top at 300, in a
/// picture 640 × 360.
fn lifts(lines: &[(i32, &str, &str)]) -> Vec<f32> {
    let script = script_in(FONT);
    let texts = || -> Vec<Text> {
        lines
            .iter()
            .enumerate()
            .map(|(order, (layer, effect, text))| {
                let source = format!("{order},{layer},Default,,0,0,0,{effect},{text}");
                let line = Dialogue::parse(&source);
                script::parse(line.text, Some((&script, &line))).unwrap()
            })
            .collect()
    };
    let tops = |controls: Option<f32>| -> Vec<f32> {
        let mut place = place(640.0, 360.0, false);
        place.controls_top = controls.map(px);
        laid_out(texts(), &SubtitleStyle::default(), &place)
            .into_iter()
            .map(|(area, _)| f32::from(area.top()))
            .collect()
    };
    let (still, moved) = (tops(None), tops(Some(300.0)));
    still
        .iter()
        .zip(moved)
        .map(|(still, moved)| still - moved)
        .collect()
}

#[test]
fn placed_lines_under_the_controls_move_up_as_far_as_the_bottom_lines_do() {
    let lifts = lifts(&[
        (0, "", "Bottom"),
        // Under the controls, then into where the bottom line was, then
        // above it.
        (0, "", r"{\an5\pos(100,310)}Under"),
        (0, "", r"{\an2\move(300,295,300,295)}Into"),
        (0, "", r"{\an2\pos(500,280)}Above"),
        (0, "", r"{\an5\pos(100,100)}Top"),
        (0, "", r"{\an8}Up top"),
    ]);
    let lift = lifts[0];
    assert!(lift > 1.0, "{lifts:?}");
    for (at, expected) in [lift, lift, lift, 0.0, 0.0, 0.0].into_iter().enumerate() {
        near(lifts[at], expected, 1e-3);
    }

    // As far as the one moved furthest, a bigger one on a layer of its
    // own, kept a quarter of its font size above the controls.
    let lifts = self::lifts(&[
        (0, "", r"{\fs72}Big"),
        (1, "", "Bottom"),
        (2, "", r"{\an5\pos(100,310)}Under"),
    ]);
    assert!(lifts[0] > lifts[1] + 1.0, "{lifts:?}");
    near(lifts[2], lifts[0], 1e-3);

    // With a banner along the bottom, but not one scrolling up, or none.
    let lifts = self::lifts(&[
        (0, "Banner;10", "Bottom"),
        (1, "", r"{\an5\pos(100,310)}Under"),
    ]);
    near(lifts[1], lifts[0], 1e-3);
    for lines in [
        &[
            (0, "Scroll up;0;360;10", "Rising"),
            (1, "", r"{\an5\pos(100,310)}Under"),
        ][..],
        &[(1, "", r"{\an5\pos(100,310)}Under")][..],
    ] {
        assert_eq!(self::lifts(lines).last(), Some(&0.0), "{lines:?}");
    }
}

#[test]
fn pos_puts_a_line_where_it_says_on_the_picture() {
    let lines = [
        ("Default", r"{\an5\pos(100,50)}X"),
        ("Default", r"{\an1\pos(600,300)}Y"),
    ];
    let style = SubtitleStyle::default();
    let areas = laid_out(texts(FONT, &lines), &style, &place(640.0, 360.0, false));
    let center = |area: Bounds<Pixels>| {
        let center = area.center();
        (f32::from(center.x), f32::from(center.y))
    };
    let (x, y) = center(areas[0].0);
    near(x, 100.0, 0.01);
    near(y, 50.0, 0.01);
    // Its alignment's corner is at the point: bottom left here.
    assert_eq!(areas[1].1, TextAlign::Left);
    near(f32::from(areas[1].0.left()), 600.0, 0.01);
    near(f32::from(areas[1].0.bottom()), 300.0, 0.01);

    // Turned with the picture, which shows 360 × 640.
    let turned = place(640.0, 360.0, true);
    let areas = laid_out(texts(FONT, &lines), &style, &turned);
    let framing = turned.framing.unwrap();
    let ([x, y, ..], _) = framing.place([100.0 / 640.0, 50.0 / 360.0, 0.0, 0.0]);
    let (seen_x, seen_y) = center(areas[0].0);
    near(seen_x, x * 360.0, 0.01);
    near(seen_y, y * 640.0, 0.01);
    assert!(seen_x > 180.0, "the top left is now at the top right");
    near(f32::from(areas[0].0.size.height), 36.0, 0.01);
}

#[test]
fn a_script_sized_line_is_as_big_as_its_script_says_whatever_the_settings_say() {
    // Placed, set apart, and one of a style most of whose lines are placed.
    let sizes = |size: f32| {
        let mut texts = texts(
            FONT,
            &[
                ("Default", r"{\an5\pos(320,100)\fsp8}Placed"),
                ("Default", r"{\fsp8}Free"),
                ("Default", r"{\an8\fsp8}Template's"),
            ],
        );
        texts[2].styled.as_mut().unwrap().script_sized = true;
        let style = SubtitleStyle {
            size,
            ..SubtitleStyle::default()
        };
        let mut sizes: Vec<(String, f32, f32)> =
            lines_in(texts, &style, &place(640.0, 360.0, false))
                .into_iter()
                .map(|(line, area, _)| {
                    let width = line.unwrapped_layout.width;
                    (
                        line.text.to_string(),
                        f32::from(width),
                        f32::from(area.size.height),
                    )
                })
                .collect();
        sizes.sort_by(|a, b| a.0.cmp(&b.0));
        sizes
    };
    let (whole, half) = (sizes(1.0), sizes(0.5));
    let [free, placed, template] = &half[..] else {
        panic!("{half:?}");
    };
    assert_eq!((placed, template), (&whole[1], &whole[2]));
    near(free.2, 18.0, 0.01);
    near(whole[0].2, 36.0, 0.01);
}

#[test]
fn an_outline_is_one_shape_cut_out_under_a_see_through_fill() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let [left, top, right, bottom] = ink(&draw("HHHH")).unwrap();
    let row = ((top + bottom) / 2.0) as usize;
    let at = |canvas: &Canvas, x: f32| canvas.pixels[row * canvas.width + x as usize];
    // Black at half over the grey, where its copies would overlap too.
    let half = draw(r"{\bord6\3a&H80&}HHHH");
    assert_eq!(at(&half, left - 3.0), [16448; 3]);
    assert_eq!(at(&half, right + 3.0), [16448; 3]);
    // Under white at half, the grey shows, not the outline.
    let faint = draw(r"{\bord6\1a&H80&}HHHH");
    assert_eq!(at(&faint, left + 2.0), [49087; 3]);
    assert_eq!(at(&faint, right + 3.0), [0; 3]);
    // Under opaque white, it's whole.
    let solid = draw(r"{\bord6}HHHH");
    assert_eq!(at(&solid, left + 2.0), [65535; 3]);
}

#[test]
fn each_run_has_its_own_outline_and_shadow_drawn_as_shapes() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    // Two letters apart, an H's stems at each end of them.
    let [left, top, right, bottom] = ink(&draw("H      H")).unwrap();
    let middle = (top + bottom) / 2.0;
    let dark = |canvas: &Canvas, x: f32, y: f32| {
        canvas.pixels[y as usize * canvas.width + x as usize][0] < 11000
    };
    let outlined = |text: &str| {
        let canvas = draw(text);
        [3.0, 7.0].map(|off| {
            (
                dark(&canvas, left - off, middle),
                dark(&canvas, right + off, middle),
            )
        })
    };
    assert_eq!(
        outlined(r"{\bord0}H      {\bord5}H"),
        [(false, true), (false, false)]
    );
    assert_eq!(
        outlined(r"{\bord5}H      {\bord0}H"),
        [(true, false), (false, false)]
    );
    assert_eq!(
        outlined(r"{\bord9}H      {\bord5}H"),
        [(true, true), (true, false)]
    );
    // An opaque shadow down and right of the first's left stem, and of the
    // last's right one.
    let shadowed = |text: &str| {
        let canvas = draw(&text.replace('|', r"\4a&H00&"));
        let down = bottom + 3.0;
        (
            dark(&canvas, left + 7.0, down),
            dark(&canvas, right + 4.0, down),
        )
    };
    assert_eq!(shadowed(r"{\shad0|}H      {\shad6}H"), (false, true));
    assert_eq!(shadowed(r"{\shad6|}H      {\shad0}H"), (true, false));
    assert_eq!(shadowed(r"{\shad6|}H      {\shad6}H"), (true, true));
}

#[test]
fn runs_whose_outlines_are_as_wide_are_outlined_as_one_shape() {
    // Those in a row; and no shape is made of a shadow that none has.
    let shapes = |text: &str| -> Vec<[f32; 2]> {
        let marks = marks_of(&[("Default", text)], true);
        let grown = marks.iter().filter_map(|mark| match mark {
            TextMark::Shape { grown, .. } => Some(*grown),
            _ => None,
        });
        grown.collect()
    };
    let (thin, thick) = ([1.0; 2], [3.0; 2]);
    let runs = r"{\bord3\shad2}A{\shad0}B{\bord1}C";
    assert_eq!(shapes(runs), [thick, thick, thin]);
    let runs = r"{\bord3}A{\bord0}B{\bord3}C";
    assert_eq!(shapes(runs), [thick, thick]);
}

#[test]
fn each_run_has_its_own_outline_and_shadow_drawn_as_copies() {
    // How far each copy of one of the text's three runs is from its fill,
    // which are the last three.
    let copies = |text: &str| -> Vec<[f32; 2]> {
        let lines: Vec<(String, Point<Pixels>)> = marks_of(&[("Default", text)], false)
            .into_iter()
            .filter_map(|mark| match mark {
                TextMark::Line { line, area, .. } => {
                    let runs = &line.unwrapped_layout.runs;
                    let glyphs = runs.iter().flat_map(|run| &run.glyphs);
                    let at: Vec<usize> = glyphs.map(|glyph| glyph.index).collect();
                    Some((format!("{at:?}"), area.origin))
                }
                _ => None,
            })
            .collect();
        let (copies, fills) = lines.split_at(lines.len() - 3);
        let copies = copies.iter().map(|(glyphs, at)| {
            let (_, own) = fills.iter().find(|(own, _)| own == glyphs).unwrap();
            [f32::from(at.x - own.x), f32::from(at.y - own.y)]
        });
        copies.collect()
    };
    // A shadow with no outline is drawn once: none of the second's.
    let shadows = copies(r"{\bord0\shad4}A{\shad0}B{\xshad-3}C");
    assert_eq!(shadows.len(), 2, "{shadows:?}");
    near_all(shadows[0], [4.0, 4.0]);
    near_all(shadows[1], [-3.0, 0.0]);
    // Its outline in rings around it: none around the first, the widest
    // as far out as the run's is.
    let rings = copies(r"{\bord0}A{\bord1}B{\xbord5\ybord2}C");
    let once = copies(r"{\bord0}A{\bord1}B{\bord0}C").len();
    let widest = |copies: &[[f32; 2]]| {
        let far = |of: [f32; 2]| of.map(f32::abs);
        let copies = copies.iter().copied().map(far);
        copies.fold([0.0_f32; 2], |[x, y], [across, down]| {
            [x.max(across), y.max(down)]
        })
    };
    assert!(0 < once && once < rings.len());
    // An opaque shadow is in rings too, and a see-through one drawn once,
    // so that it's no darker where they'd overlap.
    let shadow = |tags: &str| {
        copies(&format!(
            r"{{\bord1\shad4{tags}}}A{{\bord0\shad0}}B{{\1c&H0000FF&}}C"
        ))
    };
    assert_eq!(shadow("").len(), 2 * once + 1);
    assert_eq!(shadow(r"\4a&H80&").len(), once + 1);
    near_all(widest(&rings[..once]), [1.0, 1.0]);
    near_all(widest(&rings[once..]), [5.0, 2.0]);
}

#[test]
fn a_runs_rules_and_drawings_have_its_own_outline_and_shadow() {
    // The rules or the drawings of two runs: what's behind their fills, and
    // the fills.
    let drawn = |text: &str| -> (Vec<[f32; 4]>, [[f32; 4]; 2]) {
        let mut drawn: Vec<[f32; 4]> = backgrounds(texts(FONT, &[("Default", text)]))
            .0
            .into_iter()
            .map(|(bounds, _)| edges_of(bounds))
            .collect();
        let fills = drawn.split_off(drawn.len() - 2);
        (drawn, fills.try_into().unwrap())
    };
    let (none, [one, two]) = drawn(r"{\bord0\shad0\u1}HH{\1c&H0000FF&}HH");
    assert!(none.is_empty(), "{none:?}");
    let grown = |[left, top, right, bottom]: [f32; 4], by: f32| {
        [left - by, top - by, right + by, bottom + by]
    };
    let off = |edges: [f32; 4], by: f32| edges.map(|edge| edge + by);
    for (text, expected) in [
        (r"{\bord0\u1}HH{\bord3}HH", vec![grown(two, 3.0)]),
        (r"{\bord2\u1}HH{\bord0}HH", vec![grown(one, 2.0)]),
        (
            r"{\bord2\u1}HH{\bord3}HH",
            vec![grown(one, 2.0), grown(two, 3.0)],
        ),
        (r"{\shad0\u1}HH{\shad3}HH", vec![off(two, 3.0)]),
        (
            r"{\shad2\u1}HH{\shad3}HH",
            vec![off(one, 2.0), off(two, 3.0)],
        ),
    ] {
        let (behind, _) = drawn(text);
        assert_eq!(behind.len(), expected.len(), "{text}: {behind:?}");
        for (behind, expected) in behind.into_iter().zip(expected) {
            near_all(behind, expected);
        }
    }

    let square = "m 0 0 l 9 0 9 9 0 9";
    let (behind, [one, two]) = drawn(&format!(r"{{\shad2\p1}}{square}{{\shad3}}{square}"));
    assert_eq!(behind.len(), 2, "{behind:?}");
    near_all(behind[0], off(one, 2.0));
    near_all(behind[1], off(two, 3.0));
    let (behind, _) = drawn(&format!(r"{{\shad0\p1}}{square}{{\shad3}}{square}"));
    assert_eq!(behind.len(), 1, "{behind:?}");
    near_all(behind[0], off(two, 3.0));
    // In rings, all around the second only.
    let (behind, [_, two]) = drawn(&format!(r"{{\bord0\p1}}{square}{{\bord2}}{square}"));
    assert!(behind.len() >= 8);
    for edges in behind {
        let [x, y] = [edges[0] - two[0], edges[1] - two[1]];
        assert!(x.hypot(y) < 2.01, "{edges:?} around {two:?}");
    }
}

#[test]
fn an_underline_is_outlined_shadowed_and_cut_out_with_its_letters() {
    if !installed(FONT) {
        return;
    }
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    // Between two letters, where only the underline goes, at its middle.
    let [left, _, right, _] = ink(&draw("H      H")).unwrap();
    let x = ((left + right) / 2.0) as usize;
    let underlined = draw(r"{\u1}H      H");
    let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels[y * canvas.width + x];
    let under: Vec<usize> = (0..underlined.height)
        .filter(|&y| at(&underlined, x, y)[0] > 54000)
        .collect();
    let (top, bottom) = (under[0], under[under.len() - 1]);
    // A red outline below it.
    let outlined = draw(r"{\u1\bord4\3c&H0000FF&}H      H");
    assert_eq!(at(&outlined, x, bottom + 2), [65535, 0, 0]);
    // A blue shadow of it.
    let shadowed = draw(r"{\u1\shad6\4c&HFF0000&}H      H");
    assert_eq!(at(&shadowed, x + 6, top + 6), [0, 0, 65535]);
    // Under it at half, the grey, not the outline.
    let faint = draw(r"{\u1\bord4\1a&H80&\3c&H0000FF&}H      H");
    assert_eq!(at(&faint, x, top), [49087; 3]);
}

#[test]
fn a_wide_outline_goes_all_around_a_small_letter() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let [left, top, right, bottom] = ink(&draw(".")).expect("a dot");
    let outlined = draw(r"{\bord20}.");
    // How far a pixel's middle is from the dot.
    let from_dot = |x: usize, y: usize| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let across = (left - x).max(x - right - 1.0).max(0.0);
        let down = (top - y).max(y - bottom - 1.0).max(0.0);
        across.hypot(down)
    };
    let mut around = 0;
    for (at, pixel) in outlined.pixels.iter().enumerate() {
        let (x, y) = (at % outlined.width, at / outlined.width);
        if (3.0..18.0).contains(&from_dot(x, y)) {
            assert!(pixel[0] < 11000, "({x}, {y}) is {pixel:?}");
            around += 1;
        }
    }
    assert!(around > 900, "{around} pixels around");
}

#[test]
fn an_emojis_outline_is_its_outline_in_the_outlines_color() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let face = |canvas: &Canvas| extent(canvas, |[r, g, b]| r > 50000 && g > 35000 && b < 30000);
    if face(&draw("\u{1F600}")).is_none() {
        test_skipped::skip(
            test_skipped::Need::Fonts,
            "no font here draws emoji in color",
        );
        return;
    }
    let outlined = draw("{\\bord6\\3c&H0000FF&}\u{1F600}");
    let red = extent(&outlined, |[r, g, b]| r > 54000 && g < 11000 && b < 11000);
    let yellow = face(&outlined);
    let [left, top, right, bottom] = red.expect("a red outline");
    let [face_left, face_top, face_right, face_bottom] = yellow.expect("its face");
    // All around its face, not copies of it.
    for (outside, side) in [
        (face_left - left, "left"),
        (face_top - top, "top"),
        (right - face_right, "right"),
        (bottom - face_bottom, "bottom"),
    ] {
        assert!(outside > 4.0, "{outside} on the {side}: {red:?} {yellow:?}");
    }
}

#[test]
fn a_line_is_drawn_in_its_colors() {
    let style = SubtitleStyle::default();
    let red = drawn(texts(FONT, &[("Default", r"{\c&H0000FF&}HHHH")]), &style);
    let reds = extent(&red, |[r, g, b]| r > 54000 && g < 11000 && b < 11000);
    let [left, top, right, bottom] = reds.expect("red text");
    assert_eq!(ink(&red), None, "and no white");
    assert_eq!(shade(&red), None, "no outline or shadow");
    // Centered between its margins, 36 tall with capitals about 0.7 of it.
    near((left + right) / 2.0, (20.0 + 610.0) / 2.0, 3.0);
    assert!(bottom <= 320.0 && bottom > 300.0, "rows {top}..{bottom}");
    let capitals = bottom - top + 1.0;
    assert!((18.0..29.0).contains(&capitals), "{capitals}px capitals");

    let faint = drawn(texts(FONT, &[("Default", r"{\1a&HFF&}HHHH")]), &style);
    assert_eq!(ink(&faint), None, "all see-through");
}

#[test]
fn outlines_shadows_and_boxes_are_as_wide_as_the_script_says() {
    let style = SubtitleStyle::default();
    let draw = |style_name: &str, text: &str| drawn(texts(FONT, &[(style_name, text)]), &style);
    let plain = draw("Default", "HHHH");
    let [left, top, right, bottom] = ink(&plain).unwrap();

    let outlined = draw("Default", r"{\bord4}HHHH");
    let [outline_left, outline_top, outline_right, outline_bottom] = shade(&outlined).unwrap();
    near(outline_left, left - 4.0, 1.5);
    near(outline_right, right + 4.0, 1.5);
    near(outline_top, top - 4.0, 1.5);
    near(outline_bottom, bottom + 4.0, 1.5);

    let shadowed = draw("Default", r"{\shad4\4a&H00&}HHHH");
    let [_, _, shadow_right, shadow_bottom] = shade(&shadowed).unwrap();
    near(shadow_right, right + 4.0, 1.5);
    near(shadow_bottom, bottom + 4.0, 1.5);
    // A shadow is the outlined text's, a see-through one drawn once: half
    // over the grey.
    let row = ((top + bottom) / 2.0) as usize;
    let past_outline = |canvas: &Canvas| canvas.pixels[row * canvas.width + right as usize + 6];
    let opaque = draw("Default", r"{\bord3\shad4\4a&H00&}HHHH");
    assert!(
        past_outline(&opaque)[0] < 11000,
        "{:?}",
        past_outline(&opaque)
    );
    let see_through = draw("Default", r"{\bord3\shad4\4a&H80&}HHHH");
    assert_eq!(past_outline(&see_through), [16448; 3]);
    let see_through = draw("Default", r"{\shad4\4a&H80&}HHHH");
    assert_eq!(
        shade(&see_through),
        None,
        "no darker where copies would meet"
    );

    let boxed = draw("Box", "HHHH");
    let [box_left, box_top, box_right, box_bottom] = shade(&boxed).unwrap();
    // Out from where the row's glyphs start and end, a line tall, and
    // solid between the letters.
    assert!(
        box_left < left - 6.0 && box_left > left - 12.0,
        "{box_left}"
    );
    assert!(
        box_right > right + 6.0 && box_right < right + 12.0,
        "{box_right}"
    );
    near(box_bottom - box_top + 1.0, 36.0 + 12.0, 1.5);
    let solid =
        (left as usize..right as usize).all(|x| boxed.pixels[row * boxed.width + x] != [GREY; 3]);
    assert!(solid, "the box is solid");
    // Lined up with its rows, as they're lined up.
    let [_, _, right_box, _] = shade(&draw("Box", r"{\an3}HHHH")).unwrap();
    near(right_box, 610.0 + 6.0, 1.5);
}

#[test]
fn outlines_and_shadows_are_as_wide_and_far_across_and_down_as_the_script_says() {
    let style = SubtitleStyle::default();
    let draw = |style_name: &str, text: &str| drawn(texts(FONT, &[(style_name, text)]), &style);
    let [left, top, right, bottom] = ink(&draw("Default", "HHHH")).unwrap();
    let edges = |text: &str| shade(&draw("Default", text)).unwrap();
    let [wide_left, wide_top, wide_right, wide_bottom] = edges(r"{\xbord4}HHHH");
    near(wide_left, left - 4.0, 1.5);
    near(wide_right, right + 4.0, 1.5);
    near(wide_top, top, 1.5);
    near(wide_bottom, bottom, 1.5);
    let [tall_left, tall_top, tall_right, tall_bottom] = edges(r"{\ybord4}HHHH");
    near(tall_left, left, 1.5);
    near(tall_right, right, 1.5);
    near(tall_top, top - 4.0, 1.5);
    near(tall_bottom, bottom + 4.0, 1.5);
    // Shadows go left and up too.
    let [shadow_left, shadow_top, ..] = edges(r"{\xshad-4\yshad-3\4a&H00&}HHHH");
    near(shadow_left, left - 4.0, 1.5);
    near(shadow_top, top - 3.0, 1.5);
    // Each in its own units across and down: here twice as many pixels
    // across as down. (Its Format line is its own, which would scale them
    // with the canvas.)
    let script = script_with(
        FONT,
        "LayoutResX: 320\nLayoutResY: 360\nScaledBorderAndShadow: no",
    );
    let in_layout = |text: &str| {
        let source = format!("0,0,Default,,0,0,0,,{text}");
        let line = Dialogue::parse(&source);
        let text = script::parse(line.text, Some((&script, &line))).unwrap();
        shade(&drawn(vec![text], &style)).unwrap()
    };
    let [wide_left, wide_top, ..] = in_layout(r"{\bord4}HHHH");
    near(wide_left, left - 8.0, 1.5);
    near(wide_top, top - 4.0, 1.5);
    let [_, _, far_right, far_bottom] = in_layout(r"{\shad4\4a&H00&}HHHH");
    near(far_right, right + 8.0, 1.5);
    near(far_bottom, bottom + 4.0, 1.5);
    // Boxes reach out as far as their outlines across and down, and their
    // shadows go either way.
    let [_, _, _, plain_bottom] = shade(&draw("Box", "HHHH")).unwrap();
    let [_, _, _, below] = shade(&draw("Box", r"{\yshad4\4a&H00&}HHHH")).unwrap();
    near(below, plain_bottom + 4.0, 1.5);
    let [box_left, box_top, _, box_bottom] = shade(&draw("Box", r"{\xbord10\ybord2}HHHH")).unwrap();
    assert!(
        box_left < left - 10.0 && box_left > left - 16.0,
        "{box_left}"
    );
    near(box_bottom - box_top + 1.0, 36.0 + 4.0, 1.5);
}

/// The boxes and rules `texts` draw in a 640 × 360 picture, in order; the
/// underline position and thickness and the x-height of the font they're
/// drawn in, at the size it's drawn; and the first text's first baseline
/// with letters on it, its font's win ascent down.
fn backgrounds(texts: Vec<Text>) -> (Vec<(Bounds<Pixels>, Hsla)>, [f32; 4]) {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let place = place(640.0, 360.0, false);
    let family = SharedString::from(FONT);
    let style = SubtitleStyle::default();
    let found = cx.add_empty_window().update(|window, _| {
        let places = &mut Places::default();
        let marks = unclipped(text_marks(
            &[cue],
            &style,
            &family,
            &place,
            places,
            window.text_system(),
        ));
        let shaped = marks.iter().find_map(|mark| match mark {
            TextMark::Line {
                line,
                area,
                line_height,
                ..
            } if !line.unwrapped_layout.runs.is_empty() => {
                Some((line.clone(), area.top(), *line_height))
            }
            _ => None,
        });
        let metrics = shaped.map_or([0.0; 4], |(line, top, line_height)| {
            let layout = &line.unwrapped_layout;
            let (font, size) = (layout.runs[0].font_id, layout.font_size);
            let text_system = window.text_system();
            let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
            let below = text_system.win_metrics(font).map_or_else(
                || (f32::from(line_height) - ascent - descent) / 2.0 + ascent,
                |[ascent, _]| ascent * f32::from(size),
            );
            [
                f32::from(text_system.underline_position(font, size)),
                f32::from(text_system.underline_thickness(font, size)),
                f32::from(text_system.x_height(font, size)),
                f32::from(top) + below,
            ]
        });
        let backgrounds = marks
            .into_iter()
            .filter_map(|mark| match mark {
                TextMark::Background { bounds, color, .. } => Some((bounds, color)),
                _ => None,
            })
            .collect();
        (backgrounds, metrics)
    });
    cx.quit();
    found
}

fn color(rgba_color: u32) -> Hsla {
    rgba(rgba_color).into()
}

#[test]
fn underlines_and_strikethroughs_go_where_their_font_says() {
    let (rules, [position, thickness, x_height, baseline]) =
        backgrounds(texts(FONT, &[("Default", r"{\u1\s1}HHHH")]));
    let [(under, white), (strike, _)] = rules[..] else {
        panic!("{rules:?}");
    };
    assert_eq!(white, color(0xffff_ffff));
    near(f32::from(under.size.height), thickness.max(1.0), 0.01);
    near(f32::from(strike.size.height), thickness.max(1.0), 0.01);
    // The underline's middle where the font has it, below the baseline,
    // and the strikethrough's halfway up the x-height.
    let middle = |bounds: Bounds<Pixels>| f32::from(bounds.center().y);
    assert!(position < 0.0, "{position}");
    near(middle(under), baseline - position, 0.01);
    near(
        middle(under) - middle(strike),
        x_height / 2.0 - position,
        0.01,
    );
    // A pixel thick at least.
    let (tiny, [_, thin, ..]) = backgrounds(texts(FONT, &[("Default", r"{\fs4\u1}HH")]));
    assert!(thin < 1.0, "{thin}");
    near(f32::from(tiny[0].0.size.height), 1.0, 0.01);
}

#[test]
fn a_rule_is_as_wide_as_each_letter_not_what_sets_them_apart() {
    // Where the rules of `HAM` with `tags` go across, and where its letters
    // start and its row ends.
    let rules = |tags: &str, text: &str| -> Vec<[f32; 2]> {
        let text = format!("{{{tags}}}{text}");
        backgrounds(texts(FONT, &[("Default", &text)]))
            .0
            .into_iter()
            // Not a drawing's fill.
            .filter(|(bounds, _)| bounds.size.height < px(10.0))
            .map(|(bounds, _)| [f32::from(bounds.left()), f32::from(bounds.right())])
            .collect()
    };
    for tag in [r"\u1", r"\s1"] {
        let (starts, end) = glyphs_across(r"{\fsp10}HAM");
        let apart = rules(&format!(r"{tag}\fsp10"), "HAM");
        let expected = [
            [starts[0], starts[1] - 10.0],
            [starts[1], starts[2] - 10.0],
            [starts[2], end - 10.0],
        ];
        assert_eq!(apart.len(), 3, "{tag}: {apart:?}");
        for (rule, expected) in apart.into_iter().zip(expected) {
            near_all(rule, expected);
        }
        // Those that touch are one, spaces between them too.
        let (starts, end) = glyphs_across("HA M");
        let [whole] = rules(tag, "HA M")[..] else {
            panic!("{tag}: {:?}", rules(tag, "HA M"));
        };
        near_all(whole, [starts[0], end]);
        // So are those over each other, to where the last one goes.
        let (starts, end) = glyphs_across(r"{\fsp-5}HAM");
        let [whole] = rules(&format!(r"{tag}\fsp-5"), "HAM")[..] else {
            panic!("{tag}: {:?}", rules(&format!(r"{tag}\fsp-5"), "HAM"));
        };
        near_all(whole, [starts[0], end + 5.0]);
    }
    // Letters set back past those before them have theirs too, each where
    // it is.
    let (starts, _) = glyphs_across(r"{\fsp-60}HAM");
    let mut lefts: Vec<f32> = rules(r"\u1\fsp-60", "HAM")
        .iter()
        .map(|rule| rule[0])
        .collect();
    lefts.sort_by(f32::total_cmp);
    assert!(starts[2] < starts[1] && starts[1] < starts[0], "{starts:?}");
    near_all(
        <[f32; 3]>::try_from(lefts).unwrap(),
        [starts[2], starts[1], starts[0]],
    );
    // A drawing has none; the letters on either side of it do.
    let drawing = r"A{\p1}m 0 0 l 50 0 50 20 0 20{\p0}B";
    let ruled = rules(r"\u1", drawing);
    let [first, second] = ruled[..] else {
        panic!("{ruled:?}");
    };
    near(second[0] - first[1], 50.0, 0.1);
}

#[test]
fn underlines_and_strikethroughs_are_outlined_and_shadowed_with_their_text() {
    let black = color(0x0000_00ff);
    let rules = |text: &str| backgrounds(texts(FONT, &[("Default", text)])).0;
    let outlined = rules(r"{\u1\bord3\shad2\4a&H00&}HHHH");
    let [(shadow, shade), (outline, edge), (fill, _)] = outlined[..] else {
        panic!("{outlined:?}");
    };
    assert_eq!(outline, grow(fill, [3.0; 2]));
    assert_eq!((shade, edge), (black, black));
    // An opaque shadow is the outlined rule's, a see-through one the rule's.
    assert_eq!(shadow, outline + point(px(2.0), px(2.0)));
    let see_through = rules(r"{\u1\bord3\shad2\4a&H80&}HHHH");
    assert_eq!(see_through[0].0, fill + point(px(2.0), px(2.0)));
    // Across and down on their own.
    let apart = rules(r"{\u1\xbord4\ybord1\xshad-2\yshad0}HHHH");
    let [(shadow, _), (outline, _), (fill, _)] = apart[..] else {
        panic!("{apart:?}");
    };
    assert_eq!(outline, grow(fill, [4.0, 1.0]));
    assert_eq!(shadow, outline + point(px(-2.0), px(0.0)));
    // Neither without one.
    assert_eq!(rules(r"{\u1\bord0\shad0}HHHH").len(), 1);
    // Boxed, the box is the outline and shadow.
    let boxed = backgrounds(texts(FONT, &[("Box", r"{\u1}HHHH")])).0;
    assert_eq!(boxed.len(), 2, "{boxed:?}");
    assert_eq!(boxed[1].1, color(0xffff_ffff));
}

#[test]
fn boxes_go_behind_each_run_in_its_own_colors_and_widths() {
    let boxes = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    let runs = boxes(r"{\3c&H0000FF&}HH{\3c&HFF0000&\bord10}HH");
    let [(red, reds), (blue, blues)] = runs[..] else {
        panic!("{runs:?}");
    };
    assert_eq!((reds, blues), (color(0xff00_00ff), color(0x0000_ffff)));
    // Side by side, each as far out as its own outline: the style's 6, then
    // 10.
    near(
        f32::from(red.right()) - 6.0,
        f32::from(blue.left()) + 10.0,
        0.01,
    );
    near(f32::from(red.size.height), 36.0 + 12.0, 0.01);
    near(f32::from(blue.size.height), 36.0 + 20.0, 0.01);
    // Shadows of their own, under all the boxes.
    let shadowed = boxes(r"HH{\shad4\4c&H00FF00&}HH");
    let [(shadow, green), (_, _), (second, _)] = shadowed[..] else {
        panic!("{shadowed:?}");
    };
    assert_eq!(green, color(0x00ff_00ff));
    assert_eq!(shadow, second + point(px(4.0), px(4.0)));
    // Each row's reach out above and below as its own say.
    let rows = boxes(r"One\N{\bord2}Two\NThree");
    let [(one, _), (two, _), (three, _)] = rows[..] else {
        panic!("{rows:?}");
    };
    near(f32::from(one.size.height), 36.0 + 12.0, 0.01);
    near(f32::from(two.size.height), 36.0 + 4.0, 0.01);
    near(f32::from(three.size.height), 36.0 + 4.0, 0.01);
    near(f32::from(two.top()), f32::from(one.bottom()) - 8.0, 0.01);
    // Runs of a look but of other sizes are each as tall as they are.
    let sizes = boxes(r"One{\fs18}Two");
    let heights = sizes
        .iter()
        .map(|(bounds, _)| f32::from(bounds.size.height));
    near_all(
        <[f32; 2]>::try_from(heights.collect::<Vec<_>>()).unwrap(),
        [48.0, 30.0],
    );
    // An empty row has none.
    let after = boxes(r"\NOne");
    near(f32::from(after[0].0.size.height), 36.0 + 12.0, 0.01);
    // In their own units across and down: here twice as many pixels across.
    let script = script_with(
        FONT,
        "LayoutResX: 320\nLayoutResY: 360\nScaledBorderAndShadow: no",
    );
    let source = r"0,0,Box,,0,0,0,,{\shad2}HHHH";
    let line = Dialogue::parse(source);
    let text = script::parse(line.text, Some((&script, &line))).unwrap();
    let wide = backgrounds(vec![text]).0;
    let [(shadow, _), (front, _)] = wide[..] else {
        panic!("{wide:?}");
    };
    assert_eq!(shadow, front + point(px(4.0), px(2.0)));
    let plain = boxes("HHHH")[0].0;
    near(
        f32::from(front.size.width),
        f32::from(plain.size.width) + 12.0,
        0.01,
    );
    near(
        f32::from(front.size.height),
        f32::from(plain.size.height),
        0.01,
    );
}

/// The width of each row of `text` in the Default style, and where each
/// of its glyphs starts, on a picture `width` wide.
pub(super) fn spread(text: &str, width: f32) -> Vec<(f32, Vec<f32>)> {
    lines_in(
        texts(FONT, &[("Default", text)]),
        &SubtitleStyle::default(),
        &place(width, width * 9.0 / 16.0, false),
    )
    .iter()
    .map(|(line, _, _)| {
        let layout = &line.unwrapped_layout;
        let xs = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        (f32::from(layout.width), xs)
    })
    .collect()
}

#[test]
fn letters_are_set_apart_by_their_spacing_the_last_too() {
    let [(plain, xs)] = &spread("HHHH", 640.0)[..] else {
        panic!();
    };
    let [(spaced, apart)] = &spread(r"{\fsp5}HHHH", 640.0)[..] else {
        panic!();
    };
    near(*spaced, plain + 20.0, 0.01);
    for (at, (x, apart)) in xs.iter().zip(apart).enumerate() {
        near(*apart, x + 5.0 * at as f32, 0.01);
    }
    // Closer for less than none, and only from where it's set.
    near(spread(r"{\fsp-2}HHHH", 640.0)[0].0, plain - 8.0, 0.01);
    let [(part, partly)] = &spread(r"HH{\fsp5}HH", 640.0)[..] else {
        panic!();
    };
    near(*part, plain + 10.0, 0.01);
    near(partly[2], xs[2], 0.01);
    near(partly[3], xs[3] + 5.0, 0.01);
    // A mark with the letter it's on.
    let marked = spread("e\u{301}e", 640.0)[0].0;
    near(spread("{\\fsp5}e\u{301}e", 640.0)[0].0, marked + 10.0, 0.01);
    // In the script's units, and on each row.
    let large = spread("HHHH", 1280.0)[0].0;
    near(spread(r"{\fsp5}HHHH", 1280.0)[0].0, large + 40.0, 0.01);
    let rows = spread(r"{\fsp5}HH\NHHH", 640.0);
    let widths: Vec<f32> = rows.iter().map(|(width, _)| *width).collect();
    let unspaced: Vec<f32> = spread(r"HH\NHHH", 640.0)
        .iter()
        .map(|(width, _)| *width)
        .collect();
    near(widths[0], unspaced[0] + 10.0, 0.01);
    near(widths[1], unspaced[1] + 15.0, 0.01);
    let below = spread(r"HH\N{\fsp5}HHH", 640.0);
    near(below[0].0, unspaced[0], 0.01);
    near(below[1].0, unspaced[1] + 15.0, 0.01);
    let third = spread(r"A\NB\N{\fsp5}CC", 640.0);
    near(third[2].0, spread("CC", 640.0)[0].0 + 10.0, 0.01);
    // Wrapped, each row as its letters are.
    let wrapped = spread(r"HHHHHHHHHHHHHHHH {\fsp5}HHHHHHHHHHHH", 640.0);
    let [(first, _), (second, _)] = wrapped[..] else {
        panic!("{wrapped:?}");
    };
    near(first, spread("HHHHHHHHHHHHHHHH", 640.0)[0].0, 0.01);
    near(second, spread("HHHHHHHHHHHH", 640.0)[0].0 + 60.0, 0.01);
    // Narrower than nothing, set back further than they're wide.
    let two = spread("HH", 640.0)[0].0;
    near(spread(r"{\fsp-100}HH", 640.0)[0].0, two - 200.0, 0.01);
}

/// Where the white of `text`, a line of `style`, goes across.
fn across_in(style: &str, text: &str) -> (f32, f32) {
    let picture = drawn(texts(FONT, &[(style, text)]), &SubtitleStyle::default());
    let [left, _, right, _] = ink(&picture).unwrap();
    (left, right)
}

#[test]
fn a_row_is_lined_up_by_its_width_below_nothing_too() {
    if !installed(FONT) {
        return;
    }
    // A letter's spacing is after it: centered, it's half of that further
    // right, and right-aligned all of it, however far back it sets.
    for (align, moved) in [(2, 0.5), (3, 1.0), (1, 0.0)] {
        let (left, right) = across_in("Default", &format!(r"{{\an{align}}}i"));
        for spacing in [-4.0, -12.0, -18.0] {
            let text = format!(r"{{\an{align}\fsp{spacing}}}i");
            let (back_left, back_right) = across_in("Default", &text);
            near(back_left, left - spacing * moved, 1.0);
            near(back_right, right - spacing * moved, 1.0);
        }
    }
    // Each row of a line by its own.
    let (plain, _) = across_in("Default", "A");
    let rows = drawn(
        texts(FONT, &[("Default", r"A\N{\fsp-100}A")]),
        &SubtitleStyle::default(),
    );
    let [above, below] = across_rows(&rows, 284.0);
    near(above.0, plain, 1.0);
    near(below.0, plain + 50.0, 1.0);
}

#[test]
fn a_line_set_back_further_than_its_letters_are_wide_is_placed_by_where_they_go() {
    if !installed(FONT) {
        return;
    }
    // Where the leftmost of its letters starts and the furthest any ends,
    // from where its first starts: each ends where the next starts, the
    // last where its row does.
    let ends = |text: &str| {
        let (width, starts) = spread(text, 640.0).remove(0);
        let ends = starts.iter().copied().skip(1).chain([width]);
        (
            starts.iter().copied().fold(f32::INFINITY, f32::min),
            ends.fold(f32::NEG_INFINITY, f32::max),
        )
    };
    for letters in [
        "HAM",
        r"{\fsp-10}HAM",
        r"{\fsp-100}HAM",
        r"{\fsp-100}A",
        r"{\fsp-100}H{\fsp0}AM",
    ] {
        let (first, last) = ends(letters);
        let (plain, _) = across_in("Default", &format!(r"{{\an4\pos(320,100)}}{letters}"));
        for (align, anchor) in [(5, (first + last) / 2.0), (6, last)] {
            let text = format!(r"{{\an{align}\pos(320,100)}}{letters}");
            near(across_in("Default", &text).0, plain + first - anchor, 1.0);
        }
        // Turned about the same point: half a turn mirrors it there.
        let still = across_in("Default", &format!(r"{{\an5\pos(320,180)}}{letters}"));
        let turned = format!(r"{{\an5\pos(320,180)\frz180}}{letters}");
        let turned = across_in("Default", &turned);
        near(turned.0, 640.0 - still.1, 1.5);
        near(turned.1, 640.0 - still.0, 1.5);
    }
    // The leftmost where `\pos` says.
    let (h, _) = across_in("Default", r"{\an4\pos(320,100)}M");
    let (back, _) = across_in("Default", r"{\an4\pos(320,100)\fsp-100}HAM");
    near(back, h, 1.0);
}

#[test]
fn a_drawing_beside_letters_set_back_is_where_its_own_space_is() {
    let square = "m 0 0 l 50 0 50 50 0 50";
    let laid = |text: &str| {
        let (starts, end) = glyphs_across(text);
        let marks = marks_in(
            texts(FONT, &[("Default", text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        );
        let [([left, _, right, _], _)] = drawings_among(&marks)[..] else {
            panic!("one drawing");
        };
        (starts, end, [left, right])
    };
    let wide = |letter: &str| spread(letter, 640.0)[0].0;
    // First: as far as it's wide to the next letter, not set apart from it
    // itself.
    for spacing in [0.0, 10.0, -100.0] {
        let text = format!(r"{{\fsp{spacing}\p1}}{square}{{\p0}}AB");
        let (starts, end, [left, right]) = laid(&text);
        let [drawing, a, b] = starts[..] else {
            panic!("{starts:?}");
        };
        near_all([left, right], [drawing, drawing + 50.0]);
        near_all(
            [a, b, end],
            [
                right,
                right + wide("A") + spacing,
                right + wide("A") + wide("B") + 2.0 * spacing,
            ],
        );
    }
    // Between them, and last.
    let (starts, _, [left, right]) = laid(&format!(r"{{\fsp-100}}A{{\p1}}{square}{{\p0}}B"));
    near_all([left, right], [starts[1], starts[2]]);
    near(left, starts[0] + wide("A") - 100.0, 0.01);
    let (starts, end, [left, right]) = laid(&format!(r"{{\fsp-100}}AB{{\p1}}{square}"));
    near_all([left, right], [starts[2], end]);
}

#[test]
fn letters_spaced_further_than_a_point_goes_are_spaced_as_far_as_one_goes() {
    // Spaced near the most an f32 holds, their row was past it.
    let far = spread(r"{\fsp3e38}HHHH", 640.0);
    let finite =
        |(width, xs): &(f32, Vec<f32>)| width.is_finite() && xs.iter().all(|x| x.is_finite());
    assert!(far.iter().all(finite), "{far:?}");
    assert_eq!(far, spread(r"{\fsp2147483647}HHHH", 640.0));
    // Their boxes too.
    let boxes = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    let boxed = boxes(r"{\fsp3e38}HH");
    let sides = |bounds: &Bounds<Pixels>| [bounds.left(), bounds.right()].map(f32::from);
    assert!(
        boxed
            .iter()
            .all(|(bounds, _)| sides(bounds).iter().all(|side| side.is_finite())),
        "{boxed:?}"
    );
    assert_eq!(boxed, boxes(r"{\fsp2147483647}HH"));
}

#[test]
fn letters_are_kerned_only_as_the_script_says() {
    if !installed(FONT) {
        return;
    }
    let spaced = |info: &str, text: &str| {
        let script = script_with(FONT, info);
        let line = format!("0,0,Default,,0,0,0,,{text}");
        let line = Dialogue::parse(&line);
        let text = script::parse(line.text, Some((&script, &line))).unwrap();
        let lines = lines_in(
            vec![text],
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        );
        f32::from(lines[0].0.unwrapped_layout.width)
    };
    let width = |info: &str| spaced(info, "AVAVAVAV");
    let (kerned, not) = (width("Kerning: yes"), width(""));
    assert!(kerned < not - 1.0, "{kerned} {not}");
    near(width("Kerning: no"), not, 0.01);
    near(width("Kerning: 1"), kerned, 0.01);
    // Letters set apart too, though not as ligatures.
    let (kerned, not) = (
        spaced("Kerning: yes", r"{\fsp1}AVAVAVAV"),
        spaced("", r"{\fsp1}AVAVAVAV"),
    );
    assert!(kerned < not - 1.0, "{kerned} {not}");
    let off = |kerned: bool| FEATURES[usize::from(kerned)][1].tag_value_list().to_vec();
    assert_eq!(off(true), [("liga".to_owned(), 0), ("clig".to_owned(), 0)]);
    assert_eq!(off(false)[0], ("kern".to_owned(), 0));
}

#[test]
fn alike_scales_scale_a_line_and_its_boxes_twice() {
    let boxes = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    let lines = lines_in(
        texts(FONT, &[("Box", r"{\fscx200\fscy200}HH")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let layout = &lines[0].0.unwrapped_layout;
    near(f32::from(lines[0].1.size.height), 72.0, 0.01);
    let row = f32::from(layout.width);
    // Each letter's box twice as big again from where it starts, and as far
    // out as its outline twice over, across and down.
    let big = boxes(r"{\fscx200\fscy200}HH");
    let [(bounds, _)] = big[..] else {
        panic!("{big:?}");
    };
    near(f32::from(bounds.size.width), row * 1.5 + 24.0, 0.01);
    near(f32::from(bounds.size.height), 144.0 + 24.0, 0.01);
    near(
        f32::from(bounds.top()),
        f32::from(lines[0].1.top()) - 12.0,
        0.01,
    );
    // A wide letter's reaches past a narrow one's after it.
    let lines = lines_in(
        texts(FONT, &[("Box", r"{\fscx200\fscy200}Wi")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let layout = &lines[0].0.unwrapped_layout;
    let narrow = f32::from(layout.runs[0].glyphs[1].position.x);
    let wide = narrow * 2.0;
    assert!(wide > narrow + 2.0 * (f32::from(layout.width) - narrow));
    let wi = boxes(r"{\fscx200\fscy200}Wi");
    near(f32::from(wi[0].0.size.width), wide + 24.0, 0.01);
    // Half as big, a letter's box is too small to meet the next's, and
    // reaches out a pixel at least.
    let small = boxes(r"{\fscx50\fscy50\bord1}HH");
    let [(first, _), (second, _)] = small[..] else {
        panic!("{small:?}");
    };
    let half = lines_in(
        texts(FONT, &[("Box", r"{\fscx50\fscy50\bord1}HH")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let advance = f32::from(half[0].0.unwrapped_layout.width) / 2.0;
    near(f32::from(first.size.width), advance / 2.0 + 2.0, 0.01);
    near(f32::from(first.size.height), 9.0 + 2.0, 0.01);
    near(
        f32::from(second.left()) - f32::from(first.left()),
        advance,
        0.01,
    );
    // Stretched, the line's no taller, nor its boxes, which are as wide as
    // for a line as much wider and taller.
    let unlike = boxes(r"{\fscx200}HH");
    near(f32::from(unlike[0].0.size.height), 36.0 + 12.0, 0.01);
    let alike = boxes(r"{\fscx200\fscy200}HH");
    near(
        f32::from(unlike[0].0.size.width),
        f32::from(alike[0].0.size.width),
        0.01,
    );
}

#[test]
fn a_line_scaled_past_a_thousand_times_is_drawn_as_at_a_thousand() {
    // Its box as much bigger again as its letters are scaled, which,
    // scaled as far as an f32 goes, would be past what it holds.
    let boxes = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    let most = boxes(r"{\fscy100000}A");
    let [(bounds, _)] = most[..] else {
        panic!("{most:?}");
    };
    let sides = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    assert!(
        sides.iter().all(|side| f32::from(*side).is_finite()),
        "{bounds:?}"
    );
    assert_eq!(boxes(r"{\fscy3e38}A"), most);
    // A drawing as much bigger as its letters are scaled.
    let style = SubtitleStyle::default();
    let drawings = |text: &str| -> Vec<[f32; 4]> {
        let texts = texts(FONT, &[("Default", text)]);
        let marks = marks_in(texts, &style, &place(640.0, 360.0, false));
        drawings_among(&marks)
            .into_iter()
            .map(|(at, _)| at)
            .collect()
    };
    let square =
        |scale: &str| format!(r"{{\an7\pos(0,0)\fscx{scale}\fscy{scale}\p1}}m 0 0 l 1 0 1 1 0 1");
    let [drawn] = drawings(&square("3e38"))[..] else {
        panic!("one drawing");
    };
    near_all(drawn, [0.0, 0.0, 1000.0, 1000.0]);
    near_all(drawings(&square("200"))[0], [0.0, 0.0, 2.0, 2.0]);
}

#[test]
fn boxes_are_where_letters_have_outlines_or_shadows_and_take_in_their_spacing() {
    let boxes = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    // None without an outline or a shadow; a pixel out at least with one.
    assert_eq!(boxes(r"{\bord0}HH"), []);
    let shadowed = boxes(r"{\bord0\shad2}HH");
    let [(shadow, _), (front, _)] = shadowed[..] else {
        panic!("{shadowed:?}");
    };
    near(f32::from(front.size.height), 36.0 + 2.0, 0.01);
    assert_eq!(shadow, front + point(px(2.0), px(2.0)));
    // Spaced letters' boxes take in their spacing, the last's too, and
    // reach as far back as any letter goes.
    let plain = boxes("HH")[0].0;
    let spaced = boxes(r"{\fsp5}HH")[0].0;
    near(
        f32::from(spaced.size.width),
        f32::from(plain.size.width) + 10.0,
        0.01,
    );
    let back = r"{\fsp-30}HH";
    let lines = lines_in(
        texts(FONT, &[("Box", back)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let (line, area, align) = &lines[0];
    let (left, _) = rows(
        line,
        f32::from(area.left()),
        f32::from(area.size.width),
        *align,
    )[0];
    let leftmost = line.unwrapped_layout.runs[0]
        .glyphs
        .iter()
        .map(|glyph| f32::from(glyph.position.x))
        .fold(f32::INFINITY, f32::min);
    assert!(leftmost < 0.0, "{leftmost}");
    let furthest = boxes(back)
        .iter()
        .map(|(bounds, _)| f32::from(bounds.left()))
        .fold(f32::INFINITY, f32::min);
    near(furthest, left + leftmost - 6.0, 0.01);
    // One to each row a line wraps into, and to each part.
    let wrapping = "HH ".repeat(30);
    let rows = lines_in(
        texts(FONT, &[("Box", &wrapping)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    )
    .len();
    assert!(rows > 1, "{rows}");
    assert_eq!(boxes(&wrapping).len(), rows);
    let apart = boxes(r"HH{\bord0}H\N{\bord6}HH");
    let [(above, _), (below, _)] = apart[..] else {
        panic!("{apart:?}");
    };
    near(f32::from(below.top()), f32::from(above.top()) + 36.0, 0.01);
    near(
        f32::from(above.bottom()),
        f32::from(below.top()) + 12.0,
        0.01,
    );
}

#[test]
fn a_box_set_back_further_than_its_letter_is_wide_runs_from_its_end_to_its_start() {
    // As VSFilter and libass fill it: from where the next letter starts,
    // its outline in, back to its own start, its outline in.
    let boxes_of = |text: &str| backgrounds(texts(FONT, &[("Box", text)])).0;
    let back = r"{\fsp-100}A{\1c&H0000FF&}B";
    let boxes = boxes_of(back);
    let [(a, _), (b, _)] = boxes[..] else {
        panic!("{boxes:?}");
    };
    let lines = lines_in(
        texts(FONT, &[("Box", back)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let (line, area, align) = &lines[0];
    let (left, _) = rows(
        line,
        f32::from(area.left()),
        f32::from(area.size.width),
        *align,
    )[0];
    let starts: Vec<f32> = line
        .unwrapped_layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| left + f32::from(glyph.position.x))
        .collect();
    let [a_start, b_start] = starts[..] else {
        panic!("{starts:?}");
    };
    assert!(b_start + 6.0 < a_start - 6.0, "{starts:?}");
    near(f32::from(a.left()), b_start + 6.0, 0.01);
    near(f32::from(a.right()), a_start - 6.0, 0.01);
    // The last letter's to its left too, as wide as the letter less how
    // far it's set back.
    let wide = spread("B", 640.0)[0].0;
    near(f32::from(b.left()), b_start + wide - 100.0 + 6.0, 0.01);
    near(f32::from(b.right()), b_start - 6.0, 0.01);
    // Alike, they're boxes of their own where they don't touch, and one
    // where they do.
    let alike = boxes_of(r"{\fsp-100}AB").into_iter();
    let alike: Vec<_> = alike.map(|(bounds, _)| bounds).collect();
    assert_eq!(alike, [a, b]);
    for touching in [r"{\fsp-20}HAM", r"{\fsp5}HAM", "HAM"] {
        assert_eq!(boxes_of(touching).len(), 1, "{touching}");
    }
    // Set back less than its outline is wide past its own width, it's
    // around where it starts.
    let narrow = boxes_of(r"{\fsp-30}A");
    let [(narrow, _)] = narrow[..] else {
        panic!("{narrow:?}");
    };
    let wide = spread("A", 640.0)[0].0;
    near(f32::from(narrow.size.width), wide - 30.0 + 12.0, 0.01);
}

#[test]
fn boxes_reach_out_above_and_below_rows_however_narrow() {
    let ends = |text: &str| {
        let boxes = backgrounds(texts(FONT, &[("Box", text)])).0;
        let tops = boxes.iter().map(|(bounds, _)| f32::from(bounds.top()));
        let bottoms = boxes.iter().map(|(bounds, _)| f32::from(bounds.bottom()));
        (
            tops.fold(f32::INFINITY, f32::min),
            bottoms.fold(f32::NEG_INFINITY, f32::max),
        )
    };
    // As a plain row's: the outline of 6 above and below it.
    assert_eq!(ends("A"), (278.0, 326.0));
    assert_eq!(ends(r"{\fsp-100}A"), ends("A"));
    assert_eq!(ends(r"A\NB"), (242.0, 326.0));
    for rows in [
        r"{\fsp-100}A\N{\fsp-100}B",
        r"{\fsp-100}A\N{\fsp0}B",
        r"A\N{\fsp-100}B",
    ] {
        assert_eq!(ends(rows), ends(r"A\NB"), "{rows}");
    }
}

#[test]
fn see_through_boxes_are_no_darker_where_they_overlap() {
    // Rows 36 tall, their boxes 6 out: they overlap in 12 of them, around
    // where the rows meet.
    let line = r"{\3a&H80&}HHHHHHHH\NHHHH";
    let canvas = drawn(texts(FONT, &[("Box", line)]), &SubtitleStyle::default());
    let [.., bottom] = shade_of(&canvas, GREY - 4000).unwrap();
    near(bottom, 325.0, 1.0);
    let at = |x: usize, y: usize| canvas.pixels[y * canvas.width + x][1];
    // Left of the second row's letters, in its box alone and in both.
    let (_, [second, ..]) = (0, second_row_box(line));
    let x = second as usize + 2;
    let alone = at(x, 305);
    assert!(alone < GREY - 4000 && alone > 4000, "{alone}");
    for y in 280..289 {
        assert_eq!(at(x, y), alone, "{y}");
    }
    // Opaque ones, and those of other colors, are each their own.
    let marks = |text: &str| {
        let kinds = marks_of(&[("Box", text)], true);
        let shapes = kinds
            .iter()
            .filter(|mark| matches!(mark, TextMark::Shape { .. }))
            .count();
        let boxes = kinds
            .iter()
            .filter(|mark| matches!(mark, TextMark::Background { .. }))
            .count();
        (shapes, boxes)
    };
    assert_eq!(marks(r"HHH\NH"), (0, 2));
    assert_eq!(marks(r"{\3a&H80&}HHH\NH"), (1, 0));
    assert_eq!(marks(r"{\3a&H80&}HHH\N{\3a&H40&}H"), (0, 2));
    assert_eq!(marks(r"{\3a&H80&\4a&H80&\shad4}HHH\NH"), (2, 0));
    assert_eq!(marks(r"{\3a&HFF&}HHH\NH"), (0, 2));
}

/// Where the box of the second row of `line`, one of the Box style, goes.
fn second_row_box(line: &str) -> [f32; 4] {
    edges_of(backgrounds(texts(FONT, &[("Box", line)])).0[1].0)
}

fn edges_of(bounds: Bounds<Pixels>) -> [f32; 4] {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f32::from)
}

/// Where `canvas` is darker than `most`.
fn shade_of(canvas: &Canvas, most: u16) -> Option<[f32; 4]> {
    extent(canvas, |pixel| pixel.iter().all(|c| *c < most))
}

#[test]
fn borderstyle_4_is_one_box_behind_the_whole_line_and_no_shadow() {
    let back = |text: &str| backgrounds(texts(FONT, &[("Back", text)])).0;
    let widest = |text: &str| {
        lines_in(
            texts(FONT, &[("Back", text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        )
        .iter()
        .flat_map(|(line, _, _)| row_widths(line))
        .fold(0.0, f32::max)
    };
    let both = back(r"Two\Nrows");
    let [(bounds, red)] = both[..] else {
        panic!("{both:?}");
    };
    assert_eq!(red, color(0xff00_00ff));
    // As tall as its rows and as wide as the widest, its shadow's 6 out.
    near(f32::from(bounds.size.height), 2.0 * 36.0 + 12.0, 0.01);
    near(
        f32::from(bounds.size.width),
        widest(r"Two\Nrows") + 12.0,
        0.01,
    );
    // Only as far as its shadow is past 0, in its last look's color.
    let left = back(r"{\xshad-4}Two\N{\4c&H00FF00&}rows");
    let [(bounds, green)] = left[..] else {
        panic!("{left:?}");
    };
    assert_eq!(green, color(0x00ff_00ff));
    near(f32::from(bounds.size.width), widest(r"Two\Nrows"), 0.01);
    near(f32::from(bounds.size.height), 2.0 * 36.0 + 12.0, 0.01);
    // Around its outlines too, those of its first and last rows above and
    // below it.
    let outlined = back(r"{\bord3}Two\N{\bord5}rows");
    let [(around, _)] = outlined[..] else {
        panic!("{outlined:?}");
    };
    near(f32::from(around.size.height), 2.0 * 36.0 + 8.0 + 12.0, 0.01);
    near(
        f32::from(around.size.width),
        widest(r"Two\Nrows") + 10.0 + 12.0,
        0.01,
    );
    // As far as its letters go, set back too; none where they're set back
    // further than its shadow makes up for.
    let wide = |text: &str| {
        back(text)
            .first()
            .map(|(bounds, _)| f32::from(bounds.size.width))
    };
    let letter = widest("A");
    near(wide("A").unwrap(), letter + 12.0, 0.01);
    near(wide(r"{\fsp-30}A").unwrap(), letter - 30.0 + 12.0, 0.01);
    assert_eq!(wide(r"{\fsp-60}A"), None);
    // Its text has no shadow, but its outline.
    let outlined = lines_in(
        texts(FONT, &[("Back", r"{\bord2}Two")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    assert!(outlined.len() > 1, "{}", outlined.len());
    let drawn = lines_in(
        texts(FONT, &[("Back", r"Two\Nrows")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    assert_eq!(drawn.len(), 2);
}

#[test]
fn underlines_and_strikethroughs_rule_across_the_letters() {
    if !installed(FONT) {
        return;
    }
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let plain = draw("HH HH");
    let [left, top, right, bottom] = ink(&plain).unwrap();
    let underlined = draw(r"{\u1}HH HH");
    let [_, _, _, underline_bottom] = ink(&underlined).unwrap();
    // Down in the descent, clear of the letters.
    assert!(
        underline_bottom > bottom + (bottom - top) * 0.1,
        "{underline_bottom} under {bottom}"
    );
    // A row across the letters, the space between them too.
    let across = |canvas: &Canvas| {
        (top as usize..=bottom as usize).any(|y| {
            (left as usize..=right as usize).all(|x| canvas.pixels[y * canvas.width + x][0] > 54000)
        })
    };
    assert!(!across(&plain));
    assert!(across(&draw(r"{\s1}HH HH")));
}

/// `lines` as `texts` has them, sung `since` seconds in, drawn as `drawn`
/// draws them.
fn sung_at(lines: &[(&str, &str)], since: f64) -> Canvas {
    let mut content = CueContent {
        texts: texts(FONT, lines),
        bitmaps: Vec::new(),
    };
    content.sing(since);
    drawn(content.texts, &SubtitleStyle::default())
}

fn red(pixel: [u16; 3]) -> bool {
    let [r, g, b] = pixel;
    r > 54000 && g < 11000 && b < 11000
}

fn white(pixel: [u16; 3]) -> bool {
    pixel.iter().all(|c| *c > 54000)
}

#[test]
fn a_sweep_fills_its_syllable_from_the_left_as_it_goes() {
    let line = [("Default", r"{\2c&H0000FF&\kf100}HHHH")];
    let before = sung_at(&line, 0.0);
    assert_eq!(ink(&before), None, "not yet");
    let [left, top, right, bottom] = extent(&before, red).unwrap();
    let after = sung_at(&line, 1.0);
    assert_eq!(extent(&after, red), None, "all sung");
    assert_eq!(ink(&after), Some([left, top, right, bottom]));
    // Three eighths in, three eighths across.
    let part = sung_at(&line, 0.375);
    let [sung_left, _, sung_right, _] = ink(&part).unwrap();
    let [rest_left, _, rest_right, _] = extent(&part, red).unwrap();
    let across = left + (right - left) * 0.375;
    assert_eq!((sung_left, rest_right), (left, right));
    near(sung_right, across, 3.0);
    near(rest_left, across, 3.0);
    assert!(rest_left > sung_right);
    // Its underline too.
    let ruled = sung_at(&[("Default", r"{\u1\2c&H0000FF&\kf100}HHHH")], 0.375);
    let (mut sung, mut rest) = (Vec::new(), Vec::new());
    for (at, (pixel, letters)) in ruled.pixels.iter().zip(&part.pixels).enumerate() {
        let x = (at % ruled.width) as f32;
        if pixel != letters && white(*pixel) {
            sung.push(x);
        } else if pixel != letters && red(*pixel) {
            rest.push(x);
        }
    }
    near(sung.into_iter().reduce(f32::max).unwrap(), across, 3.0);
    near(rest.into_iter().reduce(f32::min).unwrap(), across, 3.0);
    // Letters that go over their row are swept whole.
    let tall = [("Default", r"{\2c&H0000FF&\kf100}ÅÅÅÅ")];
    let [_, top, _, _] = ink(&sung_at(&tall, 1.0)).unwrap();
    let [_, sung_top, _, _] = ink(&sung_at(&tall, 0.375)).unwrap();
    assert_eq!(sung_top, top);
    // A syllable sung at once looks as it will once it's over, however
    // see-through.
    let faint = [("Default", r"{\1a&H80&\k100}HHHH")];
    assert!(sung_at(&faint, 0.5).pixels == sung_at(&faint, 1.0).pixels);
}

#[test]
fn whats_sung_isnt_drawn_over_whats_still_to_be() {
    // Over a grey picture, white on it is no less green than it is red, and
    // red on it no greener than the picture, however little of a pixel each
    // covers.
    let of_white = |[r, g, b]: [u16; 3]| r == g && g == b && g > GREY;
    let of_red = |[r, g, b]: [u16; 3]| r > GREY && g < GREY && b < GREY;
    for text in [
        "OSOS",
        r"{\u1\s1}OSOS",
        r"{\1a&H80&}OSOS",
        r"{\2a&H80&}OSOS",
        r"{\blur2}OSOS",
        r"{\fscx150}OSOS",
        r"{\p1}m 0 0 l 80 10 60 40 0 30",
    ] {
        let text = format!(r"{{\2c&H0000FF&\kf100}}{text}");
        let part = sung_at(&[("Default", &text)], 0.5);
        let grey = |pixel: &[u16; 3]| *pixel == [GREY; 3];
        let [sung, ..] = extent(&part, of_white).unwrap();
        let [rest, _, right, _] = extent(&part, of_red).unwrap();
        assert!(sung + 20.0 < rest && rest + 20.0 < right, "{text}");
        // But where the sweep's edge is, in one pixel's column.
        for (at, pixel) in part.pixels.iter().enumerate() {
            let x = (at % part.width) as f32;
            let one = if x < rest { of_white } else { of_red };
            assert!(
                grey(pixel) || (x - rest).abs() <= 1.0 || one(*pixel),
                "{text}: {pixel:?} at {x}, {sung} to {rest} to {right}"
            );
        }
    }
    // Not sung yet, and all sung, there's one of them alone.
    let line = [("Default", r"{\2c&H0000FF&\kf100}OSOS")];
    assert_eq!(extent(&sung_at(&line, 0.0), of_white), None);
    assert_eq!(extent(&sung_at(&line, 1.0), of_red), None);
}

#[test]
fn what_of_a_syllable_a_row_starts_is_sung_as_it_ends() {
    let wide = |text| [("Wide", text)];
    // `\k`: its first row as it starts, the second as it ends.
    let words = wide(r"{\2c&H0000FF&\k100}HHHH HHHH");
    let switched = sung_at(&words, 0.5);
    let [_, _, _, first_bottom] = ink(&switched).unwrap();
    let [_, second_top, _, _] = extent(&switched, red).unwrap();
    assert!(
        second_top > first_bottom,
        "{second_top} over {first_bottom}"
    );
    assert_eq!(extent(&sung_at(&words, 1.0), red), None);
    // `\kf`: its first row swept over all its time.
    let words = wide(r"{\2c&H0000FF&\kf100}HHHH HHHH");
    let [left, _, right, _] = ink(&sung_at(&words, 1.0)).unwrap();
    let swept = sung_at(&words, 0.375);
    let [_, _, sung_right, sung_bottom] = ink(&swept).unwrap();
    let [_, _, _, rest_bottom] = extent(&swept, red).unwrap();
    near(sung_right, left + (right - left) * 0.375, 3.0);
    assert!(
        rest_bottom > sung_bottom + 20.0,
        "the second row's still to go"
    );
    // `\ko`: its second row unoutlined till then, underline and all.
    let words = wide(r"{\u1\bord2\3c&H000000&\2c&H0000FF&\ko100}HHHH HHHH");
    let outlined = sung_at(&words, 0.5);
    let [_, _, _, first_bottom] = ink(&outlined).unwrap();
    let [_, _, _, outline_bottom] = shade(&outlined).unwrap();
    assert!(outline_bottom <= first_bottom + 4.0, "{outline_bottom}");
    let [_, _, _, bottom] = shade(&sung_at(&words, 1.0)).unwrap();
    assert!(bottom > first_bottom + 20.0, "{bottom}");
    // Its box too.
    let boxed = [(
        "Box",
        r"{\2c&H0000FF&\ko100}HHHH HHHH HHHH HHHH HHHH HHHH HHHH HHHH",
    )];
    let boxed = sung_at(&boxed, 0.5);
    let [_, _, _, bottom] = extent(&boxed, red).unwrap();
    let [_, _, _, box_bottom] = shade(&boxed).unwrap();
    assert!(box_bottom < bottom, "{box_bottom} over {bottom}");
}

/// Where the sweeps part way through of `text`, a line of the Default
/// style on a picture 640 × 360, sung `since` seconds in, are sung.
fn sweeps_at(text: &str, since: f64) -> Vec<Bounds<Pixels>> {
    let mut content = CueContent {
        texts: texts(FONT, &[("Default", text)]),
        bitmaps: Vec::new(),
    };
    content.sing(since);
    let place = place(640.0, 360.0, false);
    let marks = marks_in(content.texts, &SubtitleStyle::default(), &place);
    // Stretched, as they're laid out.
    let laid_out = marks.iter().flat_map(|mark| match mark {
        TextMark::Transformed { marks, .. } => &marks[..],
        mark => std::slice::from_ref(mark),
    });
    laid_out
        .filter_map(|mark| match mark {
            TextMark::Clipped {
                bounds,
                inverse: false,
                ..
            } => Some(*bounds),
            _ => None,
        })
        .collect()
}

/// Where each glyph of `text`, a line of the Default style on a picture
/// 640 × 360, starts across it, and where its row ends.
fn glyphs_across(text: &str) -> (Vec<f32>, f32) {
    let lines = lines_in(
        texts(FONT, &[("Default", text)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let (line, area, align) = &lines[0];
    let (left, width) = rows(
        line,
        f32::from(area.left()),
        f32::from(area.size.width),
        *align,
    )[0];
    let starts = line
        .unwrapped_layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| left + f32::from(glyph.position.x))
        .collect();
    (starts, left + width)
}

/// Where the sweep of the first syllable of `text`, a line as `sweeps_at`
/// has it, a second long, starts, and how far across it goes; none if none
/// of it is sung before it's over.
fn sweep_of(text: &str) -> Option<(f32, f32)> {
    sweep_from(text, 0.0)
}

/// `sweep_of` the syllable that starts `from` seconds in, by how far it's
/// sung a quarter and three quarters through.
fn sweep_from(text: &str, from: f64) -> Option<(f32, f32)> {
    let [quarter, three] = [0.25, 0.75].map(|part| match sweeps_at(text, from + part)[..] {
        [] => None,
        [sweep] => Some(f32::from(sweep.right())),
        ref sweeps => panic!("{sweeps:?}"),
    });
    match (quarter, three) {
        (Some(quarter), Some(three)) => {
            let across = (three - quarter) * 2.0;
            Some((quarter - across / 4.0, across))
        }
        (None, None) => None,
        _ => panic!("{text}: {quarter:?} {three:?}"),
    }
}

/// How far across `text`'s row goes, as `glyphs_across` has it, from its
/// first letter to its end.
fn across_of(text: &str) -> f32 {
    let (starts, end) = glyphs_across(text);
    end - starts[0]
}

#[test]
fn a_sweep_goes_from_its_leftmost_ink_by_how_far_its_letters_go() {
    let left_ink = |text: &str| ink(&sung_at(&[("Default", text)], 1.0)).unwrap()[0];
    let pen = |text: &str| glyphs_across(text).0[0];
    // An H's ink is right of where it starts, and a j's left of it.
    let plain = r"{\kf100}HHHH";
    let (start, across) = sweep_of(plain).unwrap();
    near(start, left_ink(plain), 1.0);
    near(across, across_of("HHHH"), 0.01);
    let beside = start - pen(plain);
    assert!(beside > 1.0, "{beside}");
    let hung = r"{\kf100}jjj";
    let (start, across) = sweep_of(hung).unwrap();
    near(start, left_ink(hung), 1.0);
    assert!(start < pen(hung), "{start}");
    near(across, across_of("jjj"), 0.01);
    // As much further on as its letters are stretched or bigger.
    for bigger in [r"{\fscx200\kf100}HHHH", r"{\fs72\kf100}HHHH"] {
        let (start, across) = sweep_of(bigger).unwrap();
        near(start - pen(bigger), beside * 2.0, 0.01);
        near(across, across_of("HHHH") * 2.0, 0.01);
    }
    // One after another size, by its own.
    let after = r"{\kf100}HH{\fs72\kf100}HHHH";
    let (start, across) = sweep_from(after, 1.0).unwrap();
    near(start - pen(after) - across_of("HH"), beside * 2.0, 0.01);
    near(across, across_of("HHHH") * 2.0, 0.01);
    // An underline starts where its first letter does.
    let ruled = r"{\u1\kf100}HHHH";
    let (start, across) = sweep_of(ruled).unwrap();
    near(start, pen(ruled), 0.01);
    near(across, across_of("HHHH"), 0.01);
}

#[test]
fn a_sweep_goes_by_its_letters_spacing_but_for_the_last_ones() {
    let a = across_of("AB") - across_of("B");
    // How far right of its start a letter's ink is.
    let beside = |letter: &str| {
        let alone = format!(r"{{\kf100}}{letter}");
        sweep_of(&alone).unwrap().0 - glyphs_across(&alone).0[0]
    };
    // What A is set apart from B by isn't its own.
    let (_, across) = sweep_of(r"{\fsp10\kf100}A{\kf100}B").unwrap();
    near(across, a, 0.01);
    let (_, across) = sweep_of(r"{\fsp10\kf100}HHHH").unwrap();
    near(across, across_of("HHHH") + 30.0, 0.01);
    // Its second letter set back past its first's start: from that one's
    // ink, by how far that one's end is from the first's start.
    let back = r"{\fsp-20\kf100}iW";
    let (starts, _) = glyphs_across(back);
    let [i, w] = starts[..] else {
        panic!("{starts:?}");
    };
    assert!(w < i, "{starts:?}");
    let (start, across) = sweep_of(back).unwrap();
    near(start, w + beside("W"), 0.01);
    near(across, w + across_of("W") - i, 0.01);
    // One whose next syllable starts before it does: its own letter.
    let ahead = r"{\fsp-100\kf100}A{\kf100}B";
    let (starts, _) = glyphs_across(ahead);
    assert!(starts[1] < starts[0], "{starts:?}");
    let (start, across) = sweep_of(ahead).unwrap();
    near(start, starts[0] + beside("A"), 0.01);
    near(across, a, 0.01);
}

#[test]
fn a_syllable_set_back_to_end_before_it_starts_is_sung_once_its_over() {
    let back = r"{\2c&H0000FF&\fsp-100\kf100}AB";
    for since in [0.01, 0.5, 0.99] {
        assert_eq!(sweeps_at(back, since), []);
        let part = sung_at(&[("Default", back)], since);
        assert_eq!(ink(&part), None, "{since}");
    }
    let over = sung_at(&[("Default", back)], 1.0);
    assert!(ink(&over).is_some());
    assert_eq!(extent(&over, red), None);
}

#[test]
fn a_drawing_is_swept_from_its_own_left_and_apart_from_the_letters_beside_it() {
    // 80 pixels wide, centered on 315, its points starting 20 on.
    let (start, across) = sweep_of(r"{\kf100\p1}m 20 0 l 100 0 100 30 20 30").unwrap();
    near(start, 295.0, 0.01);
    near(across, 80.0, 0.01);
    // Set apart, it's as wide.
    let (_, across) = sweep_of(r"{\fsp10\kf100\p1}m 0 0 l 80 0 80 30 0 30").unwrap();
    near(across, 80.0, 0.01);
    // First in its syllable, it's swept, and the letters sung at its end.
    let before = r"{\2c&H0000FF&\kf100\p1}m 0 0 l 80 0 80 30 0 30{\p0}HH";
    let (_, across) = sweep_of(before).unwrap();
    near(across, 80.0, 0.01);
    // Last, the letters are, and it's sung at theirs.
    let after = r"{\2c&H0000FF&\kf100}HH{\p1}m 0 0 l 80 0 80 30 0 30";
    let (_, across) = sweep_of(after).unwrap();
    near(across, across_of("HH"), 0.01);
    for (text, past) in [(before, 80.0), (after, across_of("HH"))] {
        let text = [("Default", text)];
        let [left, ..] = ink(&sung_at(&text, 1.0)).unwrap();
        let part = sung_at(&text, 0.75);
        let [.., sung, _] = ink(&part).unwrap();
        assert!(sung <= left + past, "{sung} past {left} + {past}");
        assert!(extent(&part, red).unwrap()[2] > left + past);
        assert_eq!(extent(&sung_at(&text, 1.0), red), None);
    }
}

#[test]
fn right_to_left_letters_are_swept_from_the_left() {
    if !macs_fonts_here() {
        return;
    }
    let text = r"{\fnArial\2c&H0000FF&\kf100}שלום עולם";
    let (start, across) = sweep_of(text).unwrap();
    near(
        start,
        ink(&sung_at(&[("Default", text)], 1.0)).unwrap()[0],
        1.0,
    );
    near(across, across_of(text), 0.01);
    let half = sung_at(&[("Default", text)], 0.5);
    let ([.., sung, _], [rest, ..]) = (ink(&half).unwrap(), extent(&half, red).unwrap());
    assert!(sung <= rest, "{sung} {rest}");
}

/// Where each glyph of `text`, all on one row, is in its bytes, in order
/// across from the left.
fn in_row(text: Text) -> Vec<usize> {
    let lines = lines_in(
        vec![text],
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    // Each run is on its own where they're drawn apart.
    let mut glyphs: Vec<(f32, usize)> = lines
        .iter()
        .flat_map(|(line, _, _)| &line.unwrapped_layout.runs)
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (f32::from(glyph.position.x), glyph.index))
        .collect();
    glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
    glyphs.into_iter().map(|(_, index)| index).collect()
}

/// `in_row` of `text`, a line of the Default style in Arial with `tags`.
fn from_the_left(tags: &str, text: &str) -> Vec<usize> {
    let text = format!(r"{{\fnArial{tags}}}{text}");
    in_row(texts(FONT, &[("Default", &text)]).remove(0))
}

#[test]
fn runs_of_right_to_left_letters_go_from_left_to_right() {
    if !macs_fonts_here() {
        return;
    }
    // Two bytes a letter: the letters of each run from right to left, the
    // second to the right of the first.
    let two = "\u{5d0}\u{5d1}\u{5d2}{\\1c&H0000FF&}\u{5d3}\u{5d4}";
    assert_eq!(from_the_left("", two), [4, 2, 0, 8, 6]);
    // One run is as it was.
    let one = "\u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4}";
    assert_eq!(from_the_left("", one), [8, 6, 4, 2, 0]);
    // A tag that changes nothing makes no run.
    let same = "\u{5d0}\u{5d1}\u{5d2}{\\1c&HFFFFFF&}\u{5d3}\u{5d4}";
    assert_eq!(from_the_left("", same), [8, 6, 4, 2, 0]);
    // Each syllable is one, sung from the left.
    let sung = "\u{5d0}\u{5d1}{\\kf50}\u{5d2}\u{5d3}";
    assert_eq!(from_the_left(r"\kf50", sung), [2, 0, 6, 4]);
    // As is one of other letters among them.
    let mixed = "\u{5d0}\u{5d1}{\\i1}AB{\\i0}\u{5d2}\u{5d3}";
    assert_eq!(from_the_left("", mixed), [2, 0, 4, 5, 8, 6]);
}

#[test]
fn a_whole_line_is_one_run_where_its_encoding_says() {
    if !macs_fonts_here() {
        return;
    }
    let two = "\u{5d0}\u{5d1}\u{5d2}{\\1c&H0000FF&}\u{5d3}\u{5d4}";
    assert_eq!(from_the_left(r"\fe-1", two), [8, 6, 4, 2, 0]);
    // Any other is as none; the last one says, wherever it is.
    assert_eq!(from_the_left(r"\fe177", two), [4, 2, 0, 8, 6]);
    assert_eq!(from_the_left(r"\fe-1\fe1", two), [4, 2, 0, 8, 6]);
    let after = format!("{two}{{\\fe-1}}");
    assert_eq!(from_the_left("", &after), [8, 6, 4, 2, 0]);
    // A style's.
    let script = Script::parse(
        "[V4+ Styles]\nFormat: Name, Fontname, Fontsize, Encoding\n\
         Style: Default,Arial,36,-1\nStyle: Other,Arial,36,177\n",
    );
    let first = |style: &str, tags: &str| {
        let source = format!("0,0,{style},,0,0,0,,{tags}{two}");
        let line = Dialogue::parse(&source);
        in_row(script::parse(line.text, Some((&script, &line))).unwrap())[0]
    };
    assert_eq!(first("Default", ""), 8);
    assert_eq!(first("Other", ""), 4);
    assert_eq!(first("Default", r"{\rOther}"), 4);
    assert_eq!(first("Other", r"{\rDefault}"), 8);
    assert_eq!(first("Default", r"{\fe0}"), 4);
    // Each run is drawn in its own color where it is.
    let text = format!(r"{{\fnArial\fe-1}}{two}");
    let picture = drawn(
        texts(FONT, &[("Default", &text)]),
        &SubtitleStyle::default(),
    );
    let [.., red_right, _] = extent(&picture, red).unwrap();
    let [white_left, ..] = ink(&picture).unwrap();
    assert!(red_right < white_left, "{red_right} {white_left}");
}

#[test]
fn marks_after_right_to_left_letters_are_on_their_right() {
    if !macs_fonts_here() {
        return;
    }
    // As the line goes from left to right, unless it's a paragraph.
    let shout = "\u{5d0}\u{5d1}!";
    assert_eq!(from_the_left("", shout), [2, 0, 4]);
    assert_eq!(from_the_left(r"\fe-1", shout), [4, 2, 0]);
    // Letters from left to right are the same either way.
    assert_eq!(from_the_left("", "AB!"), [0, 1, 2]);
    assert_eq!(from_the_left(r"\fe-1", "AB!"), [0, 1, 2]);
}

#[test]
fn right_to_left_letters_set_apart_go_from_left_to_right() {
    if !macs_fonts_here() {
        return;
    }
    // As each is a run of its own, unlike in a paragraph.
    let letters = "\u{5d0}\u{5d1}\u{5d2}";
    assert_eq!(from_the_left(r"\fsp10", letters), [0, 2, 4]);
    assert_eq!(from_the_left(r"\fsp10\fe-1", letters), [4, 2, 0]);
    // Only those that are.
    let some = "\u{5d0}\u{5d1}{\\fsp10}\u{5d2}\u{5d3}";
    assert_eq!(from_the_left("", some), [2, 0, 4, 6]);
    // With the points on them: beth, its vowel, and gimel.
    let pointed = "\u{5d1}\u{5b8}\u{5d2}";
    let glyphs = from_the_left(r"\fsp10", pointed);
    assert_eq!(glyphs.last(), Some(&4), "{glyphs:?}");
    // Each where it is on its letter, as in a line not set apart.
    let point_on = |tags: &str| {
        let lines = texts(
            FONT,
            &[("Default", &format!(r"{{\fnArial{tags}}}{pointed}"))],
        );
        let place = place(640.0, 360.0, false);
        let line = lines_in(lines, &SubtitleStyle::default(), &place)[0]
            .0
            .clone();
        let glyphs: Vec<(usize, f32)> = (line.unwrapped_layout.runs.iter())
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
            .collect();
        let at = |index: usize| glyphs.iter().find(|(at, _)| *at == index).map(|(_, x)| *x);
        at(2).zip(at(0)).map(|(point, letter)| point - letter)
    };
    let (apart, together) = (point_on(r"\fsp10"), point_on(""));
    assert_eq!(apart.is_some(), together.is_some());
    near(apart.unwrap_or(0.0), together.unwrap_or(0.0), 0.1);
    // They're as far apart as others are.
    let wide = |tags: &str, text: &str| {
        let lines = texts(FONT, &[("Default", &format!(r"{{\fnArial{tags}}}{text}"))]);
        let place = place(640.0, 360.0, false);
        let lines = lines_in(lines, &SubtitleStyle::default(), &place);
        f32::from(lines[0].0.unwrapped_layout.width)
    };
    near(wide(r"\fsp10", letters), wide("", letters) + 30.0, 0.1);
    near(wide(r"\fsp10", pointed), wide("", pointed) + 20.0, 0.1);
}

#[test]
fn a_drawing_among_right_to_left_letters_is_a_run() {
    if !macs_fonts_here() {
        return;
    }
    // Alef, a drawing 50 wide in a space of two bytes, and beth.
    let text = "\u{5d0}{\\p1}m 0 0 l 50 0 50 20 0 20{\\p0}\u{5d1}";
    assert_eq!(from_the_left("", text), [0, 2, 4]);
    let picture = drawn(
        texts(FONT, &[("Default", &format!(r"{{\fnArial}}{text}"))]),
        &SubtitleStyle::default(),
    );
    let [left, _, right, _] = ink(&picture).unwrap();
    assert!(right - left > 50.0 + 20.0, "{left} to {right}");
}

#[test]
fn a_long_right_to_left_line_wraps() {
    if !macs_fonts_here() {
        return;
    }
    let words = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ".repeat(24);
    for tags in ["", r"\fe-1", r"\fsp3"] {
        let text = format!(r"{{\fnArial{tags}}}{}", words.trim_end());
        let rows = lines_in(
            texts(FONT, &[("Default", &text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        );
        assert!(rows.len() > 1, "{tags}: {} rows", rows.len());
        let all: String = rows.iter().map(|(line, _, _)| line.text.as_ref()).collect();
        assert_eq!(all.replace(' ', ""), words.replace(' ', ""), "{tags}");
        for (line, _, _) in &rows {
            let width = f32::from(line.unwrapped_layout.width);
            assert!(width > 100.0 && width <= 590.5, "{tags}: {width}");
        }
    }
}

#[test]
fn a_sweep_sings_what_its_blurred_into_but_no_other_syllable() {
    // Blurred, its letters go further left than their ink, by three of
    // their Gaussian's deviations: sung there too.
    let sweeps = sweeps_at(r"{\blur6\kf100}HHHH", 0.5);
    let [sweep] = sweeps[..] else {
        panic!("{sweeps:?}");
    };
    let pen = glyphs_across("HHHH").0[0];
    assert!(f32::from(sweep.left()) < pen - 18.0, "{sweep:?} {pen}");
    // One drawn with the syllable before it is sung from where it starts.
    let second = r"{\kf50}HH{\kf50}HH";
    let (starts, _) = glyphs_across(second);
    let sweeps = sweeps_at(second, 0.75);
    let [sweep] = sweeps[..] else {
        panic!("{sweeps:?}");
    };
    near(f32::from(sweep.left()), starts[2], 0.01);
}

#[test]
fn a_clipped_line_shows_only_within_its_rectangle_or_outside_it() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let plain = draw(r"{\bord2}HHHH");
    let [left, _, right, _] = ink(&plain).unwrap();
    assert!(left < 300.0 && right > 340.0, "{left}..{right}");
    // Its outline too.
    let within = draw(r"{\bord2\clip(0,0,320,360)}HHHH");
    let outside = draw(r"{\bord2\iclip(0,0,320,360)}HHHH");
    for (at, pixel) in plain.pixels.iter().enumerate() {
        let (shown, hidden) = if at % plain.width < 320 {
            (&within, &outside)
        } else {
            (&outside, &within)
        };
        assert_eq!(shown.pixels[at], *pixel, "at {at}");
        assert_eq!(hidden.pixels[at], [GREY; 3], "at {at}");
    }
}

#[test]
fn a_clip_turns_with_the_picture() {
    let lines = [
        ("Default", r"{\clip(10,20,30,40)}x"),
        ("Default", r"{\iclip(10,20,30,40)}y"),
    ];
    let corners_near = |bounds: Bounds<Pixels>, expected: [f32; 4]| {
        let seen = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
        for (seen, expected) in seen.into_iter().zip(expected) {
            near(f32::from(seen), expected, 0.01);
        }
    };
    let clips = clips_in(texts(FONT, &lines), &place(640.0, 360.0, false));
    assert_eq!(clips.len(), 2);
    corners_near(clips[0].0, [10.0, 20.0, 30.0, 40.0]);
    assert_eq!((clips[0].1, clips[1].1), (false, true));
    // Turned a quarter clockwise, the canvas's top left is the picture's
    // top right.
    let clips = clips_in(texts(FONT, &lines), &place(640.0, 360.0, true));
    corners_near(clips[0].0, [320.0, 10.0, 340.0, 30.0]);
}

#[test]
fn a_vector_clip_shows_a_line_as_much_as_its_drawing_covers_each_pixel() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| drawn(texts(FONT, &[("Default", text)]), &style);
    let plain = draw(r"{\bord2}HHHH");
    let within = draw(r"{\bord2\clip(m 0 0 l 320 0 320 360 0 360)}HHHH");
    let outside = draw(r"{\bord2\iclip(m 0 0 l 320 0 320 360 0 360)}HHHH");
    for (at, pixel) in plain.pixels.iter().enumerate() {
        let (shown, hidden) = if at % plain.width < 320 {
            (&within, &outside)
        } else {
            (&outside, &within)
        };
        assert_eq!(shown.pixels[at], *pixel, "at {at}");
        assert_eq!(hidden.pixels[at], [GREY; 3], "at {at}");
    }
    // A slanted side, across the letters: a pixel it crosses shows as
    // much of them as is above it.
    let plain = draw("HHHH");
    let slanted = draw(r"{\clip(m 0 0 l 640 0 640 300 0 320)}HHHH");
    let edges = [
        [[0.0, 0.0], [640.0, 0.0]],
        [[640.0, 0.0], [640.0, 300.0]],
        [[640.0, 300.0], [0.0, 320.0]],
        [[0.0, 320.0], [0.0, 0.0]],
    ];
    let mut crossed = 0;
    for (at, (pixel, seen)) in plain.pixels.iter().zip(&slanted.pixels).enumerate() {
        let (x, y) = (at % plain.width, at / plain.width);
        let covered = crate::ass::coverage(&edges, x as f32, y as f32);
        for (pixel, seen) in pixel.iter().zip(seen) {
            let grey = f32::from(GREY);
            let expected = grey + (f32::from(*pixel) - grey) * covered;
            assert!((f32::from(*seen) - expected).abs() <= 3.0, "at {x}, {y}");
        }
        crossed += usize::from(covered > 0.0 && covered < 1.0 && pixel[0] != GREY);
    }
    assert!(crossed > 10, "{crossed} inked pixels crossed");
}

#[test]
fn a_vector_clip_goes_where_its_drawing_is_on_the_picture() {
    let lines = [
        ("Default", r"{\clip(m 10 20 l 30 20 30 40)}x"),
        ("Default", r"{\iclip(2,m 20 40 l 60 40 60 80)}y"),
        ("Default", r"{\clip(1,2,3,4)\clip(m 10 20 l 30 20 30 40)}z"),
        ("Default", "w"),
    ];
    let edges_near = |seen: &[Edge], expected: [[f32; 2]; 3]| {
        let next = expected.iter().cycle().skip(1);
        let expected: Vec<Edge> = expected.iter().zip(next).map(|(a, b)| [*a, *b]).collect();
        assert_eq!(seen.len(), expected.len(), "{seen:?}");
        for (seen, expected) in seen
            .iter()
            .flatten()
            .flatten()
            .zip(expected.iter().flatten().flatten())
        {
            near(*seen, *expected, 0.01);
        }
    };
    let shapes = shapes_in(texts(FONT, &lines), &place(640.0, 360.0, false));
    assert_eq!(shapes.len(), 3);
    let triangle = [[10.0, 20.0], [30.0, 20.0], [30.0, 40.0]];
    for (edges, ..) in &shapes {
        edges_near(edges, triangle);
    }
    let kinds: Vec<_> = shapes
        .iter()
        .map(|(_, inverse, rect)| (*inverse, *rect))
        .collect();
    assert_eq!(kinds, [(false, false), (true, false), (false, true)]);
    // Turned a quarter clockwise, the canvas's top left is the picture's
    // top right.
    let shapes = shapes_in(texts(FONT, &lines), &place(640.0, 360.0, true));
    edges_near(&shapes[0].0, [[340.0, 10.0], [340.0, 30.0], [320.0, 30.0]]);
}

#[test]
fn a_font_not_installed_is_the_one_the_settings_give() {
    if !(installed(FONT) && installed("Georgia")) {
        return;
    }
    // Not the one gpui falls back to, so it shows which was taken.
    let style = SubtitleStyle {
        font: "Georgia".to_owned(),
        ..SubtitleStyle::default()
    };
    let hello = |font: &str| drawn(texts(font, &[("Default", "Hello")]), &style);
    let (settings, other) = (hello("Georgia"), hello(FONT));
    assert!(ink(&settings).is_some());
    assert!(settings.pixels != other.pixels, "the fonts differ");
    for missing in ["No Such Font Anywhere", ""] {
        assert!(hello(missing).pixels == settings.pixels, "{missing:?}");
    }
}

/// How many words each row of a line of `count` words has, its wrap
/// style `\q` (`wrap`), and that each is laid out as a row of its own.
fn words_in_rows(count: usize, wrap: u8) -> Vec<usize> {
    let line = format!(r"{{\q{wrap}}}{}", vec!["word"; count].join(" "));
    lines_in(
        texts(FONT, &[("Default", &line)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    )
    .iter()
    .map(|(row, _, _)| {
        assert!(row.wrap_boundaries().is_empty());
        row.text.split(' ').count()
    })
    .collect()
}

#[test]
fn lines_wrap_at_spaces_as_their_wrap_style_says() {
    let count = 30;
    assert_eq!(words_in_rows(count, 2), [count]);
    let full = words_in_rows(count, 1);
    let even = words_in_rows(count, 0);
    let below = words_in_rows(count, 3);
    assert!(full.len() > 2, "{full:?}");
    assert_eq!((even.len(), below.len()), (full.len(), full.len()));
    for rows in [&full, &even, &below] {
        assert_eq!(rows.iter().sum::<usize>(), count, "{rows:?}");
    }
    // No word moved to the next row brings the two nearer the same width.
    assert!(
        even.windows(2).all(|rows| rows[0] <= rows[1] + 1)
            && below.windows(2).all(|rows| rows[1] <= rows[0] + 1),
        "{even:?} {below:?}"
    );
    assert!(
        even.is_sorted_by(|a, b| a >= b) && below.is_sorted(),
        "{even:?} {below:?}"
    );
    assert!(
        full[0] >= even[0] && full.is_sorted_by(|a, b| a >= b),
        "{full:?}"
    );

    // Rows after a line break, from where it breaks.
    let line = format!(r"{{\q1}}X\N{}", vec!["word"; count].join(" "));
    let rows: Vec<String> = lines_in(
        texts(FONT, &[("Default", &line)]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    )
    .iter()
    .map(|(row, _, _)| row.text.to_string())
    .collect();
    assert_eq!(rows.len(), full.len() + 1);
    assert_eq!(rows[0], "X");
    assert!(
        rows[1..]
            .iter()
            .all(|row| row.split(' ').all(|word| word == "word")),
        "{rows:?}"
    );
}

#[test]
fn an_empty_row_has_no_box() {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts: texts(FONT, &[("Box", r"HH\N\NHH")]),
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let place = place(640.0, 360.0, false);
    let style = SubtitleStyle::default();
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
    let boxes = unclipped(marks)
        .iter()
        .filter(|mark| matches!(mark, TextMark::Background { .. }))
        .count();
    assert_eq!(boxes, 2);
}

#[test]
fn an_empty_line_is_a_row_and_a_hard_space_keeps_its_width() {
    let lines = lines_in(
        texts(
            FONT,
            &[("Default", r"{\an7}A\N\NB"), ("Default", r"{\an8}A\h\h")],
        ),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let tops: Vec<f32> = lines
        .iter()
        .map(|(_, area, _)| f32::from(area.top()))
        .collect();
    let texts: Vec<&str> = lines
        .iter()
        .map(|(line, _, _)| line.text.as_ref())
        .collect();
    assert_eq!(texts, ["A", "", "B", "A\u{a0}\u{a0}"]);
    near(tops[1] - tops[0], 36.0, 0.01);
    // Half as tall as one with letters.
    near(tops[2] - tops[1], 18.0, 0.01);
    let width = |line: &WrappedLine| f32::from(line.unwrapped_layout.width);
    assert!(width(&lines[3].0) > width(&lines[0].0) * 1.2);
}

#[test]
fn a_row_without_letters_is_half_as_tall_as_its_break_or_as_tall_as_its_spaces() {
    // The top of each row of letters of a line along the top, its margin
    // 40.
    let tops = |text: &str| -> Vec<f32> {
        let text = format!(r"{{\an8}}{text}");
        lines_in(
            texts(FONT, &[("Default", &text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        )
        .iter()
        .filter(|(line, _, _)| line.text.contains(char::is_alphabetic))
        .map(|(_, area, _)| f32::from(area.top()) - 40.0)
        .collect()
    };
    for (text, expected) in [
        (r"A\NB", [0.0, 36.0]),
        (r"A\N\NB", [0.0, 54.0]),
        (r"A\N\N\NB", [0.0, 72.0]),
        // As its own break is big, not the row's before it or after it.
        (r"A{\fs72}\N\N{\fs36}B", [0.0, 72.0]),
        (r"A\N{\fs72}\N{\fs36}B", [0.0, 72.0]),
        (r"A\N\N{\fs36}B", [0.0, 54.0]),
        (r"A\N{\fs18}\N{\fs36}B", [0.0, 45.0]),
        // Of spaces, as tall as one with letters.
        (r"A\N  \NB", [0.0, 72.0]),
        (r"A\N{\fs72}  \N{\fs36}B", [0.0, 108.0]),
        (r"A\N{\fs72} {\fs36}\NB", [0.0, 108.0]),
        // Spaces beside letters make a row no taller.
        (r"A{\fs72} {\fs36}\NB", [0.0, 36.0]),
        (r"A   \NB", [0.0, 36.0]),
    ] {
        near_all(<[f32; 2]>::try_from(tops(text)).unwrap(), expected);
    }
    near_all(<[f32; 1]>::try_from(tops(r"\NA")).unwrap(), [18.0]);
    near_all(<[f32; 1]>::try_from(tops(r"\N\NA")).unwrap(), [36.0]);
}

#[test]
fn no_row_comes_after_a_lines_last_break() {
    let bottom = |text: &str| {
        let lines = lines_in(
            texts(FONT, &[("Default", text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        );
        f32::from(lines[0].1.bottom())
    };
    near(bottom("A"), 320.0, 0.01);
    near(bottom(r"A\N"), 320.0, 0.01);
    // The first of two makes no row, the second one half as tall.
    near(bottom(r"A\N\N"), 320.0 - 18.0, 0.01);
    near(bottom(r"A\N{\fs72}\N"), 320.0 - 36.0, 0.01);
    near(bottom(r"A\N "), 320.0 - 36.0, 0.01);
}

#[test]
fn lines_are_drawn_by_layer_then_in_their_tracks_order() {
    let lines = events(&[
        (3, 1, "C"),
        (2, 0, r"{\pos(100,100)}B"),
        (1, 1, r"{\an8}A"),
        (4, 0, "D"),
        (0, -1, r"{\an5}E"),
    ]);
    let order: Vec<String> = bottoms(lines, &mut Places::default())
        .into_iter()
        .map(|(words, _)| words)
        .collect();
    assert_eq!(order, ["E", "B", "D", "A", "C"]);
}

#[test]
fn lines_collide_only_on_their_layer_and_where_they_overlap_across() {
    // A line 36 tall, the bottom margin 40 on a canvas 360 tall.
    let lines = events(&[
        (1, 0, "One"),
        (2, 0, "Two"),
        (3, 1, "Three"),
        (4, 2, r"{\an1}Left"),
        (5, 2, r"{\an3}Right"),
        (6, 2, r"{\an1}Lower"),
        (7, 3, r"{\an1}Left"),
        (8, 3, "Mid"),
        (9, 4, r"{\an1}L\NWide enough to meet it"),
        (10, 4, r"{\an3}Meets the row beside it"),
    ]);
    assert_eq!(
        bottoms(lines, &mut Places::default()),
        named(&[
            ("One", 320.0),
            ("Two", 284.0),
            ("Three", 320.0),
            ("Left", 320.0),
            ("Right", 320.0),
            ("Lower", 284.0),
            ("Left", 320.0),
            ("Mid", 320.0),
            ("L", 284.0),
            ("Wide enough to meet it", 320.0),
            ("Meets the row beside it", 248.0),
        ])
    );
    // Those placed, or changing as they show, stay as they are, and
    // others don't go round them.
    let lines = events(&[
        (1, 0, "Under"),
        (2, 0, r"{\t(\1c&HFF&)}Changing"),
        (3, 0, r"{\org(1,2)}Turned"),
        (4, 0, r"{\pos(320,320)}Placed"),
        (5, 0, r"{\move(320,320,320,0)}Moving"),
        (6, 0, "Over"),
    ]);
    assert_eq!(
        bottoms(lines, &mut Places::default()),
        named(&[
            ("Under", 320.0),
            ("Changing", 320.0),
            ("Turned", 320.0),
            ("Placed", 320.0),
            ("Moving", 320.0),
            ("Over", 284.0),
        ])
    );
}

/// How far down the picture the text of each of `lines` is, its top and
/// bottom, as `placed` places them.
fn spans_down(lines: &[(i32, i32, &str)], places: &mut Places) -> Vec<[f32; 2]> {
    let place = TextPlace {
        as_shapes: true,
        ..place(640.0, 360.0, false)
    };
    placed(events(lines), &place, places)
        .into_iter()
        .map(|(_, top, bottom)| [top, bottom])
        .collect()
}

#[test]
fn lines_are_kept_apart_with_their_outlines() {
    let spans = |lines: &[&str]| {
        let lines: Vec<(i32, i32, &str)> =
            (1..).zip(lines).map(|(at, line)| (at, 0, *line)).collect();
        spans_down(&lines, &mut Places::default())
    };
    // The first stays where it is without an outline, 36 tall on a margin
    // of 40.
    let first = [284.0, 320.0];
    let up = |by: f32| first.map(|edge| edge - 36.0 - by);
    assert_eq!(spans(&["One", "Two"]), [first, up(0.0)]);
    assert_eq!(spans(&[r"{\bord6}One", r"{\bord6}Two"]), [first, up(12.0)]);
    assert_eq!(spans(&[r"{\bord6}One", "Two"]), [first, up(6.0)]);
    assert_eq!(spans(&["One", r"{\bord4}Two"]), [first, up(4.0)]);
    // Down from the top.
    assert_eq!(
        spans(&[r"{\an8\bord6}One", r"{\an8\bord4}Two"]),
        [[40.0, 76.0], [86.0, 122.0]]
    );
    // Only as wide as the row beside the other line has it, but its widest
    // in that row.
    let rows = spans(&[r"{\bord6}One\N{\bord0}Two", "Three"]);
    assert_eq!(rows[2][1], 320.0 - 72.0 - 6.0, "{rows:?}");
    let rows = spans(&[r"{\bord0}One\N{\bord6}Two", "Three"]);
    assert_eq!(rows[2][1], 320.0 - 72.0, "{rows:?}");
    let rows = spans(&[r"O{\bord6}n{\bord0}e", "Two"]);
    assert_eq!(rows.last(), Some(&up(6.0)), "{rows:?}");
    // Across too, by the widest of any row.
    let beside = |outline: &str| spans(&[&format!(r"{{\an1\ybord0{outline}}}L"), "Mid"])[1];
    assert_eq!(beside(r"\xbord200"), first);
    assert_eq!(beside(r"\xbord300"), up(0.0));
    for line in [r"{\xbord300}L\N{\xbord0}L", r"L\N{\xbord300}L"] {
        let rows = spans(&[&format!(r"{{\an1\bord0}}{line}"), "Mid"]);
        assert_eq!(rows[2][1], 320.0 - 72.0, "{line}: {rows:?}");
    }
    // Of its spaces too, in a row without letters.
    let rows = spans(&[r"{\an8}One", r"{\an8\bord8} \N{\bord0}Two"]);
    let two = 40.0 + 36.0 + 8.0 + 36.0;
    assert_eq!(rows.last(), Some(&[two, two + 36.0]), "{rows:?}");
}

#[test]
fn a_line_of_nothing_is_in_the_way_of_none() {
    let spans = |line: &str| spans_down(&[(1, 0, line), (2, 0, "Two")], &mut Places::default());
    let set_back = format!(r"{{\fsp-{}}}A", across_of("A"));
    for nothing in [r"{\fscx0}A", r"{\fscx0.01}A", &set_back] {
        let spans = spans(nothing);
        assert_eq!(spans.last(), Some(&[284.0, 320.0]), "{nothing}");
    }
}

#[test]
fn a_line_keeps_its_place_with_its_outline() {
    let mut places = Places::default();
    let both = [(1, 0, r"{\bord6}One"), (2, 0, r"{\bord6}Two")];
    let up = [236.0, 272.0];
    assert_eq!(spans_down(&both, &mut places), [[284.0, 320.0], up]);
    assert_eq!(spans_down(&both[1..], &mut places), [up]);
    assert_eq!(spans_down(&both, &mut places), [[284.0, 320.0], up]);
    // Not once it's of another width.
    let thin = [(2, 0, r"{\bord4}Two")];
    assert_eq!(spans_down(&thin, &mut places), [[284.0, 320.0]]);
}

#[test]
fn middle_and_top_lines_are_pushed_down() {
    let lines = events(&[
        (1, 0, r"{\an5}One"),
        (2, 0, r"{\an5}Two"),
        (3, 0, r"{\an8}Three"),
        (4, 0, r"{\an8}Four"),
    ]);
    // The first in the middle, not the two of them.
    assert_eq!(
        bottoms(lines, &mut Places::default()),
        named(&[
            ("One", 198.0),
            ("Two", 234.0),
            ("Three", 76.0),
            ("Four", 112.0),
        ])
    );
}

#[test]
fn a_line_keeps_its_place_while_it_shows() {
    let mut places = Places::default();
    let both = events(&[(1, 0, "One"), (2, 0, "Two")]);
    assert_eq!(
        bottoms(both, &mut places),
        named(&[("One", 320.0), ("Two", 284.0)])
    );
    // The first gone, the second stays; one after it goes where there's
    // room.
    let second = events(&[(2, 0, "Two")]);
    assert_eq!(bottoms(second, &mut places), named(&[("Two", 284.0)]));
    let third = events(&[(2, 0, "Two"), (3, 0, "Three")]);
    assert_eq!(
        bottoms(third, &mut places),
        named(&[("Two", 284.0), ("Three", 320.0)])
    );
    // One after both goes past them from the bottom up, whatever order
    // they're in.
    let mut stacked = Places::default();
    let both = events(&[(1, 0, "One"), (2, 0, "Two")]);
    bottoms(both, &mut stacked);
    let three = events(&[(1, 0, "One"), (2, 0, "Two"), (3, 0, "Three")]);
    assert_eq!(
        bottoms(three, &mut stacked),
        named(&[("One", 320.0), ("Two", 284.0), ("Three", 248.0)])
    );
    // Gone a while and back, it starts afresh.
    let mut gone = Places::default();
    for (lines, bottom) in [
        (vec![(1, 0, "One"), (2, 0, "Two")], 284.0),
        (vec![(2, 0, "Two")], 284.0),
        (vec![(1, 0, "One")], 320.0),
        (vec![(2, 0, "Two")], 320.0),
    ] {
        let laid = bottoms(events(&lines), &mut gone);
        assert_eq!(laid.last().map(|(_, at)| *at), Some(bottom), "{laid:?}");
    }
    // Grown, it's placed again.
    let grown = events(&[(2, 0, r"Two\Nrows"), (3, 0, "Three")]);
    assert_eq!(
        bottoms(grown, &mut places),
        named(&[("Two", 248.0), ("rows", 284.0), ("Three", 320.0)])
    );
    // Two lines of one ReadOrder don't both take its place.
    let mut places = Places::default();
    for _ in 0..2 {
        let twins = events(&[(7, 0, "Once"), (7, 0, "Twice")]);
        assert_eq!(
            bottoms(twins, &mut places),
            named(&[("Once", 320.0), ("Twice", 284.0)])
        );
    }
    // Laid out afresh, it's where it would be alone.
    let second = events(&[(2, 0, "Two")]);
    assert_eq!(
        bottoms(second, &mut Places::default()),
        named(&[("Two", 320.0)])
    );
}

/// A line of `text` in the Default style of the script `texts` has, with
/// the Effect `effect`, as it shows `since` seconds in.
fn effected_at(effect: &str, text: &str, since: f64) -> Text {
    let script = script_in(FONT);
    let source = format!("0,0,Default,,0,0,0,{effect},{text}");
    let line = Dialogue::parse(&source);
    let start = script::parse(line.text, Some((&script, &line))).unwrap();
    let timed = start.timed.as_ref().expect("a line that moves");
    script::at(timed, script::Moment::new(since, None)).unwrap()
}

/// Where the white of that line goes, drawn as `drawn` draws it.
fn scrolled_at(effect: &str, text: &str, since: f64) -> Option<[f32; 4]> {
    let text = effected_at(effect, text, since);
    ink(&drawn(vec![text], &SubtitleStyle::default()))
}

#[test]
fn a_banner_goes_across_a_unit_each_delay() {
    if !installed(FONT) {
        return;
    }
    let still = ink(&drawn(
        texts(FONT, &[("Default", "HHHH")]),
        &SubtitleStyle::default(),
    ))
    .unwrap();
    // In from the right, as low as its alignment and margins have it.
    assert_eq!(scrolled_at("Banner;10", "HHHH", 0.0), None, "not in yet");
    let [left, top, right, bottom] = scrolled_at("Banner;10", "HHHH", 1.0).unwrap();
    assert!((540.0..544.0).contains(&left), "{left}");
    assert_eq!((top, bottom), (still[1], still[3]));
    let [later, _, later_right, _] = scrolled_at("Banner;10", "HHHH", 2.0).unwrap();
    near(left - later, 100.0, 1.0);
    near(right - later_right, 100.0, 1.0);
    // In from the left, its right edge as far as it's gone.
    assert_eq!(scrolled_at("Banner;10;1", "HHHH", 0.0), None, "not in yet");
    let [left, _, right, _] = scrolled_at("Banner;10;1", "HHHH", 3.0).unwrap();
    assert!((296.0..=300.0).contains(&right), "{right}");
    let [later, _, _, _] = scrolled_at("Banner;10;1", "HHHH", 3.5).unwrap();
    near(later - left, 50.0, 1.0);
    // Set back further than they're wide, its first letter as far as it's
    // gone; in from the left, as much further on as its letter ends back.
    let wide = spread("H", 640.0)[0].0;
    let [first, _, end, _] = scrolled_at("Banner;10", r"{\an1}H", 3.0).unwrap();
    let [_, _, back, _] = scrolled_at("Banner;10", r"{\an1\fsp-100}HH", 3.0).unwrap();
    near(back, end, 1.0);
    let [back, ..] = scrolled_at("Banner;10;1", r"{\an1\fsp-100}H", 3.0).unwrap();
    near(back, first - 40.0 + 100.0 - wide, 1.0);
    // As high as `\pos` says.
    let [_, _, _, bottom] = scrolled_at("Banner;10", r"{\pos(100,100)}HHHH", 1.0).unwrap();
    assert!(bottom < 100.0 && bottom > 85.0, "{bottom}");
}

/// How far across the white of `canvas` goes, above `middle` or below.
fn across_rows(canvas: &Canvas, middle: f32) -> [(f32, f32); 2] {
    let mut rows = [(f32::INFINITY, f32::NEG_INFINITY); 2];
    for (at, pixel) in canvas.pixels.iter().enumerate() {
        if white(*pixel) {
            let (x, y) = ((at % canvas.width) as f32, (at / canvas.width) as f32);
            let row = &mut rows[usize::from(y > middle)];
            *row = (row.0.min(x), row.1.max(x + 1.0));
        }
    }
    rows
}

#[test]
fn a_banners_rows_line_up_as_its_alignment_says() {
    let rows = |text: &str| {
        let canvas = drawn(
            vec![effected_at("Banner;10", text, 3.0)],
            &SubtitleStyle::default(),
        );
        let [_, top, _, bottom] = ink(&canvas).unwrap();
        across_rows(&canvas, (top + bottom) / 2.0)
    };
    // The widest's left as far in as it's gone, the rest lined up with it.
    let [(left, right), (short_left, short_right)] = rows(r"{\an1}HHHH\NHH");
    assert!((340.0..344.0).contains(&left), "{left}");
    near(short_left, left, 1.0);
    assert!(short_right < right - 20.0, "{short_right} of {right}");
    let [(left, right), (short_left, short_right)] = rows(r"{\an2}HHHH\NHH");
    assert!((340.0..344.0).contains(&left), "{left}");
    near(short_left + short_right, left + right, 2.0);
    let [(_, right), (short_left, short_right)] = rows(r"{\an3}HHHH\NHH");
    near(short_right, right, 1.0);
    assert!(short_left > 340.0 + 20.0, "{short_left}");
}

/// How far a line of `effect`, in a script with more `info`, moves left
/// and up from 1 to 2 seconds in, in a picture 640 × 360 of a video
/// `video` pixels big.
fn moved_in(effect: &str, info: &str, video: Option<(f32, f32)>) -> (f32, f32) {
    let script = script_with(FONT, info);
    let source = format!("0,0,Default,,0,0,0,{effect},HHHH");
    let line = Dialogue::parse(&source);
    let start = script::parse(line.text, Some((&script, &line))).unwrap();
    let timed = start.timed.as_ref().unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let framing = Upright(video, None);
    let place = TextPlace {
        picture,
        framing: Some(&framing),
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let corner = |since| {
        let text = script::at(timed, script::Moment::new(since, None)).unwrap();
        let lines = lines_in(vec![text], &SubtitleStyle::default(), &place);
        lines[0].1.origin
    };
    let (from, to) = (corner(1.0), corner(2.0));
    (f32::from(from.x - to.x), f32::from(from.y - to.y))
}

#[test]
fn a_scrolls_delay_is_in_whole_pixels_of_its_layout_or_the_video() {
    let moves = |effect: &str, info: &str, video, (left, up): (f32, f32)| {
        let (across, down) = moved_in(effect, info, video);
        near(across, left, 0.01);
        near(down, up, 0.01);
    };
    let hd = Some((1280.0, 720.0));
    moves("Banner;5", "", None, (200.0, 0.0));
    // 5 is 2 of 1280's, 4 milliseconds a unit.
    moves("Banner;5", "", hd, (250.0, 0.0));
    moves("Banner;5;1", "", hd, (-250.0, 0.0));
    let layout = "LayoutResX: 320\nLayoutResY: 1080";
    moves("Banner;5", layout, hd, (200.0, 0.0));
    // Up and down, in its height: 5 is 2 of 720's, and 1 of 1080's, 3
    // milliseconds a unit.
    let up = "Scroll up;0;360;5";
    moves(up, "", hd, (0.0, 250.0));
    moves("Scroll down;0;360;5", "", hd, (0.0, -250.0));
    moves(up, layout, hd, (0.0, 1000.0 / 3.0));
}

#[test]
fn a_scroll_goes_up_or_down_between_its_heights_only() {
    let up = "Scroll up;100;300;10";
    assert_eq!(scrolled_at(up, "HHHH", 0.0), None, "below where it shows");
    let [_, top, _, bottom] = scrolled_at(up, "HHHH", 1.0).unwrap();
    let tall = bottom - top;
    let [_, later, _, _] = scrolled_at(up, "HHHH", 1.5).unwrap();
    near(top - later, 50.0, 1.0);
    assert!(top > 200.0 && top < 215.0, "{top}");
    // Cut off at the top of where it shows.
    let [_, top, _, bottom] = scrolled_at(up, "HHHH", 2.2).unwrap();
    near(top, 100.0, 1.0);
    assert!(bottom - top < tall, "{top}..{bottom}");
    assert_eq!(scrolled_at(up, "HHHH", 3.0), None, "above where it shows");
    // Down, its bottom as far as it's gone, across as it would be.
    let still = ink(&drawn(
        texts(FONT, &[("Default", "HHHH")]),
        &SubtitleStyle::default(),
    ))
    .unwrap();
    let down = "Scroll down;100;300;10";
    assert_eq!(scrolled_at(down, "HHHH", 0.0), None, "above where it shows");
    let [left, top, right, bottom] = scrolled_at(down, "HHHH", 1.0).unwrap();
    assert_eq!((left, right), (still[0], still[2]));
    assert!(bottom < 200.0 && bottom > 185.0, "{bottom}");
    let [_, later, _, _] = scrolled_at(down, "HHHH", 1.5).unwrap();
    near(later - top, 50.0, 1.0);
    // Across as `\pos` says.
    let [left, ..] = scrolled_at(down, r"{\an7\pos(100,0)}HHHH", 1.0).unwrap();
    near(left, 100.0, 4.0);
}

/// Where macOS keeps the fonts these tests rename.
const SUPPLEMENTAL: &str = "/System/Library/Fonts/Supplemental";

/// Whether macOS's fonts, which these tests rename and draw with, are
/// here: said where they aren't.
fn macs_fonts_here() -> bool {
    let here = std::path::Path::new(SUPPLEMENTAL).is_dir();
    if !here {
        test_skipped::skip(
            test_skipped::Need::Fonts,
            &format!("no {SUPPLEMENTAL} here"),
        );
    }
    here
}

/// The font file at `path` with `from` in its names `to` instead, as long
/// as it: a font no machine has.
fn renamed(path: &str, from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut bytes = std::fs::read(path).unwrap();
    let wide = |name: &str| name.bytes().flat_map(|byte| [0, byte]).collect::<Vec<_>>();
    let names = [
        (from.as_bytes().to_vec(), to.as_bytes().to_vec()),
        (wide(from), wide(to)),
    ];
    for (from, to) in names {
        let mut at = 0;
        while let Some(found) = bytes[at..]
            .windows(from.len())
            .position(|window| window == from)
        {
            at += found;
            bytes[at..at + to.len()].copy_from_slice(&to);
            at += to.len();
        }
    }
    bytes
}

/// A script whose styles are in `font`, its `[Fonts]` bringing `font_file`.
fn script_bringing(font: &str, font_file: &[u8]) -> Script {
    let mut letters = Vec::with_capacity(font_file.len() / 3 * 4 + 4);
    for chunk in font_file.chunks(3) {
        let mut value = [0; 3];
        value[..chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes([0, value[0], value[1], value[2]]);
        for at in 0..=chunk.len() {
            letters.push(((value >> (18 - 6 * at)) & 63) as u8 + 33);
        }
    }
    let lines: Vec<&str> = letters
        .chunks(80)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    let fonts = lines.join("\n");
    script_with(font, &format!("[Fonts]\nfontname: a.ttf\n{fonts}\n"))
}

/// How wide each of `lines`, a script and a line of its Default style, is
/// laid out, one after another in the same window.
fn widths(lines: &[(&Script, &str)]) -> Vec<f32> {
    let mut cx = TestAppContext::with_native_text();
    let widths = widths_in(&mut cx, lines);
    cx.quit();
    widths
}

/// How wide each of `lines` is laid out, as `widths` has them, in a
/// window of `cx`.
fn widths_in(cx: &mut TestAppContext, lines: &[(&Script, &str)]) -> Vec<f32> {
    let family = SharedString::from(FONT);
    let style = SubtitleStyle::default();
    let place = place(640.0, 360.0, false);
    cx.add_empty_window().update(|window, _| {
        lines
            .iter()
            .map(|(script, text)| {
                let files = (*script).clone().take_font_files();
                window.text_system().load(files);
                let source = format!("0,0,Default,,0,0,0,,{text}");
                let line = Dialogue::parse(&source);
                let texts = vec![script::parse(line.text, Some((script, &line))).unwrap()];
                let cue = Arc::new(CueContent {
                    texts,
                    bitmaps: Vec::new(),
                });
                let marks = text_marks(
                    &[cue],
                    &style,
                    &family,
                    &place,
                    &mut Places::default(),
                    window.text_system(),
                );
                unclipped(marks)
                    .into_iter()
                    .find_map(|mark| match mark {
                        TextMark::Line { line, .. } => Some(f32::from(line.unwrapped_layout.width)),
                        _ => None,
                    })
                    .unwrap()
            })
            .collect()
    })
}

#[test]
fn fonts_a_script_brings_are_drawn_with_by_their_family_in_any_case() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed(&format!("{SUPPLEMENTAL}/Verdana.ttf"), "Verdana", "Playsan");
    let (verdana, brings) = (script_in("Verdana"), script_bringing("Playsan", &font));
    let lower = script_bringing("playsan", &font);
    let text = "Subtitles here";
    let found = widths(&[(&brings, text), (&lower, text), (&verdana, text)]);
    near(found[0], found[2], 0.01);
    near(found[1], found[2], 0.01);
    let missing = widths(&[(&script_in("Playsan"), text)])[0];
    assert!((missing - found[2]).abs() > 5.0, "{missing} {found:?}");
}

#[test]
fn fonts_are_found_by_their_full_and_postscript_names_too() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed(&format!("{SUPPLEMENTAL}/Arial Bold.ttf"), "Arial", "Plays");
    let text = "Subtitles here";
    let brought = ["Plays Bold", "plays bold", "Plays-BoldMT", "Plays"]
        .map(|name| script_bringing(name, &font));
    let installed = ["Arial Bold", "arial-boldmt", "Arial"].map(script_in);
    let bold = r"{\b1}Subtitles here";
    let mut lines: Vec<(&Script, &str)> = brought.iter().map(|script| (script, text)).collect();
    lines.extend(installed.iter().map(|script| (script, text)));
    lines.push((&installed[2], bold));
    let found = widths(&lines);
    let (bold, regular) = (found[7], found[6]);
    assert!(bold > regular + 5.0, "{found:?}");
    for width in &found[..6] {
        near(*width, bold, 0.01);
    }
    let missing = widths(&[(&script_in("Plays Bold"), text)])[0];
    near(missing, widths(&[(&script_in(FONT), text)])[0], 0.01);
}

#[test]
fn a_files_fonts_and_each_of_a_collection_are_drawn_with_those_that_load() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed("/System/Library/Fonts/Times.ttc", "Times", "Plays");
    let (fonts, files) = Fonts::new(&[b"not a font".to_vec(), font], None);
    let brings = script_in("Plays").with_fonts(fonts.clone());
    let brings = brings.with_font_files(files);
    let times = script_in("Times");
    let (text, bold) = ("Subtitles here", r"{\b1}Subtitles here");
    // By its family in any case too, which is no full name.
    let lower = script_in("plays").with_fonts(fonts);
    let found = widths(&[
        (&brings, text),
        (&brings, bold),
        (&times, text),
        (&times, bold),
        (&lower, text),
        (&lower, bold),
    ]);
    near(found[0], found[2], 0.01);
    near(found[1], found[3], 0.01);
    near(found[4], found[2], 0.01);
    near(found[5], found[3], 0.01);
    assert!(found[1] > found[0] + 5.0, "{found:?}");
}

#[test]
fn a_font_brought_is_drawn_with_in_place_of_one_installed_of_its_name() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed(&format!("{SUPPLEMENTAL}/Verdana.ttf"), "Verdana", "Georgia");
    let (georgia, brings) = (script_in("Georgia"), script_bringing("Georgia", &font));
    let text = "Subtitles here";
    let found = widths(&[
        (&georgia, text),
        (&brings, text),
        (&script_in("Verdana"), text),
    ]);
    assert!((found[0] - found[2]).abs() > 5.0, "{found:?}");
    near(found[1], found[2], 0.01);
}

#[test]
fn a_font_one_file_brings_is_drawn_with_for_its_subtitles_alone() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed(
        &format!("{SUPPLEMENTAL}/Georgia Bold.ttf"),
        "Georgia",
        "Verdana",
    );
    let (verdana, bold) = (script_in("Verdana"), script_in("Verdana Bold"));
    let (brings, georgia) = (script_bringing("Verdana", &font), script_in("Georgia"));
    let by_full_name = script_bringing("Verdana Bold", &font);
    let text = "Subtitles here";
    let found = widths(&[
        (&verdana, text),
        (&bold, text),
        (&brings, text),
        (&by_full_name, text),
        (&verdana, text),
        (&bold, text),
        (&georgia, r"{\b1}Subtitles here"),
    ]);
    let georgia_bold = found[6];
    assert!((found[0] - georgia_bold).abs() > 5.0, "{found:?}");
    assert!((found[1] - georgia_bold).abs() > 5.0, "{found:?}");
    // By its family, then its full name, for those that bring it.
    near(found[2], georgia_bold, 0.01);
    near(found[3], georgia_bold, 0.01);
    // Verdana's still Verdana for those that don't.
    near(found[4], found[0], 0.01);
    near(found[5], found[1], 0.01);
}

#[test]
fn a_font_brought_again_is_added_once() {
    if !macs_fonts_here() {
        return;
    }
    let font = renamed(&format!("{SUPPLEMENTAL}/Verdana.ttf"), "Verdana", "Georgia");
    // The same file opened twice: its script read again.
    let (first, again) = (
        script_bringing("Georgia", &font),
        script_bringing("Georgia", &font),
    );
    let text = "Subtitles here";
    let mut cx = TestAppContext::with_native_text();
    let found = widths_in(&mut cx, &[(&first, text), (&again, text)]);
    near(found[0], found[1], 0.01);
    let verdana = widths_in(&mut cx, &[(&script_in("Verdana"), text)]);
    near(found[0], verdana[0], 0.01);
    // Brought once more, it's none the text system hasn't.
    let (_, faces) = Fonts::new(&[font], None);
    let text_system = cx.update(|cx| cx.text_system().clone());
    let added = text_system.add_fonts(faces.into_iter().map(Cow::Owned).collect());
    assert_eq!(added.unwrap(), 0);
    cx.quit();
}

/// A line of `script`'s Default style.
fn line_of(script: &Script, text: &str) -> Vec<Text> {
    let source = format!("0,0,Default,,0,0,0,,{text}");
    let line = Dialogue::parse(&source);
    vec![script::parse(line.text, Some((script, &line))).unwrap()]
}

/// Verdana, `name` in its names instead, its OS/2 win ascent and descent
/// `win`, in units of its em of 2048.
fn verdana_with_win(name: &str, win: [i16; 2]) -> Vec<u8> {
    let mut bytes = renamed(&format!("{SUPPLEMENTAL}/Verdana.ttf"), "Verdana", name);
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = (0..tables)
        .map(|at| 12 + 16 * at)
        .find(|&record| &bytes[record..record + 4] == b"OS/2")
        .unwrap();
    let os2 = u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
    for (at, value) in [74, 76].into_iter().zip(win) {
        bytes[os2 + at..os2 + at + 2].copy_from_slice(&value.to_be_bytes());
    }
    bytes
}

#[test]
fn a_line_is_as_tall_as_its_fonts_win_ascent_and_descent_or_else_its_ascent_and_descent() {
    if !macs_fonts_here() {
        return;
    }
    // How big a line 36 tall is drawn, and its ascent and descent, the
    // same for the next line in it.
    let sized = |name: &str, win: [i16; 2]| {
        let mut script = script_bringing(name, &verdana_with_win(name, win));
        let mut texts = line_of(&script, "Subtitles");
        texts.extend(line_of(&script, "More"));
        let lines = lines_with(
            script.take_font_files(),
            texts,
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        );
        let sizes: Vec<(f32, f32)> = lines
            .iter()
            .map(|(row, area, _)| {
                near(f32::from(area.size.height), 36.0, 0.01);
                let layout = &row.unwrapped_layout;
                (
                    f32::from(layout.font_size),
                    f32::from(layout.ascent + layout.descent),
                )
            })
            .collect();
        assert_eq!(sizes.len(), 2);
        assert_eq!(sizes[0], sizes[1]);
        sizes[0]
    };
    near(sized("Playsaa", [1500, 548]).0, 36.0, 0.01);
    near(
        sized("Playsab", [1000, 365]).0,
        36.0 * 2048.0 / 1365.0,
        0.01,
    );
    // Adding up to less than half an em, a line still, one on the other.
    let mut script = script_bringing("Playsae", &verdana_with_win("Playsae", [10, 10]));
    let mut texts = line_of(&script, "Subtitles");
    texts.extend(line_of(&script, "More"));
    let place = place(640.0, 360.0, false);
    let files = script.take_font_files();
    let lines = lines_with(files, texts, &SubtitleStyle::default(), &place);
    let [(_, low, _), (_, high, _)] = &lines[..] else {
        panic!("two lines");
    };
    near(f32::from(low.top() - high.top()), 36.0, 0.01);
    // Adding up to none, or none at all.
    for (name, win) in [("Playsac", [0, 0]), ("Playsad", [1000, -1000])] {
        let (size, tall) = sized(name, win);
        near(tall, 36.0, 0.5);
        assert!(size < 32.0, "{size}");
    }
}

/// Each run of `text` drawn, in a line of `style` at the bottom left: its
/// font size, where gpui puts its baseline, and how wide it is.
fn runs_drawn(style: &str, text: &str) -> Vec<[f32; 3]> {
    let text = format!(r"{{\an1}}{text}");
    let place = place(640.0, 360.0, false);
    let marks = marks_in(
        texts(FONT, &[(style, &text)]),
        &SubtitleStyle::default(),
        &place,
    );
    unclipped(marks)
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Line {
                line,
                area,
                line_height,
                lowered,
                ..
            } => {
                let layout = &line.unwrapped_layout;
                let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
                let middle = (f32::from(line_height) - ascent - descent) / 2.0;
                Some([
                    f32::from(layout.font_size),
                    f32::from(area.top() + lowered) + middle + ascent,
                    f32::from(area.size.width),
                ])
            }
            _ => None,
        })
        .collect()
}

#[test]
fn each_run_is_drawn_in_its_own_font_and_size_on_its_rows_baseline() {
    if !(installed(FONT) && installed("Courier")) {
        return;
    }
    let [[size, baseline, _]] = runs_drawn("Default", "H")[..] else {
        panic!("one run");
    };
    // How far below the baseline the line's letters go.
    let below = 320.0 - baseline;
    assert!(below > 0.0 && below < 18.0, "{below}");
    // Twice as big as `\fs` or `\fscy` say, the row as far below the
    // baseline as they go.
    for text in [r"H{\fs72}H", r"H{\fscy200}H", r"{\fs72}H{\fs36}H"] {
        let runs = runs_drawn("Default", text);
        let [[first, one, _], [second, other, _]] = runs[..] else {
            panic!("{text}: {runs:?}");
        };
        let big = if first > second { first } else { second };
        near(first.min(second), size, 0.01);
        near(big, 2.0 * size, 0.01);
        near(one, other, 0.01);
        near(320.0 - one, 2.0 * below, 0.01);
    }
    // No taller than the picture, a thousandth as big at least; however
    // big, a number.
    for (text, bigger) in [(r"H{\fs3600}H", 10.0), (r"H{\fs0.001}H", 1e-3)] {
        let runs = runs_drawn("Default", text);
        let [[_, one, _], [sized, other, _]] = runs[..] else {
            panic!("{text}: {runs:?}");
        };
        near(sized, bigger * size, 1e-4);
        near(one, other, 0.01);
    }
    let runs = runs_drawn("Default", r"{\fs+9e99\fscy200}H{\fscy300}H");
    let [[one, ..], [other, ..]] = runs[..] else {
        panic!("{runs:?}");
    };
    assert!(one.is_finite() && one == other, "{runs:?}");
    // Each row as tall as its tallest run, wherever it is: a line on one
    // that's 72 tall.
    let stacked = lines_in(
        texts(FONT, &[("Default", r"{\fs72}H{\fs36}H"), ("Default", "H")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let (_, above, _) = stacked.last().unwrap();
    near(f32::from(above.top()), 320.0 - 72.0 - 36.0, 0.01);
    let runs = runs_drawn("Default", r"H{\fs72}H{\fs36}\NH");
    let baselines: Vec<f32> = runs.iter().map(|&[_, baseline, _]| baseline).collect();
    let high = 320.0 - 36.0 - 2.0 * below;
    near_all::<3>(baselines.try_into().unwrap(), [high, high, baseline]);
    // In its own font, sized by its own win ascent and descent: Courier's
    // letters are each 0.6 of its em across.
    let runs = runs_drawn("Default", r"H{\fnCourier}iiii");
    let [[_, one, _], [courier, other, wide]] = runs[..] else {
        panic!("{runs:?}");
    };
    near(one, other, 0.01);
    near(wide, 4.0 * 0.6 * courier, 0.1);
    // Wrapped as wide as its runs are.
    let rows = |text: &str| {
        let mut baselines: Vec<f32> = runs_drawn("Default", text)
            .iter()
            .map(|&[_, baseline, _]| baseline)
            .collect();
        baselines.dedup_by(|one, other| (*one - *other).abs() < 0.01);
        baselines.len()
    };
    assert_eq!(rows("Some words to wrap"), 1);
    assert_eq!(rows(r"Some {\fs216}words{\fs36} to wrap"), 2);
    // Drawn at their sizes: twice as tall, on the same baseline.
    let style = SubtitleStyle::default();
    let [_, top, _, bottom] = ink(&drawn(texts(FONT, &[("Default", "H")]), &style)).unwrap();
    let mixed = texts(FONT, &[("Default", r"H{\fs72}H")]);
    let [_, high, _, low] = ink(&drawn(mixed, &style)).unwrap();
    near(low, bottom - below, 1.0);
    near(low - high, 2.0 * (bottom - top), 1.0);
    // Its drawings as big as they are, not as its letters.
    let place = place(640.0, 360.0, false);
    let square = r"H{\fs72\p1}m 0 0 l 10 0 10 10 0 10";
    let marks = marks_in(texts(FONT, &[("Default", square)]), &style, &place);
    let [([left, top, right, bottom], _)] = drawings_among(&marks)[..] else {
        panic!("one drawing");
    };
    near_all([right - left, bottom - top], [10.0, 10.0]);
}

#[test]
fn a_run_that_ends_before_it_starts_is_drawn_as_wide_as_nothing() {
    // Its letters set back further than they're wide, the run after it
    // starts before it does.
    let runs = runs_drawn("Default", r"{\fsp-100}AB{\fs20}C");
    let [[_, _, back], [_, _, last]] = runs[..] else {
        panic!("{runs:?}");
    };
    assert_eq!(back, 0.0, "{runs:?}");
    assert!(last >= 0.0, "{runs:?}");
    // Set apart, as wide as from its start to where the next starts.
    let apart = runs_drawn("Default", r"{\fsp10}AB{\fs20}C");
    let together = runs_drawn("Default", r"AB{\fs20}C");
    near(apart[0][2], together[0][2] + 20.0, 0.01);
}

#[test]
fn a_runs_rules_and_box_are_as_big_as_its_letters() {
    let (rules, [position, thickness, x_height, baseline]) =
        backgrounds(texts(FONT, &[("Default", r"{\u1\s1}HH{\fs72}HH")]));
    let middle = |bounds: Bounds<Pixels>| f32::from(bounds.center().y);
    let [(under, _), (strike, _), (big_under, _), (big_strike, _)] = rules[..] else {
        panic!("{rules:?}");
    };
    for (scale, under, strike) in [(1.0, under, strike), (2.0, big_under, big_strike)] {
        let thick = (scale * thickness).max(1.0);
        near(f32::from(under.size.height), thick, 0.01);
        near(f32::from(strike.size.height), thick, 0.01);
        near(middle(under), baseline - scale * position, 0.01);
        near(middle(strike), baseline - scale * x_height / 2.0, 0.01);
    }
    // On their row's baseline beside a font that goes higher.
    let (rules, [position, _, _, baseline]) =
        backgrounds(texts(FONT, &[("Default", r"{\u1}HH{\fnGeorgia}HH")]));
    near(middle(rules[0].0), baseline - position, 0.01);
    // As tall as its letters and as high as its face's win ascent goes, as
    // far out as the style's outline of 6 above and below.
    let [[_, plain, _]] = runs_drawn("Default", "H")[..] else {
        panic!("one run");
    };
    let below = 320.0 - plain;
    let (boxes, _) = backgrounds(texts(FONT, &[("Box", r"HH{\fs72}HH")]));
    let [(small, _), (big, _)] = boxes[..] else {
        panic!("{boxes:?}");
    };
    near(f32::from(small.size.height), 36.0 + 12.0, 0.01);
    near(f32::from(big.size.height), 72.0 + 12.0, 0.01);
    near(f32::from(big.bottom() - small.bottom()), below, 0.01);
}

#[test]
fn a_lines_baseline_is_its_fonts_win_ascent_down() {
    if !macs_fonts_here() {
        return;
    }
    // The top of its letters, drawn.
    let top = |name: &str, win: [i16; 2]| {
        let mut script = script_bringing(name, &verdana_with_win(name, win));
        let files = script.take_font_files();
        let line = line_of(&script, "HHHH");
        ink(&drawn_with(files, line, &SubtitleStyle::default())).unwrap()[1]
    };
    // Both an em, one 300 units of it lower.
    let (high, low) = (top("Playsaa", [1500, 548]), top("Playsab", [1800, 248]));
    near(low - high, 300.0 / 2048.0 * 36.0, 0.5);
}

/// The colors `text`'s letters and boxes are painted in, a line of the
/// Box style of a script whose YCbCr Matrix is `matrix`, over a picture
/// encoded as `video` says.
fn painted_in(matrix: &str, video: Option<YCbCr>, text: &str) -> (Vec<Hsla>, Vec<Hsla>) {
    let script = script_with(FONT, &format!("YCbCr Matrix: {matrix}"));
    let source = format!("0,0,Box,,0,0,0,,{text}");
    let line = Dialogue::parse(&source);
    let cue = Arc::new(CueContent {
        texts: vec![script::parse(line.text, Some((&script, &line))).unwrap()],
        bitmaps: Vec::new(),
    });
    let mut cx = TestAppContext::with_native_text();
    let font = SharedString::from(FONT);
    let paints = cx.add_empty_window().update(|window, _| {
        raster::text_overlay(
            CueLayout {
                cues: &[cue],
                style: &SubtitleStyle::default(),
                font: &font,
                framing: Some(&Upright(None, video)),
                places: &mut Places::default(),
                controls_top: None,
                text_system: window.text_system(),
            },
            (640.0, 360.0),
        )
    });
    cx.quit();
    let (mut letters, mut boxes) = (Vec::new(), Vec::new());
    for paint in paints {
        match paint {
            raster::Paint::Glyph(glyph) => letters.push(glyph.color),
            raster::Paint::Box { color, .. } => boxes.push(color),
            raster::Paint::Clipped { .. }
            | raster::Paint::Shaped { .. }
            | raster::Paint::Shape { .. }
            | raster::Paint::Turned { .. }
            | raster::Paint::Blurred { .. } => {}
        }
    }
    letters.dedup();
    (letters, boxes)
}

#[test]
fn colors_are_carried_from_the_scripts_ycbcr_matrix_into_the_videos() {
    let tv = |matrix| YCbCr {
        matrix,
        full_range: false,
    };
    // Red letters in a blue box.
    let text = r"{\1c&H0000FF&\3c&HFF0000&}HH";
    let (letters, boxes) = painted_in("TV.601", Some(tv(Matrix::Bt709)), text);
    assert_eq!(letters, [color(0xff18_00ff)]);
    assert_eq!(boxes, [color(0x000f_ffff)]);
    // As written without one, with one of its own, or on a picture that
    // isn't Y'CbCr.
    let written = (vec![color(0xff00_00ff)], vec![color(0x0000_ffff)]);
    let ways = [
        ("None", Some(tv(Matrix::Bt709))),
        ("", Some(tv(Matrix::Bt709))),
        ("TV.2020", Some(tv(Matrix::Bt709))),
        ("TV.709", Some(tv(Matrix::Bt709))),
        ("TV.601", None),
    ];
    for (matrix, video) in ways {
        assert_eq!(
            painted_in(matrix, video, text),
            written,
            "{matrix} {video:?}"
        );
    }
}

/// The marks of the `texts` in `place`, in `style`.
fn marks_in(texts: Vec<Text>, style: &SubtitleStyle, place: &TextPlace) -> Vec<TextMark> {
    let mut cx = TestAppContext::with_native_text();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let family = SharedString::from(FONT);
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            style,
            &family,
            place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    marks
}

/// Each drawing filled among `marks`, wherever it is among them: around
/// its edges, as left, top, right and bottom, and its color.
fn drawings_among(marks: &[TextMark]) -> Vec<([f32; 4], Hsla)> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            TextMark::Shaped { edges, marks, .. } => match marks.as_slice() {
                [TextMark::Background { bounds, color, .. }] => {
                    // Its fill as big as it is, to be clipped to it.
                    let filled = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
                    near_all(filled.map(f32::from), around(edges));
                    vec![(around(edges), *color)]
                }
                marks => drawings_among(marks),
            },
            TextMark::Clipped { marks, .. } => drawings_among(marks),
            TextMark::Shape { marks, cut, .. } => {
                let mut drawings = drawings_among(marks);
                drawings.extend(drawings_among(cut));
                drawings
            }
            _ => Vec::new(),
        })
        .collect()
}

/// Around `edges`, as left, top, right and bottom.
fn around(edges: &[Edge]) -> [f32; 4] {
    let far = [f32::INFINITY, f32::INFINITY, -f32::INFINITY, -f32::INFINITY];
    edges.iter().flatten().fold(far, |[l, t, r, b], [x, y]| {
        [l.min(*x), t.min(*y), r.max(*x), b.max(*y)]
    })
}

/// Around all of `drawings` in `color`.
fn all_in(drawings: &[([f32; 4], Hsla)], color: Hsla) -> [f32; 4] {
    let far = [f32::INFINITY, f32::INFINITY, -f32::INFINITY, -f32::INFINITY];
    drawings.iter().filter(|(_, of)| *of == color).fold(
        far,
        |[l, t, r, b], ([left, top, right, bottom], _)| {
            [l.min(*left), t.min(*top), r.max(*right), b.max(*bottom)]
        },
    )
}

fn near_all<const N: usize>(seen: [f32; N], expected: [f32; N]) {
    for (seen, expected) in seen.into_iter().zip(expected) {
        near(seen, expected, 0.01);
    }
}

#[test]
fn a_drawing_is_drawn_where_its_line_puts_it_at_its_scripts_scale() {
    let style = SubtitleStyle::default();
    let drawings = |text: &str, (width, height): (f32, f32)| -> Vec<[f32; 4]> {
        let texts = texts(FONT, &[("Default", text)]);
        let marks = marks_in(texts, &style, &place(width, height, false));
        drawings_among(&marks)
            .into_iter()
            .map(|(at, _)| at)
            .collect()
    };
    let rect = r"{\an7\pos(0,0)\p1}m 0 0 l 100 0 100 50 0 50";
    let [drawn] = drawings(rect, (640.0, 360.0))[..] else {
        panic!("one drawing");
    };
    near_all(drawn, [0.0, 0.0, 100.0, 50.0]);
    // On a picture twice the script's, twice as big.
    near_all(drawings(rect, (1280.0, 720.0))[0], [0.0, 0.0, 200.0, 100.0]);
    // A scale halves its units for each step past 1.
    let halved = r"{\an7\pos(0,0)\p2}m 0 0 l 200 0 200 100 0 100";
    near_all(drawings(halved, (640.0, 360.0))[0], [0.0, 0.0, 100.0, 50.0]);
    // Scaled with its letters.
    let scaled = r"{\an7\pos(0,0)\fscx200\fscy200\p1}m 0 0 l 100 0 100 50 0 50";
    near_all(
        drawings(scaled, (640.0, 360.0))[0],
        [0.0, 0.0, 200.0, 100.0],
    );
    // Its points from where its line puts it, wherever they start, and its
    // baseline as far below its row's top as it's tall.
    let away = r"{\an7\pos(10,20)\p1}m 20 10 l 120 10 120 60 20 60";
    near_all(drawings(away, (640.0, 360.0))[0], [30.0, 30.0, 130.0, 80.0]);
    // A drawing of nothing isn't drawn, nor that of a line not shown.
    assert!(drawings(r"{\p1}m 0 0 n 5 5", (640.0, 360.0)).is_empty());
    assert!(drawings(r"{\p1}m 0 0 l 1 1{\p0}x", (0.5, 0.5)).is_empty());
}

#[test]
fn a_drawing_is_as_wide_in_its_row_as_it_is_and_what_follows_moves_on() {
    let style = SubtitleStyle::default();
    let place = place(640.0, 360.0, false);
    let row = |text: &str| {
        let lines = lines_in(texts(FONT, &[("Default", text)]), &style, &place);
        let (line, ..) = &lines[0];
        let glyphs: Vec<f32> = line
            .unwrapped_layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        (f32::from(line.unwrapped_layout.width), glyphs)
    };
    let (plain, letters) = row(r"{\an7\pos(0,0)}HH");
    let drawing = r"{\an7\pos(0,0)}H{\p1}m 0 0 l 100 0 100 10 0 10{\p0}H";
    let (wide, glyphs) = row(drawing);
    near(wide, plain + 100.0, 0.01);
    let [first, space, last] = glyphs[..] else {
        panic!("{glyphs:?}");
    };
    near(first, letters[0], 0.01);
    near(space, letters[1], 0.01);
    near(last, space + 100.0, 0.01);
    // Drawn from where its space starts.
    let marks = marks_in(texts(FONT, &[("Default", drawing)]), &style, &place);
    let drawn = drawings_among(&marks);
    near(drawn[0].0[0], space, 0.01);
    // As wide as its points go across, wherever they start; one after
    // another.
    let (twice, glyphs) =
        row(r"{\an7\pos(0,0)\p1}m 50 0 l 150 0 150 10{\p0}H{\p1}m 0 0 l 30 0 30 10");
    let [space, letter, second] = glyphs[..] else {
        panic!("{glyphs:?}");
    };
    near(space, 0.0, 0.01);
    near(letter, 100.0, 0.01);
    near(twice, second + 30.0, 0.01);
}

#[test]
fn a_row_is_as_tall_as_its_drawings_and_letters_go_above_and_below_its_baseline() {
    // Lines at the bottom left, 40 up from the picture's bottom: how far up
    // from there each drawing's top and bottom are, and each row of letters'
    // top.
    let laid = |style: &SubtitleStyle, text: &str| -> (Vec<[f32; 2]>, Vec<f32>) {
        let text = format!(r"{{\an1}}{text}");
        let place = place(640.0, 360.0, false);
        let marks = marks_in(texts(FONT, &[("Default", &text)]), style, &place);
        let drawings = drawings_among(&marks)
            .into_iter()
            .map(|([_, top, _, bottom], _)| [320.0 - top, 320.0 - bottom])
            .collect();
        let rows = unclipped(marks)
            .into_iter()
            .filter_map(|mark| match mark {
                TextMark::Line { area, .. } => Some(320.0 - f32::from(area.top())),
                _ => None,
            })
            .collect();
        (drawings, rows)
    };
    let style = SubtitleStyle::default();
    let tall = |height: u32| format!(r"{{\p1}}m 0 0 l 10 0 10 {height} 0 {height}{{\p0}}");
    let near_each = |seen: &[f32], expected: &[f32]| {
        assert_eq!(seen.len(), expected.len(), "{seen:?}");
        for (seen, expected) in seen.iter().zip(expected) {
            near(*seen, *expected, 0.01);
        }
    };
    // Drawings alone as tall as they are, lowered or not.
    for lowered in ["", r"{\pbo20}"] {
        let (drawings, _) = laid(&style, &format!("{lowered}{}", tall(80)));
        near_each(drawings.as_flattened(), &[80.0, 0.0]);
    }
    // With letters, from the higher top to the lower bottom: a short one
    // on the baseline, as far up as the letters go below it.
    let (drawings, rows) = laid(&style, &format!("H{}", tall(1)));
    let descent = drawings[0][1];
    assert!(descent > 0.0 && descent < 18.0, "{descent}");
    near_each(drawings.as_flattened(), &[descent + 1.0, descent]);
    near_each(&rows, &[36.0]);
    let (drawings, rows) = laid(&style, &format!("H{}H", tall(200)));
    near_each(drawings.as_flattened(), &[200.0 + descent, descent]);
    near_each(&rows, &[36.0]);
    // Lowered past the letters, the row as far below the baseline.
    let (drawings, rows) = laid(&style, &format!(r"{{\pbo80}}H{}", tall(100)));
    near_each(drawings.as_flattened(), &[100.0, 0.0]);
    near_each(&rows, &[36.0 - descent + 80.0]);
    // Each row its own.
    let (drawings, rows) = laid(&style, &format!(r"{}\NH", tall(100)));
    near_each(drawings.as_flattened(), &[136.0, 36.0]);
    near_each(&rows[1..], &[36.0]);
    // Not sized as the settings size letters.
    let bigger = SubtitleStyle {
        size: 2.0,
        ..SubtitleStyle::default()
    };
    let (_, rows) = laid(&bigger, "H");
    near_each(&rows, &[72.0]);
    let (drawings, _) = laid(&bigger, &tall(80));
    near_each(drawings.as_flattened(), &[80.0, 0.0]);
}

#[test]
fn a_drawing_is_outlined_shadowed_and_cut_out_as_its_letters_are() {
    let rect = r"{\an7\pos(0,0)\bord4\shad3\3c&H0000FF&\4c&H00FF00&\p1}m 0 0 l 100 0 100 50 0 50";
    let style = SubtitleStyle::default();
    let (white, red, green) = (color(0xffff_ffff), color(0xff00_00ff), color(0x00ff_00ff));
    for as_shapes in [false, true] {
        let place = TextPlace {
            as_shapes,
            ..place(640.0, 360.0, false)
        };
        let marks = marks_in(texts(FONT, &[("Default", rect)]), &style, &place);
        let drawings = drawings_among(&marks);
        near_all(all_in(&drawings, white), [0.0, 0.0, 100.0, 50.0]);
        // As copies of it around it, or the one grown.
        let (outline, shadow) = if as_shapes {
            ([0.0, 0.0, 100.0, 50.0], [3.0, 3.0, 103.0, 53.0])
        } else {
            ([-4.0, -4.0, 104.0, 54.0], [-1.0, -1.0, 107.0, 57.0])
        };
        near_all(all_in(&drawings, red), outline);
        near_all(all_in(&drawings, green), shadow);
        let count = |color| drawings.iter().filter(|(_, of)| *of == color).count();
        if as_shapes {
            // Its fill alone: an opaque one cuts nothing out.
            assert_eq!([white, red, green].map(count), [1, 1, 1]);
        } else {
            assert_eq!(count(white), 1);
            assert!(count(red) > 1 && count(green) > 1);
        }
        if as_shapes {
            let grown: Vec<[f32; 2]> = marks
                .iter()
                .filter_map(|mark| match mark {
                    TextMark::Shape { grown, .. } => Some(*grown),
                    _ => None,
                })
                .collect();
            assert_eq!(grown, [[4.0; 2]; 2]);
        }
    }
    // A see-through one cuts its outline out under it, made opaque.
    let faint = rect.replace(r"\p1", r"\1a&H80&\p1");
    let place = TextPlace {
        as_shapes: true,
        ..place(640.0, 360.0, false)
    };
    let marks = marks_in(texts(FONT, &[("Default", faint.as_str())]), &style, &place);
    let cuts: Vec<_> = marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Shape { cut, .. } if !cut.is_empty() => Some(drawings_among(cut)),
            _ => None,
        })
        .collect();
    assert_eq!(cuts.len(), 1);
    near_all(all_in(&cuts[0], white), [0.0, 0.0, 100.0, 50.0]);
    // In a screenshot, its shadow where the fill doesn't cover it.
    let shadowed = r"{\an7\pos(100,100)\shad3\4c&H00FF00&\p1}m 0 0 l 100 0 100 50 0 50";
    let canvas = drawn(texts(FONT, &[("Default", shadowed)]), &style);
    let green = |[r, g, b]: [u16; 3]| r < 11000 && g > 54000 && b < 11000;
    assert_eq!(ink(&canvas), Some([100.0, 100.0, 199.0, 149.0]));
    assert_eq!(extent(&canvas, green), Some([103.0, 103.0, 202.0, 152.0]));
}

#[test]
fn a_drawing_is_boxed_as_wide_and_tall_as_it_is() {
    let boxes = |text: &str| {
        let black = color(0x0000_00ff);
        let (backgrounds, _) = backgrounds(texts(FONT, &[("Box", text)]));
        backgrounds
            .into_iter()
            .filter(|(_, color)| *color == black)
            .map(|(bounds, _)| {
                [
                    f32::from(bounds.left()),
                    f32::from(bounds.top()),
                    f32::from(bounds.right()),
                    f32::from(bounds.bottom()),
                ]
            })
            .collect::<Vec<_>>()
    };
    let rect = r"{\an7\pos(0,0)\p1}m 0 0 l 100 0 100 50 0 50";
    let [drawn] = boxes(rect)[..] else {
        panic!("{:?}", boxes(rect));
    };
    near_all(drawn, [-6.0, -6.0, 106.0, 56.0]);
    // Beside letters, each as tall as it is.
    let tall = r"{\an7\pos(0,0)\p1}m 0 0 l 10 0 10 100 0 100{\p0}H";
    let [drawn, letter] = boxes(tall)[..] else {
        panic!("{:?}", boxes(tall));
    };
    near_all(drawn, [-6.0, -6.0, 16.0, 106.0]);
    let [alone] = boxes(r"{\an7\pos(0,0)}H")[..] else {
        panic!("a box");
    };
    let [left, top, right, bottom] = letter;
    near(left, 10.0 - 6.0, 0.01);
    near_all([right - left, bottom - top], [alone[2] + 6.0, 36.0 + 12.0]);
    // Below the baseline, where the drawing's bottom is, as far as the
    // letter goes below it.
    assert!(bottom > 106.0 && bottom < 106.0 + 18.0, "{letter:?}");
}

#[test]
fn a_drawing_is_sung_as_its_syllable_is() {
    let line = [(
        "Default",
        r"{\an7\pos(100,100)\2c&H0000FF&\kf100\p1}m 0 0 l 200 0 200 100 0 100",
    )];
    let before = sung_at(&line, 0.0);
    assert_eq!(ink(&before), None, "not yet");
    let whole = extent(&before, red).unwrap();
    near_all(whole, [100.0, 100.0, 299.0, 199.0]);
    // Three eighths in, three eighths across, top to bottom.
    let part = sung_at(&line, 0.375);
    let [left, top, right, bottom] = ink(&part).unwrap();
    near_all([left, top, bottom], [100.0, 100.0, 199.0]);
    near(right, 100.0 + 200.0 * 0.375, 1.0);
    assert_eq!(extent(&sung_at(&line, 1.0), red), None, "all sung");
    // `\k`: what of its syllable a later row starts, sung as it ends.
    let rows = [(
        "Default",
        r"{\an7\pos(100,100)\2c&H0000FF&\k100}H\N{\p1}m 0 0 l 200 0 200 100 0 100",
    )];
    let switched = sung_at(&rows, 0.5);
    let [_, _, _, letters] = ink(&switched).unwrap();
    let [_, top, _, _] = extent(&switched, red).unwrap();
    assert!(letters < top, "{letters} {top}");
    assert_eq!(extent(&sung_at(&rows, 1.0), red), None);
}

#[test]
fn a_vector_clip_clips_a_lines_drawings_with_it() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| ink(&drawn(texts(FONT, &[("Default", text)]), &style));
    let rect = r"{\an7\pos(100,100)\p1}m 0 0 l 200 0 200 100 0 100";
    assert_eq!(draw(rect), Some([100.0, 100.0, 299.0, 199.0]));
    let clipped =
        r"{\an7\pos(100,100)\clip(m 0 0 l 150 0 150 360 0 360)\p1}m 0 0 l 200 0 200 100 0 100";
    assert_eq!(draw(clipped), Some([100.0, 100.0, 149.0, 199.0]));
    let inverse =
        r"{\an7\pos(100,100)\iclip(m 0 0 l 150 0 150 360 0 360)\p1}m 0 0 l 200 0 200 100 0 100";
    assert_eq!(draw(inverse), Some([150.0, 100.0, 299.0, 199.0]));
    // On screen, a shape within the clip's.
    let marks = marks_in(
        texts(FONT, &[("Default", clipped)]),
        &style,
        &place(640.0, 360.0, false),
    );
    let [TextMark::Shaped { marks, .. }] = &marks[..] else {
        panic!("one line, clipped");
    };
    assert!(
        marks
            .iter()
            .any(|mark| matches!(mark, TextMark::Shaped { .. }))
    );
}

/// Each mark drawn through a projection among `marks`, wherever it is
/// among them, in order, and its marks.
fn transformed(marks: &[TextMark]) -> Vec<(Projection, &[TextMark])> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            TextMark::Transformed { projection, marks } => {
                let mut within = vec![(*projection, marks.as_slice())];
                within.extend(transformed(marks));
                within
            }
            TextMark::Clipped { marks, .. }
            | TextMark::Shaped { marks, .. }
            | TextMark::Blurred { marks, .. } => transformed(marks),
            TextMark::Shape { marks, cut, .. } => {
                let mut within = transformed(marks);
                within.extend(transformed(cut));
                within
            }
            TextMark::Background { .. } | TextMark::Line { .. } => Vec::new(),
        })
        .collect()
}

/// The edges of every drawing or clip among `marks`, wherever it is.
fn shaped_edges(marks: &[TextMark]) -> Vec<Edge> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            TextMark::Shaped { edges, marks, .. } => {
                let mut all = edges.to_vec();
                all.extend(shaped_edges(marks));
                all
            }
            TextMark::Transformed { marks, .. }
            | TextMark::Clipped { marks, .. }
            | TextMark::Blurred { marks, .. } => shaped_edges(marks),
            TextMark::Shape { marks, cut, .. } => {
                let mut all = shaped_edges(marks);
                all.extend(shaped_edges(cut));
                all
            }
            TextMark::Background { .. } | TextMark::Line { .. } => Vec::new(),
        })
        .collect()
}

/// The marks of the `lines` (each a style's name and text) on a picture
/// 640 × 360, drawn into pixels if `as_shapes`.
fn marks_of(lines: &[(&str, &str)], as_shapes: bool) -> Vec<TextMark> {
    let place = TextPlace {
        as_shapes,
        ..place(640.0, 360.0, false)
    };
    marks_in(texts(FONT, lines), &SubtitleStyle::default(), &place)
}

#[test]
fn a_turned_line_is_drawn_through_libass_s_projection_about_its_org() {
    let marks = marks_of(
        &[("Default", r"{\an7\pos(100,100)\org(100,100)\frz90}HH")],
        false,
    );
    let turned = transformed(&marks);
    let [(projection, within)] = turned[..] else {
        panic!("{}", turned.len());
    };
    // A quarter turn the other way to a clock's, about its `\org`.
    near_all(projection.apply([100.0, 100.0]), [100.0, 100.0]);
    near_all(projection.apply([150.0, 100.0]), [100.0, 50.0]);
    near_all(projection.apply([100.0, 120.0]), [120.0, 100.0]);
    assert_eq!(projection.stretch, 1.0);
    // Seen from far enough away that it's flat, nothing behind the eye
    // shown.
    let [_, _, w] = projection.matrix;
    near_all(w, [0.0, 0.0, 1.0]);
    assert!(projection.floor > 0.0 && projection.floor < 1.0);
    // Its letters drawn through it alone.
    assert!(matches!(within, [TextMark::Line { .. }]));
    assert_eq!(
        marks
            .iter()
            .filter(|mark| matches!(mark, TextMark::Line { .. }))
            .count(),
        0
    );
    // Without an `\org`, about its alignment's point.
    let marks = marks_of(&[("Default", r"{\an5\pos(320,180)\frz180}HH")], false);
    let (projection, _) = transformed(&marks)[0];
    near_all(projection.apply([330.0, 180.0]), [310.0, 180.0]);
    near_all(projection.apply([320.0, 190.0]), [320.0, 170.0]);
    for (an, pivot) in [(1, [100.0, 100.0]), (9, [100.0, 100.0])] {
        let text = format!(r"{{\an{an}\pos(100,100)\frz180}}HH");
        let marks = marks_of(&[("Default", &text)], false);
        let (projection, _) = transformed(&marks)[0];
        near_all(projection.apply(pivot), pivot);
    }
}

#[test]
fn a_turned_line_is_turned_toward_and_away_from_the_eye_and_slanted() {
    let projection = |text: &str| {
        let marks = marks_of(&[("Default", text)], false);
        transformed(&marks)[0].0
    };
    // Turned about y, what's right of its `\org` goes away and shrinks
    // toward it, what's left comes nearer and grows.
    let away = projection(r"{\an7\pos(100,100)\org(320,100)\fry60}HH");
    near_all(away.apply([320.0, 100.0]), [320.0, 100.0]);
    let [right, _] = away.apply([420.0, 100.0]);
    let [left, _] = away.apply([220.0, 100.0]);
    assert!(
        right - 320.0 < 50.0 && 320.0 - left > 50.0,
        "{left} {right}"
    );
    assert!(right - 320.0 < 320.0 - left);
    // As libass sees them, from 312.5 pixels a unit of the script away:
    // as far as cos 60° of their distance across, over how much nearer
    // or further they are.
    let eye = 312.5;
    let near_by = 1.0 - 100.0 * 60_f32.to_radians().sin() / eye;
    let far = 1.0 + 100.0 * 60_f32.to_radians().sin() / eye;
    near(right, 320.0 + 50.0 / far, 0.01);
    near(left, 320.0 - 50.0 / near_by, 0.01);
    // About x, what's below comes nearer, as far down as cos 60° over how
    // much nearer.
    let tipped = projection(r"{\an7\pos(100,100)\org(320,100)\frx60}HH");
    let [_, below] = tipped.apply([320.0, 200.0]);
    near(below, 100.0 + 50.0 / near_by, 0.01);
    // Slanted across from its row's top, and down from its run's left,
    // as much as it says.
    let slanted = projection(r"{\an7\pos(100,100)\fax1\fay0.5}HH");
    near_all(slanted.apply([100.0, 100.0]), [100.0, 100.0]);
    near_all(slanted.apply([100.0, 120.0]), [120.0, 120.0]);
    near_all(slanted.apply([110.0, 100.0]), [110.0, 105.0]);
    // As its letters are stretched: across more, down less.
    let stretched = projection(r"{\an7\pos(100,100)\fax1\fay0.5\fscx200}HH");
    near_all(stretched.apply([100.0, 120.0]), [140.0, 120.0]);
    near_all(stretched.apply([110.0, 100.0]), [110.0, 102.5]);
    // Nothing in front of a sixteenth as far as its run's middle is shown.
    let marks = marks_of(
        &[("Default", r"{\an7\pos(100,100)\org(320,100)\fry60}HH")],
        false,
    );
    let [(away, [TextMark::Line { area, .. }])] = transformed(&marks)[..] else {
        panic!("one run");
    };
    let middle = f32::from(area.left()) + f32::from(area.size.width) / 2.0;
    let [g, h, i] = away.matrix[2];
    assert_eq!(h, 0.0);
    near(away.floor, (g * middle + i) / 16.0, 1e-6);
    // Seen from as much further away as the picture's bigger.
    let marks = marks_in(
        texts(
            FONT,
            &[("Default", r"{\an7\pos(100,100)\org(320,100)\fry60}HH")],
        ),
        &SubtitleStyle::default(),
        &place(1280.0, 720.0, false),
    );
    let bigger = transformed(&marks)[0].0;
    let [x, y] = away.apply([420.0, 150.0]);
    near_all(bigger.apply([840.0, 300.0]), [x * 2.0, y * 2.0]);
    // Nothing of a run whose middle is behind the eye is drawn.
    let behind = marks_of(
        &[("Default", r"{\an7\pos(100,100)\org(20000,100)\fry90}HH")],
        false,
    );
    assert!(transformed(&behind).is_empty());
    assert!(unclipped(behind).is_empty());
}

#[test]
fn a_turned_lines_shadow_is_its_shadow_off_where_it_shows() {
    let marks = marks_of(
        &[("Default", r"{\an7\pos(100,100)\org(100,100)\frz90\shad4}HH")],
        false,
    );
    let turned = transformed(&marks);
    let (shadow, text) = (turned[0].0, turned[turned.len() - 1].0);
    // Turned about its `\org` less its shadow, as libass turns it.
    near_all(text.apply([96.0, 96.0]), [96.0, 96.0]);
    for at in [[96.0, 96.0], [150.0, 120.0], [0.0, 0.0]] {
        let [x, y] = text.apply(at);
        near_all(shadow.apply(at), [x + 4.0, y + 4.0]);
    }
    // Its copy where its letters are, as its projection's moved.
    let areas: Vec<Bounds<Pixels>> = turned
        .iter()
        .flat_map(|(_, marks)| marks.iter())
        .filter_map(|mark| match mark {
            TextMark::Line { area, .. } => Some(*area),
            _ => None,
        })
        .collect();
    assert_eq!(areas.len(), 2);
    assert_eq!(areas[0], areas[1]);
    // A drawing's too.
    let square = r"{\an7\pos(100,100)\org(100,100)\frz90\shad4\p1}m 0 0 l 9 0 9 9 0 9";
    let marks = marks_of(&[("Default", square)], false);
    // Not the space in its row that it's as wide as.
    let mut drawn = transformed(&marks);
    drawn.retain(|(_, within)| !matches!(within[0], TextMark::Line { .. }));
    let [(shadow, _), (drawing, _)] = drawn[..] else {
        panic!("a drawing and its shadow, not {}", drawn.len());
    };
    let [x, y] = drawing.apply([96.0, 96.0]);
    near_all(shadow.apply([96.0, 96.0]), [x + 4.0, y + 4.0]);
    // The shadow is that run's, not the line's first's.
    let second = r"{\an7\pos(100,100)\org(100,100)\shad9}A{\frz90\shad4}HH";
    let marks = marks_of(&[("Default", second)], false);
    near_all(transformed(&marks)[0].0.apply([96.0, 96.0]), [100.0, 100.0]);
    // As shapes, one shape of it, cut out under its see-through fill.
    let marks = marks_of(
        &[(
            "Default",
            r"{\an7\pos(100,100)\org(100,100)\frz90\shad4\bord2\1a&H80&}HH",
        )],
        true,
    );
    let shapes: Vec<&TextMark> = marks
        .iter()
        .filter(|mark| matches!(mark, TextMark::Shape { .. }))
        .collect();
    let [
        TextMark::Shape { marks: shadow, .. },
        TextMark::Shape {
            marks: outline,
            cut,
            ..
        },
    ] = shapes[..]
    else {
        panic!("{}", shapes.len());
    };
    let (shadow, outline, cut) = (
        transformed(shadow)[0].0,
        transformed(outline)[0].0,
        transformed(cut)[0].0,
    );
    assert_eq!(outline, cut);
    let [x, y] = outline.apply([96.0, 96.0]);
    near_all(shadow.apply([96.0, 96.0]), [x + 4.0, y + 4.0]);
}

#[test]
fn stretched_letters_are_wider_and_drawn_wider_about_their_origins() {
    let rows = |text: &str| {
        lines_in(
            texts(FONT, &[("Default", text)]),
            &SubtitleStyle::default(),
            &place(640.0, 360.0, false),
        )
    };
    let plain = rows(r"{\an7\pos(100,100)}HHi");
    let wide = rows(r"{\an7\pos(100,100)\fscx200}HHi");
    let x = |lines: &[(Rc<WrappedLine>, Bounds<Pixels>, TextAlign)]| -> Vec<f32> {
        let layout = &lines[0].0.unwrapped_layout;
        let mut at: Vec<f32> = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        at.push(f32::from(layout.width));
        at
    };
    let (plain, wide) = (x(&plain), x(&wide));
    assert_eq!(plain.len(), wide.len());
    for (plain, wide) in plain.iter().zip(&wide) {
        near(*wide, plain * 2.0, 0.01);
    }
    // Drawn twice as wide, where they are.
    let marks = marks_of(&[("Default", r"{\an7\pos(100,100)\fscx200}HHi")], false);
    let [(projection, _)] = transformed(&marks)[..] else {
        panic!("one run");
    };
    assert_eq!(projection.matrix, Projection::IDENTITY.matrix);
    assert_eq!(projection.stretch, 2.0);
    // On a row of their own after others too.
    let second = |text: &str| x(&rows(text)[1..]);
    let plain = second(r"{\an7\pos(100,100)}a\NHHi");
    let wide = second(r"{\an7\pos(100,100)}a\N{\fscx200}HHi");
    assert_eq!(plain.len(), wide.len());
    for (plain, wide) in plain.iter().zip(&wide) {
        near(*wide, plain * 2.0, 0.01);
    }
    // And drawings, as wide as their points go twice.
    let across = |text: &str| {
        let marks = marks_of(&[("Default", text)], false);
        let ends: Vec<f32> = shaped_edges(&marks)
            .iter()
            .flatten()
            .map(|[x, _]| *x)
            .collect();
        let (least, most) = ends
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, m), x| (l.min(*x), m.max(*x)));
        most - least
    };
    let rect = r"\p1}m 0 0 l 100 0 100 50 0 50";
    let plain = across(&format!(r"{{\an7\pos(100,100){rect}"));
    near(plain, 100.0, 0.01);
    near(
        across(&format!(r"{{\an7\pos(100,100)\fscx200{rect}")),
        200.0,
        0.01,
    );
    // Only those stretched: what follows moved on as much as they're wider.
    let half = rows(r"{\an7\pos(100,100)}H{\fscx50}H{\fscx100}H");
    let plain = x(&rows(r"{\an7\pos(100,100)}H{\fscx100}H{\fscx100}H"));
    let advance = plain[1] - plain[0];
    let half: Vec<f32> = half
        .iter()
        .map(|(line, area, _)| {
            let layout = &line.unwrapped_layout;
            f32::from(area.left()) + f32::from(layout.runs[0].glyphs[0].position.x)
        })
        .collect();
    near_all(
        half[..].try_into().unwrap(),
        [100.0, 100.0 + advance, 100.0 + advance * 1.5],
    );
}

#[test]
fn letters_of_no_scale_take_up_as_much_as_their_other_scale_says() {
    // How far a letter goes from where a line along the left starts, after
    // `AB` with `tags`.
    let after = |tags: &str| {
        let text = format!(r"{{\an1{tags}}}AB{{\fscx100\fscy100\fsp0}}HH");
        let picture = drawn(
            texts(FONT, &[("Default", &text)]),
            &SubtitleStyle::default(),
        );
        ink(&picture).unwrap()[0]
    };
    let alone = {
        let line = [("Default", r"{\an1}HH")];
        ink(&drawn(texts(FONT, &line), &SubtitleStyle::default())).unwrap()[0]
    };
    let across = across_of("AB");
    near(after(r"\fscx0"), alone, 1.0);
    near(after(r"\fscx0\fscy0"), alone, 1.0);
    near(after(r"\fscx0\fsp10"), alone, 1.0);
    near(after(r"\fscy0"), alone + across, 1.0);
    near(after(r"\fscy0\fscx200"), alone + 2.0 * across, 1.0);
}

#[test]
fn a_turned_lines_runs_are_drawn_each_through_its_own_projection() {
    let marks = marks_of(
        &[("Default", r"{\an7\pos(100,100)}a{\frz30}b{\frz60}c")],
        false,
    );
    // The first as it is, the others each turned, each its own glyphs
    // where they'd be.
    let flat: Vec<&TextMark> = marks
        .iter()
        .filter(|mark| matches!(mark, TextMark::Line { .. }))
        .collect();
    let turned = transformed(&marks);
    assert_eq!((flat.len(), turned.len()), (1, 2));
    assert_ne!(turned[0].0, turned[1].0);
    let whole = lines_in(
        texts(FONT, &[("Default", r"{\an7\pos(100,100)}abc")]),
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    let starts: Vec<f32> = whole[0]
        .0
        .unwrapped_layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| 100.0 + f32::from(glyph.position.x))
        .collect();
    let lines = flat
        .into_iter()
        .chain(turned.iter().flat_map(|(_, marks)| marks.iter()));
    for (mark, start) in lines.zip(starts) {
        let TextMark::Line { line, area, .. } = mark else {
            panic!("a row");
        };
        let glyphs: Vec<&ShapedGlyph> = line
            .unwrapped_layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .collect();
        let [glyph] = glyphs[..] else {
            panic!("{} glyphs", glyphs.len());
        };
        near(
            f32::from(area.left()) + f32::from(glyph.position.x),
            start,
            0.01,
        );
    }
    // Its second run turned about the line's alignment point, slanted
    // down from its own left.
    let (projection, _) = transformed(&marks)[0];
    assert!(projection.matrix[1][0] != 0.0);
    let marks = marks_of(&[("Default", r"{\an7\pos(100,100)}a{\fay0.5}b")], false);
    let [(slanted, [TextMark::Line { line, area, .. }])] = transformed(&marks)[..] else {
        panic!("one run slanted");
    };
    let left =
        f32::from(area.left()) + f32::from(line.unwrapped_layout.runs[0].glyphs[0].position.x);
    assert!(left > 105.0, "{left}");
    near_all(slanted.apply([left, 100.0]), [left, 100.0]);
    near_all(slanted.apply([left + 10.0, 100.0]), [left + 10.0, 105.0]);
}

#[test]
fn a_turned_lines_rows_are_each_turned_where_they_are() {
    let words = "HHHH ".repeat(12);
    let text = format!(r"{{\an7\pos(20,100)\frz1}}{words}");
    let marks = marks_of(&[("Default", &text)], false);
    let mut tops: Vec<(f32, f32)> = transformed(&marks)
        .iter()
        .flat_map(|(_, marks)| marks.iter())
        .filter_map(|mark| match mark {
            TextMark::Line {
                area, line_height, ..
            } => Some((f32::from(area.top()), f32::from(*line_height))),
            _ => None,
        })
        .collect();
    tops.sort_by(|a, b| a.0.total_cmp(&b.0));
    tops.dedup();
    let [(first, tall), (second, _), ..] = tops[..] else {
        panic!("{tops:?}");
    };
    near(first, 100.0, 0.01);
    near(second, first + tall, 0.01);
}

#[test]
fn what_a_turned_run_draws_with_its_letters_is_turned_with_them() {
    let within = |lines: &[(&str, &str)]| -> Vec<&'static str> {
        let marks = marks_of(lines, false);
        let mut kinds: Vec<&str> = transformed(&marks)
            .iter()
            .flat_map(|(_, marks)| marks.iter())
            .map(|mark| match mark {
                TextMark::Background { .. } => "box",
                TextMark::Line { .. } => "row",
                TextMark::Clipped { .. } => "clipped",
                TextMark::Shaped { .. } => "drawing",
                TextMark::Shape { .. }
                | TextMark::Transformed { .. }
                | TextMark::Blurred { .. } => "other",
            })
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    };
    // Its rules and drawings.
    assert_eq!(
        within(&[(
            "Default",
            r"{\an7\pos(100,100)\frz30\u1}H{\p1}m 0 0 l 10 0 10 10 0 10"
        )]),
        ["box", "drawing", "row"]
    );
    // Its boxes, and their shadows each its own shadow off.
    let boxed = marks_of(
        &[("Box", r"{\an7\pos(100,100)\org(100,100)\frz90\shad3}HH")],
        false,
    );
    let turned = transformed(&boxed);
    let [(shadow, [TextMark::Background { .. }]), .., (front, _)] = turned[..] else {
        panic!("{}", turned.len());
    };
    let [x, y] = front.apply([150.0, 120.0]);
    near_all(shadow.apply([150.0, 150.0 - 30.0]), [x + 3.0, y + 3.0]);
    // Its karaoke sweeps.
    let mut content = CueContent {
        texts: texts(
            FONT,
            &[("Default", r"{\an7\pos(100,100)\frz30\2c&H0000FF&\kf100}HH")],
        ),
        bitmaps: Vec::new(),
    };
    content.sing(0.5);
    let marks = marks_in(
        content.texts,
        &SubtitleStyle::default(),
        &place(640.0, 360.0, false),
    );
    // What's still to sing outside of what's sung, which is inside it.
    let outside: Vec<Option<bool>> = transformed(&marks)
        .iter()
        .map(|(_, marks)| match marks {
            [TextMark::Clipped { inverse, .. }] => Some(*inverse),
            _ => None,
        })
        .collect();
    assert_eq!(outside, [Some(true), Some(false)]);
}

#[test]
fn lines_not_turned_are_drawn_as_they_are() {
    for text in [
        r"HH",
        r"{\frz0\fax0\fay0\fscx100\fscy100}HH",
        r"{\frz10\frz0}HH",
    ] {
        let marks = marks_of(&[("Default", text)], false);
        assert!(transformed(&marks).is_empty(), "{text}");
    }
}

#[test]
fn turned_lines_are_drawn_into_pixels_where_they_show() {
    let style = SubtitleStyle::default();
    let draw = |text: &str| ink(&drawn(texts(FONT, &[("Default", text)]), &style));
    let rect = r"\p1}m 0 0 l 200 0 200 100 0 100";
    // A quarter turn the other way to a clock's, about its `\org`.
    assert_eq!(
        draw(&format!(r"{{\an7\pos(100,100)\org(100,100)\frz90{rect}")),
        Some([100.0, 0.0, 199.0, 99.0])
    );
    // From off the picture, onto it.
    assert_eq!(
        draw(r"{\an7\pos(-150,100)\org(0,100)\frz90\p1}m 0 0 l 100 0 100 50 0 50"),
        Some([0.0, 150.0, 49.0, 249.0])
    );
    // Slanted.
    let [left, top, right, bottom] = draw(&format!(r"{{\an7\pos(100,100)\fax0.5{rect}")).unwrap();
    assert_eq!([left, top, bottom], [100.0, 100.0, 199.0]);
    near(right, 299.0 + 50.0, 1.0);
    // Stretched letters twice as wide about their origins, their bearings
    // too.
    let [left, _, right, _] = draw(r"{\an7\pos(100,100)}HHHH").unwrap();
    let [wide_left, _, wide_right, _] = draw(r"{\an7\pos(100,100)\fscx200}HHHH").unwrap();
    near(wide_left - 100.0, (left - 100.0) * 2.0, 1.5);
    near(wide_right - 100.0, (right - 100.0) * 2.0, 1.5);
    // Behind the eye, not at all.
    assert_eq!(
        draw(&format!(r"{{\an7\pos(100,100)\org(20000,100)\fry90{rect}")),
        None
    );
}

/// What each mark among `marks` that draws is, wherever it is, and the
/// blur it's within, if any.
fn blurred_kinds(marks: &[TextMark], within: Option<Blur>) -> Vec<(&'static str, Option<Blur>)> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            TextMark::Background { .. } => vec![("box", within)],
            TextMark::Line { .. } => vec![("row", within)],
            TextMark::Clipped { marks, .. }
            | TextMark::Shaped { marks, .. }
            | TextMark::Shape { marks, .. }
            | TextMark::Transformed { marks, .. } => blurred_kinds(marks, within),
            TextMark::Blurred { blur, marks } => blurred_kinds(marks, Some(*blur)),
        })
        .collect()
}

#[test]
fn a_blurred_run_blurs_its_outline_and_shadow_and_its_fill_without_an_outline() {
    let kinds = |text: &str| blurred_kinds(&marks_of(&[("Default", text)], false), None);
    // A Gaussian as far as libass's: 2 / √(ln 256) of `\blur` in the
    // video's pixels, as the script has no LayoutRes.
    let blur = |sigma: f32, passes: u8| {
        Some(Blur {
            sigma: [sigma * 0.849_321_8; 2],
            passes,
        })
    };
    assert_eq!(kinds("HH"), [("row", None)]);
    assert_eq!(kinds(r"{\blur2}HH"), [("row", blur(2.0, 0))]);
    assert_eq!(kinds(r"{\be2}HH"), [("row", blur(0.0, 2))]);
    // Not at all where libass skips it.
    assert_eq!(kinds(r"{\blur0.01}HH"), [("row", None)]);
    // Each run its own.
    assert_eq!(
        kinds(r"{\blur2}a{\blur0}b{\blur1\be3}c"),
        [("row", blur(2.0, 0)), ("row", None), ("row", blur(1.0, 3))]
    );
    // Its outline and shadow, not its fill over them, nor where it isn't
    // blurred.
    let outlined = kinds(r"{\bord2\shad3\blur2}H{\blur0}H");
    let (unblurred, around): (Vec<_>, Vec<_>) = outlined
        .iter()
        .copied()
        .partition(|(_, blur)| blur.is_none());
    assert!(around.iter().all(|kind| *kind == ("row", blur(2.0, 0))));
    assert!(around.len() > 16, "{}", around.len());
    // The other's shadow, outline and fill, and this one's fill.
    assert_eq!(unblurred.len(), around.len() + 2, "{outlined:?}");
    assert_eq!(outlined.last(), Some(&("row", None)));
    // Boxed, all of it.
    let boxed = blurred_kinds(&marks_of(&[("Box", r"{\blur1}HH")], false), None);
    assert_eq!(boxed, [("box", blur(1.0, 0)), ("row", blur(1.0, 0))]);
    // In pixels, its outline as one shape, blurred.
    let marks = marks_of(&[("Default", r"{\bord2\blur2}HH")], true);
    assert!(
        matches!(&marks[..], [TextMark::Blurred { marks, .. }, TextMark::Line { .. }]
            if matches!(&marks[..], [TextMark::Shape { .. }])),
        "{:?}",
        blurred_kinds(&marks, None)
    );
    // As far in its script's LayoutRes, here half the video's pixels.
    let script = script_with(FONT, "LayoutResX: 320\nLayoutResY: 180");
    let line = Dialogue::parse(r"0,0,Default,,0,0,0,,{\blur2}HH");
    let text = script::parse(line.text, Some((&script, &line))).unwrap();
    let place = place(640.0, 360.0, false);
    let marks = marks_in(vec![text], &SubtitleStyle::default(), &place);
    assert_eq!(blurred_kinds(&marks, None), [("row", blur(4.0, 0))]);
}

#[test]
fn a_blurred_sweep_is_blurred_within_where_it_is_sung() {
    let blur = Blur {
        sigma: [1.0; 2],
        passes: 0,
    };
    let row = || TextMark::Background {
        bounds: Bounds::default(),
        radius: px(0.),
        color: Hsla::white(),
    };
    let clipped = |marks| TextMark::Clipped {
        bounds: Bounds::default(),
        inverse: false,
        marks,
    };
    let marks = blurred_within_clips(blur, vec![row(), row(), clipped(vec![row()]), row()]);
    let kinds: Vec<&str> = marks
        .iter()
        .map(|mark| match mark {
            TextMark::Blurred { marks, .. } if marks.len() == 2 => "two blurred",
            TextMark::Blurred { .. } => "blurred",
            TextMark::Clipped { marks, .. }
                if matches!(&marks[..], [TextMark::Blurred { marks, .. }] if marks.len() == 1) =>
            {
                "clipped, blurred"
            }
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["two blurred", "clipped, blurred", "blurred"]);
}

#[test]
fn a_drawing_ending_a_stretched_row_is_laid_out_no_narrower_than_nothing() {
    // A picture a pixel wide, where the drawing's space starts a rounding
    // error past where its row ends, as Hegel found it.
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(1.0), px(192.0)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let style = SubtitleStyle {
        size: 0.5,
        ..SubtitleStyle::default()
    };
    let mut narrower = Vec::new();
    for size in 1..=40 {
        let script = Script::parse(&format!(
            "[Script Info]\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, Outline, Shadow\n\
             Style: Default,{FONT},{size},0,0\n"
        ));
        for scale in [1, 3, 10] {
            let line = format!(r"0,0,Default,,0,0,0,,A{{\org(0,0)\fscy{scale}\p1}}m 0 0");
            let line = Dialogue::parse(&line);
            let text = script::parse(line.text, Some((&script, &line))).unwrap();
            for (_, area, _) in lines_in(vec![text], &style, &place) {
                if area.size.width < px(0.0) {
                    narrower.push((size, scale, area));
                }
            }
        }
    }
    assert!(narrower.is_empty(), "{narrower:?}");
}

#[test]
fn a_family_of_cff_outlines_brought_alone_and_with_more_of_it_is_found_each_way() {
    if !macs_fonts_here() {
        return;
    }
    let regular = std::fs::read(format!("{SUPPLEMENTAL}/STIXGeneral.otf")).unwrap();
    let bold = std::fs::read(format!("{SUPPLEMENTAL}/STIXGeneralBol.otf")).unwrap();
    // The same face, named for each set of the family it's in.
    let with = |fonts: &[Vec<u8>]| {
        let (fonts, files) = Fonts::new(fonts, None);
        script_in("STIXGeneral")
            .with_fonts(fonts)
            .with_font_files(files)
    };
    let (alone, both) = (with(slice::from_ref(&regular)), with(&[regular, bold]));
    let text = "Subtitles here";
    let found = widths(&[
        (&alone, text),
        (&both, text),
        (&both, r"{\b1}Subtitles here"),
        (&script_in(FONT), text),
    ]);
    near(found[0], found[1], 0.01);
    assert!(found[2] > found[1] + 5.0, "{found:?}");
    assert!((found[0] - found[3]).abs() > 5.0, "{found:?}");
}
