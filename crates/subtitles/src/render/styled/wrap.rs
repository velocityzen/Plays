//! How wide a line's rows go and where it wraps into them, at spaces, as
//! full as they go or as even, and how they line up across where they wrap.

use std::ops::Range;
use std::rc::Rc;

use gpui::{TextAlign, WrappedLine};

use super::shape::starts_cluster;
use crate::cue::{Styled, Wrap};
use crate::render::layout::{TextPlace, lined_up, row_widths};
use crate::render::theme::MIN_WRAP;

/// How wide `styled`'s rows go, `across` pixels a unit of its script: its
/// canvas or the picture, but for its margins, a quarter of the picture at
/// least.
pub(super) fn wrap_width(styled: &Styled, place: &TextPlace, across: f32) -> f32 {
    let visible = f32::from(place.visible.size.width);
    let [left, right, _] = styled.margins;
    match styled.position {
        Some(_) => (styled.canvas.0 - left - right) * across,
        None => visible - (left + right) * across,
    }
    .max(visible * MIN_WRAP)
}

/// How far across rows `fills`, each unwrapped, go from the left of where
/// they're lined up across `width` as `align` says, as libass measures
/// them: from where the leftmost of their letters starts to the furthest
/// any ends, each where the next in its row starts, which is to the left
/// of the first where they're set back further than they're wide. Where
/// they line up if they've no letters.
pub(super) fn extent(fills: &[Rc<WrappedLine>], width: f32, align: TextAlign) -> (f32, f32) {
    fills
        .iter()
        .flat_map(|fill| {
            let left = lined_up(align, width, f32::from(fill.unwrapped_layout.width));
            clusters(fill)
                .into_iter()
                .map(move |[start, end]| (left + start, left + end))
        })
        .reduce(|(left, right), (l, r)| (left.min(l), right.max(r)))
        .unwrap_or_else(|| {
            let at = lined_up(align, width, 0.0);
            (at, at)
        })
}

/// Where each letter of `row`, unwrapped, starts and ends across it, with
/// the marks on it: where the next starts, the last where the row ends.
fn clusters(row: &WrappedLine) -> Vec<[f32; 2]> {
    let layout = &row.unwrapped_layout;
    let mut before = None;
    let mut clusters: Vec<[f32; 2]> = Vec::with_capacity(row.text.len());
    for glyph in layout.runs.iter().flat_map(|run| &run.glyphs) {
        if starts_cluster(&row.text, glyph.index, before) {
            let x = f32::from(glyph.position.x);
            if let Some([_, end]) = clusters.last_mut() {
                *end = x;
            }
            clusters.push([x, f32::from(layout.width)]);
        }
        before = Some(glyph.index);
    }
    clusters
}

/// Where each row of `text` starts and ends in it, in bytes: each of its
/// parts between line breaks, which `parts` are shaped from unwrapped, a
/// row, or rows wrapped at spaces across `width` as `wrap` says.
pub(super) fn rows_of(
    text: &str,
    parts: &[Rc<WrappedLine>],
    width: f32,
    wrap: Wrap,
) -> Vec<Range<usize>> {
    let mut rows = Vec::with_capacity(parts.len());
    let mut start = 0;
    for (part, shaped) in text.split('\n').zip(parts) {
        let layout = &shaped.unwrapped_layout;
        if wrap == Wrap::Never || f32::from(layout.width) <= width {
            rows.push(start..start + part.len());
        } else {
            let words = words(part, layout);
            rows.extend(
                wrapped(&words, width, wrap)
                    .into_iter()
                    .map(|row| start + words[row.start].start..start + words[row.end - 1].end),
            );
        }
        start += part.len() + 1;
    }
    rows
}

/// A word of a part of a line: where it starts and ends in it, in bytes,
/// and how far across it the part's shaped, unwrapped.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Word {
    start: usize,
    end: usize,
    left: f32,
    right: f32,
}

/// The words of `part`, between its spaces, and how far across them
/// `layout`, its shape, goes.
fn words(part: &str, layout: &gpui::LineLayout) -> Vec<Word> {
    let mut edges: Vec<(usize, f32)> = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
        .collect();
    let width = f32::from(layout.width);
    // Letters from right to left are as far across as those before them in
    // the text are wide, as rows are filled in that order.
    if !edges.is_sorted_by_key(|(index, _)| *index) {
        let ends: Vec<f32> = edges
            .iter()
            .skip(1)
            .map(|(_, x)| *x)
            .chain([width])
            .collect();
        for ((_, x), end) in edges.iter_mut().zip(ends) {
            *x = end - *x;
        }
        edges.sort_by_key(|(index, _)| *index);
        let mut across = 0.0;
        for (_, x) in &mut edges {
            across += std::mem::replace(x, across);
        }
    }
    // Where the first glyph from `at` on starts, or the part ends.
    let x = |at: usize| {
        let next = edges.partition_point(|(index, _)| *index < at);
        edges.get(next).map_or(width, |(_, x)| *x)
    };
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in part.char_indices().chain([(part.len(), ' ')]) {
        match (c == ' ', start) {
            (false, None) => start = Some(at),
            (true, Some(from)) => {
                words.push(Word {
                    start: from,
                    end: at,
                    left: x(from),
                    right: x(at),
                });
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// Which of `words` each row has, wrapped across `width` as `wrap` says:
/// as many to a row as fit, or as few rows as that takes, evened.
fn wrapped(words: &[Word], width: f32, wrap: Wrap) -> Vec<Range<usize>> {
    match wrap {
        Wrap::Full | Wrap::Never => filled_from_top(words, width),
        Wrap::Even => evened(words, filled_from_top(words, width), false),
        Wrap::EvenBelow => evened(words, filled_from_bottom(words, width), true),
    }
}

/// How much nearer the same width a word moved must bring two rows: less
/// is how the text system rounds where it puts glyphs, words as wide
/// moving back and forth.
const NEARER: f32 = 1.0 / 64.0;

/// `rows` of `words` evened as libass evens them: a word moved from a row
/// to the one below (or, `below`, up from it) while that brings the two
/// nearer the same width (`NEARER`), so those above (or below) are the
/// wider.
fn evened(words: &[Word], mut rows: Vec<Range<usize>>, below: bool) -> Vec<Range<usize>> {
    let width = |row: &Range<usize>| words[row.end - 1].right - words[row.start].left;
    let mut moved = true;
    while moved {
        moved = false;
        for at in 1..rows.len() {
            let (upper, lower) = (rows[at - 1].clone(), rows[at].clone());
            let (to_upper, to_lower) = if below {
                (upper.start..upper.end + 1, lower.start + 1..lower.end)
            } else {
                (upper.start..upper.end - 1, lower.start - 1..lower.end)
            };
            if to_upper.is_empty() || to_lower.is_empty() {
                continue;
            }
            let apart = (width(&upper) - width(&lower)).abs();
            if (width(&to_upper) - width(&to_lower)).abs() < apart - NEARER {
                (rows[at - 1], rows[at]) = (to_upper, to_lower);
                moved = true;
            }
        }
    }
    rows
}

/// Which of `words` each row has, as many to a row as fit across `width`
/// from the top; a word wider than that is a row of its own.
fn filled_from_top(words: &[Word], width: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    for at in 1..words.len() {
        if words[at].right - words[start].left > width {
            rows.push(start..at);
            start = at;
        }
    }
    rows.push(start..words.len());
    rows
}

/// Which of `words` each row has, as many to a row as fit across `width`
/// from the bottom; a word wider than that is a row of its own.
fn filled_from_bottom(words: &[Word], width: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut end = words.len();
    for at in (0..end.saturating_sub(1)).rev() {
        if words[end - 1].right - words[at].left > width {
            rows.push(at + 1..end);
            end = at + 1;
        }
    }
    rows.push(0..end);
    rows.reverse();
    rows
}

/// The left of each row `line` wraps into, and its width, lined up across
/// `width` from `x` as `align` says, as gpui lines them up.
pub(super) fn rows(line: &WrappedLine, x: f32, width: f32, align: TextAlign) -> Vec<(f32, f32)> {
    row_widths(line)
        .into_iter()
        .map(|row| (x + lined_up(align, width, row), row))
        .collect()
}

#[cfg(test)]
#[path = "tests/wrap.rs"]
mod tests;
