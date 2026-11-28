//! Bitmap subtitles (PGS, VobSub, DVB): their pictures (`image`), made
//! from palette indices (`palette`), where their canvas goes on the
//! picture (`fit`), the part of a PGS object shown (`pgs`), and what a
//! VobSub index's header says of them (`vobsub`).

pub mod fit;
mod image;
mod palette;
pub mod pgs;
pub mod vobsub;

pub use image::Image;
pub use palette::pixels;
