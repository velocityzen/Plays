//! How loud sound is to people, and the gain that makes files as loud as one
//! another.

use std::f64::consts::PI;

use crate::CHANNELS;

/// The loudness that files are brought to, in LUFS, as ReplayGain has it.
const TARGET: f32 = -18.0;
/// The most a quiet file is turned up, in decibels: past that, what's heard
/// is its noise.
const MOST: f32 = 12.0;

/// Returns the gain, as a factor, for sound with this loudness in LUFS. It
/// makes all sound equally loud.
///
/// Very quiet sound is made at most 12 dB louder.
pub fn loudness_gain(loudness: f32) -> f32 {
    let decibels = (TARGET - loudness).min(MOST);
    10.0f32.powf(decibels / 20.0)
}

/// How many times a second a block starts, and how many of those steps it
/// lasts.
const STEPS: u32 = 10;
const BLOCK: usize = 4;
/// Blocks quieter than this aren't heard as sound at all, in LUFS.
const SILENCE: f64 = -70.0;
/// Nor do blocks this much quieter than the others say how loud it is, in LU.
const QUIET: f64 = 10.0;

/// Measures the loudness of stereo sound as EBU R 128 does.
///
/// The result is the integrated loudness: one value for the whole sound, which
/// ignores silence and very quiet parts.
///
/// # Examples
///
/// ```
/// use effects::LoudnessMeter;
///
/// let mut meter = LoudnessMeter::new(48_000);
/// let tone = |at: usize| (at as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin();
/// let sound: Vec<f32> = (0..96_000).flat_map(|at| [tone(at), tone(at)]).collect();
/// meter.feed(&sound);
/// // A tone of 1 kHz at full scale in both channels.
/// assert!(meter.loudness().unwrap().abs() < 0.1);
/// ```
pub struct LoudnessMeter {
    /// What a listener hears of each channel: the head's effect, and then
    /// less of the lows.
    weighting: [Filter; 2],
    /// The frames of a step, and those left of this one.
    step: usize,
    left: usize,
    /// The power of this step so far, and of the steps before it, up to a
    /// block's.
    sum: f64,
    steps: [f64; BLOCK],
    filled: usize,
    /// The power of each block that is heard as sound.
    blocks: Vec<f64>,
}

impl LoudnessMeter {
    /// Creates a meter for sound with this sample rate in Hz.
    pub fn new(rate: u32) -> Self {
        let step = (rate / STEPS).max(1) as usize;
        Self {
            weighting: [Filter::head(rate), Filter::lows(rate)],
            step,
            left: step,
            sum: 0.0,
            steps: [0.0; BLOCK],
            filled: 0,
            blocks: Vec::new(),
        }
    }

    /// Measures the next frames of the sound.
    pub fn feed(&mut self, sound: &[f32]) {
        for frame in sound.as_chunks::<CHANNELS>().0 {
            let mut heard = frame.map(|sample| {
                // One that isn't a number would stay in the filters for good.
                if sample.is_finite() {
                    f64::from(sample)
                } else {
                    0.0
                }
            });
            for filter in &mut self.weighting {
                heard = filter.next(heard);
            }
            self.sum += heard.iter().map(|sample| sample * sample).sum::<f64>();
            self.left -= 1;
            if self.left == 0 {
                self.end_step();
            }
        }
    }

    /// Tells the meter that the next sound is from another part of the file.
    pub fn skip(&mut self) {
        for filter in &mut self.weighting {
            filter.past = [[0.0; 2]; CHANNELS];
        }
        self.left = self.step;
        self.sum = 0.0;
        self.filled = 0;
    }

    fn end_step(&mut self) {
        self.steps.rotate_left(1);
        self.steps[BLOCK - 1] = self.sum / self.step as f64;
        self.sum = 0.0;
        self.left = self.step;
        self.filled = (self.filled + 1).min(BLOCK);
        if self.filled == BLOCK {
            let block = mean(&self.steps);
            if loudness(block) > SILENCE {
                self.blocks.push(block);
            }
        }
    }

    /// Returns the loudness of all the sound so far, in LUFS.
    ///
    /// Returns `None` if there was only silence, or less than 0.4 seconds of
    /// sound.
    pub fn loudness(&self) -> Option<f32> {
        if self.blocks.is_empty() {
            return None;
        }
        let quiet = loudness(mean(&self.blocks)) - QUIET;
        let loud: Vec<f64> = (self.blocks.iter().copied())
            .filter(|&block| loudness(block) > quiet)
            .collect();
        Some(loudness(mean(&loud)) as f32)
    }
}

/// The mean of `powers`, of which there are some.
fn mean(powers: &[f64]) -> f64 {
    powers.iter().sum::<f64>() / powers.len() as f64
}

/// The loudness of sound of this power, weighted, in LUFS.
fn loudness(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

/// One stage of the weighting, for each of the channels.
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    past: [[f64; 2]; CHANNELS],
}

impl Filter {
    /// What a head does to the sound around it: more of the highs. ITU-R
    /// BS.1770 gives the filter for 48 kHz, and this is the same one at any
    /// rate.
    fn head(rate: u32) -> Self {
        let q = 0.707_175_236_955_419_6;
        let high = 10.0f64.powf(3.999_843_853_973_347 / 20.0);
        let band = high.powf(0.499_666_774_154_541_6);
        let k = warped(1_681.974_450_955_533, rate);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [
                (high + band * k / q + k * k) / a0,
                2.0 * (k * k - high) / a0,
                (high - band * k / q + k * k) / a0,
            ],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            past: [[0.0; 2]; CHANNELS],
        }
    }

    /// Less of the lows, which are heard as less loud.
    fn lows(rate: u32) -> Self {
        let q = 0.500_327_037_323_877_3;
        let k = warped(38.135_470_876_024_44, rate);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [1.0, -2.0, 1.0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            past: [[0.0; 2]; CHANNELS],
        }
    }

    fn next(&mut self, frame: [f64; CHANNELS]) -> [f64; CHANNELS] {
        let (b, a) = (self.b, self.a);
        let mut out = frame;
        for (sample, past) in out.iter_mut().zip(&mut self.past) {
            let new = *sample - a[0] * past[0] - a[1] * past[1];
            *sample = b[0] * new + b[1] * past[0] + b[2] * past[1];
            *past = [new, past[0]];
        }
        out
    }
}

/// The frequency `hertz` as a filter at `rate` takes it. One the rate is too
/// low for is taken as the highest that it has.
fn warped(hertz: f64, rate: u32) -> f64 {
    (PI * (hertz / f64::from(rate)).min(0.49)).tan()
}

#[cfg(test)]
#[path = "tests/loudness.rs"]
mod tests;
