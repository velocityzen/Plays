use std::sync::Arc;

use gpui::{SharedString, TestAppContext};

use crate::webvtt::{Anchor, CueBox, Header};

use super::*;
use crate::cue::Span;
use crate::placing::MIN_BOTTOM;
use crate::render::testing::{Canvas, GREY, canvas, extent, installed};
use crate::render::theme::LAYOUT_HEIGHT;
use crate::render::{CueLayout, raster};
#[cfg(target_os = "macos")]
use crate::style::SubtitleWeight;

/// A font every Mac has, and one in its place elsewhere.
const FONT: &str = "Helvetica";

/// Text subtitles laid out and drawn as a screenshot draws them, with
/// the system's own text system, over a grey picture `width` × `height`.
fn subtitled(width: usize, height: usize, text: &str, style: &SubtitleStyle) -> Canvas {
    subtitled_in(FONT, (width, height), text, style)
}

/// Those in the font `family`.
fn subtitled_in(family: &str, size: (usize, usize), text: &str, style: &SubtitleStyle) -> Canvas {
    subtitled_over(None, family, size, text, style)
}

/// Those with the player controls from `controls_top` down.
fn subtitled_over(
    controls_top: Option<f32>,
    family: &str,
    (width, height): (usize, usize),
    text: &str,
    style: &SubtitleStyle,
) -> Canvas {
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let font = SharedString::from(family.to_owned());
    let cue = Arc::new(CueContent {
        texts: vec![Text {
            text: text.into(),
            spans: vec![Span {
                len: text.len(),
                ..Span::default()
            }],
            placement: Placement::Bottom,
            align: Align::Center,
            cue_box: None,
            text_box: None,
            styled: None,
            timed: None,
            size: 1.0,
            fonts: Vec::new(),
        }],
        bitmaps: Vec::new(),
    });
    let paints = cx.add_empty_window().update(|window, _| {
        raster::text_overlay(
            CueLayout {
                cues: &[cue],
                style,
                font: &font,
                framing: None,
                places: &mut Places::default(),
                controls_top: controls_top.map(px),
                text_system: window.text_system(),
            },
            (width as f32, height as f32),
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
fn text_over_a_picture_alone_stays_above_the_controls() {
    let bottom = |controls_top| {
        let shot = subtitled_over(controls_top, FONT, (640, 360), "HHHH", &plain());
        ink(&shot).expect("drawn")[3]
    };
    let free = bottom(None);
    // In the pixels of the layout, whatever the size of the picture.
    let half = LAYOUT_HEIGHT / 2.0;
    let lifted = bottom(Some(half));
    assert!(lifted < 180.0 && lifted > 150.0, "{lifted}");
    // Controls under the text leave it where it is.
    assert_eq!(bottom(Some(LAYOUT_HEIGHT)), free);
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

/// How much of each column the white text covers, in each letter: runs of
/// columns it covers, apart.
#[cfg(target_os = "macos")]
fn letters(canvas: &Canvas) -> Vec<Vec<f32>> {
    let covered = |x: usize| -> f32 {
        (0..canvas.height)
            .map(|y| {
                let [red, ..] = canvas.pixels[y * canvas.width + x];
                (f32::from(red) - f32::from(GREY)).max(0.0) / f32::from(u16::MAX - GREY)
            })
            .sum()
    };
    let mut letters: Vec<Vec<f32>> = Vec::new();
    let mut apart = true;
    for x in 0..canvas.width {
        let column = covered(x);
        if column > 0.0 {
            if apart {
                letters.push(Vec::new());
            }
            letters.last_mut().unwrap().push(column);
        }
        apart = column == 0.0;
    }
    letters
}

/// How far `letter`'s columns are from mirroring each other, as a share
/// of all it covers.
#[cfg(target_os = "macos")]
fn lopsided(letter: &[f32]) -> f32 {
    let off: f32 = letter
        .iter()
        .zip(letter.iter().rev())
        .map(|(left, right)| (left - right).abs())
        .sum();
    off / letter.iter().sum::<f32>()
}

#[cfg(target_os = "macos")]
#[test]
fn round_letters_in_the_system_font_are_whole_at_both_sides() {
    // Large, where the system font's outlines are other than at the size
    // it's first loaded at: the O and the o are as round on the left as on
    // the right.
    let style = SubtitleStyle {
        size: 2.0,
        ..plain()
    };
    let shot = subtitled_in(".SystemUIFont", (1200, 2000), "O o", &style);
    let letters = letters(&shot);
    assert_eq!(letters.len(), 2, "two letters");
    for (letter, columns) in ["O", "o"].iter().zip(&letters) {
        let lopsided = lopsided(columns);
        assert!(lopsided < 0.1, "{letter} {lopsided} lopsided");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn each_weight_is_drawn_heavier_than_the_one_before() {
    // The system font's, and others' with a Medium as Core Text weighs it.
    for family in [".SystemUIFont", "Helvetica Neue", "Avenir Next"] {
        if !installed(family) {
            continue;
        }
        let weights = [
            SubtitleWeight::Regular,
            SubtitleWeight::Medium,
            SubtitleWeight::Bold,
        ];
        let inked = weights.map(|weight| {
            let style = SubtitleStyle { weight, ..plain() };
            let shot = subtitled_in(family, (640, 360), "Ghosts will emerge", &style);
            letters(&shot).iter().flatten().sum::<f32>()
        });
        assert!(
            inked[0] < inked[1] && inked[1] < inked[2],
            "{family}: {inked:?}"
        );
    }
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
    let font = 720.0 * FONT_SIZE;
    let outlined = subtitled(1280, 720, "HHHH", &SubtitleStyle::default());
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
    let font = 360.0 * FONT_SIZE;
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
        as_shapes: false,
    };
    let marks = cx.add_empty_window().update(|window, _| {
        text_marks(
            &[cue],
            &boxed,
            &font,
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    let boxes = marks
        .iter()
        .filter(|mark| matches!(mark, TextMark::Background { .. }))
        .count();
    assert_eq!(boxes, 2);
}

/// A cue of `text` that WebVTT `settings` place.
fn vtt(text: &str, settings: &str) -> Text {
    Text {
        text: text.into(),
        spans: vec![Span {
            len: text.len(),
            ..Span::default()
        }],
        placement: Placement::Bottom,
        align: Align::Center,
        cue_box: CueBox::parse(settings),
        text_box: None,
        styled: None,
        timed: None,
        size: 1.0,
        fonts: Vec::new(),
    }
}

/// The marks `texts` are laid out as in `style`, on a picture `width` ×
/// `height` that shows whole.
fn laid_out(width: f32, height: f32, texts: &[Text], style: &SubtitleStyle) -> Vec<TextMark> {
    laid_out_in(FONT, (width, height), texts, style)
}

/// The marks `texts` are laid out as, in font `family` and `style`, on a
/// picture `width` × `height` that shows whole.
fn laid_out_in(
    family: &str,
    (width, height): (f32, f32),
    texts: &[Text],
    style: &SubtitleStyle,
) -> Vec<TextMark> {
    laid_out_on(family, ((0.0, 0.0), (width, height)), texts, style)
}

/// `laid_out_in`'s marks, its picture's top left at `(x, y)`.
fn laid_out_on(
    family: &str,
    rect: ((f32, f32), (f32, f32)),
    texts: &[Text],
    style: &SubtitleStyle,
) -> Vec<TextMark> {
    marks_on(family, rect, texts, style, (false, None))
}

/// `laid_out`'s marks, the controls showing from `controls_top` down.
fn laid_out_over(controls_top: Option<f32>, texts: &[Text]) -> Vec<TextMark> {
    let picture = ((0.0, 0.0), (640.0, 360.0));
    marks_on(FONT, picture, texts, &plain(), (false, controls_top))
}

/// `laid_out`'s marks, edges drawn as shapes.
fn shaped_out(width: f32, height: f32, texts: &[Text], style: &SubtitleStyle) -> Vec<TextMark> {
    marks_on(
        FONT,
        ((0.0, 0.0), (width, height)),
        texts,
        style,
        (true, None),
    )
}

/// `laid_out_on`'s marks, edges drawn as shapes if `as_shapes`.
fn marks_on(
    family: &str,
    ((x, y), (width, height)): ((f32, f32), (f32, f32)),
    texts: &[Text],
    style: &SubtitleStyle,
    (as_shapes, controls_top): (bool, Option<f32>),
) -> Vec<TextMark> {
    let mut cx = TestAppContext::with_native_text();
    let bounds = Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    };
    let place = TextPlace {
        picture: bounds,
        framing: None,
        visible: bounds,
        area: bounds,
        controls_top: controls_top.map(px),
        as_shapes,
    };
    let texts: Vec<&Text> = texts.iter().collect();
    let font = SharedString::from(family.to_owned());
    let marks = cx
        .add_empty_window()
        .update(|window, _| plain_marks(&texts, style, &font, &place, window.text_system()));
    cx.quit();
    marks
}

/// Where each line of `texts` goes on a 640 × 360 picture, and how its
/// rows line up there.
fn lines(texts: &[Text]) -> Vec<([f32; 4], TextAlign)> {
    laid_out(640.0, 360.0, texts, &plain())
        .into_iter()
        .filter_map(|mark| match mark {
            TextMark::Line { area, align, .. } => Some((
                [
                    f32::from(area.left()),
                    f32::from(area.top()),
                    f32::from(area.size.width),
                    f32::from(area.size.height),
                ],
                align,
            )),
            _ => None,
        })
        .collect()
}

fn tops(texts: &[Text]) -> Vec<f32> {
    lines(texts)
        .iter()
        .map(|([_, top, _, _], _)| *top)
        .collect()
}

#[track_caller]
fn near(seen: &[f32], expected: &[f32]) {
    assert!(
        seen.len() == expected.len()
            && seen.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.01),
        "{seen:?}, not {expected:?}"
    );
}

/// How tall a row is on a 640 × 360 picture, and how far text stacks from
/// its top and bottom.
fn rows() -> (f32, f32) {
    let style = plain();
    let font = (360.0 * FONT_SIZE).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) * style.size;
    (font * LINE_HEIGHT, (360.0 * style.position).max(MIN_BOTTOM))
}

#[test]
fn a_webvtt_cue_goes_on_its_line_rows_from_the_top_or_bottom_or_a_share_down() {
    let (row, offset) = rows();
    let last = 360.0 - offset - row;
    let top = |settings: &str| tops(&[vtt("Hi", settings)]);
    near(&top("line:0"), &[offset]);
    near(&top("line:2"), &[offset + 2.0 * row]);
    near(&top("line:12"), &[offset + 12.0 * row]);
    near(&top("line:-1"), &[last]);
    near(&top("line:-3"), &[last - 2.0 * row]);
    // As those placed by none, or by no line.
    near(&top(""), &[last]);
    near(&top("line:auto align:left"), &[last]);
    near(&top("line:50%,center"), &[180.0 - row / 2.0]);
    near(&top("line:25%"), &[90.0]);
    near(&top("line:75%,end"), &[270.0 - row]);
    // Kept where text stacks.
    near(&top("line:40"), &[last]);
    near(&top("line:-40"), &[offset]);
    near(&top("line:0%"), &[offset]);
    near(&top("line:100%,end"), &[last]);
}

#[test]
fn a_webvtt_cue_lines_up_in_the_box_its_position_and_size_give() {
    let one = |settings: &str| lines(&[vtt("Hi", settings)])[0];
    let ([left, _, width, _], align) = one("position:10%,line-left size:50% align:left");
    near(&[left, width], &[64.0, 320.0]);
    assert_eq!(align, TextAlign::Left);
    // Otherwise as wide as text goes, its alignment read.
    let default = 640.0 * WRAP_WIDTH;
    let ([left, _, width, _], align) = one("align:end");
    near(&[left, width], &[(640.0 - default) / 2.0, default]);
    assert_eq!(align, TextAlign::Right);
    assert_eq!(one("line:0").1, TextAlign::Center);
    assert_eq!(one("").1, TextAlign::Center);
    // Never narrower than a letter, nor past the right.
    let font = rows().0 / LINE_HEIGHT;
    let ([left, _, width, _], _) = one("position:100%,line-left");
    near(&[left, width], &[640.0 - font, font]);
    // Rows wrap in it.
    let words = "a line long enough to wrap in a narrow box";
    let height = |settings: &str| lines(&[vtt(words, settings)])[0].0[3];
    assert!(height("size:20%") > height("") + rows().0, "wraps more");
}

/// How many boxes taken `work` has cues on lines checked against.
fn looked_at(work: impl FnOnce()) -> usize {
    LOOKED.with(|looked| looked.set(0));
    work();
    LOOKED.with(std::cell::Cell::get)
}

/// A cue on a line is kept clear of as many boxes as the most, not of
/// more, going where it's wanted then: of a thousand at once, which only
/// a hostile file shows, those past the most are checked against none,
/// those that fit go clear of each other and the rest where they're
/// wanted.
#[test]
fn webvtt_cues_on_lines_are_kept_clear_of_the_most_boxes_at_most() {
    let (row, _) = rows();
    // Where a cue wanted over another goes, with `column` more boxes taken
    // down the left, apart from both.
    let lower = |column: usize| {
        let mut texts = vec![vtt("Low", "line:80% size:20%")];
        let left = "line:0 position:0%,line-left size:10%";
        texts.extend((0..column).map(|_| vtt("Left", left)));
        texts.push(vtt("Lower", "line:85% size:20%"));
        tops(&texts)[column + 1]
    };
    near(&[lower(MAX_KEPT_CLEAR - 1)], &[288.0 + row]);
    near(&[lower(MAX_KEPT_CLEAR)], &[306.0]);

    let middle = 180.0 - row / 2.0;
    let many: Vec<Text> = (0..1000)
        .map(|_| vtt("Middle", "line:50%,center"))
        .collect();
    // The last kept clear checks the boxes taken, and those after it none.
    let looked = |cues: usize| looked_at(|| drop(tops(&many[..cues])));
    let most = looked(MAX_KEPT_CLEAR + 1);
    assert!(most > looked(MAX_KEPT_CLEAR), "{most}");
    let mut placed = Vec::new();
    assert_eq!(looked_at(|| placed = tops(&many)), most);
    near(&placed[..2], &[middle, middle - row]);
    near(&placed[999..], &[middle]);
}

#[test]
fn webvtt_cues_on_lines_go_clear_of_each_other_and_of_the_rest() {
    let (row, offset) = rows();
    let last = 360.0 - offset - row;
    // On to the next row on their way, down from the top and up from the
    // bottom.
    near(
        &tops(&[vtt("One", "line:0"), vtt("Two", "line:0")]),
        &[offset, offset + row],
    );
    near(
        &tops(&[vtt("Stacked", ""), vtt("Last", "line:-1")]),
        &[last, last - row],
    );
    // A share of the way down, to the nearest place, the higher of two.
    near(
        &tops(&[vtt("Low", "line:80%"), vtt("Lower", "line:85%")]),
        &[288.0, 288.0 + row],
    );
    near(
        &tops(&[vtt("Low", "line:80%"), vtt("Higher", "line:75%")]),
        &[288.0, 288.0 - row],
    );
    let middle = 180.0 - row / 2.0;
    near(
        &tops(&[
            vtt("Middle", "line:50%,center"),
            vtt("Same", "line:50%,center"),
        ]),
        &[middle, middle - row],
    );
    // The other way where theirs leaves no room.
    near(
        &tops(&[vtt("Bottom", "line:-1"), vtt("Past it", "line:40")]),
        &[last, last - row],
    );
    near(
        &tops(&[vtt("Three", "line:3"), vtt("Four", "line:3")]),
        &[offset + 3.0 * row, offset + 4.0 * row],
    );
    near(
        &tops(&[vtt("Third", "line:-3"), vtt("Fourth", "line:-3")]),
        &[last - 2.0 * row, last - 3.0 * row],
    );
    // Where nowhere's clear, where they were wanted.
    let rows_between = ((last - offset) / row).floor() as usize + 1;
    let mut full: Vec<Text> = (0..=rows_between).map(|_| vtt("Row", "line:0")).collect();
    full.push(vtt("Middle", "line:50%,center"));
    full.push(vtt("Last", "line:-1"));
    let mut expected: Vec<f32> = (0..rows_between).map(|n| offset + n as f32 * row).collect();
    expected.extend([offset, 180.0 - row / 2.0, last]);
    near(&tops(&full), &expected);
    // Side by side on the same row, in their boxes or lined up apart in
    // one.
    near(
        &tops(&[
            vtt("Left", "line:0 position:0%,line-left size:40%"),
            vtt("Right", "line:0 position:100%,line-right size:40%"),
        ]),
        &[offset, offset],
    );
    near(
        &tops(&[
            vtt("Left", "line:0 align:left"),
            vtt("Right", "line:0 align:right"),
        ]),
        &[offset, offset],
    );
}

#[test]
fn lines_showing_together_stack_up_from_the_bottom_the_first_lowest_and_down_from_the_top() {
    let (row, offset) = rows();
    let last = 360.0 - offset - row;
    let placed = |placement, text: &str| Text {
        placement,
        ..vtt(text, "")
    };
    near(
        &tops(&[vtt("First", ""), vtt("Second", ""), vtt("Third", "")]),
        &[last, last - row, last - 2.0 * row],
    );
    // A cue of two rows as tall as two, its rows in their order.
    near(
        &tops(&[vtt("One\nTwo", ""), vtt("Three", "")]),
        &[last - row, last, last - 2.0 * row],
    );
    near(
        &tops(&[
            placed(Placement::Top, "First"),
            placed(Placement::Top, "Second"),
        ]),
        &[offset, offset + row],
    );
    near(
        &tops(&[
            placed(Placement::Middle, "First"),
            placed(Placement::Middle, "Second"),
        ]),
        &[180.0 - row, 180.0],
    );
    // A cue on a line clear of them.
    near(
        &tops(&[vtt("First", ""), vtt("Second", ""), vtt("Last", "line:-1")]),
        &[last, last - row, last - 2.0 * row],
    );
}

#[test]
fn a_webvtt_cues_boxes_line_up_with_its_rows() {
    let boxed = SubtitleStyle {
        background_opacity: 1.0,
        ..plain()
    };
    let edges = |settings: &str| {
        let marks = laid_out(640.0, 360.0, &[vtt("HHHH", settings)], &boxed);
        let line = marks.iter().find_map(|mark| match mark {
            TextMark::Line { area, line, .. } => Some((*area, f32::from(line.width()))),
            _ => None,
        });
        let backing = marks.iter().find_map(|mark| match mark {
            TextMark::Background { bounds, .. } => Some(*bounds),
            _ => None,
        });
        let ((area, width), backing) = (line.unwrap(), backing.unwrap());
        let padding = (f32::from(backing.size.width) - width) / 2.0;
        (
            f32::from(backing.left()) + padding - f32::from(area.left()),
            f32::from(area.right()) - (f32::from(backing.right()) - padding),
        )
    };
    let (left, right) = edges("size:50% align:left");
    near(&[left], &[0.0]);
    assert!(right > 100.0, "{right}");
    let (left, right) = edges("size:50% align:right");
    near(&[right], &[0.0]);
    assert!(left > 100.0, "{left}");
    let (left, right) = edges("size:50%");
    near(&[left], &[right]);
    // Drawn so.
    let mut cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let cue = Arc::new(CueContent {
        texts: vec![vtt("HHHH", "position:0%,line-left size:50% align:left")],
        bitmaps: Vec::new(),
    });
    let font = SharedString::from(FONT);
    let paints = cx.add_empty_window().update(|window, _| {
        raster::text_overlay(
            CueLayout {
                cues: &[cue],
                style: &plain(),
                font: &font,
                framing: None,
                places: &mut Places::default(),
                controls_top: None,
                text_system: window.text_system(),
            },
            (640.0, 360.0),
        )
    });
    let mut picture = canvas(640, 360, |_, _| [GREY; 3]);
    raster::draw_text(&mut picture, &paints, &text_system);
    cx.quit();
    let [left, ..] = ink(&picture).expect("drawn");
    assert!(left < 8.0, "at the left: {left}");
}

/// A line of `parts`, each its words, whether they're underlined and
/// struck out, and the color tags give them, its rows lined up as `align`
/// says.
fn tagged(parts: &[(&str, bool, bool, Option<u32>)], align: Align) -> Text {
    Text {
        text: parts.iter().map(|(words, ..)| *words).collect(),
        spans: parts
            .iter()
            .map(|&(words, underline, strikeout, color)| Span {
                len: words.len(),
                underline,
                strikeout,
                color,
                ..Span::default()
            })
            .collect(),
        placement: Placement::Bottom,
        align,
        cue_box: None,
        text_box: None,
        styled: None,
        timed: None,
        size: 1.0,
        fonts: Vec::new(),
    }
}

/// Where a line is drawn, the line, and its rules: each's left, top, width
/// and height, and color.
type Ruled = (Bounds<Pixels>, Rc<WrappedLine>, Vec<([f32; 4], Hsla)>);

/// The line `marks` draw, and its rules.
fn ruled(marks: &[TextMark]) -> Ruled {
    let (area, line) = marks
        .iter()
        .find_map(|mark| match mark {
            TextMark::Line { area, line, .. } => Some((*area, line.clone())),
            _ => None,
        })
        .expect("a line");
    let rules = marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Background { bounds, color, .. } => Some((
                [
                    f32::from(bounds.left()),
                    f32::from(bounds.top()),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ],
                *color,
            )),
            _ => None,
        })
        .collect();
    (area, line, rules)
}

#[test]
fn underlines_and_strikeouts_go_under_and_through_their_words_in_their_colors() {
    let text = tagged(
        &[
            ("HH", false, false, None),
            ("HH", true, false, Some(0xFF_00_00)),
            ("HH", true, false, None),
            ("HH", false, true, None),
        ],
        Align::Left,
    );
    let white = Hsla::from(rgb(0xFF_FF_FF));
    let red = Hsla::from(rgb(0xFF_00_00));
    let rule = |rules: &[([f32; 4], Hsla)], i: usize| rules[i];
    for file_styles in [true, false] {
        let style = SubtitleStyle {
            file_styles,
            ..plain()
        };
        let (area, line, rules) =
            ruled(&laid_out(640.0, 360.0, std::slice::from_ref(&text), &style));
        let x = |index| f32::from(area.left() + line.unwrapped_layout.x_for_index(index));
        // Where colors meet, a rule of each; else one.
        let underlines = if file_styles {
            vec![(x(2), x(4) - x(2), red), (x(4), x(6) - x(4), white)]
        } else {
            vec![(x(2), x(6) - x(2), white)]
        };
        assert_eq!(
            rules.len(),
            underlines.len() + 1,
            "file styles {file_styles}"
        );
        let [_, top, _, height] = rule(&rules, 0).0;
        for (i, (left, width, color)) in underlines.into_iter().enumerate() {
            let ([at, down, wide, _], drawn) = rule(&rules, i);
            near(&[at, down, wide], &[left, top, width]);
            assert_eq!(drawn, color, "file styles {file_styles}");
        }
        let ([struck_left, struck_top, struck_width, struck_height], color) =
            rule(&rules, rules.len() - 1);
        near(&[struck_left, struck_width], &[x(6), x(8) - x(6)]);
        assert_eq!(color, white);
        assert!(height > 0.0 && height == struck_height);
        let baseline = f32::from(area.top() + line.unwrapped_layout.ascent);
        assert!(
            struck_top < baseline && baseline < top,
            "{struck_top} through, {top} under {baseline}"
        );
    }
}

/// A line of `parts`, each its words and the background its classes give.
fn highlighted(parts: &[(&str, Option<u32>)]) -> Text {
    let mut text = tagged(
        &parts
            .iter()
            .map(|&(words, _)| (words, false, false, None))
            .collect::<Vec<_>>(),
        Align::Left,
    );
    for (span, (_, background)) in text.spans.iter_mut().zip(parts) {
        span.background = *background;
    }
    text
}

#[test]
fn a_spans_background_is_drawn_behind_its_words_under_file_styles() {
    // Opaque, and half see-through.
    let (yellow, blue) = (0xFF_FF_00_FF, 0x00_00_FF_80);
    let mut text = highlighted(&[
        ("HH", None),
        ("HH", Some(yellow)),
        ("H H", Some(yellow)),
        ("HH", Some(blue)),
    ]);
    // Its words' colour doesn't split what's behind them.
    text.spans[2].color = Some(0xFF_00_00);
    for file_styles in [true, false] {
        let style = SubtitleStyle {
            file_styles,
            ..plain()
        };
        let marks = laid_out(640.0, 360.0, std::slice::from_ref(&text), &style);
        let (area, line, behind) = ruled(&marks);
        if !file_styles {
            assert_eq!(behind, [], "Settings' looks alone");
            continue;
        }
        let x = |index| f32::from(area.left() + line.unwrapped_layout.x_for_index(index));
        let (top, height) = (f32::from(area.top()), f32::from(area.size.height));
        assert_eq!(behind.len(), 2);
        for (([left, down, width, tall], color), (from, to, of)) in
            behind.iter().zip([(2, 7, yellow), (7, 9, blue)])
        {
            near(&[*left, *width], &[x(from), x(to) - x(from)]);
            near(&[*down, *tall], &[top, height]);
            assert_eq!(*color, Hsla::from(rgba(of)));
        }
        let first_line = marks
            .iter()
            .position(|mark| matches!(mark, TextMark::Line { .. }));
        assert!(
            matches!(marks.first(), Some(TextMark::Background { .. })) && first_line > Some(1),
            "behind the words"
        );
    }
    // On the line its words are on.
    let second = highlighted(&[("HH\n", None), ("HH", Some(blue))]);
    let marks = laid_out(640.0, 360.0, &[second], &plain());
    let kinds: Vec<_> = marks
        .iter()
        .map(|mark| matches!(mark, TextMark::Line { .. }))
        .collect();
    assert_eq!(kinds, [true, false, true]);
}

#[test]
fn rules_go_on_their_line_in_runs_and_under_the_edge() {
    let struck = tagged(&[("HH", false, true, None)], Align::Left);
    let (_, _, rules) = ruled(&laid_out(640.0, 360.0, &[struck], &plain()));
    assert_eq!(rules.len(), 1, "struck out alone");
    // On the line its words are on, one a run of them.
    let second = tagged(
        &[
            ("Hi\n", false, false, None),
            ("HH", true, false, None),
            ("HH", false, false, None),
            ("HH", true, false, None),
        ],
        Align::Left,
    );
    let marks = laid_out(640.0, 360.0, &[second], &plain());
    let lines: Vec<_> = marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Line { area, line, .. } => Some((*area, line.clone())),
            _ => None,
        })
        .collect();
    let (_, _, rules) = ruled(&marks);
    let (area, line) = &lines[1];
    let x = |index| f32::from(area.left() + line.unwrapped_layout.x_for_index(index));
    let spans: Vec<_> = rules
        .iter()
        .map(|([left, _, width, _], _)| [*left, *width])
        .collect();
    near(
        spans.as_flattened(),
        &[x(0), x(2) - x(0), x(4), x(6) - x(4)],
    );
    assert!(
        rules
            .iter()
            .all(|([_, top, ..], _)| *top > f32::from(area.top()))
    );
    // Under the edge too, in its color, where the edge is.
    let text = tagged(
        &[
            ("HH", false, false, None),
            ("HH", true, false, Some(0xFF_00_00)),
            ("HH", true, false, None),
            ("HH", false, true, None),
        ],
        Align::Left,
    );
    let outlined = SubtitleStyle {
        edge: SubtitleEdge::Outline,
        ..plain()
    };
    let (_, _, rules) = ruled(&laid_out(640.0, 360.0, &[text], &outlined));
    let black = Hsla::from(rgb(0)).opacity(EDGE_OPACITY);
    let edged: Vec<_> = rules.iter().filter(|(_, color)| *color == black).collect();
    assert_eq!(
        (edged.len(), rules.len()),
        (3 * OUTLINE.len(), 3 * (OUTLINE.len() + 1))
    );
    let main: Vec<_> = rules[rules.len() - 3..]
        .iter()
        .map(|([left, top, ..], _)| (*left, *top))
        .collect();
    assert!(
        edged
            .iter()
            .all(|([left, top, ..], _)| !main.contains(&(*left, *top)))
    );
}

/// Where each of `marks` is drawn, and a box's color; a shape's marks
/// after its `None`.
fn drawn(marks: &[TextMark]) -> Vec<Option<([f32; 4], Option<Hsla>)>> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            TextMark::Background { bounds, color, .. } => vec![Some((rect(*bounds), Some(*color)))],
            TextMark::Line { area, .. } => vec![Some((rect(*area), None))],
            TextMark::Shape { marks, .. } => [None].into_iter().chain(drawn(marks)).collect(),
            _ => vec![],
        })
        .collect()
}

#[test]
fn the_outline_as_shapes_is_one_shape_of_its_rows_and_rules_over_their_boxes() {
    let text = tagged(&[("HH\nHH", true, false, None)], Align::Center);
    let outlined = SubtitleStyle {
        edge: SubtitleEdge::Outline,
        background_opacity: 1.0,
        ..plain()
    };
    let marks = shaped_out(640.0, 360.0, std::slice::from_ref(&text), &outlined);
    let at = marks
        .iter()
        .position(|mark| matches!(mark, TextMark::Shape { .. }))
        .expect("a shape");
    let (
        under,
        [
            TextMark::Shape {
                marks: shape,
                grown,
                cut,
            },
            over @ ..,
        ],
    ) = marks.split_at(at)
    else {
        unreachable!()
    };
    let font = 360.0 * FONT_SIZE;
    assert_eq!(*grown, [font * EDGE_WIDTH; 2]);
    assert!(cut.is_empty());
    // The rows' boxes under it, their text and rules over it.
    let boxes = Hsla::from(rgb(outlined.background.0));
    assert_eq!(drawn(under).len(), 2);
    assert!(
        drawn(under)
            .iter()
            .all(|mark| matches!(mark, Some((_, Some(color))) if *color == boxes))
    );
    let text_lines: Vec<_> = over
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Line { line, area, .. } => Some((line, rect(*area))),
            _ => None,
        })
        .collect();
    assert_eq!(text_lines.len(), 2);
    assert!(!drawn(over).contains(&None));
    // In it, each row's edge where its text is, and its rules where they
    // are, in the edge's color.
    let edge = Hsla::from(rgb(0)).opacity(EDGE_OPACITY);
    let edged: Vec<_> = drawn(over)
        .into_iter()
        .map(|mark| mark.map(|(at, color)| (at, color.map(|_| edge))))
        .collect();
    assert_eq!(drawn(shape), edged);
    let edge_lines = shape.iter().filter_map(|mark| match mark {
        TextMark::Line { line, .. } => Some(line),
        _ => None,
    });
    for (edge, (text, _)) in edge_lines.zip(&text_lines) {
        assert!(!Rc::ptr_eq(edge, text));
        assert_eq!(edge.text, text.text);
    }
}

/// How many shapes `marks` draw, those clipped too.
fn shapes(marks: &[TextMark]) -> usize {
    marks
        .iter()
        .map(|mark| match mark {
            TextMark::Shape { .. } => 1,
            TextMark::Clipped { marks, .. } => shapes(marks),
            _ => 0,
        })
        .sum()
}

#[test]
fn wherever_a_line_goes_its_outline_as_shapes_is_one_shape() {
    let header = "WEBVTT\n\nREGION\nid:low lines:2 viewportanchor:10%,80%\n";
    let regions = Header::read(header.as_bytes()).regions;
    let texts = [
        vtt("A", ""),
        vtt("B", "line:0"),
        Text {
            cue_box: CueBox::parse_with_regions("region:low", &regions),
            ..vtt("C", "")
        },
        boxed("D", [0.1, 0.5, 0.9, 0.75], None),
    ];
    let outlined = SubtitleStyle {
        edge: SubtitleEdge::Outline,
        ..plain()
    };
    for text in texts {
        let texts = [text];
        assert_eq!(shapes(&shaped_out(640.0, 360.0, &texts, &outlined)), 1);
        assert_eq!(shapes(&laid_out(640.0, 360.0, &texts, &outlined)), 0);
    }
}

#[test]
fn a_shadow_or_no_edge_as_shapes_is_drawn_as_without() {
    let text = tagged(&[("HH\nHH", true, false, None)], Align::Center);
    for edge in [SubtitleEdge::Shadow, SubtitleEdge::None] {
        let style = SubtitleStyle {
            edge,
            background_opacity: 1.0,
            ..plain()
        };
        let texts = std::slice::from_ref(&text);
        let shaped = drawn(&shaped_out(640.0, 360.0, texts, &style));
        assert!(!shaped.contains(&None));
        assert_eq!(shaped, drawn(&laid_out(640.0, 360.0, texts, &style)));
    }
}

#[test]
fn a_lines_rows_and_rules_line_up_in_its_column() {
    let long = "Underlined words long enough to wrap onto a second row and then a third one";
    for (align, lined) in [
        (Align::Left, TextAlign::Left),
        (Align::Center, TextAlign::Center),
        (Align::Right, TextAlign::Right),
    ] {
        let marks = laid_out(
            640.0,
            360.0,
            &[tagged(&[(long, true, false, None)], align)],
            &plain(),
        );
        let (area, line, rules) = ruled(&marks);
        let aligned = marks.iter().find_map(|mark| match mark {
            TextMark::Line { align, .. } => Some(*align),
            _ => None,
        });
        assert_eq!(aligned, Some(lined));
        assert_eq!(
            rules.len(),
            line.wrap_boundaries().len() + 1,
            "a rule a row"
        );
        assert!(rules.len() > 1, "wrapped");
        let (row, _) = rows();
        for (i, ([left, top, width, _], _)) in rules.iter().enumerate() {
            let before = left - f32::from(area.left());
            let after = f32::from(area.right()) - (left + width);
            match align {
                Align::Left => near(&[before], &[0.0]),
                Align::Center => near(&[before], &[after]),
                Align::Right => near(&[after], &[0.0]),
            }
            near(&[top - rules[0].0[1]], &[i as f32 * row]);
        }
    }
}

#[test]
fn a_tags_color_is_drawn_under_file_styles() {
    let draw = |file_styles: bool| {
        let mut cx = TestAppContext::with_native_text();
        let text_system = cx.update(|cx| cx.text_system().clone());
        let cue = Arc::new(CueContent {
            texts: vec![tagged(
                &[("HHHH", true, false, Some(0xFF_00_00))],
                Align::Center,
            )],
            bitmaps: Vec::new(),
        });
        let font = SharedString::from(FONT);
        let style = SubtitleStyle {
            file_styles,
            ..plain()
        };
        let paints = cx.add_empty_window().update(|window, _| {
            raster::text_overlay(
                CueLayout {
                    cues: &[cue],
                    style: &style,
                    font: &font,
                    framing: None,
                    places: &mut Places::default(),
                    controls_top: None,
                    text_system: window.text_system(),
                },
                (640.0, 360.0),
            )
        });
        let mut picture = canvas(640, 360, |_, _| [GREY; 3]);
        raster::draw_text(&mut picture, &paints, &text_system);
        cx.quit();
        (
            extent(&picture, |pixel| pixel[0] > 54000 && pixel[1] < 11000),
            extent(&picture, |pixel| pixel[1] > 54000),
        )
    };
    let (red, white) = draw(true);
    assert!(red.is_some() && white.is_none(), "{red:?} {white:?}");
    let (red, white) = draw(false);
    assert!(red.is_none() && white.is_some(), "{red:?} {white:?}");
}

#[test]
fn under_file_styles_a_text_is_drawn_at_its_size_and_its_spans_in_their_fonts() {
    if !(installed("Times") && installed("Courier")) {
        return;
    }
    let span = |len, font| Span {
        len,
        font,
        ..Span::default()
    };
    let text = Text {
        spans: vec![span(4, 2), span(5, 1), span(4, 0)],
        size: 2.0,
        fonts: vec!["Times".into(), "No Font Is Called This".into()],
        ..vtt("Big serif rest", "")
    };
    // Each line's height, and the fonts of its runs of glyphs in turn.
    let drawn = |file_styles: bool| {
        let style = SubtitleStyle {
            file_styles,
            ..plain()
        };
        // Not gpui's own fallback, which a font not installed would get.
        let marks = laid_out_in(
            "Courier",
            (640.0, 360.0),
            std::slice::from_ref(&text),
            &style,
        );
        marks
            .iter()
            .filter_map(|mark| match mark {
                TextMark::Line {
                    line, line_height, ..
                } => {
                    let mut fonts: Vec<_> = line
                        .unwrapped_layout
                        .runs
                        .iter()
                        .map(|run| run.font_id)
                        .collect();
                    fonts.dedup();
                    let size = f32::from(line.unwrapped_layout.font_size);
                    Some((f32::from(*line_height), size, fonts))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (row, _) = rows();
    let [(height, size, ref fonts)] = drawn(true)[..] else {
        panic!("one line");
    };
    near(&[height, size], &[2.0 * row, 2.0 * row / LINE_HEIGHT]);
    // Times, between the settings' font for one not installed and the
    // settings' own.
    let [settings, times, again] = fonts[..] else {
        panic!("{fonts:?}");
    };
    assert_ne!(settings, times);
    assert_eq!(settings, again);
    let [(height, size, ref fonts)] = drawn(false)[..] else {
        panic!("one line");
    };
    near(&[height, size], &[row, row / LINE_HEIGHT]);
    assert_eq!(fonts.len(), 1, "the settings' alone");
}

/// Left, top, width and height.
fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.left()),
        f32::from(bounds.top()),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

/// Where each line of `marks` goes, all its numbers in a row.
fn line_areas(marks: &[TextMark]) -> Vec<f32> {
    marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Line { area, .. } => Some(rect(*area)),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn a_regions_webvtt_cues_stack_up_from_its_bottom_cut_off_at_its_top() {
    let header = "WEBVTT\n\n\
                  REGION\nid:low width:50% lines:2 viewportanchor:10%,80%\n\n\
                  REGION\nid:high lines:1 regionanchor:0%,0% viewportanchor:0%,10%\n";
    let regions = Header::read(header.as_bytes()).regions;
    let cue = |text: &str, settings: &str| Text {
        cue_box: CueBox::parse_with_regions(settings, &regions),
        ..vtt(text, "")
    };
    let texts = [
        cue("A", "region:low"),
        cue("B", "region:high"),
        cue("C", ""),
        cue("D", "region:low"),
        cue("E", "region:low"),
    ];
    let marks = laid_out(640.0, 360.0, &texts, &plain());
    let (row, offset) = rows();
    // Those in none, as ever.
    let wide = 640.0 * WRAP_WIDTH;
    near(
        &line_areas(&marks),
        &[(640.0 - wide) / 2.0, 360.0 - offset - row, wide, row],
    );
    let clipped: Vec<_> = marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Clipped {
                bounds,
                inverse: false,
                marks,
            } => Some((rect(*bounds), line_areas(marks))),
            _ => None,
        })
        .collect();
    assert_eq!(clipped.len(), 2);
    // Its bottom left 10% across and 80% down, two rows of the three
    // showing, the newest last.
    let bottom = 288.0;
    near(&clipped[0].0, &[64.0, bottom - 2.0 * row, 320.0, 2.0 * row]);
    near(
        &clipped[0].1,
        &[
            [64.0, bottom - 3.0 * row, 320.0, row],
            [64.0, bottom - 2.0 * row, 320.0, row],
            [64.0, bottom - row, 320.0, row],
        ]
        .concat(),
    );
    // Its top left 10% down, as wide as the picture.
    near(&clipped[1].0, &[0.0, 36.0, 640.0, row]);
    near(&clipped[1].1, &[0.0, 36.0, 640.0, row]);
}

/// A line of timed text in its box (its left, top, right and bottom as
/// shares of the picture), at its top, centered, scrolling as `marquee`
/// says.
fn boxed(text: &str, rect: [f32; 4], marquee: Option<Marquee>) -> Text {
    let [left, top, right, _] = rect;
    Text {
        cue_box: Some(CueBox {
            line: Some(Line::Share {
                at: top,
                anchor: Anchor::Start,
            }),
            across: Some((left, right - left)),
            align: Align::Center,
            region: None,
        }),
        text_box: Some(Box::new(TextBox { rect, marquee })),
        ..vtt(text, "")
    }
}

/// Each box `marks` clip to, and where the lines in it go.
fn clipped(marks: &[TextMark]) -> Vec<([f32; 4], Vec<f32>)> {
    marks
        .iter()
        .filter_map(|mark| match mark {
            TextMark::Clipped {
                bounds,
                inverse: false,
                marks,
            } => Some((rect(*bounds), line_areas(marks))),
            _ => None,
        })
        .collect()
}

#[test]
fn still_timed_text_goes_where_its_box_puts_it_whole() {
    // A tenth in from each side, from half way down to three quarters.
    let rect = [0.1, 0.5, 0.9, 0.75];
    let (row, _) = rows();
    let still = laid_out(640.0, 360.0, &[boxed("HH", rect, None)], &plain());
    assert!(clipped(&still).is_empty(), "not clipped");
    near(&line_areas(&still), &[64.0, 180.0, 512.0, row]);
    // On a picture moved right and down, its box with it.
    let picture = ((100.0, 50.0), (640.0, 360.0));
    let moved = laid_out_on(FONT, picture, &[boxed("HH", rect, None)], &plain());
    near(&line_areas(&moved), &[164.0, 230.0, 512.0, row]);
    // Rows past its box, a row tall, all shown.
    let short = [0.1, 0.5, 0.9, 0.5 + row / 360.0];
    let rows_of = laid_out(640.0, 360.0, &[boxed("HH\nHH\nHH", short, None)], &plain());
    assert!(clipped(&rows_of).is_empty(), "not cut");
    near(
        &line_areas(&rows_of),
        &[
            [64.0, 180.0, 512.0, row],
            [64.0, 180.0 + row, 512.0, row],
            [64.0, 180.0 + 2.0 * row, 512.0, row],
        ]
        .concat(),
    );
}

/// A line of timed text at the bottom of its box, as MP4's own sits:
/// rows past the box go up from there.
fn boxed_low(text: &str, rect: [f32; 4], marquee: Option<Marquee>) -> Text {
    let mut text = boxed(text, rect, marquee);
    if let Some(cue_box) = &mut text.cue_box {
        cue_box.line = Some(Line::Share {
            at: rect[3],
            anchor: Anchor::End,
        });
    }
    text
}

/// `laid_out_over`'s marks, the subtitles' height at `position`.
fn laid_out_at(position: f32, controls_top: Option<f32>, texts: &[Text]) -> Vec<TextMark> {
    let style = SubtitleStyle {
        position,
        ..plain()
    };
    let picture = ((0.0, 0.0), (640.0, 360.0));
    marks_on(FONT, picture, texts, &style, (false, controls_top))
}

#[test]
fn timed_text_rises_to_the_height_setting_and_above_the_controls_as_far_as_it_must() {
    // The bottom sixth of the picture, as a strip of timed text is.
    let rect = [0.0, 5.0 / 6.0, 1.0, 1.0];
    let (row, offset) = rows();
    let font = (360.0 * FONT_SIZE).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) * plain().size;
    let above = |controls_top: f32| controls_top - font * ABOVE_CONTROLS;
    let still = |controls_top, text: &str| {
        line_areas(&laid_out_over(controls_top, &[boxed_low(text, rect, None)]))
    };
    // Where text at the bottom goes: the setting's height above the
    // bottom, as much of the picture's; at none, a little above it.
    let lowest = 360.0 - offset;
    near(&still(None, "HH"), &[0.0, lowest - row, 640.0, row]);
    let at = |position| line_areas(&laid_out_at(position, None, &[boxed_low("HH", rect, None)]));
    near(&at(0.25), &[0.0, 270.0 - row, 640.0, row]);
    near(&at(0.0), &[0.0, 360.0 - MIN_BOTTOM - row, 640.0, row]);
    near(
        &still(Some(300.0), "HH"),
        &[0.0, above(300.0) - row, 640.0, row],
    );
    // Rows past its box, the first above the rest.
    let three = still(Some(300.0), "HH\nHH\nHH");
    near(
        &[three[1], three[9]],
        &[above(300.0) - 3.0 * row, above(300.0) - row],
    );
    // Controls below the setting's height leave it there; ten higher, it
    // rises ten.
    let low = lowest + font * ABOVE_CONTROLS;
    near(&still(Some(low), "HH"), &[0.0, lowest - row, 640.0, row]);
    near(
        &still(Some(low - 10.0), "HH"),
        &[0.0, lowest - 10.0 - row, 640.0, row],
    );
    near(
        &still(Some(low + 20.0), "HH"),
        &[0.0, lowest - row, 640.0, row],
    );

    // A box higher up stays where its file puts it, however high the
    // setting and the controls: a third of the way down, its bottom.
    let high = [0.0, 0.1, 1.0, 1.0 / 3.0];
    near(
        &line_areas(&laid_out_at(
            0.4,
            Some(200.0),
            &[boxed_low("HH", high, None)],
        )),
        &[0.0, 120.0 - row, 640.0, row],
    );

    // Scrolling, held still, clipped to its box, which rises with it.
    let held = Marquee {
        direction: ScrollDirection::Up,
        scrolls: (true, true),
        delay: 1.0,
        length: 1.0,
        from: 0.0,
        at: 0.5,
    };
    let scrolling = |controls_top| {
        clipped(&laid_out_over(
            controls_top,
            &[boxed_low("HH", rect, Some(held))],
        ))
        .remove(0)
    };
    let (bounds, rows) = scrolling(None);
    near(&bounds, &[0.0, 300.0 - offset, 640.0, 60.0]);
    near(&rows, &[0.0, lowest - row, 640.0, row]);
    let (bounds, rows) = scrolling(Some(300.0));
    let lift = 360.0 - above(300.0);
    near(&bounds, &[0.0, 300.0 - lift, 640.0, 60.0]);
    near(&rows, &[0.0, 360.0 - row - lift, 640.0, row]);
}

#[test]
fn a_region_at_the_bottom_rises_to_the_height_setting_and_above_the_controls() {
    let header = "WEBVTT\n\n\
                  REGION\nid:foot lines:1 regionanchor:0%,100% viewportanchor:0%,100%\n\n\
                  REGION\nid:low lines:1 regionanchor:0%,100% viewportanchor:0%,80%\n";
    let regions = Header::read(header.as_bytes()).regions;
    let cue = |text: &str, settings: &str| Text {
        cue_box: CueBox::parse_with_regions(settings, &regions),
        ..vtt(text, "")
    };
    let (row, offset) = rows();
    let font = (360.0 * FONT_SIZE).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) * plain().size;
    let foot = |position, controls_top| {
        clipped(&laid_out_at(
            position,
            controls_top,
            &[cue("A", "region:foot")],
        ))
        .remove(0)
    };
    let (bounds, rows) = foot(0.04, None);
    near(&bounds, &[0.0, 360.0 - offset - row, 640.0, row]);
    near(&rows, &[0.0, 360.0 - offset - row, 640.0, row]);
    near(&foot(0.25, None).0, &[0.0, 270.0 - row, 640.0, row]);
    let above = 300.0 - font * ABOVE_CONTROLS;
    near(&foot(0.04, Some(300.0)).0, &[0.0, above - row, 640.0, row]);

    // One above both stays where its file puts it.
    let (bounds, _) = clipped(&laid_out_at(0.04, Some(300.0), &[cue("B", "region:low")])).remove(0);
    near(&bounds, &[0.0, 288.0 - row, 640.0, row]);
}

#[test]
fn timed_text_scrolls_through_its_box_clipped_to_it() {
    // A tenth in from each side, from half way down to three quarters.
    let rect = [0.1, 0.5, 0.9, 0.75];
    let bounds = [64.0, 180.0, 512.0, 90.0];
    let (row, _) = rows();
    let shown = |text: &str, marquee| {
        let marks = laid_out(640.0, 360.0, &[boxed(text, rect, marquee)], &plain());
        let mut clipped = clipped(&marks);
        assert_eq!((marks.len(), clipped.len()), (1, 1), "its box's alone");
        near(&clipped[0].0, &bounds);
        clipped.remove(0).1
    };
    let scrolled = |direction, at| {
        let marquee = Marquee {
            direction,
            scrolls: (true, true),
            delay: 0.0,
            length: 1.0,
            from: 0.0,
            at,
        };
        shown("HH", Some(marquee))
    };
    // Up, in from below its box and out above it; down, the other way.
    let (up, down) = (ScrollDirection::Up, ScrollDirection::Down);
    let top = |direction, at| scrolled(direction, at)[1];
    near(&[top(up, 0.0), top(up, 1.0)], &[270.0, 180.0 - row]);
    near(&[top(down, 0.0), top(down, 1.0)], &[180.0 - row, 270.0]);
    // Still once it's come in, 90 down, and a row to go out.
    let coming = 90.0 / (90.0 + row);
    near(&[top(up, coming), top(up, coming / 2.0)], &[180.0, 225.0]);
    // Across, its row as wide as its words, from beside its box to beside
    // it on the other side.
    let (left, right) = (ScrollDirection::Left, ScrollDirection::Right);
    let across = |direction, at| {
        let areas = scrolled(direction, at);
        (areas[0], areas[2])
    };
    let (start, wide) = across(left, 0.0);
    assert!(wide < 512.0 / 4.0, "{wide}");
    let starts = [
        across(left, 1.0).0,
        across(right, 0.0).0,
        across(right, 1.0).0,
    ];
    near(
        &[&[start][..], &starts].concat(),
        &[576.0, 64.0 - wide, 64.0 - wide, 576.0],
    );
    let middle = Marquee {
        direction: left,
        scrolls: (true, true),
        delay: 1.0,
        length: 1.0,
        from: 0.0,
        at: 0.5,
    };
    near(&shown("HH", Some(middle))[..1], &[320.0 - wide / 2.0]);
    // A ticker's words in one row, however long.
    let ticker = shown(&"HH ".repeat(40), Some(middle));
    assert_eq!(ticker.len(), 4, "one row");
    assert!(ticker[2] > 512.0, "{ticker:?}");
}
