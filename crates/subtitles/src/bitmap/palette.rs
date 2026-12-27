//! Converts palette indices to pixels.

/// Converts an image from palette indices to BGRA pixels.
///
/// Each row starts `stride` bytes after the previous one in `indices`. The
/// colors in `palette` are `0xAARRGGBB`. An index outside the palette gives a
/// transparent pixel.
///
/// Returns `None` if `indices` does not have all the rows.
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
