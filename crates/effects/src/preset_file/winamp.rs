//! The `.eqf` files of Winamp.
//!
//! After the header comes the preset: its name, padded with zeros, then a byte
//! for each fader from the lowest frequency to the highest, and one for the
//! preamp. A library such as `winamp.q1` has one preset after another.

use super::{Change, PresetFileError};

/// What a file begins with. Its header has a few bytes more.
const MARK: &[u8] = b"Winamp EQ library file v1.1";
/// The number of bytes in the header, the name, and the whole preset.
const HEADER: usize = 31;
const NAME: usize = 257;
const PRESET: usize = NAME + FADERS.len() + 1;
/// The frequency of each fader, in Hz.
const FADERS: [f64; 10] = [
    60.0, 170.0, 310.0, 600.0, 1_000.0, 3_000.0, 6_000.0, 12_000.0, 14_000.0, 16_000.0,
];
/// The byte of a fader at the bottom. At the top, it's 0.
const BOTTOM: u8 = 63;
/// The gain of a fader at the top, in decibels.
const TOP_GAIN: f64 = 12.0;

/// Whether `file` is one of Winamp.
pub(super) fn is_in(file: &[u8]) -> bool {
    file.starts_with(MARK)
}

/// What the preset in `file` does to the sound: a curve through its faders.
pub(super) fn read(file: &[u8]) -> Result<Vec<Change>, PresetFileError> {
    let presets = file.get(HEADER..).unwrap_or_default();
    let (presets, _) = presets.as_chunks::<PRESET>();
    let (preset, others) = presets.split_first().ok_or(PresetFileError::Damaged)?;
    // One without a name is where a library ends.
    let more = (others.iter()).take_while(|preset| preset[0] != 0).count();
    if more > 0 {
        return Err(PresetFileError::Several(1 + more));
    }
    let gains = preset[NAME..].iter().map(|&fader| gain(fader));
    Ok(vec![Change::Curve(FADERS.into_iter().zip(gains).collect())])
}

/// The gain in decibels of a fader whose byte is `fader`.
fn gain(fader: u8) -> f64 {
    let middle = f64::from(BOTTOM) / 2.0;
    let up = middle - f64::from(fader.min(BOTTOM));
    // The middle is between two bytes, and both leave the sound as it is.
    if up.abs() < 1.0 {
        0.0
    } else {
        up / middle * TOP_GAIN
    }
}

#[cfg(test)]
#[path = "tests/winamp.rs"]
pub(super) mod tests;
