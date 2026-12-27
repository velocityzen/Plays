//! Matching of a captured picture to a frame of the clip.
//!
//! The score of a match is the correlation between the two thumbnails, which
//! is a number from -1 to 1. Changes of brightness and contrast by the player
//! do not change the score. Only the rows of
//! [`COMPARED`](crate::thumb::COMPARED) count.

use crate::metrics::Shown;
use crate::thumb::{COMPARED_CELLS, Thumb};

/// The lowest score at which a picture is accepted as a frame.
///
/// A correct match scores above 0.995, even if the player scales and tone maps
/// the video. Another picture, or a mix of two frames, scores far below this
/// limit.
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

/// A frame that a picture was compared with, and its score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    /// The index of the frame in the clip.
    pub frame: usize,
    /// The score, from -1 to 1. A higher score is a better match.
    pub score: f32,
}

/// The frames of a clip, prepared for the comparison with pictures.
pub struct Matcher {
    vectors: Vec<[f32; COMPARED_CELLS]>,
}

impl Matcher {
    /// Creates a matcher for the frames `thumbs`, in the order of the clip.
    ///
    /// A frame with only one color, such as a black frame, never matches.
    pub fn new<'a>(thumbs: impl IntoIterator<Item = &'a Thumb>) -> Self {
        let vectors = thumbs
            .into_iter()
            .map(|thumb| vector(thumb).unwrap_or([0.0; COMPARED_CELLS]))
            .collect();
        Self { vectors }
    }

    /// Returns the frame with the highest score, even if that score is below
    /// [`MATCHED`].
    ///
    /// If several frames have the same score, the first one is returned.
    /// Returns `None` if the picture has only one color, or if there are no
    /// frames.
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

    /// Returns the index of the frame with the best match, or `None` if no
    /// frame reaches [`MATCHED`].
    pub fn frame(&self, thumb: &Thumb) -> Option<usize> {
        self.frame_near(thumb, None, None)
    }

    /// Returns the index of the frame that the picture shows, or `None` if no
    /// frame reaches [`MATCHED`].
    ///
    /// A clip can have several frames that look the same. The first of these
    /// rules that applies then selects the frame:
    ///
    /// 1. The frame `last`, which was shown before, because the picture did
    ///    not change.
    /// 2. The frame nearest to `expected`.
    /// 3. The frame nearest to `last`.
    /// 4. The frame with the highest score.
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

    /// Returns the index of the frame that the picture shows during playback,
    /// or `None` if no frame reaches [`MATCHED`].
    ///
    /// `due` is the frame that playback must have reached. If several frames
    /// look the same, the result is the one nearest to `due`. In a still shot,
    /// a picture can score slightly higher with a wrong frame by chance, so
    /// the score alone does not decide. If `due` is `None`, the result is the
    /// frame with the highest score.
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

/// Returns `true` if a picture of `a` cannot be distinguished from a picture
/// of `b`. Two frames with only one color also count as alike.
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

/// The frame that a picture is expected to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Expected {
    /// This frame, for example the one at the position of a click.
    Frame(usize),
    /// A frame of a running playback that shows this many frames per second.
    ///
    /// If several frames look the same, the expected one is selected, and not
    /// the last one. This prevents a false result in which the picture stands
    /// still and then skips a frame.
    Moving(f64),
}

/// Matches each captured picture to a frame of the clip.
///
/// `taken` holds the pictures with their times. `expected` returns what a
/// picture at a given time is expected to show, or `None` if this is not
/// known. During playback, the match follows [`Matcher::frame_moving`]. At all
/// other times, it follows [`Matcher::frame_near`].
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
