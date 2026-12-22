//! Where lines go, by their alignments and margins or `\pos`, those that
//! collide moved out of each other's way, and where each part of a line,
//! its runs of glyphs, its drawings and its rules go in it.

use std::iter;
use std::sync::Arc;

use gpui::{Bounds, Pixels, TextAlign, WrappedLine, point, px, size};

use super::shape::{CURVE_TOLERANCE, on_picture};
use super::wrap::rows;
use super::{Area, Line, PLAIN, Places, Rules, Sizing, align, row};
use crate::ass::Edge;
use crate::cue::{Look, ScrollDirection, Span};
use crate::render::layout::{TextPlace, lined_up};
use crate::render::theme::ABOVE_CONTROLS;

/// Put each line where its alignment and margins, or `\pos`, say, in
/// the order they're drawn in, by layer, then ReadOrder; then those that
/// collide, on each layer, out of each other's way, where `places` had
/// them if they still can be, and `places` where they go.
pub(super) fn place_lines(lines: &mut [Line], place: &TextPlace, places: &mut Places) {
    lines.sort_by_key(|line| (line.styled.layer, line.styled.read_order));
    for line in lines.iter_mut() {
        line.origin = alone(line, place);
    }
    follow_up(lines, place);
    std::mem::swap(&mut places.now, &mut places.before);
    places.now.clear();
    let mut used = Vec::with_capacity(lines.len());
    for layer in lines.chunk_by_mut(|a, b| a.styled.layer == b.styled.layer) {
        used.clear();
        collide(layer, &places.before, &mut used, &mut places.now);
    }
}

/// Lines placed by `\pos` or `\move` that reach down under the controls,
/// or into where the bottom lines were before they moved up out of their
/// way, moved up as far as those did, the most any did: a karaoke
/// template's effects stay on its line's syllables. None move if no
/// bottom line did.
fn follow_up(lines: &mut [Line], place: &TextPlace) {
    let Some(controls) = place.controls_top else {
        return;
    };
    let (mut lift, mut from) = (0.0_f32, f32::from(controls));
    for line in lines.iter() {
        let by = lifted_by(line, place);
        // A line scrolled up or down isn't placed by its margin.
        let scrolled = line
            .styled
            .scroll
            .as_deref()
            .is_some_and(|scroll| !scroll.direction.is_across());
        if by > 0.0 && !scrolled {
            lift = lift.max(by);
            from = from.min(line.origin.1 + by);
        }
    }
    for line in lines.iter_mut() {
        if line.styled.position.is_some() && line.area().bottom > from {
            line.origin.1 -= lift;
        }
    }
}

/// How far a line at the bottom, placed by its alignment and margins, is
/// moved up out of the way of the controls: a quarter of its font size
/// above them, if it'd be any closer; none for any other.
fn lifted_by(line: &Line, place: &TextPlace) -> f32 {
    let Some(controls) = place.controls_top else {
        return 0.0;
    };
    if line.styled.position.is_some() || row(line) != 0 {
        return 0.0;
    }
    let bottom = f32::from(place.visible.bottom()) - line.styled.margins[2] * line.scale.1;
    (bottom - (f32::from(controls) - line.font_size * ABOVE_CONTROLS)).max(0.0)
}

/// Where a line goes by its alignment and margins, or `\pos`, as if it
/// were the only one, and as far as its Banner or Scroll has moved it
/// one way: the left of where it wraps, and its top.
fn alone(line: &Line, place: &TextPlace) -> (f32, f32) {
    let (x, y) = still(line, place);
    let Some(scroll) = line.styled.scroll.as_deref() else {
        return (x, y);
    };
    let styled = line.styled;
    let (canvas_width, canvas_height) = styled.canvas;
    let video = place.framing.and_then(|framing| framing.pixels());
    let across = |x| on_picture(styled, place, (x, 0.0)).0;
    let down = |y| on_picture(styled, place, (0.0, y)).1;
    // Its rows are lined up as wide as the widest, none narrower than
    // nothing, from where that starts.
    let widths = line.fills.iter().map(|fill| fill.unwrapped_layout.width);
    let widest = widths.map(f32::from).fold(0.0, f32::max);
    let left = lined_up(align(styled.alignment), line.wrap_width, widest);
    let (from, to) = line.extent;
    let [top, bottom] = scroll.between;
    match scroll.direction {
        ScrollDirection::Left => {
            let shift = scroll.shift(canvas_width, video.map(|(width, _)| width));
            (across(canvas_width - shift) - left, y)
        }
        ScrollDirection::Right => {
            let shift = scroll.shift(canvas_width, video.map(|(width, _)| width));
            (across(shift) - (to - from) - left, y)
        }
        ScrollDirection::Up => {
            let shift = scroll.shift(canvas_height, video.map(|(_, height)| height));
            (x, down(bottom - shift))
        }
        ScrollDirection::Down => {
            let shift = scroll.shift(canvas_height, video.map(|(_, height)| height));
            (x, down(top + shift) - line.height)
        }
    }
}

/// Where a line goes by its alignment and margins, or `\pos`, as if it
/// were the only one: the left of where it wraps, and its top.
fn still(line: &Line, place: &TextPlace) -> (f32, f32) {
    let visible = place.visible;
    let (left, top) = (f32::from(visible.left()), f32::from(visible.top()));
    let (width, height) = (
        f32::from(visible.size.width),
        f32::from(visible.size.height),
    );
    let styled = line.styled;
    let (across, down) = line.scale;
    let [margin_left, margin_right, margin_vertical] = styled.margins;
    let (wrap, tall) = (line.wrap_width, line.height);
    let x = match styled.position {
        Some(at) => {
            let (x, _) = on_picture(styled, place, at);
            x - line.anchor()
        }
        None if wrap > width - (margin_left + margin_right) * across => left + (width - wrap) / 2.0,
        None => left + margin_left * across,
    };
    let y = match (styled.position, row(line)) {
        (Some(at), row) => {
            let (_, y) = on_picture(styled, place, at);
            match row {
                0 => y - tall,
                1 => y - tall / 2.0,
                _ => y,
            }
        }
        (None, 0) => top + height - margin_vertical * down - lifted_by(line, place) - tall,
        (None, 1) => top + (height - tall) / 2.0,
        (None, _) => top + margin_vertical * down,
    };
    (x, y)
}

/// `lines` of one layer that collide moved out of each other's way, as
/// libass moves them: those `kept` from before (by ReadOrder, with their
/// heights) where they were, unless they've grown or shrunk or would
/// overlap one there already, then each of the rest past those it would
/// overlap, up from the bottom and down from the top and middle, each with
/// its outlines; where each went, in `used` and added to `placed`. One as
/// wide or as tall as nothing isn't in the way of any.
fn collide(
    lines: &mut [Line],
    kept: &[(i32, f32, Area)],
    used: &mut Vec<Area>,
    placed: &mut Vec<(i32, f32, Area)>,
) {
    // Rounded to whole pixels as libass rounds them.
    let any =
        |Area {
             top,
             bottom,
             left,
             right,
         }: Area| { (right - left + 0.5).trunc() != 0.0 && (bottom - top).trunc() != 0.0 };
    let height = |line: &Line| line.height + line.around[1] + line.around[2];
    for line in lines.iter_mut() {
        line.kept = line
            .styled
            .read_order
            .and_then(|order| kept.iter().find(|(kept, ..)| *kept == order))
            .filter(|(_, was, _)| *was == height(line) && any(line.outlined_area()))
            .map(|&(.., was)| was)
            .filter(|was| !used.iter().any(|used| was.overlaps(*used)));
        used.extend(line.kept);
    }
    used.sort_by(|a, b| a.top.total_cmp(&b.top));
    for line in lines.iter_mut() {
        let area = line.outlined_area();
        if !line.styled.collides || !any(area) {
            continue;
        }
        let area = line.kept.unwrap_or_else(|| fit(area, used, row(line) == 0));
        line.origin.1 = area.top + line.around[1];
        if let Some(order) = line.styled.read_order {
            placed.push((order, height(line), area));
        }
    }
}

/// Where `area` goes to clear the `used` areas, in order from the top, as
/// libass fits it in: down (or `up`) past each in turn from the top (or
/// bottom) that it would still overlap. It's then used too.
fn fit(area: Area, used: &mut Vec<Area>, up: bool) -> Area {
    let height = area.bottom - area.top;
    let mut at = area;
    let mut past = |other: &Area| {
        if at.overlaps(*other) {
            (at.top, at.bottom) = if up {
                (other.top - height, other.top)
            } else {
                (other.bottom, other.bottom + height)
            };
        }
    };
    if up {
        used.iter().rev().for_each(&mut past);
    } else {
        used.iter().for_each(&mut past);
    }
    let index = used.partition_point(|other| other.top <= at.top);
    used.insert(index, at);
    at
}

/// The parts of `line` between its line breaks, lined up as `align` says,
/// one under the other.
pub(super) fn parts(line: &Line, align: TextAlign) -> Vec<Part> {
    let (x, mut y) = line.origin;
    line.fills
        .iter()
        .zip(&line.starts)
        .zip(&line.heights)
        .enumerate()
        .map(|(index, ((fill, &start), &(drop, tall)))| {
            let row = (y, y + tall);
            y += tall;
            let rows = rows(fill, x, line.wrap_width, align);
            let runs = glyph_runs((index, fill), (line, start), &rows);
            Part {
                top: row.0 + drop,
                row,
                rows,
                runs,
            }
        })
        .collect()
}

/// A drawing of a line where it's drawn: its edges, around them, its top
/// as libass slants it, how its span looks, whether that starts in its
/// row, which of the line's parts that is, and which of the part's glyphs,
/// in order, is its space.
pub(super) struct Placed {
    pub(super) edges: Arc<[Edge]>,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) top: f32,
    pub(super) look: Look,
    pub(super) first: bool,
    pub(super) part: usize,
    pub(super) glyph: usize,
}

/// Where `line`'s drawings are drawn, laid out in `parts`: each from where
/// its space starts, as far above the baseline as libass puts it, which
/// is as far as it's tall less how far it's lowered, wherever its points
/// start; those that draw nothing left out.
pub(super) fn placed(line: &Line, parts: &[Part]) -> Vec<Placed> {
    line.drawings
        .iter()
        .filter_map(|sized| {
            let at = sized.drawn.at;
            let index = line
                .starts
                .partition_point(|&start| start <= at)
                .checked_sub(1)?;
            let (fill, part, start) = (
                line.fills.get(index)?,
                parts.get(index)?,
                line.starts[index],
            );
            let &(left, _) = part.rows.first()?;
            let (glyph, pen) = fill
                .unwrapped_layout
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .enumerate()
                .find(|(_, glyph)| glyph.index == at - start)
                .map(|(order, glyph)| (order, left + f32::from(glyph.position.x)))?;
            let baseline = part.top + line.ascent;
            let (across, down) = sized.scale;
            let map = |[x, y]: [f32; 2]| [pen + x * across, baseline + y * down - sized.above];
            let [l, t, r, b] = sized.drawn.drawing.bounds()?;
            let ([l, t], [r, b]) = (map([l, t]), map([r, b]));
            let bounds = Bounds::from_corners(
                point(px(l.min(r)), px(t.min(b))),
                point(px(l.max(r)), px(t.max(b))),
            );
            let mut edges = Vec::new();
            sized.drawn.drawing.edges(map, CURVE_TOLERANCE, &mut edges);
            if edges.is_empty() {
                return None;
            }
            let (look, first) = look_at(&line.text.spans, at, start);
            Some(Placed {
                edges: edges.into(),
                bounds,
                top: baseline - sized.above,
                look,
                first,
                part: index,
                glyph,
            })
        })
        .collect()
}

/// How the span of `spans` that `at` is in looks, and whether it starts
/// in a part of their line from `start` on.
fn look_at(spans: &[Span], at: usize, start: usize) -> (Look, bool) {
    let mut end = 0;
    for span in spans {
        let from = end;
        end += span.len;
        if at < end {
            return (span.look.unwrap_or(PLAIN), from >= start);
        }
    }
    (PLAIN, true)
}

/// A part of a line between line breaks, laid out: the top of its
/// letters, the top and bottom of its row, its rows' lefts and widths, and
/// its runs of glyphs that look the same.
pub(super) struct Part {
    pub(super) top: f32,
    pub(super) row: (f32, f32),
    pub(super) rows: Vec<(f32, f32)>,
    pub(super) runs: Vec<Run>,
}

/// Glyphs in a row of a part that look the same: the part and row, which
/// of the part's glyphs they are, in order, from the first to past the
/// last, where the first is in the part's text, in bytes, where they start
/// and end from its left, where the last ends on its own, where the
/// leftmost of their ink is, if any has any, how they look and are sized,
/// and whether their span starts in the part. They end where the next run
/// starts, as far as the last is set apart from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Run {
    pub(super) part: usize,
    pub(super) row: usize,
    pub(super) glyphs: [usize; 2],
    pub(super) at: usize,
    pub(super) start: f32,
    pub(super) end: f32,
    pub(super) own_end: f32,
    pub(super) ink: Option<f32>,
    pub(super) look: Look,
    pub(super) sizing: Sizing,
    pub(super) first: bool,
}

/// The runs of glyphs in each of the `rows` of a part of `line`, the
/// `index`th, that look and are sized the same, the part from `start` in
/// its text.
fn glyph_runs(
    (index, part): (usize, &WrappedLine),
    (line, start): (&Line, usize),
    rows: &[(f32, f32)],
) -> Vec<Run> {
    let mut runs = glyphs((index, part), (line, start), rows);
    runs.dedup_by(|glyph, run| {
        let alike = (run.row, run.look, run.sizing, run.first)
            == (glyph.row, glyph.look, glyph.sizing, glyph.first);
        if alike {
            run.end = glyph.end;
            run.own_end = glyph.own_end;
            run.ink = run.ink.into_iter().chain(glyph.ink).reduce(f32::min);
            run.glyphs[1] = glyph.glyphs[1];
        }
        alike
    });
    runs
}

/// Each glyph of a part of `line`, the `index`th, from `start` in its
/// text, as a run of its own: its row, where it starts and ends in it, and
/// ends on its own, where its ink is, how its span looks and is sized, and
/// whether that starts in the part.
pub(super) fn glyphs(
    (index, part): (usize, &WrappedLine),
    (line, start): (&Line, usize),
    rows: &[(f32, f32)],
) -> Vec<Run> {
    let layout = &part.unwrapped_layout;
    let count = layout.runs.iter().map(|run| run.glyphs.len()).sum();
    let mut glyphs: Vec<Run> = Vec::with_capacity(count);
    let mut boundaries = part.wrap_boundaries().iter().peekable();
    let (mut row, mut row_start) = (0, 0.0);
    let sizings = line
        .sizings
        .iter()
        .copied()
        .chain(iter::repeat(Sizing::LINE));
    let spans: Vec<_> = line
        .text
        .spans
        .iter()
        .zip(sizings)
        .scan(0, |end, (span, sizing)| {
            let first = *end >= start;
            *end += span.len;
            Some((*end, (span.look.unwrap_or(PLAIN), sizing, first)))
        })
        .collect();
    let own_widths = line.glyph_widths.get(index).map_or(&[][..], Vec::as_slice);
    let inks = line.inks.get(index).map_or(&[][..], Vec::as_slice);
    for (run_ix, run) in layout.runs.iter().enumerate() {
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            if boundaries
                .next_if(|wrap| (wrap.run_ix, wrap.glyph_ix) == (run_ix, glyph_ix))
                .is_some()
            {
                row += 1;
                row_start = f32::from(glyph.position.x);
            }
            // Not always one after the last glyph's: letters from right to
            // left are in order from the last.
            let at = start + glyph.index;
            let span = spans.get(spans.partition_point(|&(end, _)| end <= at));
            let (look, sizing, first) =
                span.map_or((PLAIN, Sizing::LINE, true), |&(_, looks)| looks);
            let x = f32::from(glyph.position.x) - row_start;
            let order = glyphs.len();
            let end = rows.get(row).map_or(x, |&(_, width)| width);
            glyphs.push(Run {
                part: index,
                row,
                glyphs: [order, order + 1],
                at: glyph.index,
                start: x,
                end,
                own_end: end,
                ink: inks.get(order).copied().flatten().map(|ink| x + ink),
                look,
                sizing,
                first,
            });
        }
    }
    // Each but a row's last ends where the next starts.
    for at in 1..glyphs.len() {
        let next = glyphs[at];
        let glyph = &mut glyphs[at - 1];
        if glyph.row == next.row {
            glyph.end = next.start;
            glyph.own_end = next.start;
        }
    }
    // On its own, one set apart ends as far on as it's wide.
    for (glyph, width) in glyphs.iter_mut().zip(own_widths) {
        glyph.own_end = glyph.start + width;
    }
    glyphs
}

/// Where the underlines and strikethroughs of a part of `line`, the
/// `index`th, go: across each of its glyphs that have them, as wide as it
/// is on its own, as libass draws them, those of a run that touch as one;
/// centred on their font's underline and halfway up its x-height at their
/// size, as thick as its underline; and the runs they're of. Drawings have
/// none.
pub(super) fn rule_bounds(
    (index, wrapped): (usize, &WrappedLine),
    part: &Part,
    line: &Line,
) -> Vec<(Bounds<Pixels>, Run)> {
    let rules = |run: &Run| run.look.underline || run.look.strikeout;
    let Some(&start) = line
        .starts
        .get(index)
        .filter(|_| part.runs.iter().any(rules))
    else {
        return Vec::new();
    };
    let glyphs = glyphs((index, wrapped), (line, start), &part.rows);
    // Where gpui puts its baseline, or, its runs each drawn on it at their
    // own size, its line's.
    let baseline = if line.is_sized() {
        line.ascent
    } else {
        let layout = &wrapped.unwrapped_layout;
        let (ascent, descent) = (f32::from(layout.ascent), f32::from(layout.descent));
        (line.line_height - ascent - descent) / 2.0 + ascent + line.lowered
    };
    let mut bounds = Vec::new();
    for run in part.runs.iter().filter(|run| rules(run)) {
        let Some(&(left, _)) = part.rows.get(run.row) else {
            continue;
        };
        let across = under(&glyphs[run.glyphs[0]..run.glyphs[1]], |glyph| {
            let at = start + glyph.at;
            line.drawings.iter().any(|sized| sized.drawn.at == at)
        });
        let (face, font_size) = line.sized(run.sizing);
        let Rules {
            underline,
            strikeout,
            thickness,
        } = face.rules.at(font_size);
        let top = part.top + run.row as f32 * line.line_height;
        let lines = [
            (run.look.underline, baseline + underline),
            (run.look.strikeout, baseline - strikeout),
        ];
        for (_, middle) in lines.into_iter().filter(|(on, _)| *on) {
            bounds.extend(across.iter().map(|&[from, to]| {
                let rule = Bounds {
                    origin: point(px(left + from), px(top + middle - thickness / 2.0)),
                    size: size(px(to - from), px(thickness)),
                };
                (rule, *run)
            }));
        }
    }
    bounds
}

/// How far apart, in pixels, two rules at most are that touch: how far off
/// where a glyph starts is from where the one before ends as they're added
/// up.
const TOUCHING: f32 = 1.0 / 64.0;

/// From where to where across the rules of `glyphs` go, those that are
/// `drawn` as drawings left out: each from its start to its own end, if
/// that's past it, those that touch joined.
fn under(glyphs: &[Run], drawn: impl Fn(&Run) -> bool) -> Vec<[f32; 2]> {
    let mut across: Vec<[f32; 2]> = glyphs
        .iter()
        .filter(|glyph| glyph.own_end > glyph.start && !drawn(glyph))
        .map(|glyph| [glyph.start, glyph.own_end])
        .collect();
    across.sort_by(|[a, _], [b, _]| a.total_cmp(b));
    across.dedup_by(|[from, to], [_, end]| {
        let touching = *from <= *end + TOUCHING;
        if touching {
            *end = end.max(*to);
        }
        touching
    });
    across
}

#[cfg(test)]
#[path = "tests/place_properties.rs"]
mod properties;
