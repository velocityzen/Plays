//! SubRip's text, and the HTML-like markup SAMI's shares: tags, entities,
//! and the ASS override blocks SubRip files carry, as an ASS line for
//! `ass::parse` to read without a script; and cues written as SubRip
//! (`write`).

mod colors;
mod markup;
pub(crate) mod write;

pub(crate) use colors::named as named_color;
pub(crate) use markup::char_of;
pub use markup::{Coordinates, markup, to_ass};
pub use write::write_cue;
