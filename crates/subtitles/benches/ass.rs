//! ASS and SSA read: a script's header, its lines, and a line that moves
//! read again for a moment of it.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::ass::{self, Dialogue, Moment, Script};

mod common;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[divan::bench]
fn header() -> Script {
    Script::parse(black_box(common::HEADER))
}

#[divan::bench]
fn line(bencher: Bencher) {
    let script = common::script();
    bencher.bench_local(|| {
        let dialogue = Dialogue::parse(black_box(common::LINE));
        ass::parse(dialogue.text, Some((&script, &dialogue)))
    });
}

/// As every text format but ASS reaches the crate from FFmpeg.
#[divan::bench]
fn line_without_a_script() -> Option<subtitles::Text> {
    ass::parse_ass(black_box(
        r"{\i1}Where{\i0} are you going,\Nso late at night?",
    ))
}

/// What a moving line's cue does each frame it shows.
#[divan::bench]
fn moving_line_at_a_moment(bencher: Bencher) {
    let script = common::script();
    let moving = common::line(&script, common::MOVING);
    let timed = moving.timed.expect("a line that moves");
    bencher.bench_local(|| ass::at(&timed, Moment::new(black_box(1.25), Some(4.0))));
}
