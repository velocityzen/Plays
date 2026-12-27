//! Reads the images of bitmap subtitles: PGS, VobSub and DVB.
//!
//! FFmpeg decodes these formats to palette indices. [`pixels`] turns the
//! indices into the pixels of an [`Image`].
//!
//! - [`fit`] places the canvas of a track on the picture.
//! - [`pgs`] finds the part of a PGS image that shows.
//! - [`vobsub`] reads the header of a VobSub index.

pub mod fit;
mod image;
mod palette;
pub mod pgs;
pub mod vobsub;

pub use image::Image;
pub use palette::pixels;
