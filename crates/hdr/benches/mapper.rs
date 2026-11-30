//! A 4K row fitted to an SDR screen, as Plays' threads each do a row of a
//! picture: RGB48 in PQ and HLG, and Dolby Vision's planes reshaped; and
//! a tone mapper made, and its gamma set.

use divan::counter::ItemsCount;
use divan::{AllocProfiler, Bencher, black_box};
use hdr::testing::{reshaping, streamed_reshaping};
use hdr::{Reshaping, ToneMapper, Transfer};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// A video mastered at 1,000 nits.
const PEAK: Option<f32> = Some(1000.0);

/// `common::codes` as RGB48LE.
fn rgb48() -> Vec<u8> {
    common::codes()
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect()
}

fn row(bencher: Bencher, mapper: &ToneMapper) {
    let rgb48 = rgb48();
    let mut bgra = vec![0; common::ROW * 4];
    bencher
        .counter(ItemsCount::new(common::ROW))
        .bench_local(|| mapper.row(black_box(&rgb48), black_box(&mut bgra)));
}

#[divan::bench]
fn pq_row(bencher: Bencher) {
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_peak(PEAK);
    row(bencher, &mapper);
}

#[divan::bench]
fn pq_row_without_a_peak(bencher: Bencher) {
    row(bencher, &ToneMapper::new(Transfer::Pq));
}

#[divan::bench]
fn hlg_row(bencher: Bencher) {
    let mut mapper = ToneMapper::new(Transfer::Hlg);
    mapper.set_peak(Some(hdr::HLG_PEAK_NITS));
    row(bencher, &mapper);
}

/// `common::codes`' luma ramping, chroma around neutral, as 16-bit
/// planes of 10-bit codes in their top bits.
fn planes() -> [Vec<u8>; 3] {
    let codes = common::codes();
    std::array::from_fn(|c| {
        codes
            .iter()
            .map(|pixel| match c {
                0 => pixel[0],
                _ => 26_000 + pixel[c] / 5,
            })
            .flat_map(|code| (code & !0x3f).to_le_bytes())
            .collect()
    })
}

fn reshaped_row(bencher: Bencher, reshaping: &Reshaping) {
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_peak(reshaping.peak_nits());
    let planes = planes();
    let rows = planes.each_ref().map(Vec::as_slice);
    let mut bgra = vec![0; common::ROW * 4];
    bencher
        .counter(ItemsCount::new(common::ROW))
        .bench_local(|| mapper.reshaped_row(reshaping, black_box(rows), black_box(&mut bgra)));
}

#[divan::bench]
fn reshaped_row_of_polynomials(bencher: Bencher) {
    reshaped_row(bencher, &reshaping());
}

#[divan::bench]
fn reshaped_row_streamed(bencher: Bencher) {
    reshaped_row(bencher, &streamed_reshaping());
}

/// Its sRGB encoding's table made, with the tables shared already.
#[divan::bench]
fn made(bencher: Bencher) {
    hdr::Tables::get();
    bencher.bench_local(|| ToneMapper::new(black_box(Transfer::Pq)));
}

/// Its gamma changed, as Settings' slider does, its table made again.
#[divan::bench]
fn gamma_set(bencher: Bencher) {
    let mut mapper = ToneMapper::new(Transfer::Pq);
    let mut gamma = 1.0;
    bencher.bench_local(|| {
        gamma = if gamma == 1.0 { 1.2 } else { 1.0 };
        mapper.set_gamma(black_box(gamma));
    });
}
