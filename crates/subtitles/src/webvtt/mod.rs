//! WebVTT: a cue's text (`text`) and how a file's STYLE blocks have it
//! look (`style`), where it goes, from its settings (`settings`) and the
//! file's REGION blocks (`region`), both read from its header (`header`),
//! and cues written as WebVTT (`write`).

mod header;
mod region;
mod settings;
mod style;
mod text;
mod write;

pub use crate::cue::Align;
pub use header::Header;
pub use region::{Region, Regions};
pub use settings::{Anchor, CueBox, Line};
pub use style::Sheet;
pub use text::parse;
pub use write::{write_cue, write_header};
