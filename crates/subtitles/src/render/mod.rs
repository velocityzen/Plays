//! Subtitles drawn with gpui: text laid out in the settings' style
//! (`layout`) or as an ASS or SSA script has it (`styled`), painted over a
//! block's picture (`paint`), or drawn into pixels for screenshots and
//! Picture in Picture (`raster`), at the sizes `theme` gives. Cues are
//! read already: nothing here parses.

mod layout;
mod paint;
pub mod raster;
mod styled;
pub mod theme;

#[cfg(test)]
mod testing;

pub use layout::Framing;
pub use paint::{Layout, overlay, paint_text, picture_painter};
pub use styled::Places;
