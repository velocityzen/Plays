//! A picture's rows shared out over the cores of the thread pool it is
//! composed in: rayon's own, or the one the caller installs.

use rayon::prelude::*;

/// Threads at most that share out a picture's rows.
const MOST_BANDS: usize = 8;
/// Rows at least that are worth a thread.
const BAND_ROWS: usize = 64;

/// Make `height` rows of `row_len` items each, with `row` filling in each
/// row.
pub(crate) fn rows<T: Clone + Default + Send>(
    row_len: usize,
    height: usize,
    row: impl Fn(usize, &mut [T]) + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); row_len * height];
    in_rows_with(&mut out, row_len, || (), |(), y, out| row(y, out));
    out
}

/// Run `row` over each of the rows of `row_len` items `pixels` holds, in
/// bands of them, each band's rows given what `kept` makes, once a band,
/// to keep from one row to the next. The last row may be shorter, as a
/// frame's plane's is, to the end of its picture.
pub(crate) fn in_rows_with<T: Send, K>(
    pixels: &mut [T],
    row_len: usize,
    kept: impl Fn() -> K + Sync,
    row: impl Fn(&mut K, usize, &mut [T]) + Sync,
) {
    if row_len == 0 || pixels.is_empty() {
        return;
    }
    let height = pixels.len().div_ceil(row_len);
    let bands = rayon::current_num_threads()
        .min(MOST_BANDS)
        .min(height.div_ceil(BAND_ROWS))
        .max(1);
    let band_rows = height.div_ceil(bands);
    pixels
        .par_chunks_mut(band_rows * row_len)
        .enumerate()
        .for_each(|(band, out)| {
            let mut kept = kept();
            for (y, out) in out.chunks_mut(row_len).enumerate() {
                row(&mut kept, band * band_rows + y, out);
            }
        });
}

#[cfg(test)]
#[path = "tests/rows.rs"]
mod tests;
