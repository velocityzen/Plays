//! Traits for drawing text subtitles into the frames of a video.
//!
//! A [`Typesetter`] knows the fonts. It makes a [`Typeset`] for one style and
//! one [`Picture`], and the [`Typeset`] draws the text into a [`Target`]. On
//! macOS, it can also draw into a texture on the GPU.
//!
//! With the `gpui` feature, `render::Typesetter` implements the trait.

use crate::{FontLoader, Showing, SubtitleStyle, YCbCr};

/// Pixels that subtitles can be drawn into, for example a frame of a video.
pub trait Target {
    /// Returns the width and height, in pixels.
    fn size(&self) -> (usize, usize);

    /// Converts an sRGB color to the color values of these pixels.
    ///
    /// The components of `srgb` are in the range 0 to 1.
    fn signal(&self, srgb: [f32; 3]) -> [f32; 3];

    /// Blends a color over the pixel at `x` and `y`.
    ///
    /// `signal` is a color that [`Target::signal`] returned, and `alpha` is
    /// its opacity in the range 0 to 1.
    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32);

    /// Blends one color over a run of pixels in row `y`, which starts at `x`.
    ///
    /// `alphas` has the opacity for each pixel. The default implementation
    /// calls [`Target::blend`] for each of them.
    fn blend_span(&mut self, x: usize, y: usize, signal: [f32; 3], alphas: &[f32]) {
        for (x, &alpha) in (x..).zip(alphas) {
            self.blend(x, y, signal, alpha);
        }
    }
}

/// The picture that the text is drawn on.
///
/// It must be upright, and it must fill the whole target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    /// Width and height of the source video, in pixels.
    pub pixels: (u32, u32),
    /// Color encoding of the video.
    pub ycbcr: YCbCr,
}

/// A renderer that can lay out text subtitles.
///
/// Load the fonts that the subtitles bring before it draws them.
pub trait Typesetter: FontLoader {
    /// Returns an object that draws text in `style` on `picture`.
    ///
    /// Keep the object for the whole video, because it remembers data between
    /// the frames.
    fn typeset(&self, style: &SubtitleStyle, picture: Picture) -> Box<dyn Typeset>;
}

/// A renderer for the text subtitles of one video, in one style.
///
/// It remembers data from one frame to the next. For example, ASS lines that
/// were moved out of the way of each other keep their places.
pub trait Typeset: Send {
    /// Draws the text of `showing` into `target`, on the CPU.
    fn draw(&mut self, showing: &Showing, target: &mut dyn Target);

    /// Draws the text of `showing` into a texture on the GPU, and returns the
    /// texture.
    ///
    /// `size` is the width and height of the texture, in pixels. The colors
    /// are in extended sRGB and are multiplied by their opacity. The texture
    /// is clear where there is no text. The next call draws into the same
    /// texture, so use the result before it.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no GPU to draw with, or if the text cannot
    /// be rendered.
    #[cfg(target_os = "macos")]
    fn render(&mut self, showing: &Showing, size: (u32, u32))
    -> Result<&metal::TextureRef, String>;
}
