//! A preset of the equalizer: a name for the gain of each band.
//!
//! [`DEFAULT_PRESETS`] are those that Plays comes with. The user can change and
//! delete them, as all others ([`Presets`](super::Presets)).

use media::{BANDS, Bands};

/// The largest number of bytes in the name of a preset.
pub(super) const MAX_NAME_BYTES: usize = 63;

/// What each band is called, from the lowest to the highest.
pub const BAND_NAMES: [&str; BANDS] = [
    "31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz",
];

/// The presets that Plays comes with: the name, and the gain of each band in
/// decibels.
pub(super) const DEFAULT_PRESETS: [(&str, [f32; BANDS]); 12] = [
    ("Flat", [0.0; BANDS]),
    (
        "Bass Boost",
        [6.0, 5.5, 4.5, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "Bass Reducer",
        [-6.0, -5.5, -4.5, -3.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "Treble Boost",
        [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 4.0, 5.5, 6.0],
    ),
    (
        "Treble Reducer",
        [0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.5, -4.0, -5.5, -6.0],
    ),
    (
        "Vocal",
        [-3.0, -3.0, -2.0, 0.0, 2.0, 3.5, 3.5, 2.5, 0.5, -1.0],
    ),
    (
        "Quiet Listening",
        [6.0, 4.5, 2.0, 0.0, -1.0, -1.0, 0.0, 1.5, 4.0, 4.5],
    ),
    (
        "Small Speakers",
        [-9.0, -3.0, 3.0, 4.0, 3.0, 1.5, 0.0, -1.0, -1.5, -2.0],
    ),
    (
        "Classical",
        [3.5, 3.0, 2.5, 1.5, 0.0, 0.0, 0.0, 1.5, 2.5, 3.0],
    ),
    (
        "Electronic",
        [5.0, 4.5, 2.0, 0.0, -1.5, 1.0, 0.5, 1.5, 3.5, 4.5],
    ),
    ("Jazz", [3.0, 2.5, 1.0, 1.5, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Rock", [4.5, 3.5, 2.5, 1.0, -0.5, -1.0, 0.5, 2.0, 3.0, 3.5]),
];

/// A preset of the equalizer.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    /// The name that the user sees.
    pub name: String,
    /// The gains.
    pub bands: Bands,
}

/// Returns `name` as the name of a preset. It is also the name of its file.
///
/// # Errors
///
/// Returns the reason if no preset can have this name.
pub fn valid_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name for the preset".to_owned());
    }
    if name.len() > MAX_NAME_BYTES || network::shown_name(name) != name {
        return Err(format!(
            "A name has at most {MAX_NAME_BYTES} bytes and no control characters"
        ));
    }
    if name.contains('/') || name.starts_with('.') {
        return Err("A name has no slash and does not start with a dot".to_owned());
    }
    Ok(name.to_owned())
}

/// Returns a gain as the user sees it, for example `+3.5 dB`.
pub fn gain_label(gain: f32) -> String {
    if gain == 0.0 {
        "0 dB".to_owned()
    } else {
        // A real minus sign is as wide as the plus.
        format!("{gain:+} dB").replace('-', "−")
    }
}

#[cfg(test)]
#[path = "tests/preset.rs"]
mod tests;
