use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Stereo frames, up to a packet's, of sound of any kind: any samples,
/// those near each other as music's are, runs of silence, or the loudest
/// either way.
fn sound(tc: &TestCase) -> Vec<i16> {
    let frames = tc.draw(gs::integers::<usize>().min_value(1).max_value(FRAMES));
    let kind = tc.draw(gs::integers::<u8>().max_value(3));
    let mut sound = Vec::with_capacity(frames * 2);
    let mut last = [0i16; 2];
    for _ in 0..frames {
        for (channel, last) in last.iter_mut().enumerate() {
            let sample = match kind {
                0 => tc.draw(gs::integers::<i16>()),
                1 => last
                    .saturating_add(tc.draw(gs::integers::<i16>().min_value(-300).max_value(300))),
                2 => match tc.draw(gs::weighted_booleans(0.9)) {
                    true => 0,
                    false => tc.draw(gs::integers::<i16>()),
                },
                _ => match tc.draw(gs::booleans()) ^ (channel == 1) {
                    true => i16::MAX,
                    false => i16::MIN,
                },
            };
            *last = sample;
            sound.push(sample);
        }
    }
    sound
}

/// Whatever the sound, it comes back the same, in no more bytes than its
/// samples take.
#[hegel::test]
fn any_sound_comes_back_the_same_in_no_more_bytes_than_its_samples(tc: TestCase) {
    let sound = sound(&tc);
    let frames = sound.len() / 2;
    let frame = encode(&sound);
    assert_eq!(decode(&frame).as_ref(), Some(&sound));
    let plain = (header_bits(frames) as usize + frames * 2 * 16 + 3).div_ceil(8);
    assert!(frame.len() <= plain, "{} bytes of {plain}", frame.len());
}

/// 24-bit stereo frames, up to a packet's: any samples, those near each
/// other, or the loudest either way.
fn sound_24(tc: &TestCase) -> Vec<i32> {
    let frames = tc.draw(gs::integers::<usize>().min_value(1).max_value(FRAMES));
    let kind = tc.draw(gs::integers::<u8>().max_value(2));
    let (top, bottom) = ((1 << 23) - 1, -(1 << 23));
    let mut sound = Vec::with_capacity(frames * 2);
    let mut last = [0i32; 2];
    for _ in 0..frames {
        for (channel, last) in last.iter_mut().enumerate() {
            let sample = match kind {
                0 => tc.draw(gs::integers::<i32>().min_value(bottom).max_value(top)),
                1 => (*last + tc.draw(gs::integers::<i32>().min_value(-70_000).max_value(70_000)))
                    .clamp(bottom, top),
                _ => match tc.draw(gs::booleans()) ^ (channel == 1) {
                    true => top,
                    false => bottom,
                },
            };
            *last = sample;
            sound.push(sample);
        }
    }
    sound
}

/// Whatever the 24-bit sound, it comes back the same, in no more bytes
/// than its samples take.
#[hegel::test]
fn any_24_bit_sound_comes_back_the_same_in_no_more_bytes_than_its_samples(tc: TestCase) {
    let sound = sound_24(&tc);
    let frames = sound.len() / 2;
    let frame = encode_24(&sound);
    assert_eq!(decode_24(&frame).as_ref(), Some(&sound));
    let plain = (header_bits(frames) as usize + frames * 2 * 24 + 3).div_ceil(8);
    assert!(frame.len() <= plain, "{} bytes of {plain}", frame.len());
}
