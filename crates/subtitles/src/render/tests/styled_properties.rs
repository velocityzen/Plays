use gpui::TestAppContext;
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::{Dialogue, Script, parse};

/// Any area a few lines' worth across and down a picture, or off it.
#[hegel::composite]
fn area(tc: &TestCase) -> Area {
    let at = || gs::floats::<f32>().min_value(-100.0).max_value(500.0);
    let (left, top) = (tc.draw(at()), tc.draw(at()));
    let width = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(300.0));
    let height = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0));
    Area {
        top,
        bottom: top + height,
        left,
        right: left + width,
    }
}

#[hegel::test]
fn areas_fitted_in_in_turn_never_overlap(tc: TestCase) {
    let mut used: Vec<Area> = Vec::new();
    for area in tc.draw(gs::vecs(area()).max_size(10)) {
        let up = tc.draw(gs::booleans());
        let clear = !used.iter().any(|other| area.overlaps(*other));
        let at = fit(area, &mut used, up);
        // Only up or down, as it says, only if it has to, and as tall.
        assert_eq!((at.left, at.right), (area.left, area.right));
        assert!(if up {
            at.top <= area.top
        } else {
            at.top >= area.top
        });
        if clear {
            assert_eq!(at, area);
        }
        let (height, now) = (area.bottom - area.top, at.bottom - at.top);
        assert!((height - now).abs() <= height.abs() * 1e-5 + 1e-3);
        assert!(used.contains(&at));
        assert!(used.is_sorted_by(|a, b| a.top <= b.top));
    }
    for (at, area) in used.iter().enumerate() {
        for other in &used[at + 1..] {
            assert!(!area.overlaps(*other), "{area:?} {other:?}");
        }
    }
}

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
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,36,0,0,5\n",
    );
    let runs = tc.draw(gs::vecs(sized_run()).min_size(1).max_size(5));
    // On one row, unwrapped.
    let source = format!(r"0,0,Default,,0,0,0,,{{\q2}}{}", runs.concat());
    let line = Dialogue::parse(&source);
    let Some(text) = parse(line.text, Some((&script, &line))) else {
        return;
    };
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
    let mut found = Vec::new();
    baselines(&marks, &mut found);
    let Some(&first) = found.first() else {
        return;
    };
    for baseline in found {
        assert!((baseline - first).abs() < 1e-3, "{baseline} {first}");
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

#[hegel::test(test_cases = 30)]
fn placed_lines_move_up_with_the_bottom_line_or_stay(tc: TestCase) {
    let script = Script::parse(
        "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, Outline, Shadow, Alignment, MarginV\n\
         Style: Default,Helvetica,36,0,0,2,20\n",
    );
    let big = tc.draw(gs::integers::<u16>().min_value(8).max_value(100));
    let y = tc.draw(gs::integers::<u16>().max_value(360));
    let controls = tc.draw(gs::integers::<u16>().min_value(150).max_value(380));
    let texts: Vec<Text> = [
        format!(r"{{\fs{big}}}Bottom"),
        format!(r"{{\an5\pos(320,{y})}}Placed"),
    ]
    .iter()
    .map(|source| {
        let source = format!("0,0,Default,,0,0,0,,{source}");
        let line = Dialogue::parse(&source);
        parse(line.text, Some((&script, &line))).unwrap()
    })
    .collect();
    let picture = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(640.), px(360.)),
    };
    let mut cx = TestAppContext::with_native_text();
    let family = SharedString::from("Helvetica");
    let mut areas = |controls_top: Option<Pixels>| -> Vec<(f32, f32)> {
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
                TextMark::Line { area, .. } => {
                    Some((f32::from(area.top()), f32::from(area.bottom())))
                }
                _ => None,
            })
            .collect()
    };
    let (still, moved) = (areas(None), areas(Some(px(f32::from(controls)))));
    cx.quit();
    let [(bottom_top, _), (placed_top, placed_bottom)] = still[..] else {
        panic!("{still:?}");
    };
    let lifted = bottom_top - moved[0].0;
    let followed = placed_top - moved[1].0;
    assert!(lifted >= 0.0, "{still:?} {moved:?}");
    if lifted > 0.0 && placed_bottom > bottom_top.min(f32::from(controls)) {
        assert!((followed - lifted).abs() < 1e-3, "{still:?} {moved:?}");
    } else {
        assert_eq!(followed, 0.0, "{still:?} {moved:?}");
    }
}
