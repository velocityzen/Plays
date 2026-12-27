//! Lays out and draws subtitles with gpui.
//!
//! - [`overlay`] draws the subtitles over the picture of a player.
//! - [`paint_cues`] draws them into any painter, for example the one of
//!   [`picture_painter`], which needs no window.
//! - [`raster`] draws text into pixels on the CPU.
//! - [`Typesetter`] draws text into the frames of a video.
//!
//! Text is laid out in the style of the settings, or as its ASS or SSA script
//! says. The caller describes the position, rotation and crop of the picture
//! with [`Framing`].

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
