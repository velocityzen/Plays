//! The pauses in a sound, which a player can play faster.

use std::ops::Range;

use crate::CHANNELS;

/// How many times a second the level of the sound is measured.
const STEPS: u32 = 100;
/// The shortest pause, in seconds. People make shorter ones all the time, and a
/// picture that is faster for each of them is hard to watch.
const SHORTEST: f64 = 0.5;
/// How much of a pause is left out at either end, in seconds: a word starts and
/// ends more quietly than it goes on.
const KEPT: f64 = 0.15;
/// How much quieter than the loud parts of the sound a pause is, in decibels.
const BELOW: f32 = 35.0;
/// Quieter than the first of these, all sound is a pause, and louder than the
/// second, none is, in decibels below full scale.
const PAUSES: (f32, f32) = (-60.0, -40.0);
/// How loud the loud parts are before any is heard, in decibels.
const AT_FIRST: f32 = -20.0;
/// How fast a loud part is forgotten while it's no longer as loud, in decibels
/// a second.
const FORGOTTEN: f32 = 1.0;
/// Sound that starts this far from where the sound before it ended, in seconds,
/// is another part of the file.
const APART: f64 = 0.05;

/// Finds the pauses in a stereo sound while it is decoded.
///
/// A pause is a part of at least half a second that is much quieter than the
/// loud parts of the sound, so the noise of a room is also a pause. A short part
/// at both ends of each pause does not count, so that no word is cut.
///
/// # Examples
///
/// ```
/// use effects::Pauses;
///
/// let tone = |at: usize| 0.2 * (at as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin();
/// // Two seconds of silence, and then a tone.
/// let mut sound = vec![0.0; 2 * 96_000];
/// sound.extend((0..48_000).flat_map(|at| [tone(at), tone(at)]));
///
/// let found = Pauses::new().hear(10.0, &sound, 48_000);
/// assert_eq!(found.len(), 1);
/// assert!((found[0].start - 10.15).abs() < 0.001);
/// assert!((found[0].end - 11.85).abs() < 0.001);
/// ```
pub struct Pauses {
    rate: u32,
    /// The time where the sound heard so far ends.
    to: Option<f64>,
    /// The frames of this step so far, and their power.
    frames: u32,
    power: f64,
    /// How loud the loud parts are, in decibels.
    loud: f32,
    /// Where it became quiet, if it is.
    since: Option<f64>,
    /// How far the pause it is in was told.
    told: Option<f64>,
}

impl Default for Pauses {
    fn default() -> Self {
        Self::new()
    }
}

impl Pauses {
    /// Creates a finder that has heard no sound.
    pub fn new() -> Self {
        Self {
            rate: 0,
            to: None,
            frames: 0,
            power: 0.0,
            loud: AT_FIRST,
            since: None,
            told: None,
        }
    }

    /// Hears the next interleaved stereo samples, and returns the pauses that
    /// they show, as times in seconds.
    ///
    /// `from` is the time of the first sample, and `rate` is in Hz. A long pause
    /// comes in parts, each of which starts where the one before it ends. A part
    /// can start before `from`.
    ///
    /// If `from` is not where the sound before it ended, for example after a
    /// seek, no pause goes on across it.
    pub fn hear(&mut self, from: f64, sound: &[f32], rate: u32) -> Vec<Range<f64>> {
        let goes_on = self.to.is_some_and(|to| (from - to).abs() < APART);
        if !goes_on || rate != self.rate {
            self.rate = rate;
            self.frames = 0;
            self.power = 0.0;
            self.sounds();
        }
        let step = (rate / STEPS).max(1);
        let mut found = Vec::new();
        let (frames, _) = sound.as_chunks::<CHANNELS>();
        let time = |frames: usize| from + frames as f64 / f64::from(rate);
        for (index, frame) in frames.iter().enumerate() {
            for sample in frame.iter().filter(|sample| sample.is_finite()) {
                self.power += f64::from(*sample).powi(2);
            }
            self.frames += 1;
            if self.frames >= step {
                self.end_step(time(index + 1), &mut found);
            }
        }
        self.to = Some(time(frames.len()));
        found
    }

    /// A step ends at `end`: what it adds to the pauses goes to `found`.
    fn end_step(&mut self, end: f64, found: &mut Vec<Range<f64>>) {
        let mean = self.power / f64::from(self.frames) / CHANNELS as f64;
        let level = 10.0 * mean.log10() as f32;
        let start = end - f64::from(self.frames) / f64::from(self.rate);
        self.frames = 0;
        self.power = 0.0;
        if level >= (self.loud - BELOW).clamp(PAUSES.0, PAUSES.1) {
            self.loud = level.max(self.loud - FORGOTTEN / STEPS as f32);
            self.sounds();
            return;
        }
        let since = *self.since.get_or_insert(start);
        if end - since < SHORTEST {
            return;
        }
        let from = self.told.unwrap_or(since + KEPT);
        let to = end - KEPT;
        self.told = Some(to);
        match found.last_mut() {
            Some(last) if last.end == from => last.end = to,
            _ => found.push(from..to),
        }
    }

    /// It's no pause, or no longer.
    fn sounds(&mut self) {
        self.since = None;
        self.told = None;
    }
}

#[cfg(test)]
#[path = "tests/pauses.rs"]
mod tests;
