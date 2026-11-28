//! SubRip's text, and the HTML-like markup SAMI's shares: tags, entities,
//! and the ASS override blocks SubRip files carry, as an ASS line for
//! `ass::parse` to read without a script.

mod colors;
mod markup;

pub use markup::{Coordinates, markup, to_ass};
