//! The pieces a line is drawn in, a part or a run of glyphs each, and
//! the projections those turned, slanted or stretched are drawn
//! through, as libass turns them.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, LineLayout, Pixels, Projection, ShapedRun, TextAlign, WrappedLine, WrappedLineLayout,
    point, px, size,
};

use super::place::{Part, Placed, Run};
use super::{Line, align, blur_of, row};
use crate::cue::Turn;
use crate::render::layout::TextMark;

/// Glyphs of a line drawn together, and what's drawn with them: a part of
/// it, or a run of one whose glyphs are turned, slanted or stretched.
pub(super) struct Piece<'a> {
    pub(super) rows: Rows,
    /// The left of where its rows are lined up, their top, and how wide
    /// they're lined up across, and how.
    from: (f32, f32, f32),
    align: TextAlign,
    /// Its runs of glyphs, of one part.
    pub(super) runs: &'a [Run],
    pub(super) turning: Turning,
    /// Where it's turned about, and the left, top and baseline of its row.
    pivot: (f32, f32),
    row: [f32; 3],
    /// How far below where gpui puts its rows' baseline they're drawn.
    lowered: f32,
    /// How wide its outline is, and how far off its shadow, across and
    /// down, in pixels.
    pub(super) outline: [f32; 2],
    pub(super) shadow: [f32; 2],
}

/// The rows of a piece of a line: in their fill colors, and in their
/// outline and shadow colors, their fills for karaoke sweeps and what
/// they cut out of its outline, if its line has them.
pub(super) struct Rows {
    pub(super) fill: Rc<WrappedLine>,
    pub(super) outline: Option<Rc<WrappedLine>>,
    pub(super) shadow: Option<Rc<WrappedLine>>,
    pub(super) sung: Option<Rc<WrappedLine>>,
    pub(super) cut: Option<Rc<WrappedLine>>,
}

/// How a piece of a line is drawn: as it's laid out, through a projection,
/// or not at all, being behind where it's seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Turning {
    Flat,
    Through(Projection),
    Behind,
}

impl Piece<'_> {
    /// A row of it shaped as `wrapped`, `offset` from where it goes.
    pub(super) fn row(
        &self,
        line: &Line,
        wrapped: &Rc<WrappedLine>,
        (dx, dy): (f32, f32),
    ) -> TextMark {
        let line_height = px(line.line_height);
        let (x, top, width) = self.from;
        TextMark::Line {
            line: wrapped.clone(),
            area: Bounds {
                origin: point(px(x + dx), px(top + dy)),
                size: size(px(width), wrapped.size(line_height).height),
            },
            line_height,
            align: self.align,
            lowered: px(self.lowered),
        }
    }

    /// Whether the `glyph`th glyph of the `part`th part is in it.
    pub(super) fn has(&self, part: usize, glyph: usize) -> bool {
        self.runs
            .iter()
            .any(|run| run.part == part && (run.glyphs[0]..run.glyphs[1]).contains(&glyph))
    }

    /// Those of `placed` drawn in it.
    fn placed<'b>(&self, placed: &'b [Placed]) -> impl Iterator<Item = &'b Placed> {
        placed
            .iter()
            .filter(move |drawn| self.has(drawn.part, drawn.glyph))
    }

    /// Those of `ruled` under or through its runs.
    pub(super) fn ruled<'b>(
        &self,
        ruled: &'b [(Bounds<Pixels>, Run)],
    ) -> impl Iterator<Item = &'b (Bounds<Pixels>, Run)> {
        ruled.iter().filter(move |(_, run)| self.runs.contains(run))
    }

    /// How `drawn`, in it, is drawn: as it is, if it's turned, but slanted
    /// from the drawing's own top, as libass slants it.
    fn drawn(&self, line: &Line, drawn: &Placed) -> Turning {
        match (self.turning, self.runs) {
            (Turning::Through(_), [run]) => {
                let [left, _, baseline] = self.row;
                projection(line, [left, drawn.top, baseline], run, self.pivot)
                    .map_or(Turning::Behind, Turning::Through)
            }
            (turning, _) => turning,
        }
    }

    fn is_shadowed(&self) -> bool {
        self.shadow != [0.0; 2]
    }

    /// How far from where it's drawn its shadow is drawn, `around` that:
    /// as far off as its shadow is, unless that's drawn through its
    /// projection.
    pub(super) fn shadowed(&self, (dx, dy): (f32, f32)) -> (f32, f32) {
        match self.turning {
            Turning::Through(_) => (dx, dy),
            Turning::Flat | Turning::Behind => (dx + self.shadow[0], dy + self.shadow[1]),
        }
    }
}

/// The marks `of` makes for each of `pieces` added to `marks`: as they are
/// for one drawn flat, through its projection for a turned one, and moved
/// as far off after it as its shadow is, if they're its `shadow`; none for
/// one behind, nor a shadow that isn't off it.
pub(super) fn layer(
    pieces: &[Piece],
    shadow: bool,
    marks: &mut Vec<TextMark>,
    mut of: impl FnMut(&Piece, &mut Vec<TextMark>),
) {
    for piece in pieces.iter().filter(|piece| !shadow || piece.is_shadowed()) {
        match piece.turning {
            Turning::Flat => of(piece, marks),
            Turning::Through(_) => {
                let mut turned = Vec::new();
                of(piece, &mut turned);
                turned_as(piece.turning, shadow.then_some(piece.shadow), turned, marks);
            }
            Turning::Behind => {}
        }
    }
}

/// The marks `of` makes for each drawing of `placed` in each of `pieces`
/// added to `marks`, as `layer` adds them, but each through its own
/// projection in a turned piece, slanted from its own top as libass
/// slants it.
pub(super) fn drawings_layer(
    line: &Line,
    (pieces, placed): (&[Piece], &[Placed]),
    shadow: bool,
    marks: &mut Vec<TextMark>,
    mut of: impl FnMut(&Piece, &Placed) -> Vec<TextMark>,
) {
    for piece in pieces.iter().filter(|piece| !shadow || piece.is_shadowed()) {
        for drawn in piece.placed(placed) {
            let turning = piece.drawn(line, drawn);
            let shadow = shadow.then_some(piece.shadow);
            turned_as(turning, shadow, of(piece, drawn), marks);
        }
    }
}

/// `turned` added to `marks`, drawn as `turning` says: as they are,
/// through its projection, moved `shadow` pixels off after it if they're
/// a shadow, or not at all.
fn turned_as(
    turning: Turning,
    shadow: Option<[f32; 2]>,
    turned: Vec<TextMark>,
    marks: &mut Vec<TextMark>,
) {
    match turning {
        Turning::Flat => marks.extend(turned),
        Turning::Through(projection) if !turned.is_empty() => {
            marks.push(TextMark::Transformed {
                projection: shadow.map_or(projection, |by| moved(projection, by)),
                marks: turned,
            });
        }
        Turning::Through(_) | Turning::Behind => {}
    }
}

/// `projection`, then moved `by` across and down.
pub(super) fn moved(mut projection: Projection, [dx, dy]: [f32; 2]) -> Projection {
    let [across, down, w] = &mut projection.matrix;
    for (at, w) in w.iter().enumerate() {
        across[at] += dx * w;
        down[at] += dy * w;
    }
    projection
}

/// The pieces `line`, laid out in `parts`, is drawn in: each part, or if
/// any of its glyphs are turned, slanted, stretched, blurred, or in another
/// font or size, or its runs' outlines aren't all as wide or their shadows
/// as far off, or the runs aren't in the order they're in its text, as gpui
/// colors them in, each run of each, through its projection if it's turned,
/// at its own size if it's sized.
pub(super) fn pieces<'a>(line: &Line, parts: &'a [Part]) -> Vec<Piece<'a>> {
    let sized = line.is_sized();
    let borders = |run: &Run| (line.outline(&run.look), line.shadow(&run.look));
    let mut runs = parts.iter().flat_map(|part| &part.runs);
    let first = runs.clone().next().map(borders);
    let apart = sized
        || runs.any(|run| {
            run.look.turn != Turn::NONE
                || blur_of(line, &run.look).is_some()
                || Some(borders(run)) != first
        })
        || parts
            .iter()
            .any(|part| !part.runs.is_sorted_by_key(|run| run.at));
    let rows = |at: usize, glyphs: Option<([usize; 2], Option<[Pixels; 3]>)>| {
        let row = |rows: &[Rc<WrappedLine>]| {
            rows.get(at).map(|row| match glyphs {
                Some((glyphs, drawn_as)) => only(row, glyphs, drawn_as).0,
                None => Rc::clone(row),
            })
        };
        Some(Rows {
            fill: row(&line.fills)?,
            outline: row(&line.outlines),
            shadow: row(&line.shadows),
            sung: row(&line.sung),
            cut: row(&line.cuts),
        })
    };
    let alignment = align(line.styled.alignment);
    if !apart {
        let (outline, shadow) = first.unwrap_or_default();
        return parts
            .iter()
            .enumerate()
            .filter_map(|(at, part)| {
                Some(Piece {
                    rows: rows(at, None)?,
                    from: (line.origin.0, part.top, line.wrap_width),
                    align: alignment,
                    runs: &part.runs,
                    turning: Turning::Flat,
                    pivot: (0.0, 0.0),
                    row: [0.0; 3],
                    lowered: line.lowered,
                    outline,
                    shadow,
                })
            })
            .collect();
    }
    let pivot = pivot(line);
    let mut pieces = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        for run in &part.runs {
            let (drawn_as, lowered) = if sized {
                let (metrics, lowered) = line.drawn_as(run.sizing);
                (Some(metrics), lowered)
            } else {
                (None, line.lowered)
            };
            let (Some(rows), Some(fill), Some(&(left, _))) = (
                rows(at, Some((run.glyphs, drawn_as))),
                line.fills.get(at),
                part.rows.get(run.row),
            ) else {
                continue;
            };
            let (_, first) = only(fill, [run.glyphs[0], run.glyphs[0]], None);
            let top = part.top + run.row as f32 * line.line_height;
            let row = [left, top, top + line.ascent];
            let turning = if run.look.turn == Turn::NONE {
                Turning::Flat
            } else {
                projection(line, row, run, pivot).map_or(Turning::Behind, Turning::Through)
            };
            let (outline, shadow) = borders(run);
            // As wide as nothing where it ends before it starts, its
            // letters set back further than they're wide, as its rules are.
            pieces.push(Piece {
                rows,
                from: (
                    left + run.start - first,
                    top,
                    (run.end - run.start).max(0.0),
                ),
                align: TextAlign::Left,
                runs: std::slice::from_ref(run),
                turning,
                pivot,
                row,
                lowered,
                outline,
                shadow,
            });
        }
    }
    pieces
}

/// `row` with only its glyphs from the `first`th to before the `end`th,
/// in order, drawn as one row, at the font size and with the ascent and
/// descent of `drawn_as` if it's given, and how far across its layout the
/// first is, or its width if it's past its glyphs.
fn only(
    row: &WrappedLine,
    [first, end]: [usize; 2],
    drawn_as: Option<[Pixels; 3]>,
) -> (Rc<WrappedLine>, f32) {
    let layout = &row.unwrapped_layout;
    let mut glyph = 0;
    let mut start = None;
    let runs = layout
        .runs
        .iter()
        .map(|run| {
            let from = glyph;
            glyph += run.glyphs.len();
            let kept = first.clamp(from, glyph) - from..end.clamp(from, glyph) - from;
            if start.is_none() {
                start = run.glyphs.get(first.wrapping_sub(from));
            }
            ShapedRun {
                font_id: run.font_id,
                glyphs: run.glyphs[kept].to_vec(),
            }
        })
        .filter(|run| !run.glyphs.is_empty())
        .collect();
    let start = start.map_or(f32::from(layout.width), |glyph| f32::from(glyph.position.x));
    let [font_size, ascent, descent] =
        drawn_as.unwrap_or([layout.font_size, layout.ascent, layout.descent]);
    let unwrapped = LineLayout {
        font_size,
        width: layout.width,
        ascent,
        descent,
        runs,
        len: layout.len,
    };
    let mut only = row.clone();
    let wrapped: &mut Arc<WrappedLineLayout> = &mut only;
    *wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(unwrapped),
        wrap_boundaries: Default::default(),
        wrap_width: None,
    });
    (Rc::new(only), start)
}

/// Where `line` is turned about: its `\org` on the picture, else its
/// alignment's point on its text, as libass turns it.
fn pivot(line: &Line) -> (f32, f32) {
    line.about.unwrap_or_else(|| {
        let (x, y) = line.origin;
        let across = x + line.anchor();
        let down = match row(line) {
            0 => y + line.height,
            1 => y + line.height / 2.0,
            _ => y,
        };
        (across, down)
    })
}

/// How far from the eye libass sees a line from, in its script's units
/// down: 20000 of its 64ths of a pixel.
const EYE: f32 = 20000.0 / 64.0;

/// What `run` of `line` is drawn through, turned about `pivot`, as libass
/// draws it: slanted from `top`, its letters' or a drawing's, and its own
/// left, its row's `left` on, as its letters are stretched; turned about
/// its z axis, then x, then y; seen from `EYE` away; its letters stretched
/// as they are. Turned about as far from `pivot` as its shadow is, as
/// libass turns it. Nothing in front of a sixteenth of how far its middle,
/// on its `baseline`, is from the eye shows, and none of it if that's
/// behind.
fn projection(
    line: &Line,
    [left, top, baseline]: [f32; 3],
    run: &Run,
    pivot: (f32, f32),
) -> Option<Projection> {
    let Turn {
        angles,
        slant: [across, down],
        stretch,
    } = run.look.turn;
    let [x, y, z] = angles.map(|degrees| f64::from(degrees).to_radians());
    let (sx, cx) = (-x.sin(), x.cos());
    let (sy, cy) = (y.sin(), y.cos());
    let (sz, cz) = (-z.sin(), z.cos());
    let (slant_x, slant_y) = (
        f64::from(across) * f64::from(stretch),
        f64::from(down) / f64::from(stretch),
    );
    let shadow = line.shadow(&run.look);
    let (px, py) = (
        f64::from(pivot.0 - shadow[0]),
        f64::from(pivot.1 - shadow[1]),
    );
    let (x0, top) = (f64::from(left + run.start), f64::from(top));
    // Across and down from the pivot, slanted, as rows of a matrix of
    // (x, y, 1).
    let x1 = [1.0, slant_x, -px - slant_x * top];
    let y1 = [slant_y, 1.0, -py - slant_y * x0];
    let x2: [f64; 3] = std::array::from_fn(|at| x1[at] * cz - y1[at] * sz);
    let y2: [f64; 3] = std::array::from_fn(|at| x1[at] * sz + y1[at] * cz);
    let y3 = y2.map(|v| v * cx);
    let z3 = y2.map(|v| v * sx);
    let x4: [f64; 3] = std::array::from_fn(|at| x2[at] * cy - z3[at] * sy);
    let z4: [f64; 3] = std::array::from_fn(|at| x2[at] * sy + z3[at] * cy);
    let eye = f64::from(EYE * line.scale.1);
    let w: [f64; 3] = std::array::from_fn(|at| z4[at] / eye + if at == 2 { 1.0 } else { 0.0 });
    let row = |of: [f64; 3], from: f64| -> [f32; 3] {
        std::array::from_fn(|at| (from * w[at] + of[at]) as f32)
    };
    let matrix = [row(x4, px), row(y3, py), w.map(|v| v as f32)];
    let middle = [left + (run.start + run.end) / 2.0, baseline];
    let [g, h, i] = matrix[2];
    let seen = g * middle[0] + h * middle[1] + i;
    (seen > 0.0).then_some(Projection {
        matrix,
        floor: seen / 16.0,
        stretch,
    })
}
