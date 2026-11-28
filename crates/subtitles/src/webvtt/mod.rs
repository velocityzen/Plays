//! WebVTT: where a cue goes, from its settings (`settings`), and cues
//! written as WebVTT (`write`).

mod settings;
mod write;

pub use crate::cue::Align;
pub use settings::{Anchor, CueBox, Line};
pub use write::{write_cue, write_header};
