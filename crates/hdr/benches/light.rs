//! Light's curves and primaries, each over a row of values: PQ's and
//! HLG's both ways, sRGB's, BT.2020 to BT.709, and SDR colors into HDR.

use divan::{AllocProfiler, Bencher};
use hdr::Transfer;

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[divan::bench]
fn pq_to_nits(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 1.0), hdr::pq_to_nits);
}

#[divan::bench]
fn nits_to_pq(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 10_000.0), hdr::nits_to_pq);
}

#[divan::bench]
fn hlg_to_scene(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 1.0), hdr::hlg_to_scene);
}

#[divan::bench]
fn scene_to_hlg(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 1.0), hdr::scene_to_hlg);
}

#[divan::bench]
fn srgb_encode(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 1.0), hdr::srgb_encode);
}

#[divan::bench]
fn srgb_decode(bencher: Bencher) {
    common::each(bencher, &common::ramp(0.0, 1.0), hdr::srgb_decode);
}

#[divan::bench]
fn bt2020_to_bt709(bencher: Bencher) {
    common::each(bencher, &common::colors(0.0, 4.0), hdr::bt2020_to_bt709);
}

/// HLG's OOTF, scene light to nits.
#[divan::bench]
fn hlg_scene_to_nits(bencher: Bencher) {
    common::each(bencher, &common::colors(0.0, 1.0), hdr::hlg_scene_to_nits);
}

/// A subtitle's sRGB into PQ, as burned in over HDR video.
#[divan::bench]
fn sdr_to_pq(bencher: Bencher) {
    common::each(bencher, &common::colors(0.0, 1.0), |srgb| {
        hdr::sdr_to_hdr(srgb, Transfer::Pq)
    });
}

#[divan::bench]
fn sdr_to_hlg(bencher: Bencher) {
    common::each(bencher, &common::colors(0.0, 1.0), |srgb| {
        hdr::sdr_to_hdr(srgb, Transfer::Hlg)
    });
}
