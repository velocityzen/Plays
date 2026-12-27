//! Aligns subtitles with the speech in a sound.
//!
//! Subtitles can be wrong in two ways. If they were timed for another frame
//! rate, they drift further from the video each minute. This happens, for
//! example, when a film is sped up from 24 to 25 frames per second for
//! television. If they were timed for a version that starts earlier or later,
//! they are off by the same time everywhere.
//!
//! [`fit`] therefore looks for a speed and an offset. It tries the ratios
//! between common frame rates, with every offset that the subtitle delay
//! allows. Each combination gets a score, which is high if the lines cover
//! speech and low if they cover other sound. The best one is used only if its
//! score is clearly better than the rest.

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
const MAX_CHANGE: f64 = 1.3;

/// The smallest number of lines that can be aligned. Fewer lines can match
/// speech by chance.
pub const MIN_LINES: usize = 20;

/// The shortest line fitted, in seconds: shorter, it's a sign flashed or
/// a cue of nothing.
const SHORTEST_LINE: f64 = 0.3;
/// The longest line fitted, in seconds: longer, it's a caption held over
/// a scene, or a title.
const LONGEST_LINE: f64 = 10.0;

/// The least of the sound that's speech, to fit to: a hundredth of it.
const MIN_SPEECH: f64 = 0.01;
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

/// The factor for the times of subtitles.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Speed {
    /// The times do not change.
    #[default]
    AsTimed,
    /// The times are converted from one frame rate to another.
    Rates {
        /// The name of the frame rate that the subtitles were timed for, such
        /// as "23.976".
        from: &'static str,
        /// The name of the frame rate of the video.
        to: &'static str,
        /// The factor for the times, which is the rate `from` divided by the
        /// rate `to`.
        ratio: f64,
    },
}

impl Speed {
    /// Returns the factor for the times of the subtitles.
    pub fn ratio(self) -> f64 {
        match self {
            Self::AsTimed => 1.0,
            Self::Rates { ratio, .. } => ratio,
        }
    }

    /// Returns the two frame rates as text for the user, such as "25 → 24
    /// fps".
    ///
    /// Returns `None` for [`Speed::AsTimed`].
    pub fn text(self) -> Option<String> {
        match self {
            Self::AsTimed => None,
            Self::Rates { from, to, .. } => Some(format!("{from} → {to} fps")),
        }
    }
}

/// Returns the speeds that [`fit`] tries, starting with [`Speed::AsTimed`].
///
/// If two pairs of frame rates have the same ratio, the list has only the
/// first pair.
pub fn speeds() -> Vec<Speed> {
    let mut speeds = vec![Speed::AsTimed];
    for (from_rate, from) in RATES {
        for (to_rate, to) in RATES {
            let ratio = from_rate / to_rate;
            let near = (1.0 / MAX_CHANGE..=MAX_CHANGE).contains(&ratio);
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

/// The speed and offset that align subtitles with the speech.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The factor for the times. It is applied before the offset.
    pub speed: Speed,
    /// The time in seconds to add. A negative value shows the subtitles
    /// earlier.
    pub offset: f64,
}

impl Fit {
    /// Returns the time when a line shows that the file has at `time`, both in
    /// seconds.
    pub fn place(&self, time: f64) -> f64 {
        time * self.speed.ratio() + self.offset
    }
}

/// The reason that the alignment of subtitles failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// There are fewer lines than [`MIN_LINES`].
    FewLines,
    /// The sound has too little speech.
    NoSpeech,
    /// No position for the lines is clearly better than the others.
    ///
    /// The subtitles are for another video, or the speech is too hard to
    /// recognize.
    NoMatch,
}

/// Aligns a subtitle track with the speech in an audio track.
///
/// `sound` and `subtitles` each give the path of a file, the index of a
/// stream, and a start time. The start time is where the media starts, in the
/// timestamps of the file. `frame_rate` is used for a subtitle file that gives
/// its times in frames, but does not give a frame rate.
///
/// The lines are read first, because the sound takes longer. If there are too
/// few lines, the sound is not read. The inner result is an [`Unfit`] if the
/// files can be read, but the lines cannot be aligned.
///
/// # Errors
///
/// Returns an error if one of the files cannot be read, or if `stop` becomes
/// `true` before the end.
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
    if lines.len() < MIN_LINES {
        return Ok(Err(Unfit::FewLines));
    }
    let (path, stream, start) = sound;
    let speech = speech::hear(path, stream, start, stop)?;
    Ok(fit(&lines, &speech))
}

/// Finds the speed and offset that align `lines` with `speech`.
///
/// `lines` holds the start and end of each line in seconds, as the file gives
/// them. Lines shorter than 0.3 seconds or longer than 10 seconds are ignored,
/// because they are often signs or titles. The offset is at most
/// [`MAX_SUBTITLE_DELAY`] in each direction.
///
/// # Errors
///
/// Returns an [`Unfit`] if there are too few lines, if there is too little
/// speech, or if no position is clearly the best.
///
/// # Panics
///
/// Can panic if a score in `speech` is NaN. The scores must be from 0 to 1.
pub fn fit(lines: &[(f64, f64)], speech: &Speech) -> Result<Fit, Unfit> {
    let lines: Vec<(f64, f64)> = lines
        .iter()
        .copied()
        .filter(|&(start, end)| (SHORTEST_LINE..=LONGEST_LINE).contains(&(end - start)))
        .collect();
    if lines.len() < MIN_LINES {
        return Err(Unfit::FewLines);
    }
    // A score that's no number, as sound that's none may get, is no speech.
    let scores: Vec<f32> = (speech.scores.iter())
        .map(|&score| if score.is_finite() { score } else { 0.0 })
        .collect();
    let spoken = scores.iter().filter(|&&score| score >= SPEECH).count();
    if (spoken as f64) < scores.len() as f64 * MIN_SPEECH || spoken == 0 {
        return Err(Unfit::NoSpeech);
    }
    // How much more speech than the sound has on the whole is there up to
    // each frame: a span covering speech scores above none, one covering
    // silence below.
    let mean = scores.iter().map(|&score| f64::from(score)).sum::<f64>() / scores.len() as f64;
    let mut ahead = Vec::with_capacity(scores.len() + 1);
    ahead.push(0.0);
    let mut sum = 0.0;
    for &score in &scores {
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
mod samples;
