//! Which frame of the clip a picture shows: its compared cells correlated
//! with each frame's, as vectors of no mean and a length of one, which a
//! player's brightness and contrast leave as they are.

use crate::metrics::Shown;
use crate::thumb::{COMPARED_CELLS, Thumb};

/// How well a picture must correlate with a frame to be taken for it. A
/// frame shown correlates above 0.98 with itself, scaled and tone mapped
/// as a player does; a picture of something else, or half of one frame
/// and half of the next, stays far below.
pub const MATCHED: f32 = 0.9;

/// How much less than the best a frame may correlate and still be taken
/// for the same picture: frames that look the same, as a clip that loops
/// shows again, correlate within it.
const ALIKE: f32 = 0.002;

/// A picture's spread, in grey levels, below which it's taken for flat,
/// as a black frame is: it matches every frame alike, so none.
const FLAT: f32 = 0.5;

/// The frame a picture is, and how well it correlates with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    pub frame: usize,
    pub score: f32,
}

/// A clip's frames, ready to be matched against.
pub struct Matcher {
    vectors: Vec<[f32; COMPARED_CELLS]>,
}

impl Matcher {
    /// The frames `thumbs`, in order; a flat one matches nothing.
    pub fn new<'a>(thumbs: impl IntoIterator<Item = &'a Thumb>) -> Self {
        let vectors = thumbs
            .into_iter()
            .map(|thumb| vector(thumb).unwrap_or([0.0; COMPARED_CELLS]))
            .collect();
        Self { vectors }
    }

    /// The frame `thumb` correlates with best, where it isn't flat; the
    /// first of those that correlate as well.
    pub fn best(&self, thumb: &Thumb) -> Option<Match> {
        let picture = vector(thumb)?;
        let mut best: Option<Match> = None;
        for (frame, vector) in self.vectors.iter().enumerate() {
            let score = picture.iter().zip(vector).map(|(a, b)| a * b).sum();
            if best.is_none_or(|best| score > best.score) {
                best = Some(Match { frame, score });
            }
        }
        best
    }

    /// The frame `thumb` is, where it correlates well enough with one.
    pub fn frame(&self, thumb: &Thumb) -> Option<usize> {
        self.frame_near(thumb, None, None)
    }

    /// The frame `thumb` is, where it correlates well enough with one. Of
    /// frames that look the same: `last`, the frame shown before, if it's
    /// one of them, as the picture hasn't changed; else the one nearest
    /// `expected`, where it's known; else the one nearest `last`; else the
    /// first.
    pub fn frame_near(
        &self,
        thumb: &Thumb,
        last: Option<usize>,
        expected: Option<usize>,
    ) -> Option<usize> {
        let picture = vector(thumb)?;
        let scores: Vec<f32> = self
            .vectors
            .iter()
            .map(|vector| picture.iter().zip(vector).map(|(a, b)| a * b).sum())
            .collect();
        let best = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if best < MATCHED {
            return None;
        }
        let alike = |frame: &usize| scores[*frame] >= best - ALIKE;
        let nearest = |to: usize| {
            (0..scores.len())
                .filter(alike)
                .min_by_key(|frame| frame.abs_diff(to))
        };
        if let Some(last) = last.filter(alike) {
            return Some(last);
        }
        match expected.or(last) {
            Some(to) => nearest(to),
            None => (0..scores.len())
                .filter(alike)
                .max_by(|&a, &b| scores[a].total_cmp(&scores[b]).then(b.cmp(&a))),
        }
    }
}

/// What the window showed: each picture taken, and when, matched to a
/// frame as [`Matcher::frame_near`] does, from the last matched and the
/// frame `expected` at its time.
pub fn follow(
    taken: &[(f64, Thumb)],
    matcher: &Matcher,
    expected: impl Fn(f64) -> Option<usize>,
) -> Vec<Shown> {
    let mut last = None;
    taken
        .iter()
        .map(|(time, thumb)| {
            let frame = matcher.frame_near(thumb, last, expected(*time));
            last = frame.or(last);
            Shown { time: *time, frame }
        })
        .collect()
}

/// `thumb`'s compared cells less their mean, scaled to a length of one;
/// none where it's flat.
fn vector(thumb: &Thumb) -> Option<[f32; COMPARED_CELLS]> {
    let cells = thumb.compared();
    let mean = cells.iter().map(|&cell| f32::from(cell)).sum::<f32>() / COMPARED_CELLS as f32;
    let mut vector = [0.0; COMPARED_CELLS];
    for (value, &cell) in vector.iter_mut().zip(cells) {
        *value = f32::from(cell) - mean;
    }
    let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if length / (COMPARED_CELLS as f32).sqrt() < FLAT {
        return None;
    }
    for value in &mut vector {
        *value /= length;
    }
    Some(vector)
}

#[cfg(test)]
#[path = "tests/matching.rs"]
mod tests;
