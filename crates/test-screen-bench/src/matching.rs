//! Which frame of the clip a picture shows: its compared cells correlated
//! with each frame's, as vectors of no mean and a length of one, which a
//! player's brightness and contrast leave as they are.

use crate::metrics::Shown;
use crate::thumb::{COMPARED_CELLS, Thumb};

/// How well a picture must correlate with a frame to be taken for it. A
/// frame shown correlates above 0.995 with itself, scaled and tone mapped
/// as a player does; a picture of something else, or half of one frame
/// and half of the next, stays far below.
pub const MATCHED: f32 = 0.9;

/// How much less than the best a frame may correlate and still be taken
/// for the same picture: frames that look the same, as a clip that loops
/// shows again, correlate within it. A picture correlates 0.9985 or more
/// with the frame it shows, at 1× and 2×, where the frames on either side
/// of it, moving, correlate 0.997 or less: a wider margin takes some for
/// the picture showing still, and the next for one passed over.
const ALIKE: f32 = 0.0005;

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

    /// The frame `thumb` is, playing on to `due`: of the frames that look
    /// the same, those it correlates with as well as with the best and
    /// those that look like the best, the one nearest `due`. Frames of a
    /// still shot look like each other, but a picture of one correlates
    /// better with some than others by chance: as the picture plays
    /// through them, it's taken to.
    pub fn frame_moving(&self, thumb: &Thumb, due: Option<usize>) -> Option<usize> {
        let picture = vector(thumb)?;
        let scores: Vec<f32> = self
            .vectors
            .iter()
            .map(|vector| dot(&picture, vector))
            .collect();
        let best =
            (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b]).then(b.cmp(&a)))?;
        if scores[best] < MATCHED {
            return None;
        }
        let Some(due) = due else {
            return Some(best);
        };
        let like = &self.vectors[best];
        (0..scores.len())
            .filter(|&frame| {
                scores[frame] >= scores[best] - ALIKE
                    || dot(&self.vectors[frame], like) >= 1.0 - ALIKE
            })
            .min_by_key(|frame| frame.abs_diff(due))
    }
}

/// Whether frames `a` and `b` look alike, as compared: as like as frames
/// whose pictures can't be told apart, or both flat.
pub fn looks_like(a: &Thumb, b: &Thumb) -> bool {
    match (vector(a), vector(b)) {
        (Some(a), Some(b)) => dot(&a, &b) >= 1.0 - ALIKE,
        (None, None) => true,
        _ => false,
    }
}

fn dot(a: &[f32; COMPARED_CELLS], b: &[f32; COMPARED_CELLS]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// What a picture is expected to show at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Expected {
    /// This frame: where a click landed, say.
    Frame(usize),
    /// The picture moving on this many frames a second, playing: of frames
    /// that look the same, the one it has got to is taken, rather than the
    /// last, lest frames played that look like the one before be taken for
    /// it showing still, and the next for one passed over.
    Moving(f64),
}

/// What the window showed: each picture taken, and when, matched to a
/// frame as [`Matcher::frame_near`] does, from the last matched and what
/// it's `expected` to show at its time; playing, as
/// [`Matcher::frame_moving`] does.
pub fn follow(
    taken: &[(f64, Thumb)],
    matcher: &Matcher,
    expected: impl Fn(f64) -> Option<Expected>,
) -> Vec<Shown> {
    let mut last: Option<(usize, f64)> = None;
    taken
        .iter()
        .map(|(time, thumb)| {
            let frame = match expected(*time) {
                Some(Expected::Moving(rate)) => {
                    let due = last
                        .map(|(frame, at)| frame + (rate * (time - at)).round().max(0.0) as usize);
                    matcher.frame_moving(thumb, due)
                }
                Some(Expected::Frame(frame)) => {
                    matcher.frame_near(thumb, last.map(|(frame, _)| frame), Some(frame))
                }
                None => matcher.frame_near(thumb, last.map(|(frame, _)| frame), None),
            };
            if let Some(frame) = frame {
                last = Some((frame, *time));
            }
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
