//! Text subtitles drawn as the player draws them, for what has no way of
//! its own to lay text out, such as a cast re-encoding video: the pixels
//! (`Target`), the picture they're on, and what lays the text out and
//! draws it (`Typesetter`), into pixels on the CPU or, on macOS, into a
//! texture on the GPU. With the `gpui` feature, `render::Typesetter` is
//! one, with gpui's text system and renderer.

use crate::{Showing, SubtitleStyle, YCbCr};

/// Pixels subtitles can be drawn into.
pub trait Target {
    /// Width and height, in pixels.
    fn size(&self) -> (usize, usize);

    /// An sRGB color in these pixels' signal.
    fn signal(&self, srgb: [f32; 3]) -> [f32; 3];

    /// Lay `signal` over the pixel at `x`, `y` with `alpha`.
    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32);

    /// Lay `signal` over the pixels of row `y` from `x` on, each with its
    /// alpha in `alphas`, as `blend` does each: a span of one color, on
    /// the target.
    fn blend_span(&mut self, x: usize, y: usize, signal: [f32; 3], alphas: &[f32]) {
        for (x, &alpha) in (x..).zip(alphas) {
            self.blend(x, y, signal, alpha);
        }
    }
}

/// The picture text is drawn on: upright, the whole of the pixels it's
/// drawn into, of the source's `pixels`, encoded as `ycbcr` says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub pixels: (u32, u32),
    pub ycbcr: YCbCr,
}

/// Lays text subtitles out and draws them into pixels.
pub trait Typesetter: Send + Sync {
    /// One that draws text in `style` on `picture`, from one draw to the
    /// next.
    fn typeset(&self, style: &SubtitleStyle, picture: Picture) -> Box<dyn Typeset>;
}

/// Draws text in a style on a picture, keeping what it needs from one
/// draw to the next, such as where an ASS script's lines that collide
/// went.
pub trait Typeset: Send {
    /// Draw the text of `showing`, laid out on the picture, into `target`,
    /// on the CPU.
    fn draw(&mut self, showing: &Showing, target: &mut dyn Target);

    /// Render the text of `showing`, laid out on the picture, into a
    /// texture `size` pixels big, cleared first, on the GPU windows draw
    /// with: each pixel's color in extended sRGB, premultiplied by its
    /// alpha. It's rendered into again by the next render.
    #[cfg(target_os = "macos")]
    fn render(&mut self, showing: &Showing, size: (u32, u32))
    -> Result<&metal::TextureRef, String>;
}
