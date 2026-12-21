//! What codes sound for AirPlay speakers in the formats the airplay crate
//! doesn't code itself: AAC-ELD by macOS's AudioToolbox. Linux has nothing
//! that codes AAC-ELD under the LGPL, so its speakers get the other
//! formats.

use airplay::{Encoder, Format};

#[cfg(target_os = "macos")]
#[path = "speaker_encoders+macos.rs"]
mod macos;

/// An encoder for `format`, if one here codes it.
pub fn encoder(format: Format) -> Option<Box<dyn Encoder>> {
    #[cfg(target_os = "macos")]
    if format.codec() == airplay::Codec::AacEld {
        return macos::AudioToolbox::new(format)
            .map(|encoder| Box::new(encoder) as Box<dyn Encoder>);
    }
    let _ = format;
    None
}

#[cfg(test)]
#[path = "tests/speaker_encoders.rs"]
mod tests;
