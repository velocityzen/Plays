use gpui::{TestAppContext, TextRun, px};

use super::*;
use crate::render::styled::tests::FONT;

/// `count` words, each 10 across, 2 apart.
fn spaced(count: usize) -> Vec<Word> {
    (0..count)
        .map(|at| Word {
            start: at * 5,
            end: at * 5 + 4,
            left: at as f32 * 12.0,
            right: at as f32 * 12.0 + 10.0,
        })
        .collect()
}

#[test]
fn rows_are_as_full_as_they_go_or_as_even() {
    let words = spaced(7);
    assert_eq!(wrapped(&words, 64.0, Wrap::Full), [0..5, 5..7]);
    assert_eq!(wrapped(&words, 64.0, Wrap::Even), [0..4, 4..7]);
    assert_eq!(wrapped(&words, 64.0, Wrap::EvenBelow), [0..3, 3..7]);
    for wrap in [Wrap::Full, Wrap::Even, Wrap::EvenBelow] {
        // All in a row, if they fit or there's just one.
        let one = |rows: Vec<Range<usize>>| (rows.len(), rows.first().cloned());
        assert_eq!(
            one(wrapped(&words, 82.0, wrap)),
            (1, Some(0..7)),
            "{wrap:?}"
        );
        assert_eq!(
            one(wrapped(&words[..1], 5.0, wrap)),
            (1, Some(0..1)),
            "{wrap:?}"
        );
    }
    // Evened down a row at a time, as libass evens them.
    let words = spaced(30);
    let counts =
        |rows: Vec<Range<usize>>| rows.iter().map(ExactSizeIterator::len).collect::<Vec<_>>();
    assert_eq!(counts(wrapped(&words, 96.0, Wrap::Full)), [8, 8, 8, 6]);
    assert_eq!(counts(wrapped(&words, 96.0, Wrap::Even)), [8, 8, 7, 7]);
    assert_eq!(counts(wrapped(&words, 96.0, Wrap::EvenBelow)), [7, 7, 8, 8]);
    // A word wider than a row is one of its own.
    let mut words = spaced(3);
    words[1].right = 200.0;
    words[2].left = 202.0;
    words[2].right = 210.0;
    for wrap in [Wrap::Full, Wrap::Even, Wrap::EvenBelow] {
        assert_eq!(wrapped(&words, 50.0, wrap), [0..1, 1..2, 2..3], "{wrap:?}");
    }
}

#[test]
fn words_as_wide_are_evened_as_if_placed_exactly() {
    // Where the text system puts each, off by a little rounding.
    let mut words = spaced(30);
    for (at, word) in words.iter_mut().enumerate() {
        let off = [0.0, 0.0005, -0.0003, 0.0002][at % 4];
        word.left += off;
        word.right += off * 0.5;
    }
    let counts =
        |rows: Vec<Range<usize>>| rows.iter().map(ExactSizeIterator::len).collect::<Vec<_>>();
    assert_eq!(counts(wrapped(&words, 96.0, Wrap::Even)), [8, 8, 7, 7]);
    assert_eq!(counts(wrapped(&words, 96.0, Wrap::EvenBelow)), [7, 7, 8, 8]);
    for width in [80.0, 84.0, 90.0, 120.0] {
        let even = counts(wrapped(&words, width, Wrap::Even));
        let below = counts(wrapped(&words, width, Wrap::EvenBelow));
        assert!(
            even.is_sorted_by(|a, b| a >= b) && below.is_sorted(),
            "{width}: {even:?} {below:?}"
        );
    }
}

#[test]
fn a_word_moves_for_rows_a_little_nearer_not_for_rounding() {
    // Two rows, the lower narrower: the word moved down brings them a
    // fifth of a pixel nearer.
    let mut words = spaced(3);
    words[2].right = 33.9;
    assert_eq!(wrapped(&words, 22.0, Wrap::Even), [0..1, 1..3]);
    // A thousandth of one is rounding.
    words[2].right = 33.9995;
    assert_eq!(wrapped(&words, 22.0, Wrap::Even), [0..2, 2..3]);
}

#[test]
fn words_are_between_spaces_as_far_across_as_their_glyphs_go() {
    let mut cx = TestAppContext::with_native_text();
    let part = "ab  c\u{a0}d";
    let shaped = cx.add_empty_window().update(|window, _| {
        let run = TextRun {
            len: part.len(),
            font: gpui::font(FONT),
            color: gpui::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut lines = window
            .text_system()
            .shape_text(part.into(), px(20.), &[run], None, None)
            .unwrap();
        lines.remove(0)
    });
    cx.quit();
    let layout = &shaped.unwrapped_layout;
    let x = |index: usize| {
        let glyph = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .find(|glyph| glyph.index == index);
        f32::from(glyph.unwrap().position.x)
    };
    assert_eq!(
        words(part, layout),
        [
            Word {
                start: 0,
                end: 2,
                left: x(0),
                right: x(2)
            },
            Word {
                start: 4,
                end: part.len(),
                left: x(4),
                right: f32::from(layout.width)
            }
        ]
    );
    assert!(x(0) < x(2) && x(2) < x(4));
}

#[test]
fn rows_without_letters_go_no_way_from_where_they_line_up() {
    let mut cx = TestAppContext::with_native_text();
    let rows = cx.add_empty_window().update(|window, _| {
        let run = |len: usize| TextRun {
            len,
            font: gpui::font(FONT),
            color: gpui::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text("\nHAM".into(), px(20.), &[run(4)], None, None)
            .unwrap()
            .into_iter()
            .map(Rc::new)
            .collect::<Vec<_>>()
    });
    cx.quit();
    let wide = f32::from(rows[1].unwrapped_layout.width);
    for (align, at) in [
        (TextAlign::Left, 0.0),
        (TextAlign::Center, 100.0),
        (TextAlign::Right, 200.0),
    ] {
        assert_eq!(extent(&rows[..1], 200.0, align), (at, at));
        // Beside one with letters, only those.
        let (left, right) = extent(&rows, 200.0, align);
        assert!((right - left - wide).abs() < 1e-3, "{left}..{right}");
        assert!((left - at * (200.0 - wide) / 200.0).abs() < 1e-3, "{left}");
    }
}
