//! Helpers for the tests of the layout and the drawing.

use gpui::{Bounds, ContentTransform, Pixels, px, size};

use crate::render::layout::Framing;
use crate::render::raster::Target;
use crate::ycbcr::YCbCr;

/// The picture that subtitles are drawn over in tests: mid grey, so white text
/// is lighter and a black outline or box darker.
pub(crate) const GREY: u16 = 32768;

/// RGB pixels, 16 bits a sample, in sRGB.
pub(crate) struct Canvas {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<[u16; 3]>,
}

impl Target for Canvas {
    fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let alpha = alpha.min(1.0);
        let pixel = &mut self.pixels[y * self.width + x];
        for (sample, signal) in pixel.iter_mut().zip(signal) {
            let base = f32::from(*sample) / 65535.0;
            let mixed = signal * alpha + base * (1.0 - alpha);
            *sample = (mixed.clamp(0.0, 1.0) * 65535.0).round() as u16;
        }
    }
}

/// A canvas `width` × `height`, each pixel as `pixel` gives it.
pub(crate) fn canvas(
    width: usize,
    height: usize,
    pixel: impl Fn(usize, usize) -> [u16; 3],
) -> Canvas {
    Canvas {
        width,
        height,
        pixels: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| pixel(x, y))
            .collect(),
    }
}

/// The pixels `pick` picks, as their left, top, right and bottom
/// (inclusive), if there are any.
pub(crate) fn extent(canvas: &Canvas, pick: impl Fn([u16; 3]) -> bool) -> Option<[f32; 4]> {
    let mut found: Option<[usize; 4]> = None;
    for (i, pixel) in canvas.pixels.iter().enumerate() {
        if pick(*pixel) {
            let (x, y) = (i % canvas.width, i / canvas.width);
            let [left, top, right, bottom] = found.get_or_insert([x, y, x, y]);
            *left = (*left).min(x);
            *top = (*top).min(y);
            *right = (*right).max(x);
            *bottom = (*bottom).max(y);
        }
    }
    found.map(|bounds| bounds.map(|edge| edge as f32))
}

/// A picture of `size`, upright or (`turned`) a quarter turn clockwise,
/// none of it cropped.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turned {
    pub(crate) size: (f32, f32),
    pub(crate) turned: bool,
}

impl Turned {
    /// Its size as it shows: turned, if it is.
    pub(crate) fn shown(self) -> (f32, f32) {
        let (width, height) = self.size;
        if self.turned {
            (height, width)
        } else {
            (width, height)
        }
    }
}

impl Framing for Turned {
    fn fit(&self, bounds: Bounds<Pixels>, cover: bool) -> Bounds<Pixels> {
        let (width, height) = self.shown();
        let across = f32::from(bounds.size.width) / width;
        let down = f32::from(bounds.size.height) / height;
        let scale = if cover {
            across.max(down)
        } else {
            across.min(down)
        };
        Bounds::centered_at(bounds.center(), size(px(width * scale), px(height * scale)))
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        let (width, height) = (f32::from(shown.size.width), f32::from(shown.size.height));
        if self.turned {
            (height, width)
        } else {
            (width, height)
        }
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        if !self.turned {
            return (rect, ContentTransform::IDENTITY);
        }
        // The decoded picture's left is the shown one's top, and its top
        // the shown one's right.
        let [x, y, width, height] = rect;
        let turned = ContentTransform {
            origin: [0.0, 1.0],
            across: [0.0, -1.0],
            down: [1.0, 0.0],
        };
        ([1.0 - y - height, x, height, width], turned)
    }
}

/// Whether the font `family` is installed here, as a test drawing with it
/// needs: said where it isn't.
pub(crate) fn installed(family: &str) -> bool {
    let cx = gpui::TestAppContext::with_native_text();
    let here = cx.update(|cx| {
        cx.text_system()
            .font_id(&gpui::font(family.to_owned()))
            .is_ok()
    });
    cx.quit();
    if !here {
        test_skipped::skip(test_skipped::Need::Fonts, &format!("no {family} font here"));
    }
    here
}

#[track_caller]
pub(crate) fn near(seen: f32, expected: f32, slack: f32) {
    assert!(
        (seen - expected).abs() <= slack,
        "{seen}, not {expected} (±{slack})"
    );
}

/// An upright picture, shown as big as it's decoded: of so many pixels
/// across and down, and encoded as Y'CbCr as it says, where that's known.
pub(crate) struct Upright(pub(crate) Option<(f32, f32)>, pub(crate) Option<YCbCr>);

impl Framing for Upright {
    fn fit(&self, bounds: Bounds<Pixels>, _: bool) -> Bounds<Pixels> {
        bounds
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        (f32::from(shown.size.width), f32::from(shown.size.height))
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        (rect, ContentTransform::IDENTITY)
    }

    fn pixels(&self) -> Option<(f32, f32)> {
        self.0
    }

    fn ycbcr(&self) -> Option<YCbCr> {
        self.1
    }
}
