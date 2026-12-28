//! Files with a preset of the equalizer, in the formats of other programs.
//!
//! A file is written in the text format of Equalizer APO, which most programs
//! read. It has a filter for each band, which they play exactly as the
//! equalizer does. A file with other filters or with a curve becomes the bands
//! that sound most like it.

mod easy_effects;
mod equalizer_apo;
mod foobar2000;
mod winamp;

use std::error::Error;
use std::f64::consts::{LN_2, PI, SQRT_2};
use std::fmt::{self, Display, Formatter};
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use crate::equalizer::{BAND_FREQUENCIES, BANDS, Bands, MAX_BAND_GAIN, peaking};

/// The sample rate at which filters are compared, in Hz.
const RATE: f64 = 48_000.0;
/// The frequencies that a filter or a point of a curve can have, in Hz. Close
/// to half the rate, a filter bends out of shape.
const FREQUENCIES: RangeInclusive<f64> = 1.0..=23_000.0;
/// The most that a filter or a point of a curve changes the sound, in decibels.
const MAX_GAIN: f64 = 100.0;
/// How narrow and how wide a filter can be.
const QS: RangeInclusive<f64> = 0.01..=100.0;
/// The most that a filter is widened by in its numbers. More are too large.
const WIDEST: f64 = 1e6;
/// How far from a band a filter can be to be that band, as a part of its
/// frequency and of its Q. Programs round 31.25 Hz to 31, and 62.5 Hz to 63.
const SAME: f64 = 0.02;
/// How many points of an octave are compared.
const POINTS_PER_OCTAVE: usize = 6;
/// How many points are compared below the lowest band, and above the highest:
/// as far as people hear.
const OUTSIDE: usize = 2;
/// The number of all those points. The bands are an octave apart.
const POINTS: usize = (BANDS - 1) * POINTS_PER_OCTAVE + 2 * OUTSIDE + 1;
/// How often each band moves closer to the sound of a file. More change
/// nothing.
const ROUNDS: usize = 60;

/// What each band does at each point when it is 1 dB louder, in decibels.
static SHAPES: LazyLock<[[f64; POINTS]; BANDS]> = LazyLock::new(|| {
    BAND_FREQUENCIES.map(|hertz| {
        let band = Filter::band(hertz, MAX_BAND_GAIN);
        points().map(|at| band.gain_at(at) / f64::from(MAX_BAND_GAIN))
    })
});

/// The program whose format a file with a preset has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetFormat {
    /// The text format of Equalizer APO, which many programs write.
    EqualizerApo,
    /// An `.eqf` file of Winamp.
    Winamp,
    /// A `.feq` file of foobar2000.
    Foobar2000,
    /// A JSON file of EasyEffects, or of PulseEffects, as its name was before.
    EasyEffects,
}

impl PresetFormat {
    /// Returns the format of the contents of a file.
    ///
    /// Equalizer APO ignores each line that it does not know. A file that has
    /// none of the other formats is therefore one of Equalizer APO.
    pub fn of(file: &[u8]) -> Self {
        let text = String::from_utf8_lossy(file);
        let text = without_mark(&text).trim_start();
        if winamp::is_in(file) {
            Self::Winamp
        } else if text.starts_with('{') {
            Self::EasyEffects
        } else if foobar2000::is_in(text) {
            Self::Foobar2000
        } else {
            Self::EqualizerApo
        }
    }
}

/// The reason why a file has no preset of the equalizer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetFileError {
    /// The file sets no filter and no curve.
    Nothing,
    /// A part of the file is missing, or is not what its format has there.
    Damaged,
    /// The line with this number, counted from 1, cannot be read.
    Line(usize),
    /// The band with this name cannot be read.
    Band(String),
    /// A filter has this type, which the bands cannot sound like.
    Filter(String),
    /// Some channels sound different from others.
    Channels,
    /// The file has this many presets, not one.
    Several(usize),
}

impl Display for PresetFileError {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::Nothing => write!(f, "it has no filters of an equalizer"),
            Self::Damaged => write!(f, "it's damaged or not complete"),
            Self::Line(number) => write!(f, "line {number} can't be read"),
            Self::Band(name) => write!(f, "{name} can't be read"),
            Self::Filter(kind) => write!(f, "it has a filter that Plays doesn't have: {kind}"),
            Self::Channels => write!(f, "its channels have different filters"),
            Self::Several(count) => write!(f, "it has {count} presets, not one"),
        }
    }
}

impl Error for PresetFileError {}

impl Bands {
    /// Reads the bands from the contents of a file, which can have any
    /// [`PresetFormat`].
    ///
    /// If each filter in the file is one of the bands, the gains are exactly
    /// those of the filters. If not, the bands sound as close as they can to
    /// all filters and curves of the file together. The function ignores the
    /// preamp, because the volume of a player is not a part of its bands.
    ///
    /// # Errors
    ///
    /// Returns an error if the file has no preset, more than one, or one that
    /// cannot be read.
    pub fn from_preset_file(file: &[u8]) -> Result<Self, PresetFileError> {
        // What the formats need is ASCII, whatever a comment is written in.
        let text = String::from_utf8_lossy(file);
        let text = without_mark(&text);
        let changes = match PresetFormat::of(file) {
            PresetFormat::EqualizerApo => equalizer_apo::read(text),
            PresetFormat::Winamp => winamp::read(file),
            PresetFormat::Foobar2000 => foobar2000::read(text),
            PresetFormat::EasyEffects => easy_effects::read(text),
        }?;
        if changes.is_empty() {
            return Err(PresetFileError::Nothing);
        }
        Ok(exactly(&changes).unwrap_or_else(|| closest_to(&changes)))
    }

    /// Returns the bands as the text of an Equalizer APO file.
    ///
    /// The text also has a `Preamp`, which keeps loud moments from distorting
    /// in programs without a limiter.
    pub fn to_preset_file(&self) -> String {
        let bands: Vec<(f32, f32)> = BAND_FREQUENCIES.into_iter().zip(self.gains()).collect();
        let filters: Vec<Filter> = (bands.iter())
            .map(|&(hertz, gain)| Filter::band(hertz, gain))
            .collect();
        let gain_at = |at: f64| filters.iter().map(|filter| filter.gain_at(at)).sum();
        let peak = points().map(gain_at).into_iter().fold(0.0, f64::max);
        let preamp = format!("Preamp: {:.1} dB\n", 0.0 - (peak * 10.0).ceil() / 10.0);
        let lines = bands.iter().enumerate().map(|(index, (hertz, gain))| {
            let number = index + 1;
            format!("Filter {number}: ON PK Fc {hertz} Hz Gain {gain:.1} dB Q {SQRT_2:.3}\n")
        });
        std::iter::once(preamp).chain(lines).collect()
    }
}

/// `text` without the mark that some editors begin a file with.
fn without_mark(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

/// The frequencies that are compared, in Hz, from the lowest to the highest.
fn points() -> [f64; POINTS] {
    let octave = |point: usize| (point as f64 - OUTSIDE as f64) / POINTS_PER_OCTAVE as f64;
    std::array::from_fn(|point| f64::from(BAND_FREQUENCIES[0]) * octave(point).exp2())
}

/// What a part of a file does to the sound.
#[derive(Debug, PartialEq)]
enum Change {
    Filter(Filter),
    /// The gain in decibels at some frequencies in Hz, from the lowest to the
    /// highest. It goes straight from one to the next, and steps where a
    /// frequency is there twice.
    Curve(Vec<(f64, f64)>),
}

impl Change {
    /// How much louder the sound is at `hertz`, in decibels.
    fn gain_at(&self, hertz: f64) -> f64 {
        let points = match self {
            Self::Filter(filter) => return filter.gain_at(hertz),
            Self::Curve(points) => points,
        };
        let after = points.partition_point(|&(at, _)| at <= hertz);
        match (points[..after].last(), points.get(after)) {
            (Some(&(low, from)), Some(&(high, to))) => {
                from + (to - from) * (hertz / low).ln() / (high / low).ln()
            }
            (Some(&(_, gain)), None) | (None, Some(&(_, gain))) => gain,
            (None, None) => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

/// How wide a filter is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Width {
    Q(f64),
    /// In octaves.
    Octaves(f64),
    /// How steep a shelf is: 1 is 12 dB per octave.
    Slope(f64),
}

/// One filter: its frequency in Hz, its gain in decibels, and its width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Filter {
    kind: Kind,
    hertz: f64,
    gain: f64,
    width: Width,
}

impl Filter {
    /// The band at `hertz`, louder by `gain`, as the equalizer plays it.
    fn band(hertz: f32, gain: f32) -> Self {
        Self {
            kind: Kind::Peak,
            hertz: f64::from(hertz),
            gain: f64::from(gain),
            width: Width::Q(SQRT_2),
        }
    }

    /// How much louder it makes the sound at `hertz`, in decibels.
    fn gain_at(&self, hertz: f64) -> f64 {
        let (b, a) = self.coefficients();
        let turn = 2.0 * PI * hertz / RATE;
        let power = |[now, one, two]: [f64; 3]| {
            let real = now + one * turn.cos() + two * (2.0 * turn).cos();
            let imaginary = one * turn.sin() + two * (2.0 * turn).sin();
            real * real + imaginary * imaginary
        };
        10.0 * (power(b) / power(a)).log10()
    }

    /// The numbers of the filter, as in the cookbook of Robert
    /// Bristow-Johnson: those of the sound that comes in, and of what went out.
    fn coefficients(&self) -> ([f64; 3], [f64; 3]) {
        let turn = 2.0 * PI * self.hertz / RATE;
        let half = 10.0f64.powf(self.gain / 40.0);
        let (sin, cos) = turn.sin_cos();
        let width = match self.width {
            Width::Q(q) => sin / (2.0 * q),
            Width::Octaves(octaves) => sin * (LN_2 / 2.0 * octaves * turn / sin).sinh(),
            Width::Slope(slope) => {
                sin / 2.0 * ((half + 1.0 / half) * (1.0 / slope - 1.0) + 2.0).sqrt()
            }
        }
        .min(WIDEST);
        let up = match self.kind {
            Kind::Peak => return peaking(turn, width, half),
            Kind::LowShelf => 1.0,
            Kind::HighShelf => -1.0,
        };
        let (more, less) = (half + 1.0, up * (half - 1.0));
        let bend = 2.0 * half.sqrt() * width;
        (
            [
                half * (more - less * cos + bend),
                2.0 * half * (less - more * cos),
                half * (more - less * cos - bend),
            ],
            [
                more + less * cos + bend,
                -2.0 * (less + more * cos),
                more + less * cos - bend,
            ],
        )
    }

    /// The index of the band that it is, if it's one.
    fn band_index(&self) -> Option<usize> {
        let near = |value: f64, to: f64| (value / to - 1.0).abs() <= SAME;
        let as_wide = match self.width {
            Width::Q(q) => near(q, SQRT_2),
            Width::Octaves(octaves) => near(octaves, 1.0),
            Width::Slope(_) => false,
        };
        (self.kind == Kind::Peak && as_wide)
            .then(|| (BAND_FREQUENCIES.iter()).position(|&band| near(self.hertz, band.into())))?
    }
}

fn clamped(number: f64, within: &RangeInclusive<f64>) -> f64 {
    number.clamp(*within.start(), *within.end())
}

/// The type of a filter as a file has it, short enough to show.
fn unknown(kind: &str) -> PresetFileError {
    let shown = kind.chars().filter(char::is_ascii_graphic).take(16);
    PresetFileError::Filter(shown.collect())
}

/// The bands that `changes` are, if each is one, and none twice.
fn exactly(changes: &[Change]) -> Option<Bands> {
    let mut gains = [None; BANDS];
    for change in changes {
        let Change::Filter(filter) = change else {
            return None;
        };
        let gain = &mut gains[filter.band_index()?];
        if gain.replace(filter.gain).is_some() {
            return None;
        }
    }
    Some(Bands::new(gains.map(|gain| gain.unwrap_or(0.0) as f32)))
}

/// The bands that together change the sound most like `changes`: with the least
/// squares between both at all points. Each band in turn moves to where it's
/// closest, until none moves.
fn closest_to(changes: &[Change]) -> Bands {
    let mut left = points().map(|at| changes.iter().map(|change| change.gain_at(at)).sum::<f64>());
    let mut gains = [0.0; BANDS];
    let most = f64::from(MAX_BAND_GAIN);
    for _ in 0..ROUNDS {
        for (gain, shape) in gains.iter_mut().zip(SHAPES.iter()) {
            let both: f64 = shape
                .iter()
                .zip(&left)
                .map(|(shape, left)| shape * left)
                .sum();
            let alone: f64 = shape.iter().map(|shape| shape * shape).sum();
            let moved = (*gain + both / alone).clamp(-most, most);
            for (left, shape) in left.iter_mut().zip(shape) {
                *left -= (moved - *gain) * shape;
            }
            *gain = moved;
        }
    }
    Bands::new(gains.map(|gain| gain as f32))
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
