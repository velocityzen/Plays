//! Bitmap subtitles (PGS, VobSub, DVB): their pictures (`image`), made
//! from palette indices (`palette`).

mod image;
mod palette;

pub use image::Image;
pub use palette::pixels;
