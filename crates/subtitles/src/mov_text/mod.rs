//! Reads MP4 timed text (3GPP TS 26.245, `tx3g`).
//!
//! FFmpeg has a decoder for this format, but it reads only the styles and the
//! highlight of a sample. This module also reads the karaoke, the links, the
//! blinking text, the fonts, the position of the text and its scrolling.
//!
//! 1. Read the description of the track with [`Entry::read`].
//! 2. Set [`Entry::frame`] to place the text on the picture.
//! 3. Read each packet with [`Sample::read`].
//! 4. Get the texts of the sample and their times with [`Sample::shows`].

mod entry;
mod sample;

pub use entry::{CONTINUOUS_KARAOKE, Entry, Frame, SCROLL_IN, SCROLL_OUT, Style};
pub use sample::{BLINK, LINK, Sample};

/// Codec tag of timed text, as FFmpeg gives it.
///
/// The older text format of QuickTime has the tag `text` and is not read here.
pub const TAG: u32 = u32::from_le_bytes(*b"tx3g");
