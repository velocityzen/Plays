//! A bitmap subtitle's picture made: a PGS line's palette indices into
//! pixels, and those into the picture that's drawn.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::bitmap::{Image, pixels};

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// A line 1440 × 120, in four colors: clear, white, black and grey.
const SIZE: (usize, usize) = (1440, 120);
const PALETTE: [u32; 4] = [0, 0xffff_ffff, 0xff00_0000, 0x8080_8080];

fn indices() -> Vec<u8> {
    let (width, height) = SIZE;
    (0..width * height).map(|i| (i % 7 % 4) as u8).collect()
}

#[divan::bench]
fn indices_into_pixels(bencher: Bencher) {
    let indices = indices();
    bencher.bench_local(|| pixels(black_box(&indices), SIZE.0, SIZE, &PALETTE));
}

#[divan::bench]
fn pixels_into_a_picture(bencher: Bencher) {
    let pixels = pixels(&indices(), SIZE.0, SIZE, &PALETTE).expect("every row");
    bencher
        .with_inputs(|| pixels.clone())
        .bench_local_values(|pixels| Image::from_bgra(SIZE.0 as u32, SIZE.1 as u32, pixels));
}
