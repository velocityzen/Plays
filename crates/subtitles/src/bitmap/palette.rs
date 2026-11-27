//! Bitmap subtitles' pictures (PGS, VobSub, DVB): palette indices turned
//! into pixels.

/// A bitmap's `height` rows of `width` palette indices, `stride` bytes
/// apart in `indices`, as pixels: each its color in `palette`, 0xAARRGGBB,
/// which is BGRA in memory on little-endian machines, the byte order gpui
/// reads images in; an index past it is clear. None if the rows aren't all
/// there.
pub fn pixels(
    indices: &[u8],
    stride: usize,
    (width, height): (usize, usize),
    palette: &[u32],
) -> Option<Vec<u8>> {
    let needed = stride
        .checked_mul(height.checked_sub(1)?)?
        .checked_add(width)?;
    if width == 0 || stride < width || indices.len() < needed {
        return None;
    }
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in indices.chunks(stride).take(height) {
        for &index in &row[..width] {
            let color = palette.get(usize::from(index)).copied().unwrap_or(0);
            pixels.extend_from_slice(&color.to_le_bytes());
        }
    }
    Some(pixels)
}

#[cfg(test)]
#[path = "tests/palette_properties.rs"]
mod properties;
