//! Subtitles drawn with gpui: text laid out in the settings' style
//! (`layout`) or as an ASS or SSA script has it (`styled`), painted over a
//! block's picture or, with no window, for gpui's renderer to draw off
//! screen into screenshots, Picture in Picture and casts on macOS
//! (`paint`), or drawn into pixels for casts on Linux (`raster`), at the
//! sizes `theme` gives. Cues are read already: nothing here parses.

mod layout;
mod paint;
pub mod raster;
mod styled;
pub mod theme;
mod typesetter;

#[cfg(test)]
mod testing;

pub use layout::Framing;
pub use paint::{CueLayout, Layout, overlay, paint_cues, picture_painter};
pub use styled::Places;
pub use typesetter::Typesetter;
