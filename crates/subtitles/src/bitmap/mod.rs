//! Bitmap subtitles (PGS, VobSub, DVB): their pictures (`image`), made
//! from palette indices (`palette`), and where their canvas goes on the
//! picture (`fit`).

pub mod fit;
mod image;
mod palette;

pub use image::Image;
pub use palette::pixels;
