//! Files with a preset of the equalizer, in the text format of Equalizer APO.
//!
//! Many programs read and write this format. Each line is a command and what
//! it sets, for example `Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1.41` or
//! `GraphicEQ: 100 3; 1000 0; 10000 -2`. All other lines are ignored, as
//! Equalizer APO does.
//!
//! A file written here has a filter for each band, which other programs play
//! exactly as the equalizer does. A file with other filters or with a curve
//! becomes the bands that sound most like it.

use std::error::Error;
use std::f64::consts::{LN_2, PI, SQRT_2};
use std::fmt::{self, Display, Formatter};
use std::ops::RangeInclusive;
use std::str::SplitWhitespace;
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
/// How steep a shelf is if its line does not say it. 1 is 12 dB per octave.
const SHELF_SLOPE: f64 = 0.9;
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

/// The reason why a file has no preset of the equalizer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetFileError {
    /// No line sets a filter or a curve.
    Nothing,
    /// The line with this number, counted from 1, is not complete.
    Line(usize),
    /// A filter has this type, which the bands cannot sound like.
    Filter(String),
    /// Some channels sound different from others.
    Channels,
}

impl Display for PresetFileError {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::Nothing => write!(f, "it has no filters of an equalizer"),
            Self::Line(number) => write!(f, "line {number} isn't complete"),
            Self::Filter(kind) => write!(f, "it has a filter that Plays doesn't have: {kind}"),
            Self::Channels => write!(f, "it has filters for some channels only"),
        }
    }
}

impl Error for PresetFileError {}

impl Bands {
    /// Reads the bands from the text of an Equalizer APO file.
    ///
    /// If each filter in the file is one of the bands, the gains are exactly
    /// those of the filters. If not, the bands sound as close as they can to
    /// all filters and curves of the file together. The function ignores
    /// `Preamp`, because the volume of a player is not a part of its bands.
    ///
    /// # Errors
    ///
    /// Returns an error if the file sets no filter and no curve, or one that
    /// cannot be read.
    pub fn from_preset_file(text: &str) -> Result<Self, PresetFileError> {
        let changes = read(text)?;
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

/// The frequencies that are compared, in Hz, from the lowest to the highest.
fn points() -> [f64; POINTS] {
    let octave = |point: usize| (point as f64 - OUTSIDE as f64) / POINTS_PER_OCTAVE as f64;
    std::array::from_fn(|point| f64::from(BAND_FREQUENCIES[0]) * octave(point).exp2())
}

/// What a line of a file does to the sound.
#[derive(Debug, PartialEq)]
enum Change {
    Filter(Filter),
    /// The gain in decibels at some frequencies in Hz, from the lowest to the
    /// highest. It goes straight from one to the next.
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

/// What the lines of `text` do to the sound.
fn read(text: &str) -> Result<Vec<Change>, PresetFileError> {
    let mut changes = Vec::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let Some((command, rest)) = line.split_once(':') else {
            continue;
        };
        let command = command.split_whitespace().next().unwrap_or_default();
        let incomplete = PresetFileError::Line(index + 1);
        match command.to_ascii_lowercase().as_str() {
            "filter" => changes.extend(read_filter(rest, incomplete)?.map(Change::Filter)),
            "graphiceq" => changes.push(read_curve(rest).ok_or(incomplete)?),
            "channel" if !rest.trim().eq_ignore_ascii_case("all") => {
                return Err(PresetFileError::Channels);
            }
            _ => {}
        }
    }
    if changes.is_empty() {
        return Err(PresetFileError::Nothing);
    }
    Ok(changes)
}

/// The filter that `text` sets, or `None` for one that's off. It's `incomplete`
/// without a number that the filter needs.
fn read_filter(text: &str, incomplete: PresetFileError) -> Result<Option<Filter>, PresetFileError> {
    let mut words = text.split_whitespace();
    let state = words.next().unwrap_or_default();
    let name = words.next().unwrap_or("None");
    if state.eq_ignore_ascii_case("off") || name.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if !state.eq_ignore_ascii_case("on") {
        return Err(incomplete);
    }
    let kind = match name.to_ascii_uppercase().as_str() {
        "PK" | "PEQ" | "MODAL" => Kind::Peak,
        "LS" | "LSC" => Kind::LowShelf,
        "HS" | "HSC" => Kind::HighShelf,
        _ => {
            let shown = name.chars().filter(char::is_ascii_graphic).take(16);
            return Err(PresetFileError::Filter(shown.collect()));
        }
    };
    let (mut hertz, mut gain, mut width) = (None, None, None);
    // The slope of a shelf comes first, without a name: `LSC 10.8 dB Fc …`.
    if kind != Kind::Peak {
        width = Some(Width::Slope(SHELF_SLOPE));
        if let Some(slope) = number(&mut words.clone()) {
            words.next();
            if !name.ends_with(['C', 'c']) {
                // Such a shelf counts from its corner, not from its middle.
                return Err(PresetFileError::Filter(format!("{name} {slope} dB")));
            }
            width = Some(Width::Slope((slope / 12.0).clamp(*QS.start(), 1.0)));
        }
    }
    while let Some(word) = words.next() {
        match word.to_ascii_lowercase().as_str() {
            "fc" => hertz = Some(number(&mut words)),
            "gain" => gain = Some(number(&mut words)),
            "q" => width = number(&mut words).map(|q| Width::Q(clamped(q, &QS))),
            "oct" => {
                width = number(&mut words).map(|octaves| Width::Octaves(clamped(octaves, &QS)));
            }
            _ => {}
        }
    }
    let filter = || {
        Some(Filter {
            kind,
            hertz: clamped(hertz??, &FREQUENCIES),
            gain: gain??.clamp(-MAX_GAIN, MAX_GAIN),
            width: width?,
        })
    };
    filter().map(Some).ok_or(incomplete)
}

/// The curve through the points that `text` sets, such as `100 3; 1000 0`.
fn read_curve(text: &str) -> Option<Change> {
    let mut points = Vec::new();
    for point in text.split(';').filter(|point| !point.trim().is_empty()) {
        let mut words = point.split_whitespace();
        let (hertz, gain) = (number(&mut words)?, number(&mut words)?);
        points.push((
            clamped(hertz, &FREQUENCIES),
            gain.clamp(-MAX_GAIN, MAX_GAIN),
        ));
    }
    points.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    (!points.is_empty()).then_some(Change::Curve(points))
}

/// The number that comes next in `words`, also with its unit right after it, as
/// in `100Hz`.
fn number(words: &mut SplitWhitespace) -> Option<f64> {
    let word = words.next()?;
    let number = word.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    number
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

fn clamped(number: f64, within: &RangeInclusive<f64>) -> f64 {
    number.clamp(*within.start(), *within.end())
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
#[path = "tests/preset_file.rs"]
mod tests;
