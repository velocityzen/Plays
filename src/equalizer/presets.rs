//! The presets of the equalizer: those that Plays comes with, and the user's
//! own ([`OwnPresets`]).
//!
//! A preset is a name for the gain of each band. The names that Plays comes
//! with are taken: no preset of the user can have one of them.

use super::OwnPresets;
use media::{BANDS, Bands};

/// The largest number of bytes in the name of a preset.
pub(super) const MAX_NAME_BYTES: usize = 63;

/// What each band is called, from the lowest to the highest.
pub const BAND_NAMES: [&str; BANDS] = [
    "31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz",
];

/// The presets that Plays comes with, in the order in which lists show them:
/// the name, and the gain of each band in decibels.
const PRESETS: [(&str, [f32; BANDS]); 12] = [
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
    /// Whether the user saved it.
    pub own: bool,
}

/// Returns all presets: those that Plays comes with, then those of the user by
/// name.
pub fn presets(own: &OwnPresets) -> Vec<Preset> {
    let own = own.iter().map(|(name, bands)| Preset {
        name: name.to_owned(),
        bands,
        own: true,
    });
    PRESETS
        .iter()
        .map(|&(name, gains)| Preset {
            name: name.to_owned(),
            bands: Bands::new(gains),
            own: false,
        })
        .chain(own)
        .collect()
}

/// Returns the preset with this name. Upper and lower case are the same, but a
/// preset with exactly this name comes first.
pub fn preset(name: &str, own: &OwnPresets) -> Option<Preset> {
    let name = name.trim();
    let lower = name.to_lowercase();
    let mut presets = presets(own);
    presets.sort_by_key(|preset| preset.name != name);
    (presets.into_iter()).find(|preset| preset.name.to_lowercase() == lower)
}

/// Returns the preset with exactly these bands. If there are several, the first
/// one in the lists.
pub fn preset_of(bands: Bands, own: &OwnPresets) -> Option<Preset> {
    (presets(own).into_iter()).find(|preset| preset.bands == bands)
}

/// Returns `name` as the name of a preset of the user. It is also the name of
/// its file.
///
/// # Errors
///
/// Returns the reason if no preset of the user can have this name.
pub fn own_name(name: &str) -> Result<String, String> {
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
    let taken = |&&(own, _): &&(&str, _)| own.to_lowercase() == name.to_lowercase();
    match PRESETS.iter().find(taken) {
        Some((own, _)) => Err(format!("Plays has a preset “{own}” already")),
        None => Ok(name.to_owned()),
    }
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
#[path = "tests/presets.rs"]
mod tests;
