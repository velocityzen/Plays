//! A bitmap subtitle's picture: BGRA pixels, straight alpha, row by row,
//! made once and shared. With gpui, they're held as the image gpui draws,
//! so a picture isn't copied or made again as it shows.

use std::sync::Arc;

#[cfg(feature = "gpui")]
type Pixels = gpui::RenderImage;

#[cfg(not(feature = "gpui"))]
struct Pixels {
    width: u32,
    height: u32,
    bgra: Box<[u8]>,
}

/// A picture; clones share it.
#[derive(Clone)]
pub struct Image(Arc<Pixels>);

impl Image {
    /// `width` × `height` pixels from `bgra`, four bytes each; `None`
    /// unless there are that many, and some.
    pub fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        let length = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if length == 0 || bgra.len() != length {
            return None;
        }
        Some(Self(Arc::new(Self::pixels(width, height, bgra)?)))
    }

    #[cfg(feature = "gpui")]
    fn pixels(width: u32, height: u32, bgra: Vec<u8>) -> Option<Pixels> {
        // gpui reads an image's bytes as BGRA, whatever its type says.
        let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
        Some(gpui::RenderImage::new(vec![image::Frame::new(buffer)]))
    }

    #[cfg(not(feature = "gpui"))]
    fn pixels(width: u32, height: u32, bgra: Vec<u8>) -> Option<Pixels> {
        Some(Pixels {
            width,
            height,
            bgra: bgra.into_boxed_slice(),
        })
    }

    /// Width and height, in pixels.
    pub fn size(&self) -> (u32, u32) {
        #[cfg(feature = "gpui")]
        {
            let size = self.0.size(0);
            (size.width.0 as u32, size.height.0 as u32)
        }
        #[cfg(not(feature = "gpui"))]
        {
            (self.0.width, self.0.height)
        }
    }

    /// The pixels, BGRA, row by row.
    pub fn bgra(&self) -> &[u8] {
        #[cfg(feature = "gpui")]
        {
            self.0.as_bytes(0).unwrap_or_default()
        }
        #[cfg(not(feature = "gpui"))]
        {
            &self.0.bgra
        }
    }

    /// The picture as gpui draws it.
    #[cfg(feature = "gpui")]
    pub fn render_image(&self) -> Arc<gpui::RenderImage> {
        self.0.clone()
    }
}

#[cfg(test)]
#[path = "tests/image.rs"]
mod tests;
