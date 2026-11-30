use super::*;
use crate::overlay::tests::{SDR, WHOLE, bar};

#[test]
fn copies_a_picture_at_the_canvas_size() {
    let patch = patch(&bar(2, 1, 4, 3), ((8, 8), WHOLE), (8, 8), &SDR).unwrap();
    // A pixel of nothing either side.
    assert_eq!((patch.x, patch.y), (1, 0));
    assert_eq!((patch.width, patch.height), (6, 5));
    let alpha: Vec<f32> = patch.pixels.iter().map(|pixel| pixel[3]).collect();
    assert_eq!(&alpha[..6], &[0.0; 6]);
    assert_eq!(&alpha[6..12], &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    let luma: Vec<f32> = patch.pixels[12..18].iter().map(|pixel| pixel[0]).collect();
    assert_eq!(luma, [0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn scales_a_picture_with_its_canvas() {
    // Twice the size, interpolated.
    let big = patch(&bar(2, 2, 4, 4), ((8, 8), WHOLE), (16, 16), &SDR).unwrap();
    let opaque = |patch: &Patch| {
        let mut found = (usize::MAX, usize::MAX, 0, 0);
        for (index, pixel) in patch.pixels.iter().enumerate() {
            let (x, y) = (patch.x + index % patch.width, patch.y + index / patch.width);
            if pixel[3] > 0.99 {
                found = (
                    found.0.min(x),
                    found.1.min(y),
                    found.2.max(x),
                    found.3.max(y),
                );
            }
        }
        found
    };
    // It covers 4 to 11; its edges are part covered.
    assert_eq!(opaque(&big), (5, 5, 10, 10));
    let edge = big.pixels[(8 - big.y) * big.width + (4 - big.x)];
    assert!((edge[3] - 0.75).abs() < 1e-3, "{edge:?}");
    // Half the size, averaged: its outline and middle mix to gray.
    let small = patch(&bar(2, 2, 4, 4), ((8, 8), WHOLE), (4, 4), &SDR).unwrap();
    assert_eq!(opaque(&small), (1, 1, 2, 2));
    let inside = small.pixels[(1 - small.y) * small.width + (1 - small.x)];
    assert!((inside[0] - 0.25).abs() < 1e-3, "{inside:?}");
    // A quarter of the size: all of a corner's 4x4 pixels averaged,
    // 7 of the 16 outline.
    let quarter = patch(&bar(0, 0, 8, 8), ((8, 8), WHOLE), (2, 2), &SDR).unwrap();
    assert!(
        (quarter.pixels[0][0] - 9.0 / 16.0).abs() < 1e-3,
        "{quarter:?}"
    );
    // Off the frame, nothing.
    assert!(patch(&bar(20, 2, 4, 4), ((8, 8), WHOLE), (8, 8), &SDR).is_none());
}

#[test]
fn draws_a_picture_across_the_part_its_canvas_takes() {
    // An 8-wide canvas over the middle half of an 8-wide frame: half the
    // size, from 2.
    let patch = patch(&bar(0, 0, 8, 8), ((8, 8), [0.25, 0.5]), (8, 8), &SDR).unwrap();
    assert_eq!((patch.x, patch.width), (1, 6));
    let alpha: Vec<f32> = patch.pixels[..6].iter().map(|pixel| pixel[3]).collect();
    assert_eq!(alpha, [0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    // Down, as it was.
    assert_eq!((patch.y, patch.height), (0, 8));
}

#[test]
fn blends_into_nv12_in_limited_range() {
    let (width, height) = (8, 4);
    let mut luma = vec![100u8; width * height];
    let mut chroma = vec![128u8; width * height / 2];
    let patch = Patch::new(
        2,
        0,
        2,
        2,
        vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.5, 0.0, 0.25, 0.5],
            [0.0, 0.0, 0.0, 1.0],
            [0.0; 4],
        ],
    );
    blend_luma(&mut luma, width, &patch, false);
    blend_chroma(&mut chroma, width, &patch, false);
    assert_eq!(&luma[..width], &[100, 100, 235, 168, 100, 100, 100, 100]);
    assert_eq!(
        &luma[width..2 * width],
        &[100, 100, 16, 100, 100, 100, 100, 100]
    );
    assert_eq!(&luma[2 * width..], &[100; 16]);
    // The chroma pair over x 2-3, y 0-1: 5/8 covered, red a little.
    assert_eq!(&chroma[2..4], &[128, 142]);
    assert_eq!(&chroma[..2], &[128, 128]);
}

#[test]
fn blends_into_p010_in_its_top_ten_bits() {
    let mut luma = vec![0u8; 8];
    let mut chroma = vec![0u8; 8];
    for plane in [&mut luma, &mut chroma] {
        for sample in plane.chunks_mut(2) {
            sample.copy_from_slice(&(512u16 << 6).to_le_bytes());
        }
    }
    let patch = Patch::new(0, 0, 2, 2, vec![[1.0, 0.0, 0.0, 1.0]; 4]);
    blend_luma(&mut luma, 4, &patch, true);
    blend_chroma(&mut chroma, 4, &patch, true);
    assert_eq!(u16::from_le_bytes([luma[0], luma[1]]), 940 << 6);
    assert_eq!(u16::from_le_bytes([luma[6], luma[7]]), 940 << 6);
    assert_eq!(u16::from_le_bytes([chroma[0], chroma[1]]), 512 << 6);
    assert_eq!(u16::from_le_bytes([chroma[4], chroma[5]]), 512 << 6);
}

#[test]
fn makes_a_tile_where_its_first_drawn_into_cut_at_the_frames_edge() {
    let coding = Coding::of(None, 70);
    let mut tiles = Tiles::new((100, 70), coding);
    assert_eq!(tiles.size(), (100, 70));
    tiles.blend(1, 2, [1.0; 3], 1.0);
    // Laid over what's there.
    tiles.blend(99, 69, [1.0, 0.0, 0.0], 1.0);
    tiles.blend(99, 69, [0.0, 0.0, 1.0], 0.5);
    // Nothing, and past the frame.
    tiles.blend(70, 2, [1.0; 3], 0.0);
    tiles.blend(100, 2, [1.0; 3], 1.0);
    tiles.blend(2, 70, [1.0; 3], 1.0);
    let patches = tiles.patches();
    let boxes: Vec<_> = patches
        .iter()
        .map(|patch| (patch.x, patch.y, patch.width, patch.height))
        .collect();
    assert_eq!(boxes, [(0, 0, 64, 64), (64, 64, 36, 6)]);
    for patch in &patches {
        assert_eq!(patch.pixels.len(), patch.width * patch.height);
    }
    let lit: Vec<_> = patches[0]
        .pixels
        .iter()
        .enumerate()
        .filter(|(_, pixel)| pixel[3] > 0.0)
        .map(|(at, &pixel)| (at, pixel))
        .collect();
    assert_eq!(lit, [(2 * 64 + 1, coding.ycbcr([1.0, 1.0, 1.0, 1.0]))]);
    let corner = *patches[1].pixels.last().unwrap();
    assert_eq!(corner, coding.ycbcr([0.5, 0.0, 0.5, 1.0]));
}

#[test]
fn takes_colors_to_the_frames_signal() {
    let tiles = Tiles::new((2, 2), Coding::of(None, 2));
    assert_eq!(tiles.signal([0.25, 0.5, 1.0]), [0.25, 0.5, 1.0]);
    let pq = crate::encode::Colors::HDR10;
    let tiles = Tiles::new((2, 2), Coding::of(Some(&pq), 2160));
    let [r, g, b] = tiles.signal([1.0; 3]);
    // Graphics white, 203 nits, well below PQ's top.
    assert!((0.5..0.6).contains(&r) && (r - g).abs() < 1e-3 && (r - b).abs() < 1e-3);
}
