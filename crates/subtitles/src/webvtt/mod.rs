//! WebVTT: a cue's text (`text`), where it goes, from its settings
//! (`settings`), and cues written as WebVTT (`write`).

mod settings;
mod text;
mod write;

pub use crate::cue::Align;
pub use settings::{Anchor, CueBox, Line};
pub use text::parse;
pub use write::{write_cue, write_header};
