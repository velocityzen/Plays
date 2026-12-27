//! Reads ASS and SSA subtitles, and the ASS events that FFmpeg makes from
//! other formats.
//!
//! An ASS or SSA track has a header with styles and lines with override tags,
//! such as `{\i1}`. The result looks as libass draws it.
//!
//! 1. Read the header of the track with [`Script::parse`].
//! 2. Read each event with [`parse_event`].
//!
//! FFmpeg converts most other text formats to ASS events. Read these without a
//! script. Then only the words, the line breaks, the basic styles and the
//! placement are kept. [`Defaults`] has the style in which such a track
//! starts.

mod dialogue;
mod drawing;
mod script;
mod tags;
#[cfg(test)]
mod testing;

pub use dialogue::Dialogue;
pub use drawing::{Drawing, Edge, MAX_EDGES, coverage, coverage_mask};
pub use script::Script;
pub use tags::{Defaults, Moment, Timed, at, parse, parse_ass, parse_defaulted, parse_event};
