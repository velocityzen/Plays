//! WebVTT: a cue's text (`text`) and how a file's STYLE blocks have it
//! look (`style`), where it goes, from its settings (`settings`), and cues
//! written as WebVTT (`write`).

mod settings;
mod style;
mod text;
mod write;

pub use crate::cue::Align;
pub use settings::{Anchor, CueBox, Line};
pub use style::Sheet;
pub use text::parse;
pub use write::{write_cue, write_header};
