//! Reads and writes WebVTT.
//!
//! - [`File::read`] reads a whole file.
//! - [`parse`] reads the text of one cue.
//! - [`mp4`] and [`matroska`] read WebVTT inside MP4 and Matroska files.
//! - [`write_header`] and [`write_cue`] write a file.
//!
//! The reader follows the WebVTT standard and keeps the styles and regions in
//! the header of a file. FFmpeg drops both of them.

mod file;
mod header;
pub mod matroska;
pub mod mp4;
mod region;
mod settings;
mod style;
mod text;
mod write;

pub use crate::cue::Align;
pub use file::{File, Shown};
pub use header::Header;
pub use region::{Region, Regions};
pub use settings::{Anchor, CueBox, Line};
pub use style::Sheet;
pub use text::parse;
pub use write::{write_cue, write_header};
