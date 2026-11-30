//! What the benchmarks feed in: a 4K picture's row of each, its values
//! ramping from one end to the other, as a picture's change smoothly.

// Each benchmark takes what it needs of these.
#![allow(dead_code)]

use divan::counter::ItemsCount;
use divan::{Bencher, black_box};

/// Pixels in a row of a 4K picture.
pub const ROW: usize = 3840;

/// `ROW` values from `low` to `high`.
pub fn ramp(low: f32, high: f32) -> Vec<f32> {
    (0..ROW)
        .map(|i| low + (high - low) * i as f32 / (ROW - 1) as f32)
        .collect()
}

/// `ROW` colors, each channel ramping from `low` to `high` from a third
/// of the row further on than the one before, around again from the end.
pub fn colors(low: f32, high: f32) -> Vec<[f32; 3]> {
    let ramp = ramp(low, high);
    (0..ROW)
        .map(|i| std::array::from_fn(|c| ramp[(i + c * ROW / 3) % ROW]))
        .collect()
}

/// `colors` as 16-bit codes: signals in 0..=1 to 0..=65535.
pub fn codes() -> Vec<[u16; 3]> {
    colors(0.0, 1.0)
        .into_iter()
        .map(|color| color.map(|c| (c * 65535.0).round() as u16))
        .collect()
}

/// `f` of each of `inputs`, into a row kept from one run to the next.
pub fn each<I: Copy, O: Copy + Default>(bencher: Bencher, inputs: &[I], f: impl Fn(I) -> O) {
    let mut out = vec![O::default(); inputs.len()];
    bencher
        .counter(ItemsCount::new(inputs.len()))
        .bench_local(|| {
            for (out, &input) in out.iter_mut().zip(black_box(inputs)) {
                *out = f(input);
            }
            black_box(&mut out);
        });
}
