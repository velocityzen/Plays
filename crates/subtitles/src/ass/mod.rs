//! ASS and SSA subtitles' own looks: a track's header (`script`), its
//! events' fields (`dialogue`), and the override tags of their text
//! (`tags`). Without a header, as for every other text format FFmpeg
//! turns into ASS, only the words, line breaks, italics, bold and
//! placement are kept.

mod dialogue;
mod script;
mod tags;

pub use dialogue::Dialogue;
pub use script::Script;
pub use tags::{Moment, Timed, at, parse, parse_ass};
