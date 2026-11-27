//! The cue queue asked what shows, a frame at a time (60 a second): lines
//! that stay as they are, one that moves and fades, and karaoke.

use std::sync::Arc;

use divan::{AllocProfiler, Bencher};
use subtitles::text::parse_plain;
use subtitles::{Cue, CueContent, CueQueue, Text};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

const FRAME: f64 = 1.0 / 60.0;

/// A queue showing `texts`, one cue each, from 0 to 10 seconds.
fn queue(texts: Vec<Text>) -> CueQueue {
    let mut queue = CueQueue::default();
    for text in texts {
        let content = CueContent {
            texts: vec![text],
            bitmaps: Vec::new(),
        };
        queue.push(Cue::new(0.0, Some(10.0), Some(Arc::new(content))));
    }
    queue
}

/// What `queue` shows a frame after the last, from the start again after
/// most of 10 seconds.
fn frames(bencher: Bencher, mut queue: CueQueue) {
    let mut frame = 0_u32;
    bencher.bench_local(move || {
        frame = (frame + 1) % 590;
        queue.showing(f64::from(frame) * FRAME)
    });
}

#[divan::bench]
fn still_lines(bencher: Bencher) {
    let script = common::script();
    let texts = vec![
        parse_plain("Where are you going,\nso late at night?").expect("words"),
        common::line(&script, common::LINE),
    ];
    frames(bencher, queue(texts));
}

#[divan::bench]
fn moving_line(bencher: Bencher) {
    let script = common::script();
    frames(bencher, queue(vec![common::line(&script, common::MOVING)]));
}

#[divan::bench]
fn karaoke(bencher: Bencher) {
    let script = common::script();
    frames(bencher, queue(vec![common::line(&script, common::KARAOKE)]));
}
