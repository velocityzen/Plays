//! Karaoke sweeps part way through: as far across a syllable as it's sung,
//! its letters, rules and drawings in their fills.

use gpui::{Bounds, Pixels, point, px};

use super::boxes::{background, drawn_mark};
use super::place::{Part, Placed, Run};
use super::project::{Piece, layer};
use super::{Line, swept};
use crate::render::layout::TextMark;

/// Where `line`'s karaoke sweeps are part way through, piece by piece: as
/// far across each sweeping run's first row as it's sung, from the left of
/// its leftmost letter to the right of its rightmost, as libass sweeps it
/// however far back they're set, and a line up and down past it for what
/// letters go over, its letters, underlines and strikethroughs (of those
/// `ruled`) and drawings (of those `placed`) in their fills. `parts` are
/// where its pieces' runs are.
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
            let (top, bottom) = part.row;
            let down = run.row as f32 * height;
            let [from, to] = run.reach;
            let x = left + from;
            let across = (to - from) * singing.part;
            let bounds = Bounds::from_corners(
                point(px(x), px(top + down - height)),
                point(px(x + across), px(bottom + down + height)),
            );
            let mut sung = vec![piece.row(line, sung, (0.0, 0.0))];
            sung.extend(
                ruled
                    .iter()
                    .filter(|(_, ruled)| ruled == run)
                    .map(|&(rule, run)| background(line, rule, run.look.fill)),
            );
            sung.extend(
                placed
                    .iter()
                    .filter(|drawn| {
                        drawn.part == run.part
                            && (run.glyphs[0]..run.glyphs[1]).contains(&drawn.glyph)
                    })
                    .map(|drawn| drawn_mark(line, drawn, (0.0, 0.0), drawn.look.fill)),
            );
            marks.push(TextMark::Clipped {
                bounds,
                inverse: false,
                marks: sung,
            });
        }
    });
    marks
}
