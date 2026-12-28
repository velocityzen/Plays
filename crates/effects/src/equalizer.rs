//! The equalizer: ten bands, an octave apart, each made louder or quieter.

use std::f64::consts::PI;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ramp::Ramp;

/// The number of bands of the equalizer.
pub const BANDS: usize = 10;
/// The middle of each band, in Hz.
pub const BAND_FREQUENCIES: [f32; BANDS] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];
/// The most that a band can be made louder or quieter, in decibels.
pub const MAX_BAND_GAIN: f32 = 12.0;

/// How wide a band is: an octave.
const Q: f64 = std::f64::consts::SQRT_2;
/// How long a change takes, in seconds: longer than the lowest band goes on
/// sounding by itself.
const TURN: f64 = 0.05;
/// The highest frequency that a rate has a band at, as a part of the rate:
/// closer to half of it, a band bends out of shape.
const HIGHEST: f64 = 0.45;

/// The gain of each band of the equalizer in decibels, from the lowest band to
/// the highest.
///
/// Each gain is a number from -[`MAX_BAND_GAIN`] to [`MAX_BAND_GAIN`], in steps
/// of 0.1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bands([f32; BANDS]);

impl Bands {
    /// The bands that leave the sound as it is.
    pub const FLAT: Self = Self([0.0; BANDS]);

    /// Creates the bands with these gains in decibels.
    ///
    /// Each one is rounded to 0.1 dB and limited to [`MAX_BAND_GAIN`]. One that
    /// is not a number becomes 0.
    pub fn new(gains: [f32; BANDS]) -> Self {
        Self(gains.map(|gain| {
            if gain.is_nan() {
                return 0.0;
            }
            // Never -0, which reads as a gain.
            (gain.clamp(-MAX_BAND_GAIN, MAX_BAND_GAIN) * 10.0).round() / 10.0 + 0.0
        }))
    }

    /// Returns the gain of each band in decibels.
    pub fn gains(&self) -> [f32; BANDS] {
        self.0
    }

    /// Returns these bands, but the band at `index` with the gain `gain` in
    /// decibels.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not below [`BANDS`].
    pub fn with_gain(self, index: usize, gain: f32) -> Self {
        let mut gains = self.0;
        gains[index] = gain;
        Self::new(gains)
    }

    /// Returns `true` if no band changes the sound.
    pub fn is_flat(&self) -> bool {
        *self == Self::FLAT
    }
}

impl Serialize for Bands {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // As tenths of an f64, so that 3.3 is never 3.299999952316284.
        let gains = self.0.map(|gain| (f64::from(gain) * 10.0).round() / 10.0);
        gains.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Bands {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <[f32; BANDS]>::deserialize(deserializer).map(Self::new)
    }
}

/// The equalizer of a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    /// Whether the bands change the sound.
    pub on: bool,
    /// The bands. They are kept while the equalizer is off.
    pub bands: Bands,
}

impl Equalizer {
    /// Returns the bands that change the sound: flat ones if the equalizer is
    /// off.
    pub fn heard(&self) -> Bands {
        if self.on {
            self.bands
        } else {
            Bands::default()
        }
    }
}

/// The filters of an equalizer, which fade from the bands before to new ones.
pub(crate) struct Filters<const N: usize> {
    rate: f64,
    now: Bank<N>,
    before: Bank<N>,
    /// How much of what's heard is of the bank now, the rest of the one before.
    part: Ramp,
    turn: usize,
}

impl<const N: usize> Filters<N> {
    pub(crate) fn new(rate: u32) -> Self {
        let flat = Bank::new(Bands::default(), f64::from(rate));
        Self {
            rate: f64::from(rate),
            now: flat.clone(),
            before: flat,
            part: Ramp::new(1.0),
            turn: (f64::from(rate) * TURN) as usize,
        }
    }

    /// Change the sound as `bands` say from here on, at once if it `starts`. On
    /// its way to others, it gets there first.
    pub(crate) fn go_to(&mut self, bands: Bands, starts: bool) {
        if self.now.bands == bands || !(starts || self.part.is_settled()) {
            return;
        }
        if self.is_off() {
            // It heard nothing meanwhile.
            self.now.reset();
        }
        // It goes on from what the filters hold, not from silence.
        let new = self.now.with_bands(bands, self.rate);
        self.before = std::mem::replace(&mut self.now, new);
        self.part = Ramp::new(if starts { 1.0 } else { 0.0 });
        self.part.go_to(1.0, self.turn);
    }

    /// Nothing is left of the sound before.
    pub(crate) fn reset(&mut self) {
        self.now.reset();
        self.part = Ramp::new(1.0);
    }

    /// It leaves the sound as it is.
    pub(crate) fn is_off(&self) -> bool {
        self.part.is_settled() && self.now.bands.is_flat()
    }

    pub(crate) fn next(&mut self, frame: [f32; N]) -> [f32; N] {
        let settled = self.part.is_settled();
        let part = f64::from(self.part.next());
        let frame = frame.map(f64::from);
        let mut now = self.now.next(frame);
        if !settled {
            for (now, before) in now.iter_mut().zip(self.before.next(frame)) {
                *now = before + (*now - before) * part;
            }
        }
        now.map(|sample| sample as f32)
    }
}

/// A filter for each band, one after another.
#[derive(Clone)]
struct Bank<const N: usize> {
    bands: Bands,
    filters: [Filter<N>; BANDS],
}

impl<const N: usize> Bank<N> {
    fn new(bands: Bands, rate: f64) -> Self {
        let mut index = 0..;
        let filters = bands.0.map(|gain| {
            let at = index.next().expect("a band each");
            Filter::band(f64::from(BAND_FREQUENCIES[at]), f64::from(gain), rate)
        });
        Self { bands, filters }
    }

    /// One with these `bands`, after the same sound.
    fn with_bands(&self, bands: Bands, rate: f64) -> Self {
        let mut new = Self::new(bands, rate);
        for (new, old) in new.filters.iter_mut().zip(&self.filters) {
            (new.taken, new.given) = (old.taken, old.given);
        }
        new
    }

    fn reset(&mut self) {
        for filter in &mut self.filters {
            (filter.taken, filter.given) = ([[0.0; N]; 2], [[0.0; N]; 2]);
        }
    }

    fn next(&mut self, frame: [f64; N]) -> [f64; N] {
        (self.filters.iter_mut()).fold(frame, |frame, filter| filter.next(frame))
    }
}

/// The numbers of a filter that makes the sound around a frequency louder:
/// those of the sound that comes in, and of what went out. The frequency is
/// `turn` of a circle for each sample, `half` is the square root of the gain,
/// and `width` how wide the filter is.
pub(crate) fn peaking(turn: f64, width: f64, half: f64) -> ([f64; 3], [f64; 3]) {
    let middle = -2.0 * turn.cos();
    (
        [1.0 + width * half, middle, 1.0 - width * half],
        [1.0 + width / half, middle, 1.0 - width / half],
    )
}

/// The filter of one band. It holds the last samples it took and gave, so that
/// another with other numbers can go on from there.
#[derive(Clone)]
struct Filter<const N: usize> {
    b: [f64; 3],
    a: [f64; 2],
    taken: [[f64; N]; 2],
    given: [[f64; N]; 2],
}

impl<const N: usize> Filter<N> {
    /// One that makes the sound around `hertz` louder by `gain` decibels, and
    /// leaves the rest.
    fn band(hertz: f64, gain: f64, rate: f64) -> Self {
        let gain = if hertz > rate * HIGHEST { 0.0 } else { gain };
        let turn = 2.0 * PI * hertz.min(rate * HIGHEST) / rate;
        let half = 10.0f64.powf(gain / 40.0);
        let width = turn.sin() / (2.0 * Q);
        let (b, [a0, a1, a2]) = peaking(turn, width, half);
        Self {
            b: b.map(|b| b / a0),
            a: [a1 / a0, a2 / a0],
            taken: [[0.0; N]; 2],
            given: [[0.0; N]; 2],
        }
    }

    fn next(&mut self, frame: [f64; N]) -> [f64; N] {
        let (b, a) = (self.b, self.a);
        let (taken, given) = (self.taken, self.given);
        let mut out = [0.0; N];
        for (channel, out) in out.iter_mut().enumerate() {
            *out = b[0] * frame[channel] + b[1] * taken[0][channel] + b[2] * taken[1][channel]
                - a[0] * given[0][channel]
                - a[1] * given[1][channel];
        }
        self.taken = [frame, taken[0]];
        self.given = [out, given[0]];
        out
    }
}

#[cfg(test)]
#[path = "tests/equalizer.rs"]
mod tests;
