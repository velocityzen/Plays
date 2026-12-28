//! The `.feq` files of foobar2000.
//!
//! Each of the first 18 lines is the gain of a band in decibels, from the
//! lowest band to the highest. Empty lines do not count, and what comes after
//! the 18 is a comment.

use super::{Change, MAX_GAIN, PresetFileError};

/// The number of bands, which are half an octave wide.
const BANDS: usize = 18;
/// The middle of the lowest band, in Hz.
const LOWEST: f64 = 55.0;

/// Whether `text` is a file of foobar2000.
pub(super) fn is_in(text: &str) -> bool {
    text.lines().next().and_then(gain).is_some()
}

/// What `text` does to the sound: each band is as loud as its line says, all
/// the way from its lower end to its upper end.
pub(super) fn read(text: &str) -> Result<Vec<Change>, PresetFileError> {
    let mut lines = (text.lines().enumerate()).filter(|(_, line)| !line.trim().is_empty());
    let mut points = Vec::with_capacity(2 * BANDS);
    for band in 0..BANDS {
        let (index, line) = lines.next().ok_or(PresetFileError::Damaged)?;
        let gain = gain(line).ok_or(PresetFileError::Line(index + 1))?;
        points.extend([(lower_end(band), gain), (lower_end(band + 1), gain)]);
    }
    Ok(vec![Change::Curve(points)])
}

/// The gain that `line` is, in decibels.
fn gain(line: &str) -> Option<f64> {
    let gain: f64 = line.trim().parse().ok()?;
    gain.is_finite().then(|| gain.clamp(-MAX_GAIN, MAX_GAIN))
}

/// The frequency at which the band at `index` begins, in Hz.
fn lower_end(index: usize) -> f64 {
    LOWEST * ((index as f64 - 0.5) / 2.0).exp2()
}

#[cfg(test)]
#[path = "tests/foobar2000.rs"]
pub(super) mod tests;
