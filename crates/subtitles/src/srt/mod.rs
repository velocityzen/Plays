//! Reads the markup of SubRip, and writes SubRip files.
//!
//! [`to_ass`] converts the text of a cue to an ASS line, which
//! [`parse_ass`](crate::ass::parse_ass) reads. [`write_cue`] writes a cue to a
//! SubRip file.

mod colors;
mod markup;
pub(crate) mod write;

pub(crate) use markup::char_of;
pub use markup::{Coordinates, markup, to_ass};
pub use write::write_cue;
