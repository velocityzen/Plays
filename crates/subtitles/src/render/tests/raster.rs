use gpui::Rgba;

use super::*;
use crate::render::testing::{Canvas, canvas};

/// One channel, straight over black.
struct Gray {
    width: usize,
    pixels: Vec<f32>,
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

#[test]
fn a_clipped_target_takes_only_pixels_centered_within_or_outside() {
    let blended = |rect: [f32; 4], inverse: bool| {
        let mut target = Gray {
            width: 4,
            pixels: vec![0.0; 4],
        };
        let mut clipped = Clipped {
            target: &mut target,
            rect,
            inverse,
        };
        for x in 0..4 {
            clipped.blend(x, 0, [1.0; 3], 1.0);
        }
        assert_eq!(clipped.size(), (4, 1));
        assert_eq!(clipped.signal([0.5; 3]), [0.5; 3]);
        target.pixels
    };
    assert_eq!(blended([1.0, 0.0, 3.0, 1.0], false), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(blended([1.0, 0.0, 3.0, 1.0], true), [1.0, 0.0, 0.0, 1.0]);
    // In if its center is: on the left and top, not the right and bottom.
    assert_eq!(blended([1.5, 0.5, 3.5, 1.0], false), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(blended([1.6, 0.0, 3.6, 1.0], false), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(blended([0.0, 0.0, 3.5, 0.5], false), [0.0; 4]);
}

#[test]
fn samples_bitmaps_the_way_they_are_turned() {
    // A 2 x 1 image, white on the left and clear on the right, turned a
    // quarter clockwise into a 1 x 2 spot: white goes to the top.
    let pixels = [255, 255, 255, 255, 0, 0, 0, 0];
    let image = Image::from_bgra(2, 1, pixels.to_vec()).unwrap();
    let turned = ContentTransform {
        origin: [0.0, 1.0],
        across: [0.0, -1.0],
        down: [1.0, 0.0],
    };
    let mut target = Gray {
        width: 1,
        pixels: vec![0.0; 2],
    };
    draw_image(&mut target, &image, [0.0, 0.0, 1.0, 1.0], turned);
    assert_eq!(target.pixels, [1.0, 0.0]);
}

#[test]
fn a_translucent_bitmap_blends_in_its_own_color() {
    // Half clear white over black: half white, not darkened by its alpha.
    let image = Image::from_bgra(1, 1, vec![255, 255, 255, 128]).unwrap();
    let mut target = Gray {
        width: 1,
        pixels: vec![0.0],
    };
    draw_image(
        &mut target,
        &image,
        [0.0, 0.0, 1.0, 1.0],
        ContentTransform::IDENTITY,
    );
    assert!(
        (target.pixels[0] - 128.0 / 255.0).abs() < 1e-4,
        "{}",
        target.pixels[0]
    );
}

#[test]
fn draws_bitmaps_and_boxes_over_the_picture() {
    let mut picture = canvas(8, 8, |_, _| [0; 3]);
    // A 2 x 2 image: opaque white on the left, clear on the right.
    let pixels = [
        255, 255, 255, 255, 0, 0, 0, 0, //
        255, 255, 255, 255, 0, 0, 0, 0,
    ];
    let image = Image::from_bgra(2, 2, pixels.to_vec()).unwrap();
    draw_image(
        &mut picture,
        &image,
        [0.5, 0.5, 0.5, 0.5],
        ContentTransform::IDENTITY,
    );
    let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels[y * canvas.width + x];
    assert_eq!(at(&picture, 4, 4), [65535; 3]);
    assert_eq!(at(&picture, 7, 7), [0; 3]);
    assert_eq!(at(&picture, 3, 3), [0; 3]);

    let mut picture = canvas(8, 8, |_, _| [0; 3]);
    let bounds = Bounds {
        origin: point(px(1.), px(1.)),
        size: size(px(2.), px(2.)),
    };
    let red = Hsla::from(Rgba {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 0.5,
    });
    fill_rounded(&mut picture, bounds, 0.0, red, 2.0);
    assert_eq!(at(&picture, 2, 2), [32768, 0, 0]);
    assert_eq!(at(&picture, 5, 5), [32768, 0, 0]);
    assert_eq!(at(&picture, 1, 1), [0; 3]);
    assert_eq!(at(&picture, 6, 6), [0; 3]);
}
