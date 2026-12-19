//! Plays: where a line is cut short to fit a width: where a cluster of
//! characters starts, as long as it fits with its suffix as drawn (see
//! PLAYS.md).

use crate::{LineLayout, Pixels, SharedString, px};
use collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

/// How many lines cut short are kept before all are let go.
const MAX_CUT_LINES: usize = 1024;

/// A line's widths, as drawn, where it can be cut short.
pub(super) struct Cuts {
    /// What the line ends with, cut short.
    suffix: String,
    /// How wide the whole line is.
    whole: Pixels,
    /// Where each cluster of characters starts, and how wide the line is
    /// cut there with its suffix, its clusters as wide as in the whole line.
    ends: Vec<(usize, Pixels)>,
    /// How wide the line is cut at each start tried, laid out with its
    /// suffix as it's drawn, in which its last letters may take another
    /// shape than in the whole line.
    drawn: HashMap<usize, Pixels>,
}

impl Cuts {
    /// The widths of `line` cut short with `suffix`, as `kept` has them:
    /// laid out again for another suffix than the one kept, and all let
    /// go once as many lines as can be are kept, for a line not among
    /// them.
    pub(super) fn of<'a>(
        kept: &'a mut HashMap<SharedString, Cuts>,
        line: &SharedString,
        suffix: &str,
        layout: &impl Fn(&str) -> LineLayout,
    ) -> &'a mut Cuts {
        if kept.len() >= MAX_CUT_LINES && !kept.contains_key(line) {
            kept.clear();
        }
        let cuts = kept
            .entry(line.clone())
            .or_insert_with(|| Cuts::new(line, suffix, layout));
        if cuts.suffix != suffix {
            *cuts = Cuts::new(line, suffix, layout);
        }
        cuts
    }

    /// Whether the whole line fits `width`, which it does where it is less
    /// than a pixel wider, as boxes are whole pixels.
    pub(super) fn fit_whole(&self, width: Pixels) -> bool {
        self.whole.floor() <= width
    }

    fn new(line: &str, suffix: &str, layout: &impl Fn(&str) -> LineLayout) -> Self {
        let whole = layout(line);
        let suffix_width = if suffix.is_empty() {
            px(0.)
        } else {
            layout(suffix).width
        };
        let ends = cluster_starts(line, &whole)
            .map(|(start, width)| (start, width + suffix_width))
            .collect();
        Self {
            suffix: suffix.into(),
            whole: whole.width,
            ends,
            drawn: HashMap::default(),
        }
    }

    /// Where to cut the line for it to fit `width`: the longest cut that
    /// fits as wide as its clusters are in the whole line, then shorter
    /// while it doesn't fit as drawn, or longer while the next one does.
    pub(super) fn longest_fitting(
        &mut self,
        line: &str,
        width: Pixels,
        layout: &impl Fn(&str) -> LineLayout,
    ) -> usize {
        let mut cut = self
            .ends
            .iter()
            .rposition(|(_, end)| *end <= width)
            .unwrap_or(0);
        while cut > 0 && self.drawn(cut, line, layout) > width {
            cut -= 1;
        }
        while cut + 1 < self.ends.len() && self.drawn(cut + 1, line, layout) <= width {
            cut += 1;
        }
        self.ends.get(cut).map_or(0, |(start, _)| *start)
    }

    fn drawn(&mut self, cut: usize, line: &str, layout: &impl Fn(&str) -> LineLayout) -> Pixels {
        let start = self.ends[cut].0;
        let suffix = &self.suffix;
        *self
            .drawn
            .entry(start)
            .or_insert_with(|| layout(&format!("{}{suffix}", &line[..start])).width)
    }
}

/// Where each cluster of characters in `line` starts, with how wide
/// the line is up to there as `layout` has it whole: each glyph as wide as
/// up to the next one along the line, whichever way the line reads.
fn cluster_starts(line: &str, layout: &LineLayout) -> impl Iterator<Item = (usize, Pixels)> {
    let mut glyphs: Vec<(Pixels, usize)> = layout
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|glyph| (glyph.position.x, glyph.index))
        })
        .collect();
    glyphs.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    let mut widths = vec![px(0.); line.len() + 1];
    for (ix, (x, index)) in glyphs.iter().enumerate() {
        let next = glyphs.get(ix + 1).map_or(layout.width, |(x, _)| *x);
        widths[(*index).min(line.len())] += next - *x;
    }
    let mut width = px(0.);
    let mut counted = 0;
    line.grapheme_indices(true).map(move |(start, _)| {
        for glyph_width in &widths[counted..start] {
            width += *glyph_width;
        }
        counted = start;
        (start, width)
    })
}

#[cfg(test)]
#[path = "tests/cuts.rs"]
mod tests;
