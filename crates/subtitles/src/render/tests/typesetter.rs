use std::sync::Arc;

use gpui::TestAppContext;

use super::*;
use crate::render::testing::installed;
use crate::text::parse_plain;
use crate::typeset::Typesetter as _;
use crate::{CueContent, Matrix};

const FONT: &str = "Helvetica";

/// One channel, straight over black.
struct Gray {
    width: usize,
    pixels: Vec<f32>,
}

impl Gray {
    fn new((width, height): (usize, usize)) -> Self {
        Self {
            width,
            pixels: vec![0.0; width * height],
        }
    }

    /// The pixels drawn, by where they are.
    fn drawn(&self) -> Vec<(usize, usize)> {
        (self.pixels.iter().enumerate())
            .filter(|(_, pixel)| **pixel > 0.0)
            .map(|(at, _)| (at % self.width, at / self.width))
            .collect()
    }
}

impl Target for Gray {
    fn size(&self) -> (usize, usize) {
        (self.width, self.pixels.len() / self.width)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        let pixel = &mut self.pixels[y * self.width + x];
        *pixel = signal[0] * alpha + *pixel * (1.0 - alpha);
    }
}

fn showing(texts: &[&str]) -> Showing {
    (texts.iter())
        .map(|text| {
            Arc::new(CueContent {
                texts: vec![parse_plain(text).unwrap()],
                bitmaps: Vec::new(),
            })
        })
        .collect()
}

fn picture(pixels: (u32, u32)) -> Picture {
    Picture {
        pixels,
        ycbcr: YCbCr {
            matrix: Matrix::Bt709,
            full_range: false,
        },
    }
}

/// Text shows across the middle of the bottom of the pixels, as the player
/// shows it; nothing showing draws nothing, and text drawn again over
/// fresh pixels draws them as before.
#[test]
fn text_is_drawn_at_the_middle_of_the_bottom_and_nothing_showing_draws_nothing() {
    if !installed(FONT) {
        return;
    }
    let cx = TestAppContext::with_native_text();
    let typesetter = Typesetter::new(cx.update(|cx| cx.text_system().clone()), FONT.into());
    let size = (320, 180);
    let mut typeset = typesetter.typeset(&SubtitleStyle::default(), picture((320, 180)));
    let mut gray = Gray::new(size);
    typeset.draw(&showing(&["Hello there"]), &mut gray);
    let drawn = gray.drawn();
    assert!(drawn.len() > 100, "{} drawn", drawn.len());
    assert!(
        drawn.iter().all(|&(_, y)| y > size.1 / 2),
        "below the middle"
    );
    let left = drawn.iter().map(|&(x, _)| x).min().unwrap();
    let right = drawn.iter().map(|&(x, _)| x).max().unwrap();
    assert!(left.abs_diff(size.0 - 1 - right) <= 2, "{left} to {right}");
    let mut nothing = Gray::new(size);
    typeset.draw(&showing(&[]), &mut nothing);
    assert!(nothing.drawn().is_empty());
    let mut again = Gray::new(size);
    typeset.draw(&showing(&["Hello there"]), &mut again);
    assert_eq!(again.pixels, gray.pixels);
    cx.quit();
}

/// Text is drawn as big as the pixels it's drawn into, whatever size the
/// picture's pixels are said to be.
#[test]
fn text_is_scaled_to_the_pixels_it_is_drawn_into() {
    if !installed(FONT) {
        return;
    }
    let cx = TestAppContext::with_native_text();
    let typesetter = Typesetter::new(cx.update(|cx| cx.text_system().clone()), FONT.into());
    let tall = |size: (usize, usize)| {
        let mut typeset = typesetter.typeset(&SubtitleStyle::default(), picture((1920, 1080)));
        let mut gray = Gray::new(size);
        typeset.draw(&showing(&["Hello there"]), &mut gray);
        let rows = gray.drawn().into_iter().map(|(_, y)| y);
        rows.clone().max().unwrap() - rows.min().unwrap() + 1
    };
    let (small, big) = (tall((320, 180)), tall((640, 360)));
    assert!(big.abs_diff(small * 2) <= 2, "{small} then {big} tall");
    cx.quit();
}

/// On the GPU, text is rendered into a texture the size asked for, again
/// at another size, on the GPU windows draw with; nothing showing renders
/// too.
#[cfg(target_os = "macos")]
#[test]
fn text_is_rendered_into_a_texture_the_size_asked_for() {
    if !installed(FONT) {
        return;
    }
    let cx = TestAppContext::with_native_text();
    let typesetter = Typesetter::new(cx.update(|cx| cx.text_system().clone()), FONT.into());
    let mut typeset = typesetter.typeset(&SubtitleStyle::default(), picture((320, 180)));
    for (width, height) in [(320, 180), (64, 36)] {
        let texture = typeset
            .render(&showing(&["Hello there"]), (width, height))
            .unwrap();
        let size = (texture.width(), texture.height());
        assert_eq!(size, (u64::from(width), u64::from(height)));
    }
    assert!(typeset.render(&showing(&[]), (8, 8)).is_ok());
    cx.quit();
}

/// The text system has each font after it's loaded, however large, and frees
/// the file of one it has already. One that won't load, as on macOS, keeps
/// none of the others out.
#[test]
fn fonts_are_loaded_once_and_none_keeps_another_out() {
    let cx = TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let typesetter = Typesetter::new(text_system.clone(), FONT.into());
    let (large, small) = (vec![1; 64 << 20], b"no font either".to_vec());
    let new = |file: &[u8]| {
        let file = Cow::Owned(file.to_vec());
        // On macOS, one that will not load says so.
        text_system.add_fonts(vec![file]).unwrap_or(1)
    };
    typesetter.load(vec![large.clone(), small.clone()]);
    assert_eq!([new(&large), new(&small)], [0, 0]);
    assert_eq!(new(b"another"), 1);
    // What it has already is passed over.
    typesetter.load(vec![large, small]);
    typesetter.load(Vec::new());
    cx.quit();
}
