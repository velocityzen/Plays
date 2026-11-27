//! Plain text read.

use divan::{AllocProfiler, black_box};
use subtitles::Text;
use subtitles::text::parse_plain;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

#[divan::bench]
fn plain_line() -> Option<Text> {
    parse_plain(black_box("Where are you going,\nso late at night?"))
}
