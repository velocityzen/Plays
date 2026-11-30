//! Dolby Vision's IPT reshaped, over a row of pixels: by profile 5's first
//! frame's curves (polynomials), and by curves shaped as streams' are
//! (eight pieces of luma, MMR chroma); and a frame's RPU read.

use divan::{AllocProfiler, Bencher, black_box};
use ffmpeg_next::frame;
use ffmpeg_next::util::format::Pixel;
use hdr::Reshaping;
use hdr::testing::{attach_rpu, profile5, reshaping, streamed_reshaping};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// `ROW` pixels' samples: luma ramping from black to white, chroma
/// around neutral.
fn samples() -> Vec<[f32; 3]> {
    common::colors(0.0, 1.0)
        .into_iter()
        .map(|[i, p, t]| [i, 0.4 + p / 5.0, 0.4 + t / 5.0])
        .collect()
}

#[divan::bench]
fn lms_signal_of_polynomials(bencher: Bencher) {
    let reshaping = reshaping();
    common::each(bencher, &samples(), |s| reshaping.lms_signal(s));
}

#[divan::bench]
fn lms_signal_streamed(bencher: Bencher) {
    let reshaping = streamed_reshaping();
    common::each(bencher, &samples(), |s| reshaping.lms_signal(s));
}

#[divan::bench]
fn lms_to_rgb(bencher: Bencher) {
    let reshaping = streamed_reshaping();
    common::each(bencher, &common::colors(0.0, 1000.0), |lms| {
        reshaping.lms_to_rgb(lms)
    });
}

/// A frame's RPU read into its reshaping, as every Dolby Vision frame's is.
#[divan::bench]
fn reshaping_of_a_frame(bencher: Bencher) {
    let (header, mapping, color) = profile5();
    let mut frame = frame::Video::new(Pixel::P010LE, 4, 2);
    attach_rpu(&mut frame, &header, &mapping, &color, None);
    bencher.bench_local(|| Reshaping::of(black_box(&frame)));
}

#[divan::bench]
fn shader_params(bencher: Bencher) {
    let reshaping = streamed_reshaping();
    bencher.bench_local(|| black_box(&reshaping).shader_params());
}
