//! Subtitles fitted to the sound: the speed and offset that put a track's
//! lines where people speak in it (`speech`). Subtitles timed for a video
//! of another frame rate drift from it as it plays, more each minute, as a
//! film's do once it's sped up from 24 frames a second to 25 for
//! television; those timed for a cut that starts sooner or later are off
//! by as much all through. A speed takes one of the frame rates films and
//! television are made at to another; an offset is up to as far as the
//! subtitles' delay goes, either way. Each is scored by how much speech
//! the lines it places cover and how much else, and the best is taken
//! where it stands out from the rest.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Result;

use super::external::{self, Video};
use super::player::MAX_SUBTITLE_DELAY;
use super::speech::{self, FRAME, Speech};

/// The frame rates films and television are made at, and their names.
const RATES: [(f64, &str); 5] = [
    (24000.0 / 1001.0, "23.976"),
    (24.0, "24"),
    (25.0, "25"),
    (30000.0 / 1001.0, "29.97"),
    (30.0, "30"),
];

/// The most a speed tried takes the subtitles' times from as they are:
/// 23.976 frames a second to 30 is 1.25 times.
const MOST_CHANGE: f64 = 1.3;

/// The fewest lines fitted: a few can be put over speech anywhere.
pub const FEWEST_LINES: usize = 20;

/// The shortest line fitted, in seconds: shorter, it's a sign flashed or
/// a cue of nothing.
const SHORTEST_LINE: f64 = 0.3;
/// The longest line fitted, in seconds: longer, it's a caption held over
/// a scene, or a title.
const LONGEST_LINE: f64 = 10.0;

/// The least of the sound that's speech, to fit to: a hundredth of it.
const LEAST_SPEECH: f64 = 0.01;
/// How likely speech a frame is, at least, to count as speech.
const SPEECH: f32 = 0.5;

/// How far either side of the best offset scores are left out, in
/// seconds, as it's told how far it stands out from the rest: as near as
/// the next line can be.
const PEAK: f64 = 2.0;
/// How many deviations above the rest of the offsets' scores the best is,
/// at least, to be taken.
const STANDS_OUT: f64 = 6.0;

/// The share of the best score the subtitles as they're timed, at their
/// best offset, need to be kept so: another speed is taken only where
/// it's clearly better.
const AS_TIMED: f64 = 0.99;

/// What subtitles' times are multiplied by, to show over the video: as
/// they're timed, or from the frame rate they were timed for to the
/// video's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Speed {
    #[default]
    AsTimed,
    Rates {
        /// The frame rate they were timed for, and the video's, by name.
        from: &'static str,
        to: &'static str,
        /// `from`'s over `to`'s.
        ratio: f64,
    },
}

impl Speed {
    /// What their times are multiplied by.
    pub fn ratio(self) -> f64 {
        match self {
            Self::AsTimed => 1.0,
            Self::Rates { ratio, .. } => ratio,
        }
    }

    /// As a note or the console says it: the frame rate they were timed
    /// for, then the video's, or `None` as they're timed.
    pub fn text(self) -> Option<String> {
        match self {
            Self::AsTimed => None,
            Self::Rates { from, to, .. } => Some(format!("{from} → {to} fps")),
        }
    }
}

/// The speeds tried, as they're timed first: from each frame rate to each
/// other, near enough, but once for each ratio.
pub fn speeds() -> Vec<Speed> {
    let mut speeds = vec![Speed::AsTimed];
    for (from_rate, from) in RATES {
        for (to_rate, to) in RATES {
            let ratio = from_rate / to_rate;
            let near = (1.0 / MOST_CHANGE..=MOST_CHANGE).contains(&ratio);
            let new = speeds
                .iter()
                .all(|speed| (speed.ratio() - ratio).abs() > 1e-9);
            if near && new {
                speeds.push(Speed::Rates { from, to, ratio });
            }
        }
    }
    speeds
}

/// Where subtitles show to be over the speech: at their times multiplied
/// by `speed`'s ratio, `offset` seconds later (negative: sooner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub speed: Speed,
    pub offset: f64,
}

impl Fit {
    /// Where a line timed at `time` shows.
    pub fn place(&self, time: f64) -> f64 {
        time * self.speed.ratio() + self.offset
    }
}

/// Why subtitles weren't fitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// Fewer than `FEWEST_LINES` lines to fit.
    FewLines,
    /// Too little speech in the sound to fit to.
    NoSpeech,
    /// No place for the lines stands out from the rest: they're another
    /// video's, or the speech is too hard to hear.
    NoMatch,
}

/// The speed and offset that put the lines of a subtitle track over the
/// speech of a sound, each given as a stream of a file and where the media
/// starts in it, in its timestamps; a file timed in frames that doesn't
/// say how many a second timed at `frame_rate`'s. The lines are read
/// first, as the sound takes longer: too few, and it's not heard. Fails
/// where either can't be read, or once `stop` is set.
pub fn sync(
    sound: (&Path, usize, f64),
    subtitles: (&Path, usize, f64),
    frame_rate: Option<f64>,
    stop: &AtomicBool,
) -> Result<Result<Fit, Unfit>> {
    let video = Video {
        frame_rate,
        ..Video::default()
    };
    let (path, stream, start) = subtitles;
    let lines = external::lines((path, stream), &video, start, stop)?;
    if lines.len() < FEWEST_LINES {
        return Ok(Err(Unfit::FewLines));
    }
    let (path, stream, start) = sound;
    let speech = speech::hear(path, stream, start, stop)?;
    Ok(fit(&lines, &speech))
}

/// The speed and offset that put `lines`, each its start and end in
/// seconds, as they're timed, over `speech`.
pub fn fit(lines: &[(f64, f64)], speech: &Speech) -> Result<Fit, Unfit> {
    let lines: Vec<(f64, f64)> = lines
        .iter()
        .copied()
        .filter(|&(start, end)| (SHORTEST_LINE..=LONGEST_LINE).contains(&(end - start)))
        .collect();
    if lines.len() < FEWEST_LINES {
        return Err(Unfit::FewLines);
    }
    let scores = &speech.scores;
    let spoken = scores.iter().filter(|&&score| score >= SPEECH).count();
    if (spoken as f64) < scores.len() as f64 * LEAST_SPEECH || spoken == 0 {
        return Err(Unfit::NoSpeech);
    }
    // How much more speech than the sound has on the whole is there up to
    // each frame: a span covering speech scores above none, one covering
    // silence below.
    let mean = scores.iter().map(|&score| f64::from(score)).sum::<f64>() / scores.len() as f64;
    let mut ahead = Vec::with_capacity(scores.len() + 1);
    ahead.push(0.0);
    let mut sum = 0.0;
    for &score in scores {
        sum += f64::from(score) - mean;
        ahead.push(sum);
    }
    let reach = (MAX_SUBTITLE_DELAY / FRAME).round() as i64;
    let tried: Vec<(Speed, Vec<f64>)> = speeds()
        .into_iter()
        .map(|speed| (speed, by_offset(&lines, speed.ratio(), &ahead, reach)))
        .collect();
    let peak = |scores: &[f64]| scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let best = tried
        .iter()
        .map(|(_, scores)| peak(scores))
        .fold(f64::NEG_INFINITY, f64::max);
    let (speed, scores) = tried
        .iter()
        .find(|(speed, scores)| *speed == Speed::AsTimed && peak(scores) >= best * AS_TIMED)
        .or_else(|| tried.iter().find(|(_, scores)| peak(scores) == best))
        .expect("as they're timed is tried");
    let at = scores
        .iter()
        .position(|&score| score == peak(scores))
        .expect("a speed has offsets");
    if !stands_out(scores, at) {
        return Err(Unfit::NoMatch);
    }
    Ok(Fit {
        speed: *speed,
        offset: (at as i64 - reach) as f64 * FRAME,
    })
}

/// The score of each offset, a frame apart, from `reach` frames sooner to
/// as many later, for `lines` at `ratio` times their times: how much more
/// speech than on the whole they cover, as `ahead` sums it.
fn by_offset(lines: &[(f64, f64)], ratio: f64, ahead: &[f64], reach: i64) -> Vec<f64> {
    let last = ahead.len() as i64 - 1;
    let spans: Vec<(i64, i64)> = lines
        .iter()
        .map(|&(start, end)| {
            let frame = |time: f64| (time * ratio / FRAME).round() as i64;
            (frame(start), frame(end))
        })
        .collect();
    (-reach..=reach)
        .map(|offset| {
            spans
                .iter()
                .map(|&(start, end)| {
                    let at = |frame: i64| ahead[(frame + offset).clamp(0, last) as usize];
                    at(end) - at(start)
                })
                .sum()
        })
        .collect()
}

/// Whether the score at `at` is `STANDS_OUT` deviations above the rest,
/// but for those within `PEAK` of it.
fn stands_out(scores: &[f64], at: usize) -> bool {
    let near = (PEAK / FRAME).round() as usize;
    let rest: Vec<f64> = scores
        .iter()
        .enumerate()
        .filter(|&(i, _)| i.abs_diff(at) > near)
        .map(|(_, &score)| score)
        .collect();
    if rest.is_empty() {
        return false;
    }
    let mean = rest.iter().sum::<f64>() / rest.len() as f64;
    let deviation =
        (rest.iter().map(|score| (score - mean).powi(2)).sum::<f64>() / rest.len() as f64).sqrt();
    deviation > 0.0 && (scores[at] - mean) / deviation >= STANDS_OUT
}

#[cfg(test)]
#[path = "tests/fitting.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/fitting_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/fitting_samples.rs"]
pub(crate) mod samples;
