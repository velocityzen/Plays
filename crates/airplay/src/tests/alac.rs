use super::*;

/// A packet of stereo frames, each `frame(i)`.
fn packet(frames: usize, frame: impl FnMut(usize) -> [i16; 2]) -> Vec<i16> {
    (0..frames).flat_map(frame).collect()
}

/// The bytes of a frame sent as its samples are.
fn plain_bytes(frames: usize) -> usize {
    (header_bits(frames) as usize + frames * 2 * 16 + 3).div_ceil(8)
}

/// A tone in each channel, a fifth apart, as music is.
fn tone(frames: usize) -> Vec<i16> {
    packet(frames, |i| {
        let t = i as f64 / 44_100.0;
        let left = (t * 440.0 * std::f64::consts::TAU).sin() * 12_000.0;
        let right = (t * 660.0 * std::f64::consts::TAU).sin() * 9_000.0;
        [left as i16, right as i16]
    })
}

/// The tone in 24 bits: each sample 256 times the 16-bit one, and its low
/// byte the finest detail, which goes as it is.
fn tone_24(frames: usize) -> Vec<i32> {
    tone(frames)
        .into_iter()
        .enumerate()
        .map(|(at, sample)| i32::from(sample) << 8 | (at * 37 % 256) as i32)
        .collect()
}

/// The bytes of a frame of 24-bit samples sent as they are.
fn plain_bytes_24(frames: usize) -> usize {
    (header_bits(frames) as usize + frames * 2 * 24 + 3).div_ceil(8)
}

/// The bytes shifted off, as a frame's header says.
fn shifted(frame: &[u8]) -> u32 {
    u32::from_be_bytes(frame[..4].try_into().unwrap()) >> 10 & 0b11
}

/// Samples no prediction gets near: noise from a fixed seed.
fn noise(frames: usize) -> Vec<i16> {
    let mut seed = 0x2545_f491_u32;
    packet(frames, |_| {
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as i16
        };
        [next(), next()]
    })
}

#[test]
fn a_tone_comes_back_the_same_in_well_under_the_bytes_of_its_samples() {
    let sound = tone(FRAMES);
    let frame = encode(&sound);
    assert_eq!(decode(&frame), Some(sound));
    assert!(
        frame.len() < plain_bytes(FRAMES) * 6 / 10,
        "{} bytes of {}",
        frame.len(),
        plain_bytes(FRAMES)
    );
}

/// A run of zeros in each channel: little more than the filters'
/// coefficients.
#[test]
fn silence_takes_a_few_dozen_bytes() {
    let sound = vec![0; FRAMES * 2];
    let frame = encode(&sound);
    assert_eq!(decode(&frame), Some(sound));
    assert!(frame.len() <= 32, "{} bytes", frame.len());
}

/// Each sample a step from the last, the channels opposite, as the tests
/// of sessions send.
#[test]
fn a_ramp_with_its_channels_opposite_comes_back_the_same() {
    let sound = packet(FRAMES, |i| {
        let sample = (i % 20_000) as i16 - 10_000;
        [sample, -sample]
    });
    assert_eq!(decode(&encode(&sound)), Some(sound));
}

/// The loudest samples either way, the channels' difference the widest
/// there is, and their mean.
#[test]
fn the_widest_samples_come_back_the_same() {
    let sounds = [
        packet(FRAMES, |i| match i % 2 {
            0 => [i16::MIN, i16::MAX],
            _ => [i16::MAX, i16::MIN],
        }),
        packet(FRAMES, |i| match i % 3 {
            0 => [i16::MIN, i16::MIN],
            _ => [i16::MAX, i16::MAX],
        }),
        packet(FRAMES, |i| [i16::MIN + i as i16, i16::MAX - i as i16]),
    ];
    for sound in sounds {
        let frame = encode(&sound);
        assert_eq!(decode(&frame).as_ref(), Some(&sound));
        assert!(frame.len() <= plain_bytes(FRAMES));
    }
}

/// Noise would take more bytes coded than as it is, so it goes as it is.
#[test]
fn noise_goes_as_its_samples_are() {
    let sound = noise(FRAMES);
    let frame = encode(&sound);
    assert_eq!(frame.len(), plain_bytes(FRAMES));
    assert_eq!(decode(&frame), Some(sound));
}

/// As Apple's format lays it out: a pair of channels, its instance, 12
/// bits unused, not partial, no bytes shifted, and escaped; then each
/// frame's samples, left first.
#[test]
fn a_frame_sent_as_it_is_has_the_formats_header() {
    let sound = noise(FRAMES);
    let frame = encode(&sound);
    let start = u64::from_be_bytes(frame[..8].try_into().unwrap());
    // Its 23 bits: the pair's tag, 1, in the top three, the escape in the
    // last.
    assert_eq!(start >> 41, 1 << 20 | 1);
    let first = (start >> 25 & 0xffff) as u16 as i16;
    let second = (start >> 9 & 0xffff) as u16 as i16;
    assert_eq!([first, second], sound[..2]);
}

/// A frame of fewer frames says how many.
#[test]
fn a_short_frame_says_how_many_frames_it_has() {
    for frames in [1, 5, 100, FRAMES - 1] {
        for sound in [tone(frames), noise(frames)] {
            let frame = encode(&sound);
            assert_eq!(decode(&frame).as_ref(), Some(&sound), "{frames} frames");
            let header = u32::from_be_bytes(frame[..4].try_into().unwrap());
            assert_eq!(header >> 12 & 1, 1, "partial");
        }
    }
}

#[test]
fn what_isnt_a_whole_frame_of_16_bit_stereo_isnt_decoded() {
    let frame = encode(&tone(FRAMES));
    assert_eq!(decode(&[]), None);
    assert_eq!(decode(&frame[..frame.len() / 2]), None, "cut short");
    let mut mono = frame.clone();
    mono[0] &= 0b0001_1111;
    assert_eq!(decode(&mono), None, "a single channel");
    let mut shifted = frame.clone();
    shifted[2] |= 0b0000_0100;
    assert_eq!(decode(&shifted), None, "bytes shifted off");
    let mut longer = encode(&tone(10));
    longer[3] = 0xff;
    assert_eq!(decode(&longer), None, "more frames than a packet's");
    assert_eq!(decode(b"PCM, not ALAC"), None);
}

/// A 24-bit tone comes back the same: its low bytes shifted off and sent
/// as they are, one byte, as its header says, and the rest coded, in well
/// under the bytes of its samples.
#[test]
fn a_24_bit_tone_comes_back_the_same_its_low_bytes_sent_as_they_are() {
    for frames in [FRAMES, 100, 1] {
        let sound = tone_24(frames);
        let frame = encode_24(&sound);
        assert_eq!(decode_24(&frame).as_ref(), Some(&sound), "{frames} frames");
        if frames == FRAMES {
            assert_eq!(shifted(&frame), 1);
            assert!(
                frame.len() < plain_bytes_24(frames) * 3 / 4,
                "{} bytes",
                frame.len()
            );
        }
    }
}

/// 24-bit noise goes as its samples are, three bytes each, nothing
/// shifted off; the widest samples, either way, come back the same.
#[test]
fn noise_and_the_widest_samples_in_24_bits_come_back_the_same() {
    let noise: Vec<i32> = noise(FRAMES)
        .into_iter()
        .enumerate()
        .map(|(at, sample)| i32::from(sample) << 8 | (at * 151 % 256) as i32)
        .collect();
    let frame = encode_24(&noise);
    assert_eq!(frame.len(), plain_bytes_24(FRAMES));
    assert_eq!(shifted(&frame), 0);
    assert_eq!(decode_24(&frame), Some(noise));
    let (top, bottom) = ((1 << 23) - 1, -(1 << 23));
    for sound in [
        [top, bottom].repeat(FRAMES),
        [bottom, top].repeat(FRAMES),
        vec![top; FRAMES * 2],
    ] {
        assert_eq!(decode_24(&encode_24(&sound)), Some(sound));
    }
}

/// A frame of one depth isn't taken for the other's, nor one that says
/// more bytes are shifted off than this codes.
#[test]
fn a_frame_of_another_depth_isnt_decoded() {
    let deep = encode_24(&tone_24(FRAMES));
    let shallow = encode(&tone(FRAMES));
    assert_eq!(decode(&deep), None, "24 bits as 16");
    assert_eq!(decode_24(&shallow), None, "16 bits as 24");
    let mut three = deep.clone();
    three[2] |= 0b0000_1100;
    assert_eq!(decode_24(&three), None, "three bytes shifted off");
    assert_eq!(decode(&three), None);
    assert_eq!(decode_24(&deep[..deep.len() / 2]), None, "cut short");
}
