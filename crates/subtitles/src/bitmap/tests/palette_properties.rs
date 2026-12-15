use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A bitmap's width, height and stride, its palette indices, some past
/// the palette, and the palette.
#[hegel::composite]
fn bitmap(tc: &TestCase) -> (usize, usize, usize, Vec<u8>, Vec<u32>) {
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(11));
    let height = tc.draw(gs::integers::<usize>().min_value(1).max_value(11));
    let stride = width + tc.draw(gs::integers::<usize>().max_value(3));
    let count = stride * (height - 1) + width;
    let indices = tc.draw(
        gs::vecs(gs::integers::<u8>().max_value(11))
            .min_size(count)
            .max_size(count),
    );
    let palette = tc.draw(gs::vecs(gs::integers::<u32>()).max_size(7));
    (width, height, stride, indices, palette)
}

#[hegel::test]
fn a_bitmaps_indices_become_its_palettes_colors(tc: TestCase) {
    let (width, height, stride, indices, palette) = tc.draw(bitmap());
    let made = pixels(&indices, stride, (width, height), &palette).unwrap();
    assert_eq!(made.len(), width * height * 4);
    for (n, pixel) in made.chunks(4).enumerate() {
        let index = indices[n / width * stride + n % width];
        let color = palette.get(usize::from(index)).copied().unwrap_or(0);
        assert_eq!(pixel, &color.to_le_bytes()[..]);
    }
}

#[hegel::test]
fn any_bitmap_gives_whole_rows_or_none(tc: TestCase) {
    let width = tc.draw(gs::integers::<usize>().max_value(19));
    let height = tc.draw(gs::integers::<usize>().max_value(19));
    // Often about as wide as the bitmap, and as many indices as it needs.
    let stride = tc.draw(hegel::one_of!(
        gs::integers::<usize>().max_value(19),
        gs::integers::<usize>()
            .min_value(width.saturating_sub(1))
            .max_value(width + 1),
    ));
    let needed = stride * height.saturating_sub(1) + width;
    let count = tc.draw(hegel::one_of!(
        gs::integers::<usize>().max_value(199),
        gs::integers::<usize>()
            .min_value(needed.saturating_sub(1))
            .max_value(needed + 1),
    ));
    let indices = tc.draw(gs::binary().min_size(count).max_size(count));
    let palette = tc.draw(gs::vecs(gs::integers::<u32>()).max_size(3));
    let made = pixels(&indices, stride, (width, height), &palette);
    // Some for a bitmap of rows as wide as it is, of indices enough.
    assert_eq!(
        made.is_some(),
        width > 0 && height > 0 && stride >= width && indices.len() >= needed,
        "{width} × {height}, {stride} apart, of {}",
        indices.len()
    );
    if let Some(made) = made {
        assert_eq!(made.len(), width * height * 4);
    }
}
