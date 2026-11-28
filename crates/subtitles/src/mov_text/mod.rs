//! MP4 timed text (3GPP TS 26.245, `tx3g`), read here rather than by
//! FFmpeg, whose decoder reads a sample's styles and highlight alone: a
//! track's sample entry (`Entry`), and each sample's text and the boxes
//! that style, highlight, sing, link and blink its characters
//! (`Sample`), shown a moment at a time as karaoke and blinking change
//! it (`Sample::shows`), in its text box where its file says where its
//! track is (`Frame`), scrolled through it as its display flags say.

mod entry;
mod sample;

pub use entry::{CONTINUOUS_KARAOKE, Entry, Frame, SCROLL_IN, SCROLL_OUT, Style};
pub use sample::{BLINK, LINK, Sample};

/// A sample entry's code, as FFmpeg gives it; QuickTime's own text
/// (`text`) is left to FFmpeg.
pub const TAG: u32 = u32::from_le_bytes(*b"tx3g");
