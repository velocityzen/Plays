use std::collections::BTreeMap;

use gpui::{TestAppContext, point, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::{Dialogue, Script, parse};
use crate::cue::CueContent;

/// A run of a few letters in one of a few fonts, one not installed, at
/// any size and `\fscy`.
#[hegel::composite]
fn sized_run(tc: &TestCase) -> String {
    let font = tc.draw(gs::sampled_from(vec![
        "Helvetica",
        "Courier",
        "Georgia",
        "No Such Font",
    ]));
    let size = tc.draw(gs::integers::<u16>().min_value(0).max_value(400));
    let down = tc.draw(gs::integers::<u16>().min_value(0).max_value(300));
    let letters = tc.draw(gs::from_regex(r"[A-Za-z]{1,6}").fullmatch(true));
    format!(r"{{\fn{font}\fs{size}\fscy{down}}}{letters}")
}

/// A run of a few letters of a script that goes from left to right, or from
/// right to left, set apart by a few pixels or none.
#[hegel::composite]
fn run_either_way(tc: &TestCase) -> (String, u8) {
    let letters = tc.draw(gs::sampled_from(vec![
        "[A-Za-z]{1,5}",
        "[\u{5d0}-\u{5ea}]{1,5}",
        "[\u{628}-\u{63a}]{1,5}",
        "[\u{5d0}-\u{5ea}]{1,2}[0-9!.]{1,2}",
    ]));
    let spacing = tc.draw(gs::sampled_from(vec![0, 0, 3, 12]));
    (tc.draw(gs::from_regex(letters).fullmatch(true)), spacing)
}

/// Whether a font can have `letters`, right after `before`, in the glyph of
/// those: `ff`, `fi`, `fl`, `ffi` and `ffl` are one glyph in some, whatever
/// runs their letters are of.
fn joins(before: &str, letters: &str) -> bool {
    before.ends_with('f') && letters.chars().all(|letter| "fil".contains(letter))
}

/// Where each glyph among `marks` starts across its line, and where it is in
/// its text's bytes.
fn glyphs_of(marks: &[TextMark], glyphs: &mut Vec<(usize, f32)>) {
    for mark in marks {
        match mark {
            TextMark::Line { line, .. } => {
                let runs = &line.unwrapped_layout.runs;
                let ours = runs.iter().flat_map(|run| &run.glyphs);
                glyphs.extend(ours.map(|glyph| (glyph.index, f32::from(glyph.position.x))));
            }
            TextMark::Transformed { marks, .. } => glyphs_of(marks, glyphs),
            _ => {}
        }
    }
}

#[hegel::test(test_cases = 40)]
fn runs_go_from_left_to_right_whatever_letters_they_are_of(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Arial,20,0,0,1\n",
    );
    let runs = tc.draw(gs::vecs(run_either_way()).min_size(1).max_size(5));
    let words: String = (0..)
        .zip(&runs)
        .map(|(at, (letters, spacing))| format!(r"{{\1c&H{at}&\fsp{spacing}}}{letters}"))
        .collect();
    let source = format!(r"0,0,Default,,0,0,0,,{{\q2}}{words}");
    let line = Dialogue::parse(&source);
    let text = parse(line.text, Some((&script, &line))).unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let mut cx = TestAppContext::with_native_text();
    let marks = cx.add_empty_window().update(|window, _| {
        styled_marks(
            &[&text],
            1.0,
            &SharedString::from("Arial"),
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    let mut glyphs = Vec::new();
    glyphs_of(&marks, &mut glyphs);
    // Each run's from as far as the one before it went, but one whose
    // letters are all in the glyph of those.
    let all: String = runs.iter().map(|(letters, _)| letters.as_str()).collect();
    let (mut from, mut furthest) = (0, 0.0_f32);
    for (letters, _) in &runs {
        let to = from + letters.len();
        let ours = || glyphs.iter().filter(|(at, _)| (from..to).contains(at));
        if ours().next().is_none() && joins(&all[..from], letters) {
            from = to;
            continue;
        }
        let first = ours().map(|&(_, x)| x).fold(f32::INFINITY, f32::min);
        assert!(first.is_finite(), "no glyphs of {letters:?}");
        assert!(
            first >= furthest - 0.01,
            "{letters:?} at {first}, not {furthest}"
        );
        furthest = ours().map(|&(_, x)| x).fold(furthest, f32::max);
        from = to;
    }
}

/// Where gpui puts the baseline of each row of letters among `marks`.
fn baselines(marks: &[TextMark], baselines: &mut Vec<f32>) {
    for mark in marks {
        match mark {
            TextMark::Line {
                line,
                area,
                line_height,
                lowered,
                ..
            } => {
                let layout = &line.unwrapped_layout;
                let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
                let middle = (f32::from(*line_height) - ascent - descent) / 2.0;
                baselines.push(f32::from(area.top() + *lowered) + middle + ascent);
            }
            TextMark::Clipped { marks, .. }
            | TextMark::Shaped { marks, .. }
            | TextMark::Transformed { marks, .. }
            | TextMark::Blurred { marks, .. } => self::baselines(marks, baselines),
            TextMark::Shape { marks, cut, .. } => {
                self::baselines(marks, baselines);
                self::baselines(cut, baselines);
            }
            TextMark::Background { .. } => {}
        }
    }
}

#[hegel::test(test_cases = 30)]
fn runs_in_any_fonts_and_sizes_share_their_rows_baseline(tc: TestCase) {
    // A script of any size, on a picture of any size.
    let side = || tc.draw(gs::integers::<u16>().min_value(16).max_value(4000));
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: {}\nPlayResY: {}\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,36,0,0,5\n",
        side(),
        side(),
    ));
    let (width, height) = (f32::from(side()), f32::from(side()));
    let runs = tc.draw(gs::vecs(sized_run()).min_size(1).max_size(5));
    // On one row, unwrapped.
    let source = format!(r"0,0,Default,,0,0,0,,{{\q2}}{}", runs.concat());
    let line = Dialogue::parse(&source);
    let Some(text) = parse(line.text, Some((&script, &line))) else {
        return;
    };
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
        as_shapes: false,
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let marks = cx.add_empty_window().update(|window, _| {
        styled_marks(
            &[&text],
            1.0,
            &family,
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    let mut found = Vec::new();
    baselines(&marks, &mut found);
    let Some(&first) = found.first() else {
        return;
    };
    // As f32 rounds each run's place on a line no taller than the
    // picture: a few ulps of its height.
    let slack = 16.0 * f32::EPSILON * height;
    for baseline in found {
        assert!((baseline - first).abs() <= slack, "{baseline} {first}");
    }
}

#[hegel::test(test_cases = 20)]
fn a_placed_line_is_laid_out_the_same_whatever_size_the_settings_ask_for(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,36,0,0,2\n",
    );
    let x = tc.draw(gs::integers::<u16>().max_value(640));
    let y = tc.draw(gs::integers::<u16>().max_value(360));
    let spacing = tc.draw(gs::integers::<u8>().max_value(20));
    let letters = tc.draw(gs::from_regex(r"[A-Za-z]{1,8}").fullmatch(true));
    let setting = tc.draw(gs::floats::<f32>().min_value(0.1).max_value(4.0));
    let source = format!(r"0,0,Default,,0,0,0,,{{\pos({x},{y})\fsp{spacing}}}{letters}");
    let line = Dialogue::parse(&source);
    let text = parse(line.text, Some((&script, &line))).unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let laid_out = |setting: f32, cx: &mut TestAppContext| {
        let marks = cx.add_empty_window().update(|window, _| {
            styled_marks(
                &[&text],
                setting,
                &family,
                &place,
                &mut Places::default(),
                window.text_system(),
            )
        });
        let mut found = Vec::new();
        baselines(&marks, &mut found);
        let widths: Vec<String> = marks
            .iter()
            .filter_map(|mark| match mark {
                TextMark::Line { line, area, .. } => {
                    Some(format!("{:?} {area:?}", line.unwrapped_layout.width))
                }
                _ => None,
            })
            .collect();
        (found, widths)
    };
    let (asked, written) = (laid_out(setting, &mut cx), laid_out(1.0, &mut cx));
    cx.quit();
    assert_eq!(asked, written);
}

/// A row of letters set apart any way, back past each other too.
#[hegel::composite]
fn spaced_row(tc: &TestCase) -> String {
    let spacing = tc.draw(gs::integers::<i16>().min_value(-200).max_value(200));
    let letters = tc.draw(gs::from_regex(r"[A-Za-z]{1,6}").fullmatch(true));
    format!(r"{{\fsp{spacing}}}{letters}")
}

#[hegel::test(test_cases = 30)]
fn a_placed_line_is_where_it_is_placed_however_its_letters_are_set_apart(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,36,0,0,2\n",
    );
    let x = f32::from(tc.draw(gs::integers::<u16>().max_value(640)));
    let align = tc.draw(gs::integers::<u8>().min_value(1).max_value(9));
    let rows = tc.draw(gs::vecs(spaced_row()).min_size(1).max_size(3));
    let source = format!(
        r"0,0,Default,,0,0,0,,{{\an{align}\pos({x},180)}}{}",
        rows.join(r"\N")
    );
    let line = Dialogue::parse(&source);
    let text = parse(line.text, Some((&script, &line))).unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let marks = cx.add_empty_window().update(|window, _| {
        styled_marks(
            &[&text],
            1.0,
            &family,
            &place,
            &mut Places::default(),
            window.text_system(),
        )
    });
    cx.quit();
    // Where the leftmost letter starts and the furthest any ends: each
    // where the next in its row starts, the last where its row ends.
    let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
    for mark in &marks {
        let TextMark::Line {
            line, area, align, ..
        } = mark
        else {
            panic!("only rows");
        };
        let layout = &line.unwrapped_layout;
        let (room, wide) = (f32::from(area.size.width), f32::from(layout.width));
        let from = f32::from(area.left())
            + match align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (room - wide) / 2.0,
                TextAlign::Right => room - wide,
            };
        let glyphs = layout.runs.iter().flat_map(|run| &run.glyphs);
        let starts: Vec<f32> = glyphs.map(|glyph| f32::from(glyph.position.x)).collect();
        let ends = starts.iter().copied().skip(1).chain([wide]);
        for (start, end) in starts.iter().zip(ends) {
            left = left.min(from + start);
            right = right.max(from + end);
        }
    }
    let at = match align % 3 {
        1 => left,
        2 => (left + right) / 2.0,
        _ => right,
    };
    // To a few ulps of how far across it goes, as f32 rounds it.
    let slack = 64.0 * f32::EPSILON * left.abs().max(right.abs()).max(640.0);
    assert!((at - x).abs() <= slack, "{at} {x}: {left}..{right}");
}

#[hegel::test(test_cases = 30)]
fn placed_lines_move_up_with_the_bottom_lines_or_stay(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment, MarginV\n\
         Style: Default,Helvetica,36,0,0,2,20\n",
    );
    // Lines at the bottom of any sizes, each on a layer of its own so
    // none moves out of another's way, and lines placed anywhere down.
    let (bottom, placed) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(3)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(3)),
    );
    let mut sources = Vec::new();
    for at in 0..bottom {
        let big = tc.draw(gs::integers::<u16>().min_value(8).max_value(100));
        sources.push(format!(r"0,{at},Default,,0,0,0,,{{\fs{big}}}Bottom{at}"));
    }
    for at in 0..placed {
        let y = tc.draw(gs::integers::<u16>().max_value(360));
        sources.push(format!(
            r"0,0,Default,,0,0,0,,{{\an5\pos(320,{y})}}Placed{at}"
        ));
    }
    let controls = tc.draw(gs::integers::<u16>().min_value(150).max_value(380));
    let texts: Vec<Text> = sources
        .iter()
        .map(|source| {
            let line = Dialogue::parse(source);
            parse(line.text, Some((&script, &line))).unwrap()
        })
        .collect();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    // Each line's top and bottom, by its words.
    let mut areas = |controls_top: Option<Pixels>| -> BTreeMap<String, (f32, f32)> {
        let place = TextPlace {
            picture,
            framing: None,
            visible: picture,
            area: picture,
            controls_top,
            as_shapes: false,
        };
        let texts: Vec<&Text> = texts.iter().collect();
        let marks = cx.add_empty_window().update(|window, _| {
            styled_marks(
                &texts,
                1.0,
                &family,
                &place,
                &mut Places::default(),
                window.text_system(),
            )
        });
        marks
            .iter()
            .filter_map(|mark| match mark {
                TextMark::Line { line, area, .. } => Some((
                    line.text.to_string(),
                    (f32::from(area.top()), f32::from(area.bottom())),
                )),
                _ => None,
            })
            .collect()
    };
    let (still, moved) = (areas(None), areas(Some(px(f32::from(controls)))));
    cx.quit();
    // As far as the bottom line that moves furthest, if any line placed
    // reaches down past the top of the controls or of one that moved.
    let mut lift = 0.0_f32;
    let mut from = f32::from(controls);
    for at in 0..bottom {
        let name = format!("Bottom{at}");
        let lifted = still[&name].0 - moved[&name].0;
        assert!(lifted >= 0.0, "{still:?} {moved:?}");
        if lifted > 0.0 {
            lift = lift.max(lifted);
            from = from.min(still[&name].0);
        }
    }
    for at in 0..placed {
        let name = format!("Placed{at}");
        let ((top, bottom), followed) = (still[&name], still[&name].0 - moved[&name].0);
        // To a few ulps of where lines up to 380 pixels down are, as f32
        // rounds them moved and back.
        if lift > 0.0 && bottom > from {
            let slack = 8.0 * f32::EPSILON * 380.0;
            assert!((followed - lift).abs() <= slack, "{still:?} {moved:?}");
        } else {
            assert_eq!(followed, 0.0, "{top} {still:?} {moved:?}");
        }
    }
}

/// A karaoke syllable sung over a sweep: a word, how far its letters are
/// set apart, back past each other too, and how long it is, less than a
/// second, in hundredths of one.
#[hegel::composite]
fn swept_syllable(tc: &TestCase) -> (String, i16, u32) {
    let letters = tc.draw(gs::from_regex(r"[A-Za-z]{1,6}").fullmatch(true));
    let spacing = tc.draw(gs::integers::<i16>().min_value(-200).max_value(200));
    let length = tc.draw(gs::integers::<u32>().min_value(1).max_value(99));
    (letters, spacing, length)
}

#[hegel::test(test_cases = 30)]
fn a_syllable_sung_part_way_is_swept_as_far_as_its_last_letter_ends_from_its_first(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,36,0,0,2\n",
    );
    let syllables = tc.draw(gs::vecs(swept_syllable()).min_size(1).max_size(4));
    let which = tc.draw(gs::integers::<usize>().max_value(syllables.len() - 1));
    let start: u32 = syllables[..which].iter().map(|(.., length)| length).sum();
    let from: usize = syllables[..which].iter().map(|(word, ..)| word.len()).sum();
    let (word, spacing, length) = &syllables[which];
    let words: String = syllables
        .iter()
        .map(|(word, spacing, length)| format!(r"{{\fsp{spacing}\kf{length}}}{word}"))
        .collect();
    let source = format!("0,0,Default,,0,0,0,,{words}");
    let line = Dialogue::parse(&source);
    let text = parse(line.text, Some((&script, &line))).unwrap();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let place = TextPlace {
        picture,
        framing: None,
        visible: picture,
        area: picture,
        controls_top: None,
        as_shapes: false,
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    // The row, and where it's swept to, `part` of the way through it, if
    // any of it is.
    let mut swept = |part: f64| {
        let mut sung = CueContent {
            texts: vec![text.clone()],
            bitmaps: Vec::new(),
        };
        sung.sing((f64::from(start) + f64::from(*length) * part) / 100.0);
        let marks = cx.add_empty_window().update(|window, _| {
            styled_marks(
                &[&sung.texts[0]],
                1.0,
                &family,
                &place,
                &mut Places::default(),
                window.text_system(),
            )
        });
        match &marks[..] {
            [TextMark::Line { line, .. }] => (line.clone(), None),
            [
                TextMark::Clipped {
                    bounds: sung,
                    inverse: true,
                    marks: rest,
                },
                TextMark::Clipped {
                    bounds,
                    inverse: false,
                    ..
                },
            ] => {
                assert_eq!(sung, bounds, "the rest is outside what's sung");
                let [TextMark::Line { line, .. }] = &rest[..] else {
                    panic!("{} marks still to sing", rest.len());
                };
                (line.clone(), Some(f32::from(bounds.right())))
            }
            _ => panic!("{} marks", marks.len()),
        }
    };
    let (row, quarter) = swept(0.25);
    let (half, three) = (swept(0.5).1, swept(0.75).1);
    cx.quit();
    // From its first letter's start to its last's end, but for what that's
    // set apart by.
    let layout = &row.unwrapped_layout;
    let starts = |at: usize| {
        layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .find(|glyph| glyph.index >= at)
            .map_or(layout.width, |glyph| glyph.position.x)
    };
    let across = f32::from(starts(from + word.len()) - starts(from)) - f32::from(*spacing);
    let slack = 64.0 * f32::EPSILON * f32::from(layout.width).abs().max(640.0);
    match (quarter, half, three) {
        (None, None, None) => assert!(across <= slack, "{across}"),
        (Some(quarter), Some(half), Some(three)) => {
            assert!(across >= -slack, "{across}");
            assert!((half - quarter - across / 4.0).abs() <= slack, "{across}");
            assert!((three - quarter - across / 2.0).abs() <= slack, "{across}");
        }
        _ => panic!("{across}: {quarter:?} {half:?} {three:?}"),
    }
}
