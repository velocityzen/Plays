//! A line's shadow and outline, as copies of its text around itself, as
//! one shape each, or as boxes behind its runs, and the box behind the
//! whole of a line of BorderStyle 4.

use std::f32::consts::TAU;
use std::iter;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Bounds, Pixels, WrappedLine, point, px, rgba, size};

use super::place::{Part, Placed, Run, glyphs};
use super::project::{Piece, Rows, Turning, drawings_layer, layer, moved};
use super::{Line, PLAIN, carried, cut_of, outline_of};
use crate::render::layout::TextMark;
use crate::render::theme::{OUTLINE_RING, OUTLINE_RINGS};

/// Copies of a text drawn around itself, `across` and `down` from it at
/// most, in rings close enough together that nothing shows between them.
fn ring([across, down]: [f32; 2]) -> Vec<(f32, f32)> {
    let widest = across.max(down);
    if widest <= 0.0 {
        return Vec::new();
    }
    let rings = (widest / OUTLINE_RING).ceil().clamp(1.0, OUTLINE_RINGS);
    let mut offsets = Vec::new();
    for ring in 1..=rings as usize {
        let part = ring as f32 / rings;
        let steps = if widest * part <= 2.0 { 8 } else { 16 };
        offsets.extend((0..steps).map(|step| {
            let angle = TAU * step as f32 / steps as f32;
            (across * part * angle.cos(), down * part * angle.sin())
        }));
    }
    offsets
}

/// `line`'s shadow and outline, apart, as copies of its text, rules and
/// drawings (`placed`), as gpui draws them, piece by piece: its outline in rings
/// around them, its shadow off them, around them too where it's opaque,
/// once where it's see-through so it doesn't darken where copies would
/// overlap: each piece's as wide and as far off as its own are.
pub(super) fn copies(
    line: &Line,
    pieces: &[Piece],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> [Vec<TextMark>; 2] {
    let fill = |bounds, color| background(line, bounds, color);
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    let opaque = line
        .text
        .spans
        .iter()
        .all(|span| span.look.unwrap_or(PLAIN).shadow & 0xff == 0xff);
    // Where a piece's shadow is drawn.
    let around = |piece: &Piece| {
        let rings = if opaque {
            ring(piece.outline)
        } else {
            Vec::new()
        };
        let around = iter::once((0.0, 0.0)).chain(rings);
        around
            .map(|offset| piece.shadowed(offset))
            .collect::<Vec<_>>()
    };
    layer(pieces, true, &mut shadows, |piece, marks| {
        if let Some(shadow) = &piece.rows.shadow {
            let around = around(piece).into_iter();
            marks.extend(around.map(|offset| piece.row(line, shadow, offset)));
        }
    });
    if !line.shadows.is_empty() {
        drawings_layer(
            line,
            (pieces, placed),
            true,
            &mut shadows,
            |piece, drawn| {
                let around = around(piece).into_iter();
                around
                    .map(|offset| drawn_mark(line, drawn, offset, drawn.look.shadow))
                    .collect()
            },
        );
        layer(pieces, true, &mut shadows, |piece, marks| {
            let grown = if opaque { piece.outline } else { [0.0; 2] };
            let (dx, dy) = piece.shadowed((0.0, 0.0));
            marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                fill(grow(bounds, grown) + point(px(dx), px(dy)), run.look.shadow)
            }));
        });
    }
    layer(pieces, false, &mut outlines, |piece, marks| {
        if let Some(outline) = &piece.rows.outline {
            let ring = ring(piece.outline).into_iter();
            marks.extend(ring.map(|offset| piece.row(line, outline, offset)));
        }
    });
    if !line.outlines.is_empty() {
        drawings_layer(
            line,
            (pieces, placed),
            false,
            &mut outlines,
            |piece, drawn| {
                let color = outline_of(&drawn.look, drawn.first);
                let ring = ring(piece.outline).into_iter();
                ring.map(|offset| drawn_mark(line, drawn, offset, color))
                    .collect()
            },
        );
        layer(pieces, false, &mut outlines, |piece, marks| {
            if piece.outline != [0.0; 2] {
                marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                    fill(
                        grow(bounds, piece.outline),
                        outline_of(&run.look, run.first),
                    )
                }));
            }
        });
    }
    [shadows, outlines]
}

/// `line`'s shadow and outline, each one shape, or one for each of its
/// pieces in a row whose outlines are as wide: its shadow, of its outlined
/// letters, rules and drawings (`placed`), as far off as each piece's is;
/// its outline, around them, cut out under them where they're filled with
/// a color that isn't opaque (`cut_of`); each piece by piece.
pub(super) fn shapes(
    line: &Line,
    pieces: &[Piece],
    ruled: &[(Bounds<Pixels>, Run)],
    placed: &[Placed],
) -> [Vec<TextMark>; 2] {
    type Rowed = fn(&Rows) -> Option<&Rc<WrappedLine>>;
    let all =
        |pieces: &[Piece],
         shadow: bool,
         rows: Rowed,
         rule: &dyn Fn(Run) -> u32,
         drawing: &dyn Fn(&Placed) -> u32| {
            let off = |piece: &Piece| match shadow {
                true => piece.shadowed((0.0, 0.0)),
                false => (0.0, 0.0),
            };
            let mut marks = Vec::new();
            layer(pieces, shadow, &mut marks, |piece, marks| {
                marks.extend(rows(&piece.rows).map(|row| piece.row(line, row, off(piece))));
            });
            layer(pieces, shadow, &mut marks, |piece, marks| {
                let (dx, dy) = off(piece);
                marks.extend(piece.ruled(ruled).map(|&(bounds, run)| {
                    background(line, bounds + point(px(dx), px(dy)), rule(run))
                }));
            });
            drawings_layer(
                line,
                (pieces, placed),
                shadow,
                &mut marks,
                |piece, drawn| vec![drawn_mark(line, drawn, off(piece), drawing(drawn))],
            );
            marks
        };
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    for pieces in pieces.chunk_by(|one, next| one.outline == next.outline) {
        let grown = pieces[0].outline;
        if !line.shadows.is_empty() {
            let marks = all(
                pieces,
                true,
                |rows| rows.shadow.as_ref(),
                &|run| run.look.shadow,
                &|drawn| drawn.look.shadow,
            );
            if !marks.is_empty() {
                shadows.push(TextMark::Shape {
                    marks,
                    grown,
                    cut: Vec::new(),
                });
            }
        }
        if grown != [0.0; 2] {
            outlines.push(TextMark::Shape {
                marks: all(
                    pieces,
                    false,
                    |rows| rows.outline.as_ref(),
                    &|run| outline_of(&run.look, run.first),
                    &|drawn| outline_of(&drawn.look, drawn.first),
                ),
                grown,
                cut: if line.cuts.is_empty() {
                    Vec::new()
                } else {
                    all(
                        pieces,
                        false,
                        |rows| rows.cut.as_ref(),
                        &|run| cut_of(&run.look, run.first),
                        &|drawn| cut_of(&drawn.look, drawn.first),
                    )
                },
            });
        }
    }
    [shadows, outlines]
}

/// `drawn` filled in `color`, `offset` from where it's drawn.
pub(super) fn drawn_mark(
    line: &Line,
    drawn: &Placed,
    (dx, dy): (f32, f32),
    color: u32,
) -> TextMark {
    let edges = if (dx, dy) == (0.0, 0.0) {
        Arc::clone(&drawn.edges)
    } else {
        drawn
            .edges
            .iter()
            .map(|edge| edge.map(|[x, y]| [x + dx, y + dy]))
            .collect()
    };
    TextMark::Shaped {
        edges,
        inverse: false,
        marks: vec![background(
            line,
            drawn.bounds + point(px(dx), px(dy)),
            color,
        )],
    }
}

/// A box `bounds` in `color`.
pub(super) fn background(line: &Line, bounds: Bounds<Pixels>, color: u32) -> TextMark {
    TextMark::Background {
        bounds,
        radius: px(0.),
        color: rgba(carried(line.ycbcr, color)).into(),
    }
}

/// The shadows and boxes of a line of BorderStyle 3, apart, laid out in
/// `parts`, piece by piece: through a turned piece's
/// projection, each shadow its own shadow off after it. See-through ones of
/// a color are one shape `as_shapes`, so they're no darker where they
/// overlap.
pub(super) fn box_marks(
    line: &Line,
    parts: &[Part],
    pieces: &[Piece],
    as_shapes: bool,
) -> [Vec<TextMark>; 2] {
    let boxes = boxes(line, parts);
    let (across, down) = line.borders;
    let (mut shadows, mut outlines) = (Vec::new(), Vec::new());
    for piece in pieces {
        let ours = |run: &Run| piece.has(run.part, run.glyphs[0]);
        for &(bounds, run) in boxes.iter().filter(|(_, run)| ours(run)) {
            let marked = |marks: &mut Vec<(u32, TextMark)>, color, [dx, dy]: [f32; 2]| {
                let marked = |bounds| background(line, bounds, color);
                let mark = match piece.turning {
                    Turning::Flat => marked(bounds + point(px(dx), px(dy))),
                    Turning::Through(projection) => TextMark::Transformed {
                        projection: moved(projection, [dx, dy]),
                        marks: vec![marked(bounds)],
                    },
                    Turning::Behind => return,
                };
                marks.push((color, mark));
            };
            let [dx, dy] = run.look.shadow_offset;
            if [dx, dy] != [0.0; 2] {
                marked(&mut shadows, run.look.shadow, [dx * across, dy * down]);
            }
            marked(&mut outlines, outline_of(&run.look, run.first), [0.0; 2]);
        }
    }
    [shadows, outlines].map(|marks| {
        if as_shapes {
            once(marks)
        } else {
            marks.into_iter().map(|(_, mark)| mark).collect()
        }
    })
}

/// `marks`, each with its color, those of each see-through color as one
/// shape, where the first of them is.
fn once(marks: Vec<(u32, TextMark)>) -> Vec<TextMark> {
    let mut colors: Vec<(u32, Vec<TextMark>)> = Vec::with_capacity(marks.len());
    for (color, mark) in marks {
        let see_through = (1..0xff).contains(&(color & 0xff));
        match colors
            .iter_mut()
            .find(|(of, _)| see_through && *of == color)
        {
            Some((_, marks)) => marks.push(mark),
            None => colors.push((color, vec![mark])),
        }
    }
    colors
        .into_iter()
        .flat_map(|(_, marks)| match marks.len() {
            1 => marks,
            _ => vec![TextMark::Shape {
                marks,
                grown: [0.0; 2],
                cut: Vec::new(),
            }],
        })
        .collect()
}

/// `bounds` grown by `across` and `down` on each side.
pub(super) fn grow(bounds: Bounds<Pixels>, [across, down]: [f32; 2]) -> Bounds<Pixels> {
    Bounds {
        origin: bounds.origin - point(px(across), px(down)),
        size: bounds.size + size(px(2.0 * across), px(2.0 * down)),
    }
}

/// A box behind each run of `line`'s glyphs that have outlines or shadows, as
/// far out as its outline is wide across and down, a pixel at least, and how it
/// looks. Each glyph's box is as tall as its
/// letters are big, from its face's win ascent above the baseline, and, as in
/// VSFilter, it and how far out it reaches are as much bigger again as its
/// line's letters are scaled, and as much wider again as they're stretched,
/// from where it starts and from its top.
fn boxes(line: &Line, parts: &[Part]) -> Vec<(Bounds<Pixels>, Run)> {
    let (across, down) = line.borders;
    let scale = line.styled.scale;
    let mut boxes: Vec<(Bounds<Pixels>, Run)> = Vec::new();
    let pieces = line.fills.iter().zip(&line.starts).zip(parts).enumerate();
    for (at, ((fill, &start), part)) in pieces {
        let begun = boxes.len();
        for glyph in glyphs((at, fill), (line, start), &part.rows) {
            let look = glyph.look;
            if look.outline_width == [0.0; 2] && look.shadow_offset == [0.0; 2] {
                continue;
            }
            let Some(&(left, _)) = part.rows.get(glyph.row) else {
                continue;
            };
            let [beside, pad] = look.outline_width;
            let stretch = look.turn.stretch;
            let (beside, pad) = (
                (beside * across * scale * stretch).max(1.0),
                (pad * down * scale).max(1.0),
            );
            let top = part.top + glyph.row as f32 * line.line_height;
            let x = left + glyph.start;
            // A drawing's as wide and tall as it is, as libass boxes it.
            let drawn = line
                .drawings
                .iter()
                .find(|sized| sized.drawn.at == start + glyph.at);
            let (right, top, bottom) = match drawn {
                Some(sized) => {
                    let baseline = top + line.ascent;
                    (
                        x + sized.advance,
                        baseline - sized.above,
                        baseline + sized.below,
                    )
                }
                // As high as its face's win ascent at its size, as tall as
                // its size.
                None => {
                    let (face, font_size) = line.sized(glyph.sizing);
                    let top = top + (line.ascent - font_size * face.metrics[2]);
                    (
                        x + (glyph.end - glyph.start) * scale * stretch,
                        top,
                        top + line.line_height * glyph.sizing.scale * scale,
                    )
                }
            };
            // One that ends before it starts, what follows its letter set
            // back further than that's wide, runs from its end to its
            // start, as VSFilter and libass fill it.
            let (start, end) = (x - beside, right + beside);
            let bounds = Bounds::from_corners(
                point(px(start.min(end)), px(top - pad)),
                point(px(start.max(end)), px(bottom + pad)),
            );
            let ours = boxes.len() > begun;
            match boxes.last_mut() {
                Some((united, run))
                    if ours
                        && (run.look, run.first) == (look, glyph.first)
                        && (bounds.top(), bounds.bottom()) == (united.top(), united.bottom())
                        && bounds.left() <= united.right()
                        && united.left() <= bounds.right() =>
                {
                    *united = Bounds::from_corners(
                        point(united.left().min(bounds.left()), united.top()),
                        point(united.right().max(bounds.right()), united.bottom()),
                    );
                }
                _ => boxes.push((bounds, glyph)),
            }
        }
    }
    boxes
}

/// The box behind the whole of a line of BorderStyle 4: around its text
/// with its outlines, as far out as its last look's shadow is across and down
/// where that's past 0, in its shadow's color; none if that's no wider
/// than nothing, its letters set back further than they're wide.
pub(super) fn back(line: &Line) -> Option<(Bounds<Pixels>, u32)> {
    let look = line
        .text
        .spans
        .iter()
        .rev()
        .find_map(|span| span.look)
        .unwrap_or(PLAIN);
    let area = line.outlined_area();
    let (across, down) = line.borders;
    let [x, y] = look.shadow_offset;
    let bounds = Bounds::from_corners(
        point(px(area.left), px(area.top)),
        point(px(area.right), px(area.bottom)),
    );
    let back = grow(bounds, [(x * across).max(0.0), (y * down).max(0.0)]);
    (back.size.width > px(0.0)).then_some((back, look.shadow))
}

#[cfg(test)]
#[path = "tests/boxes.rs"]
mod tests;
