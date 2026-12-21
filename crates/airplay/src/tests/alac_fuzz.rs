use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A frame as a sender might send it, or nearly: one coded here, cut
/// short, a few of its bits flipped, or any bytes.
fn frame(tc: &TestCase) -> Vec<u8> {
    if tc.draw(gs::weighted_booleans(0.2)) {
        return tc.draw(gs::binary().max_size(2048));
    }
    let frames = tc.draw(gs::integers::<usize>().min_value(1).max_value(FRAMES));
    let sound = tc.draw(
        gs::vecs(gs::integers::<i16>().min_value(-2000).max_value(2000))
            .min_size(frames * 2)
            .max_size(frames * 2),
    );
    let mut frame = encode(&sound);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        let bit = tc.draw(gs::integers::<usize>().max_value(frame.len() * 8 - 1));
        frame[bit / 8] ^= 1 << (bit % 8);
    }
    if tc.draw(gs::weighted_booleans(0.2)) {
        frame.truncate(tc.draw(gs::integers::<usize>().max_value(frame.len())));
    }
    frame
}

/// Whatever a sender sends, decoding it ends, and what it gives is whole
/// frames of stereo, no more than a packet's.
#[hegel::test]
fn any_bytes_decode_to_whole_stereo_frames_or_nothing(tc: TestCase) {
    if let Some(samples) = decode(&frame(&tc)) {
        assert!(samples.len().is_multiple_of(2));
        assert!(samples.len() <= FRAMES * 2);
    }
}
