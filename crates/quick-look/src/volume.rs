//! The volume of the previews.
//!
//! The next preview has the volume of the one before it. The extension keeps it
//! in its own preferences, because it has no access to the settings of Plays.

use objc2_foundation::{NSNumber, NSUserDefaults, ns_string};

/// The volume before the user sets one.
const DEFAULT: f32 = 1.0;

/// Returns the volume that the user set last, from 0 to 1.
pub fn last() -> f32 {
    let stored = NSUserDefaults::standardUserDefaults().objectForKey(ns_string!("volume"));
    let stored = stored.and_then(|stored| stored.downcast::<NSNumber>().ok());
    valid(stored.map(|stored| stored.floatValue()))
}

/// Keeps `volume` for the next previews.
pub fn keep(volume: f32) {
    NSUserDefaults::standardUserDefaults().setFloat_forKey(volume, ns_string!("volume"));
}

/// The volume for what the preferences have.
fn valid(stored: Option<f32>) -> f32 {
    stored
        .filter(|volume| volume.is_finite())
        .map_or(DEFAULT, |volume| volume.clamp(0.0, 1.0))
}

/// Returns the name of the symbol of the system for `volume`. Its waves show how
/// loud it is, where the system can draw that.
pub fn symbol(volume: f32) -> &'static str {
    if volume > 0.0 {
        "speaker.wave.3.fill"
    } else {
        "speaker.slash.fill"
    }
}

#[cfg(test)]
#[path = "tests/volume.rs"]
mod tests;
