use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{cover, texels};
use super::*;

/// A cover's side, from one texel to more than the background has, few
/// enough that each of its texels is read.
fn side(tc: &TestCase) -> u32 {
    tc.draw(gs::integers::<u32>().min_value(1).max_value(300))
}

/// A cover's side, from one texel to as many as a large cover has, where
/// only some of its texels are read.
fn any_side(tc: &TestCase) -> u32 {
    tc.draw(gs::integers::<u32>().min_value(1).max_value(2048))
}

/// Any cover makes a background no larger than its side, nor than the
/// cover, in its shape; or none where it is all clear.
#[hegel::test]
fn any_cover_makes_a_background_in_its_shape(tc: TestCase) {
    let (width, height) = (side(&tc), side(&tc));
    let colors = tc.draw(gs::vecs(gs::integers::<u8>()).min_size(4).max_size(16));
    let color_at = |x: u32, y: u32| {
        let at = (x as usize * 7 + y as usize * 13) % (colors.len() / 4) * 4;
        [colors[at], colors[at + 1], colors[at + 2], colors[at + 3]]
    };
    let clear = (0..height).all(|y| (0..width).all(|x| color_at(x, y)[3] == 0));
    let Some(blurred) = blur(&cover(width, height, color_at)) else {
        assert!(clear, "{width}×{height}: {colors:?}");
        return;
    };
    assert!(!clear);
    let ((across, down), texels) = texels(&blurred);
    assert_eq!((across, down), shrunk(width, height));
    assert_eq!(texels.len(), (across * down) as usize);
    let side = across.max(down);
    assert_eq!(side, width.max(height).min(COVER_BACKGROUND_SIDE));
    // In its shape, as near as whole texels come.
    for (made, of) in [(across, width), (down, height)] {
        let wanted = f64::from(of) * f64::from(side) / f64::from(width.max(height));
        assert!(
            (f64::from(made) - wanted).abs() <= 0.5 + 1e-9 || made == 1,
            "{made} for {of} of {width}×{height}"
        );
        assert!(made >= 1 && made <= of);
    }
}

/// A cover of any one opaque color makes a background of one color all
/// over, opaque. Unless a channel goes past what a texel holds, it is as
/// bright, and each channel is as far from that brightness or farther, on
/// the same side.
#[hegel::test]
fn a_cover_of_any_one_color_makes_one_color_all_over(tc: TestCase) {
    let [b, g, r] = [0; 3].map(|_| tc.draw(gs::integers::<u8>()));
    let blurred = blur(&cover(any_side(&tc), any_side(&tc), |_, _| [b, g, r, 255])).unwrap();
    let texels = texels(&blurred).1;
    assert!(texels.iter().all(|&texel| texel == texels[0]), "all over");
    let [nb, ng, nr, na] = texels[0];
    assert_eq!(na, 255, "opaque");
    if more_than_a_texel_holds([b, g, r]) {
        return;
    }
    let (before, after) = (brightness([b, g, r]), brightness([nb, ng, nr]));
    assert!((before - after).abs() <= 1., "{before} → {after}");
    for (old, new) in [b, g, r].iter().zip([nb, ng, nr]) {
        let (old, new) = (f32::from(*old) - before, f32::from(new) - after);
        assert!(new.abs() + 1.5 >= old.abs(), "{old} → {new}");
        assert!(
            old.abs() < 2. || new.signum() == old.signum(),
            "{old} → {new}"
        );
    }
}

/// How bright `color` is, blue, green and red.
fn brightness(color: [u8; 3]) -> f32 {
    color.iter().zip(LUMA).map(|(&c, w)| f32::from(c) * w).sum()
}

/// Whether `color`, made more colorful, has a channel past 0 or 255.
fn more_than_a_texel_holds(color: [u8; 3]) -> bool {
    let bright = brightness(color);
    color.iter().any(|&c| {
        let grown = bright + (f32::from(c) - bright) * COVER_BACKGROUND_SATURATION;
        !(-0.5..=255.5).contains(&grown)
    })
}
