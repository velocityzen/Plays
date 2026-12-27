//! The frequency spectrum of the sound that a player plays, for a
//! visualization.
//!
//! [`Heard`] keeps the last samples that the mixer played. [`Spectrum`]
//! calculates the loudness of each frequency band in them.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::audio::{AtomicF32, SOURCE_CHANNELS};

/// The number of bands of a spectrum.
///
/// The first band has the lowest frequencies. The frequency grows by the same
/// factor from each band to the next.
pub const BANDS: usize = 32;
/// The pitches in the middle of the lowest band and the highest, in Hz.
const PITCHES: [f32; 2] = [45., 14_000.];

/// The samples a spectrum is made of, a power of two: 43 ms of them, enough
/// to tell the lowest bands apart, at `RATE`.
const LOOK: usize = 2048;
/// The rate the samples are taken at, about: at twice as much, each is of
/// two of the sound's.
const RATE: u32 = 48_000;
/// Samples kept, a power of two: a look at 192 kHz, and what's played but
/// yet to be heard.
const KEPT: usize = 1 << 15;

/// How loud a band is at 0 and at 1, in dB, for a pitch at `EVEN`.
const LOUDNESS: [f32; 2] = [-54., -10.];
/// How much more a band counts for each octave its pitch is above `EVEN`,
/// in dB, and less below it: music is quieter the higher it is, and each
/// band moves about as much as the others.
const TILT: f32 = 2.;
const EVEN: f32 = 500.;

/// The last samples that the mixer played of a sound, with both channels mixed
/// into one.
///
/// The mixer writes and another thread reads at the same time, and neither
/// waits for the other. A read during a write can return a mix of old and new
/// samples. This is good enough for a visualization.
pub struct Heard {
    samples: Box<[AtomicF32]>,
    /// How many were kept, ever: where the next goes, around `samples`.
    end: AtomicUsize,
    /// How many of the last are played but yet to be heard.
    on_its_way: AtomicUsize,
}

impl Default for Heard {
    fn default() -> Self {
        Self {
            samples: (0..KEPT).map(|_| AtomicF32::new(0.)).collect(),
            end: AtomicUsize::new(0),
            on_its_way: AtomicUsize::new(0),
        }
    }
}

impl Heard {
    /// Keep `played`, as interleaved as sources are. The mixer does, on the
    /// output's thread: it neither allocates nor waits.
    pub(super) fn keep(&self, played: &[f32]) {
        let mut end = self.end.load(Ordering::Relaxed);
        for frame in played.as_chunks::<SOURCE_CHANNELS>().0 {
            let sample = frame.iter().sum::<f32>() / SOURCE_CHANNELS as f32;
            self.samples[end % KEPT].store(sample);
            end = end.wrapping_add(1);
        }
        self.end.store(end, Ordering::Release);
    }

    /// What's kept from now on is heard `latency` seconds later, at `rate`.
    pub(super) fn heard_in(&self, latency: f64, rate: u32) {
        let frames = (latency.max(0.) * f64::from(rate)) as usize;
        self.on_its_way.store(frames, Ordering::Relaxed);
    }

    /// The `into` samples heard last, each the average of `step` of them.
    fn last(&self, step: usize, into: usize) -> impl Iterator<Item = f32> + '_ {
        let reach = step * into;
        let later = (self.on_its_way.load(Ordering::Relaxed)).min(KEPT.saturating_sub(reach));
        let end = self.end.load(Ordering::Acquire).wrapping_sub(later);
        let start = end.wrapping_sub(reach);
        (0..into).map(move |at| {
            let of = (0..step).map(|k| start.wrapping_add(at * step + k) % KEPT);
            of.map(|k| self.samples[k].load()).sum::<f32>() / step as f32
        })
    }
}

/// A calculator for spectrums, which uses a fast Fourier transform.
///
/// It keeps its tables and buffers between calls, so use one for many calls.
pub struct Spectrum {
    /// How much each sample counts: the ones in the middle the most, so
    /// that where a look starts and ends makes no sound of its own.
    window: Vec<f32>,
    /// The turns of a circle, half of it, that parts are turned by.
    turns: Vec<[f32; 2]>,
    parts: Vec<[f32; 2]>,
}

impl Default for Spectrum {
    fn default() -> Self {
        let turn = |at: usize| TAU * at as f32 / LOOK as f32;
        Self {
            window: (0..LOOK).map(|at| 0.5 - 0.5 * turn(at).cos()).collect(),
            turns: (0..LOOK / 2)
                .map(|at| [turn(at).cos(), -turn(at).sin()])
                .collect(),
            parts: vec![[0.; 2]; LOOK],
        }
    }
}

impl Spectrum {
    /// Returns the loudness of each band of the sound that is heard now, from
    /// 0.0 to 1.0.
    ///
    /// `rate` is the sample rate that `heard` was played at, in Hz. `volume`
    /// is a factor for the samples.
    pub fn bands(&mut self, heard: &Heard, rate: u32, volume: f32) -> [f32; BANDS] {
        let step = (rate / RATE).max(1);
        let samples = heard.last(step as usize, LOOK);
        for ((part, sample), weight) in self.parts.iter_mut().zip(samples).zip(&self.window) {
            *part = [sample * volume * weight, 0.];
        }
        transform(&mut self.parts, &self.turns);
        let bin = rate as f32 / step as f32 / LOOK as f32;
        std::array::from_fn(|band| {
            let power = self.power(
                pitch(band as f32 - 0.5) / bin,
                pitch(band as f32 + 0.5) / bin,
            );
            let tilt = TILT * (pitch(band as f32) / EVEN).log2();
            let loudness = 10. * power.max(f32::MIN_POSITIVE).log10() + tilt;
            let [silent, full] = LOUDNESS;
            ((loudness - silent) / (full - silent)).clamp(0., 1.)
        })
    }

    /// How much power the parts from `from` to `to` have, a sine of 1's
    /// being 1. Closer together than parts are, it's as much as there is
    /// between the two parts next to them. None past what the rate has.
    fn power(&self, from: f32, to: f32) -> f32 {
        let power = |at: usize| {
            let [re, im] = if at < LOOK / 2 {
                self.parts[at]
            } else {
                [0.; 2]
            };
            // The window lets through half of a sine, which is two parts:
            // the other is past the middle.
            (re * re + im * im) * (4. / LOOK as f32).powi(2)
        };
        let (first, last) = (from.ceil() as usize, to.ceil() as usize);
        if last > first + 1 {
            return (first..last).map(power).sum();
        }
        let middle = (from + to) / 2.;
        let (at, between) = (middle as usize, middle.fract());
        power(at) * (1. - between) + power(at + 1) * between
    }
}

/// The pitch in the middle of `band`, in Hz.
fn pitch(band: f32) -> f32 {
    let [lowest, highest] = PITCHES;
    lowest * (highest / lowest).powf(band / (BANDS - 1) as f32)
}

/// `parts`, samples, a power of two of them, as the sines they add up to:
/// a fast Fourier transform (Cooley and Tukey's), in place. `turns` are
/// those of half a circle, as many as half the parts.
fn transform(parts: &mut [[f32; 2]], turns: &[[f32; 2]]) {
    let count = parts.len();
    let unused = usize::BITS - count.trailing_zeros();
    for at in 1..count {
        let to = at.reverse_bits() >> unused;
        if at < to {
            parts.swap(at, to);
        }
    }
    let mut half = 1;
    while half < count {
        for both in parts.chunks_exact_mut(2 * half) {
            let (first, second) = both.split_at_mut(half);
            let turns = turns.iter().step_by(count / (2 * half));
            for ((a, b), [cos, sin]) in first.iter_mut().zip(second).zip(turns) {
                let turned = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                *b = [a[0] - turned[0], a[1] - turned[1]];
                *a = [a[0] + turned[0], a[1] + turned[1]];
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
#[path = "tests/spectrum.rs"]
mod tests;
