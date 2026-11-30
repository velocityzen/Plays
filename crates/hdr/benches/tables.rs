//! PQ's and HLG's curves, and HLG's gain, read from their tables, over a row of values,
//! beside `light`'s worked out.

use divan::{AllocProfiler, Bencher};
use hdr::Tables;

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[divan::bench]
fn pq_nits(bencher: Bencher) {
    let tables = Tables::get();
    common::each(bencher, &common::ramp(0.0, 1.0), |s| tables.pq_nits(s));
}

#[divan::bench]
fn pq_signal(bencher: Bencher) {
    let tables = Tables::get();
    common::each(bencher, &common::ramp(0.0, 10_000.0), |nits| {
        tables.pq_signal(nits)
    });
}

#[divan::bench]
fn hlg_scene(bencher: Bencher) {
    let tables = Tables::get();
    common::each(bencher, &common::ramp(0.0, 1.0), |s| tables.hlg_scene(s));
}

#[divan::bench]
fn hlg_gain(bencher: Bencher) {
    let tables = Tables::get();
    common::each(bencher, &common::ramp(0.0, 1.0), |luma| {
        tables.hlg_gain(luma)
    });
}
