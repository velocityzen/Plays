use effects::{Bands, Equalizer};
use ffmpeg::Packet;

use super::*;
use crate::AudioCodec;
use crate::encode::{AudioEncoder, AudioSettings};

/// Sound with `channels` channels, one of them the center or not.
fn info(channels: u16, center: bool) -> AudioInfo {
    AudioInfo {
        codec: AudioCodec::Aac,
        channels,
        sample_rate: 48_000,
        bit_rate: None,
        deep: false,
        center,
    }
}

#[test]
fn an_effect_that_changes_nothing_in_a_sound_is_none() {
    let bands = Bands::default().with_gain(3, 6.0);
    let changing_nothing = [
        Effects::default(),
        Effects {
            skip_silence: true,
            ..Effects::default()
        },
        Effects {
            dialogue_boost: true,
            ..Effects::default()
        },
        Effects {
            same_loudness: true,
            ..Effects::default()
        },
        // On and flat, and off with bands.
        Effects {
            equalizer: Equalizer {
                on: true,
                bands: Bands::default(),
            },
            ..Effects::default()
        },
        Effects {
            equalizer: Equalizer { on: false, bands },
            ..Effects::default()
        },
    ];
    for asked in changing_nothing {
        assert_eq!(
            SoundEffects::of(asked, None, &info(2, false)),
            None,
            "{asked:?}"
        );
    }
}

#[test]
fn an_effect_that_changes_a_sound_is_in_its_shape() {
    let of = |asked, loudness, center| SoundEffects::of(asked, loudness, &info(6, center));
    let night_mode = Effects {
        night_mode: true,
        ..Effects::default()
    };
    // How loud it is changes nothing with "same loudness" off.
    let shape = of(night_mode, Some(-30.0), true).unwrap().shape;
    assert!(shape.night_mode && !shape.too_loud);
    assert_eq!(shape.loudness, 1.0);

    let boost = Effects {
        dialogue_boost: true,
        ..Effects::default()
    };
    let boosted = of(boost, None, true).unwrap();
    assert!(boosted.dialogue_boost && boosted.shape.too_loud);
    assert_eq!(of(boost, None, false), None);

    let as_loud = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    let shape = of(as_loud, Some(-24.0), true).unwrap().shape;
    assert_eq!(shape.loudness, loudness_gain(-24.0));
    assert!(shape.loudness > 1.9);

    let bands = Bands::default().with_gain(3, 6.0);
    let equalized = Effects {
        equalizer: Equalizer { on: true, bands },
        ..Effects::default()
    };
    assert_eq!(of(equalized, None, false).unwrap().shape.bands, bands);
}

#[test]
fn there_are_effects_for_up_to_eight_channels() {
    let effects = SoundEffects {
        dialogue_boost: false,
        shape: Shape {
            night_mode: true,
            ..Shape::default()
        },
    };
    let made = |channels| Sound::new(&effects, (FORMAT, channels, 48_000));
    for channels in 1..=MAX_CHANNELS {
        assert!(made(channels).is_ok(), "{channels} channels");
    }
    assert!(matches!(made(9), Err(Error::Unsupported(_))));
    assert!(matches!(made(0), Err(Error::Unsupported(_))));
}

/// The rate of the sound the tests send.
pub(super) const RATE: u32 = 48_000;

/// A frame of `samples` at `rate`, interleaved, with this layout.
fn decoded(samples: &[f32], layout: ChannelLayout, rate: u32) -> frame::Audio {
    let frames = samples.len() / layout.channels() as usize;
    let mut decoded = frame::Audio::new(FORMAT, frames, layout);
    decoded.set_rate(rate);
    decoded.data_mut(0)[..samples.len() * 4].copy_from_slice(bytemuck::cast_slice(samples));
    decoded
}

/// The 24-bit samples that a WAV of `sound`, sent in parts of so many frames
/// from `from` on, holds from `start` on, and the time that each of its
/// packets says, in samples.
pub(super) fn encoded(
    sound: &[f32],
    (layout, channels): (ChannelLayout, u16),
    effects: Option<SoundEffects>,
    parts: &[usize],
    (from, start): (f64, f64),
) -> (Vec<f32>, Vec<i64>) {
    let wide = layout.channels() as usize;
    let (mut sent, mut lengths) = (0, parts.iter().cycle());
    let mut parts = Vec::new();
    while sent < sound.len() {
        let end = (sent + lengths.next().unwrap() * wide).min(sound.len());
        let time = from + (sent / wide) as f64 / f64::from(RATE);
        parts.push((time, &sound[sent..end]));
        sent = end;
    }
    encoded_parts(&parts, (layout, RATE), channels, effects, start)
}

/// As `encoded`, for parts of sound at `rate`, each with its time.
fn encoded_parts(
    parts: &[(f64, &[f32])],
    (layout, rate): (ChannelLayout, u32),
    channels: u16,
    effects: Option<SoundEffects>,
    start: f64,
) -> (Vec<f32>, Vec<i64>) {
    crate::init();
    let mut encoder = AudioEncoder::open(&AudioSettings {
        codec: AudioCodec::Pcm,
        channels,
        sample_rate: RATE,
        bit_rate: u64::from(RATE) * u64::from(channels) * 24,
        global_header: false,
        effects,
    })
    .unwrap();
    let (mut made, mut times) = (Vec::new(), Vec::new());
    let mut take = |encoder: &mut AudioEncoder| {
        let mut packet = Packet::empty();
        while encoder.receive(&mut packet) {
            times.push(packet.pts().unwrap());
            made.extend_from_slice(packet.data().unwrap());
        }
    };
    for &(time, part) in parts {
        let mut part = decoded(part, layout, rate);
        encoder.send(&mut part, time, start).unwrap();
        take(&mut encoder);
    }
    encoder.send_eof().unwrap();
    take(&mut encoder);
    let samples = made.as_chunks::<3>().0.iter();
    let samples = samples.map(|&[a, b, c]| (i32::from_le_bytes([0, a, b, c]) >> 8) as f32);
    (samples.map(|sample| sample / FULL).collect(), times)
}

/// Full scale in 24 bits, and how far a sample rounded to them can be off.
const FULL: f32 = 8_388_608.0;
pub(super) const ROUNDED: f32 = 2.5 / FULL;

/// `frames` frames of a tone in every channel, which gets louder and quieter.
fn tone(channels: usize, frames: usize) -> Vec<f32> {
    let at = |i: usize| {
        let loud = 0.05 + 0.9 * (i as f32 / 9000.0).sin().abs();
        loud * (i as f32 * 0.06).sin()
    };
    (0..frames)
        .flat_map(|i| (0..channels).map(move |channel| at(i) / (channel + 1) as f32))
        .collect()
}

fn at_night() -> SoundEffects {
    SoundEffects {
        dialogue_boost: false,
        shape: Shape {
            loudness: 1.5,
            night_mode: true,
            bands: Bands::default().with_gain(4, 6.0),
            ..Shape::default()
        },
    }
}

/// What the chain of a player makes of stereo `sound`.
fn played(sound: &[f32], shape: &Shape) -> Vec<f32> {
    let mut chain = effects::Chain::new(RATE);
    let mut heard = Vec::new();
    chain.pass(sound, shape, &mut heard);
    chain.end(&mut heard);
    heard
}

pub(super) fn assert_alike(made: &[f32], expected: &[f32], most: f32) {
    assert!(made.len() >= expected.len(), "{} samples", made.len());
    for (at, (made, expected)) in made.iter().zip(expected).enumerate() {
        assert!(
            (made - expected).abs() <= most,
            "{made} for {expected} at {at}"
        );
    }
    // The last packet is filled with silence.
    assert!(made[expected.len()..].iter().all(|&sample| sample == 0.0));
}

/// The sound of a cast is as a player here has it, at the same times, none
/// lost at its end.
#[test]
fn a_cast_sounds_as_it_does_here() {
    let sound = tone(2, 40_000);
    let stereo = (ChannelLayout::STEREO, 2);
    let effects = at_night();
    let expected = played(&sound, &effects.shape);
    assert!((expected[20_001] - sound[20_001]).abs() > 0.001);
    for parts in [&[1024][..], &[1, 300, 5000]] {
        let (made, times) = encoded(&sound, stereo, Some(effects), parts, (0.0, 0.0));
        assert_alike(&made, &expected, ROUNDED);
        assert_eq!(times[..2], [0, 4096], "from the start on");
    }
}

/// Read from earlier on, the effects hear the sound before, which isn't sent.
#[test]
fn a_job_started_later_goes_on_from_the_sound_before() {
    let sound = tone(2, 96_000);
    let stereo = (ChannelLayout::STEREO, 2);
    let effects = at_night();
    let whole = played(&sound, &effects.shape);
    let start = 1.0;
    let from = start - effects.warm_up();
    let first = (from * f64::from(RATE)) as usize * 2;
    let sent = |first: usize, from| {
        encoded(
            &sound[first..],
            stereo,
            Some(effects),
            &[1024],
            (from, start),
        )
    };
    let (made, times) = sent(first, from);
    assert_eq!(times[0], 48_000);
    // Within what's heard: night mode heard only the last half second of it.
    assert_alike(&made, &whole[96_000..], 0.02);
    let (cold, _) = sent(96_000, start);
    let off = |made: &[f32]| {
        let first = made.iter().zip(&whole[96_000..]).take(2000);
        first.fold(0.0f32, |most, (a, b)| most.max((a - b).abs()))
    };
    assert!(
        off(&cold) > 4.0 * off(&made),
        "{} {}",
        off(&cold),
        off(&made)
    );
}

/// The center is louder, and nothing else: in a surround sound its own
/// channel, in stereo what of it is on each side.
#[test]
fn the_dialogue_boost_doubles_the_center() {
    let surround = ChannelLayout::_5POINT1;
    let frames = 9_600;
    // Quiet, so that the limiter leaves it as it is.
    let sound: Vec<f32> = tone(6, frames).iter().map(|sample| sample * 0.2).collect();
    let effects = |dialogue_boost| {
        Some(SoundEffects {
            dialogue_boost,
            shape: Shape {
                too_loud: true,
                ..Shape::default()
            },
        })
    };
    let made =
        |channels, effects| encoded(&sound, (surround, channels), effects, &[1024], (0.0, 0.0)).0;
    let expected: Vec<f32> = (sound.as_chunks::<6>().0.iter())
        .flat_map(|&[a, b, center, c, d, e]| [a, b, center * 2.0, c, d, e])
        .collect();
    assert_alike(&made(6, effects(true)), &expected, ROUNDED);

    // Without the other channels, all that's heard is the center.
    let alone: Vec<f32> = (sound.as_chunks::<6>().0.iter())
        .flat_map(|frame| [0.0, 0.0, frame[2], 0.0, 0.0, 0.0])
        .collect();
    let center = encoded(&alone, (surround, 2), effects(false), &[1024], (0.0, 0.0)).0;
    let expected: Vec<f32> = (made(2, effects(false)).iter())
        .zip(&center)
        .map(|(all, center)| all + center)
        .collect();
    assert_alike(&made(2, effects(true)), &expected, 2.0 * ROUNDED);
    assert!(center.iter().any(|sample| sample.abs() > 0.02), "a center");
}

/// The center that the boost adds is at its own time, also after a gap, and
/// from the first sample to the last where the rate changes.
#[test]
fn the_dialogue_boost_keeps_the_center_at_its_time() {
    let surround = ChannelLayout::_5POINT1;
    let boosted = |dialogue_boost| {
        Some(SoundEffects {
            dialogue_boost,
            shape: Shape {
                too_loud: true,
                ..Shape::default()
            },
        })
    };
    let sound: Vec<f32> = tone(6, 9_000).iter().map(|sample| sample * 0.2).collect();
    let alone: Vec<f32> = (sound.as_chunks::<6>().0.iter())
        .flat_map(|frame| [0.0, 0.0, frame[2], 0.0, 0.0, 0.0])
        .collect();
    // After the longest gap, other resamplers go on, so these give all they hold.
    let gaps = [(RATE, 0.5), (44_100, 0.0), (44_100, 0.5), (44_100, 11.0)];
    for (rate, gap) in gaps {
        let made = |sound: &[f32], effects| {
            let part = 1000;
            let parts: Vec<(f64, &[f32])> = (sound.chunks(part * 6).enumerate())
                .map(|(at, samples)| {
                    let after = if at < 4 { 0.0 } else { gap };
                    (after + (at * part) as f64 / f64::from(rate), samples)
                })
                .collect();
            encoded_parts(&parts, (surround, rate), 2, effects, 0.0).0
        };
        let center = made(&alone, boosted(false));
        let expected: Vec<f32> = (made(&sound, boosted(false)).iter())
            .zip(&center)
            .map(|(all, center)| all + center)
            .collect();
        let last = (4_000.0 / f64::from(rate) * f64::from(RATE)) as usize * 2;
        let end = &center[last - 20..last];
        assert!(end.iter().any(|sample| sample.abs() > 0.002), "{end:?}");
        assert_alike(&made(&sound, boosted(true)), &expected, 2.0 * ROUNDED);
    }
}

/// Sound that stops and goes on after a long gap is all there, from its times
/// on.
#[test]
fn sound_that_goes_on_after_a_gap_has_its_effects_still() {
    crate::init();
    let effects = at_night();
    let mut encoder = AudioEncoder::open(&AudioSettings {
        codec: AudioCodec::Pcm,
        channels: 2,
        sample_rate: RATE,
        bit_rate: u64::from(RATE) * 2 * 24,
        global_header: false,
        effects: Some(effects),
    })
    .unwrap();
    let sound = tone(2, 4096);
    let mut packets = Vec::new();
    for time in [0.0, 3600.0] {
        let mut part = decoded(&sound, ChannelLayout::STEREO, RATE);
        encoder.send(&mut part, time, 0.0).unwrap();
        let held = encoder.effects.as_ref().map_or(0, Sound::held);
        assert!(held > 0, "the limiter looks ahead");
        assert!((encoder.reached() - time - 4096.0 / f64::from(RATE)).abs() < 1e-6);
    }
    encoder.send_eof().unwrap();
    let mut packet = Packet::empty();
    while encoder.receive(&mut packet) {
        packets.push((packet.pts().unwrap(), packet.size()));
    }
    assert_eq!(packets, [(0, 4096 * 6), (3600 * 48_000, 4096 * 6)]);
}
