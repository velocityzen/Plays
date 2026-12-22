//! Karaoke sweeps part way through: as far across a syllable as it's sung,
//! its letters, rules and drawings in their fills.

use gpui::{Bounds, Pixels, point, px};

use super::boxes::{background, drawn_mark};
use super::place::{Part, Placed, Run};
use super::project::{Piece, layer};
use super::{Line, swept};
use crate::render::layout::TextMark;

/// Where `line`'s karaoke sweeps are part way through, piece by piece: as
/// far across each sweeping run's first row as it's sung, and a line up and
/// down past it for what letters go over, its letters, underlines and
/// strikethroughs (of those `ruled`) and drawings (of those `placed`) in
/// their fills. `parts` are where its pieces' runs are.
///
/// As libass sweeps it, it's sung from its leftmost ink, by as much of how
/// far its first letter's start is from its last's end, but for what that's
/// set apart by, as it is through: by nothing, till it's over, where its
/// letters are set back so far that it ends before it starts.
pub(super) fn sweeps(
    line: &Line,
    parts: &[Part],
    pieces: &[Piece],
    (ruled, placed): (&[(Bounds<Pixels>, Run)], &[Placed]),
) -> Vec<TextMark> {
    let height = line.line_height;
    let mut marks = Vec::new();
    layer(pieces, None, &mut marks, |piece, marks| {
        let Some(sung) = &piece.rows.sung else {
            return;
        };
        for run in piece.runs {
            let Some(singing) = run.look.singing().filter(|&singing| swept(singing)) else {
                continue;
            };
            let Some(part) = parts.get(run.part) else {
                continue;
            };
            let Some(&(left, _)) = part.rows.get(run.row).filter(|_| run.first) else {
                continue;
            };
            let across = (run.own_end - run.start) * singing.part;
            if across <= 0.0 {
                continue;
            }
            let ruled = || ruled.iter().filter(|(_, ruled)| ruled == run);
            let placed = || {
                let glyphs = run.glyphs[0]..run.glyphs[1];
                placed
                    .iter()
                    .filter(move |drawn| drawn.part == run.part && glyphs.contains(&drawn.glyph))
            };
            let start = left + run.start;
            let ink = (run.ink.map(|ink| left + ink).into_iter())
                .chain(ruled().map(|(rule, _)| f32::from(rule.left())))
                .chain(placed().map(|drawn| f32::from(drawn.bounds.left())))
                .reduce(f32::min)
                .unwrap_or(start);
            // All there is left of there is sung too, as what its ink's
            // blurred into, but nothing of other runs drawn with it.
            let from = match piece.runs {
                [_] => ink - height,
                _ => ink.min(start),
            };
            let (top, bottom) = part.row;
            let down = run.row as f32 * height;
            let bounds = Bounds::from_corners(
                point(px(from), px(top + down - height)),
                point(px(ink + across), px(bottom + down + height)),
            );
            let mut sung = vec![piece.row(line, sung, (0.0, 0.0))];
            sung.extend(ruled().map(|&(rule, run)| background(line, rule, run.look.fill)));
            sung.extend(placed().map(|drawn| drawn_mark(line, drawn, (0.0, 0.0), drawn.look.fill)));
            marks.push(TextMark::Clipped {
                bounds,
                inverse: false,
                marks: sung,
            });
        }
    });
    marks
}
