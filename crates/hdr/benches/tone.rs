//! Brightness fitted under SDR white, over a row of values from black to
//! 2,000 nits: the curve alone, and colors by their brightest channel.

use divan::{AllocProfiler, Bencher};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// 2,000 nits, relative to SDR white.
const BRIGHTEST: f32 = 2000.0 / hdr::REFERENCE_WHITE_NITS;
/// A video mastered at 1,000 nits.
const PEAK: Option<f32> = Some(1000.0 / hdr::REFERENCE_WHITE_NITS);

#[divan::bench]
fn tone_curve_to_a_peak(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, BRIGHTEST), |x| {
        hdr::tone_curve(x, 1.0, PEAK)
    });
}

#[divan::bench]
fn tone_curve_without_a_peak(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, BRIGHTEST), |x| {
        hdr::tone_curve(x, 1.0, None)
    });
}

#[divan::bench]
fn tone_map(bencher: Bencher) {
    common::each(bencher, &common::colors(0.0, BRIGHTEST), |rgb| {
        hdr::tone_map(rgb, 1.0, PEAK)
    });
}
