use hegel::TestCase;
use hegel::generators as gs;

use super::tests::read;
use super::*;

#[hegel::test]
fn any_bytes_are_read_or_refused_without_panicking(tc: TestCase) {
    let mut bytes = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(6)) {
        bytes.push(tc.draw(gs::integers::<u8>()));
        bytes.push(tc.draw(gs::sampled_from(vec![
            0, 1, 5, 125, 126, 127, 0x80, 0x85, 0xff,
        ])));
        bytes.extend(tc.draw(gs::binary().max_size(24)));
    }
    for end in [End::Client, End::Server] {
        if let Ok(incoming) = read(end, &bytes) {
            assert!(incoming.len() <= bytes.len());
        }
    }
}
