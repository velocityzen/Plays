//! Plays: the part of an image or surface a sprite shows, and turned or
//! mirrored how (see `Window::paint_image_with_content`).

/// Plays: the part of an image or surface a sprite shows, and turned or
/// mirrored how, as where its texture is sampled: at the sprite's top left
/// corner, and how that moves across the sprite's width and down its height,
/// in fractions of the image. `IDENTITY` shows the whole image as it is;
/// another picks a part (cropping) or swaps and reverses the directions
/// (quarter turns and mirroring).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct ContentTransform {
    /// Where the top left corner samples.
    pub origin: [f32; 2],
    /// What going from the left edge to the right one adds.
    pub across: [f32; 2],
    /// What going from the top edge to the bottom one adds.
    pub down: [f32; 2],
}

impl ContentTransform {
    /// The whole image, as it is.
    pub const IDENTITY: Self = Self {
        origin: [0., 0.],
        across: [1., 0.],
        down: [0., 1.],
    };
}

impl Default for ContentTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(test)]
#[path = "tests/content_transform.rs"]
mod tests;
