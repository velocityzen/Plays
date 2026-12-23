use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::bitmap::pixels;
use crate::testing::broken_bytes;

/// A segment of a display set, as a packet has it.
fn segment(kind: u8, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len()).unwrap().to_be_bytes();
    [&[kind][..], &length, payload].concat()
}

/// A display set of two objects, both cropped, after its window's segment.
fn whole() -> Vec<u8> {
    let object = |id: u8, crop: [u16; 4]| {
        let crop = crop.map(u16::to_be_bytes).concat();
        [&[0, id, 0, 0x80, 0, 10, 0, 20][..], &crop].concat()
    };
    let presentation = [
        &[7, 128, 4, 56, 0x10, 0, 1, 0x80, 0, 0, 2][..],
        &object(0, [1, 2, 3, 4]),
        &object(1, [0, 0, 8, 6]),
    ];
    [
        segment(0x17, &[1, 0, 0, 0, 0, 0, 0, 8, 0, 6]),
        segment(PRESENTATION, &presentation.concat()),
        segment(0x80, &[]),
    ]
    .concat()
}

/// Whatever crops a broken set has, what's shown of an image is a part of
/// it, all there.
#[hegel::test]
fn a_broken_sets_crops_show_a_part_of_their_images(tc: TestCase) {
    let mut crops = Crops::default();
    crops.read(&whole());
    assert_eq!(
        [crops.of(0), crops.of(1)],
        [[1, 2, 3, 4], [0, 0, 8, 6]].map(Some)
    );
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(3)) {
        crops.read(&broken_bytes(&tc, &whole()));
    }
    let size = || gs::integers::<usize>().min_value(1).max_value(12);
    let (width, height) = (tc.draw(size()), tc.draw(size()));
    let stride = width + tc.draw(gs::integers::<usize>().max_value(3));
    let indices = vec![0; stride * height];
    for index in 0..3 {
        let crop = crops.of(index);
        let shown = cropped(&indices, stride, (width, height), crop);
        assert!(shown.is_some() || crop.is_some());
        if let Some((part, (across, down))) = shown {
            assert!((1..=width).contains(&across) && (1..=height).contains(&down));
            let pixels = pixels(part, stride, (across, down), &[0xFF]);
            assert_eq!(pixels.map(|pixels| pixels.len()), Some(across * down * 4));
        }
    }
}
