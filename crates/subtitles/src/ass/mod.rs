//! ASS and SSA subtitles' own looks: a track's header (`script`), its
//! events' fields (`dialogue`), the override tags of their text (`tags`),
//! and the drawings their vector clips clip to (`drawing`). Every other
//! text format FFmpeg turns into ASS is read without a script, for its
//! words, line breaks, italics, bold, rules, fill and placement, starting
//! as the header FFmpeg writes for it says (`Defaults`).

mod dialogue;
mod drawing;
mod script;
mod tags;
#[cfg(test)]
mod testing;

pub use dialogue::Dialogue;
pub use drawing::{Drawing, Edge, MOST_EDGES, coverage, coverage_mask};
pub use script::Script;
pub use tags::{Defaults, Moment, Timed, at, parse, parse_ass, parse_defaulted, parse_event};
