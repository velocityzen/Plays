//! A 4K row fitted to an SDR screen, as Plays' threads each do a row of a
//! picture: RGB48 in PQ and HLG, and Dolby Vision's planes reshaped; and
//! a tone mapper made, and its gamma set. And a row fitted to an SDR TV, or
//! reshaped into HDR10, as the stream server does a cast's.

use divan::counter::ItemsCount;
use divan::{AllocProfiler, Bencher, black_box};
use hdr::testing::{reshaping, streamed_reshaping};
use hdr::{Reshaping, ToneMapper, Transfer, TvMapper};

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
        .bench_local(|| mapper.row(0, black_box(&rgb48), black_box(&mut bgra)));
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

/// `row` for a TV: RGB48 in place, coded by BT.1886.
fn tv_row(bencher: Bencher, transfer: Transfer, peak: Option<f32>) {
    let mut mapper = TvMapper::new();
    mapper.set_peak(peak);
    bencher
        .counter(ItemsCount::new(common::ROW))
        .with_inputs(rgb48)
        .bench_local_refs(|rgb48| mapper.row(transfer, 0, black_box(rgb48)));
}

#[divan::bench]
fn tv_pq_row(bencher: Bencher) {
    tv_row(bencher, Transfer::Pq, PEAK);
}

#[divan::bench]
fn tv_hlg_row(bencher: Bencher) {
    tv_row(bencher, Transfer::Hlg, Some(hdr::HLG_PEAK_NITS));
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
        .bench_local(|| mapper.reshaped_row(reshaping, 0, black_box(rows), black_box(&mut bgra)));
}

#[divan::bench]
fn reshaped_row_of_polynomials(bencher: Bencher) {
    reshaped_row(bencher, &reshaping());
}

#[divan::bench]
fn reshaped_row_streamed(bencher: Bencher) {
    reshaped_row(bencher, &streamed_reshaping());
}

/// Dolby Vision's planes reshaped for a TV, into RGB48 coded by BT.1886,
/// or into HDR10's PQ (`hdr10`).
fn tv_reshaped_row(bencher: Bencher, hdr10: bool) {
    let reshaping = reshaping();
    let mut mapper = TvMapper::new();
    mapper.set_peak(reshaping.peak_nits());
    let planes = planes();
    let rows = planes.each_ref().map(Vec::as_slice);
    let mut rgb48 = vec![0; common::ROW * 6];
    bencher
        .counter(ItemsCount::new(common::ROW))
        .bench_local(|| {
            if hdr10 {
                mapper.reshaped_hdr10_row(&reshaping, black_box(rows), black_box(&mut rgb48));
            } else {
                mapper.reshaped_row(&reshaping, 0, black_box(rows), black_box(&mut rgb48));
            }
        });
}

#[divan::bench]
fn tv_reshaped_row_of_polynomials(bencher: Bencher) {
    tv_reshaped_row(bencher, false);
}

#[divan::bench]
fn hdr10_reshaped_row_of_polynomials(bencher: Bencher) {
    tv_reshaped_row(bencher, true);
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
