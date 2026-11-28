//! A cue written as WebVTT, as a cast's subtitles are; SubRip's are
//! written the same way.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::ass::parse_ass;
use subtitles::webvtt::write_cue;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[divan::bench]
fn cue_written(bencher: Bencher) {
    let texts = [parse_ass(r"{\an8}Where are you going,\N{\i1}so late at night?").expect("words")];
    let mut out = String::with_capacity(256);
    bencher.bench_local(|| {
        out.clear();
        write_cue(&mut out, (3661.5, 3664.0), black_box(&texts));
        out.len()
    });
}
