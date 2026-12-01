//! A cast's HDR frames converted for a device: a 1080p and a 4K frame's
//! rows, PQ and HLG fitted to SDR, and Dolby Vision's reshaped into SDR
//! and HDR10, between the scalings either side. On one thread, as each of
//! the cores does its share of a frame's rows, and on all of them.

use divan::counter::ItemsCount;
use divan::{AllocProfiler, Bencher};
use hdr::testing::reshaping;
use hdr::{HLG_PEAK_NITS, Transfer};
use stream_server::testing::HdrRows;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// The frames, by name.
const FRAMES: [&str; 2] = ["1080p", "4K"];

fn size(frame: &str) -> (u32, u32) {
    match frame {
        "1080p" => (1920, 1080),
        _ => (3840, 2160),
    }
}

/// A video mastered at 1,000 nits.
const PEAK: Option<f32> = Some(1000.0);

/// `rows` converted, made anew for each run, as a conversion is in place:
/// on one thread, or on as many as there are cores.
fn convert(bencher: Bencher, threads: usize, rows: impl Fn() -> HdrRows + Sync) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("threads");
    let pixels = {
        let rows = rows();
        rows.pixels()
    };
    bencher
        .counter(ItemsCount::new(pixels))
        .with_inputs(rows)
        .bench_local_refs(|rows| pool.install(|| rows.convert()));
}

const ONE: usize = 1;

#[divan::bench(args = FRAMES, sample_count = 30, sample_size = 1)]
fn pq_to_sdr(bencher: Bencher, frame: &str) {
    convert(bencher, ONE, || {
        HdrRows::fitted(size(frame), Transfer::Pq, PEAK)
    });
}

#[divan::bench(args = FRAMES, sample_count = 30, sample_size = 1)]
fn hlg_to_sdr(bencher: Bencher, frame: &str) {
    convert(bencher, ONE, || {
        HdrRows::fitted(size(frame), Transfer::Hlg, Some(HLG_PEAK_NITS))
    });
}

#[divan::bench(args = FRAMES, sample_count = 30, sample_size = 1)]
fn dolby_vision_to_sdr(bencher: Bencher, frame: &str) {
    convert(bencher, ONE, || {
        HdrRows::reshaped(size(frame), reshaping(), false)
    });
}

#[divan::bench(args = FRAMES, sample_count = 30, sample_size = 1)]
fn dolby_vision_to_hdr10(bencher: Bencher, frame: &str) {
    convert(bencher, ONE, || {
        HdrRows::reshaped(size(frame), reshaping(), true)
    });
}

/// A 4K frame of PQ on every core, as a cast's is.
#[divan::bench(sample_count = 30, sample_size = 1)]
fn pq_to_sdr_on_every_core(bencher: Bencher) {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    convert(bencher, cores, || {
        HdrRows::fitted(size("4K"), Transfer::Pq, PEAK)
    });
}
