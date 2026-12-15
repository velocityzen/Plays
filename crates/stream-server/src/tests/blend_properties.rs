use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Whatever's drawn into tiles, and where, a pixel or a span of them up
/// to two tiles long, across tiles and past the frame's right: their
/// patches tile the frame apart, each pixel once at most, and hold what a
/// whole frame drawn into alike holds, in its colors; pixels nothing
/// covered are in none.
#[hegel::test]
fn tiles_hold_what_a_whole_frame_drawn_into_alike_holds(tc: TestCase) {
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(3 * TILE));
    let height = tc.draw(gs::integers::<usize>().min_value(1).max_value(3 * TILE));
    let coding = Coding::of(None, height as u32);
    let mut tiles = Tiles::new((width, height), coding);
    // A whole frame: premultiplied, as the tiles are.
    let mut whole = vec![[0.0f32; 4]; width * height];
    let unit = || gs::floats::<f32>().min_value(0.0).max_value(1.0);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let x = tc.draw(gs::integers::<usize>().max_value(width + 2));
        let y = tc.draw(gs::integers::<usize>().max_value(height + 2));
        let signal = [tc.draw(unit()), tc.draw(unit()), tc.draw(unit())];
        let alpha = || gs::floats::<f32>().min_value(-0.5).max_value(1.5);
        let alphas = tc.draw(gs::vecs(alpha()).min_size(1).max_size(2 * TILE));
        if let [alpha] = alphas[..] {
            tiles.blend(x, y, signal, alpha);
        } else {
            tiles.blend_span(x, y, signal, &alphas);
        }
        for (at, &alpha) in alphas.iter().enumerate() {
            let x = x + at;
            if alpha > 0.0 && x < width && y < height {
                let alpha = alpha.min(1.0);
                let pixel = &mut whole[y * width + x];
                for (value, signal) in pixel.iter_mut().zip(signal) {
                    *value = signal * alpha + *value * (1.0 - alpha);
                }
                pixel[3] = alpha + pixel[3] * (1.0 - alpha);
            }
        }
    }
    let mut seen = vec![None; width * height];
    for patch in tiles.patches() {
        assert_eq!(patch.pixels.len(), patch.width * patch.height);
        assert!(
            patch.x.is_multiple_of(2) && patch.y.is_multiple_of(2),
            "chroma's"
        );
        assert!(patch.x + patch.width <= width && patch.y + patch.height <= height);
        for (at, pixel) in patch.pixels.iter().enumerate() {
            let (x, y) = (patch.x + at % patch.width, patch.y + at / patch.width);
            let slot = &mut seen[y * width + x];
            assert!(slot.is_none(), "({x}, {y}) twice");
            *slot = Some(*pixel);
        }
    }
    for (at, (seen, whole)) in seen.into_iter().zip(whole).enumerate() {
        match seen {
            Some(pixel) => assert_eq!(pixel, coding.ycbcr(whole), "at {at}"),
            None => assert_eq!(whole[3], 0.0, "{at} drawn, in no patch"),
        }
    }
}
