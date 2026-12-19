use std::sync::atomic::AtomicBool;

use super::*;
use crate::testing::fixture;

/// What's heard of stream `stream` of the fixture `name`.
fn heard(name: &str, stream: usize) -> Result<Speech> {
    hear(&fixture(name), stream, 0.0, &AtomicBool::new(false))
}

#[test]
fn hears_a_tone_all_through_as_no_speech() {
    let speech = heard("tone.m4a", 0).unwrap();
    // A second of it, the last frame's part left unheard.
    assert_eq!(speech.scores.len(), (1.0 / FRAME) as usize);
    assert!(
        speech
            .scores
            .iter()
            .all(|score| (0.0..=1.0).contains(score)),
        "{:?}",
        speech.scores
    );
    // The detector takes a moment to learn what it hears: past 0.3 s, a
    // steady tone is no speech. Its SIMD code differs by CPU, and on x86
    // the frame at 0.256 s still scores 0.5.
    let settled = &speech.scores[(0.3 / FRAME) as usize..];
    assert!(settled.iter().all(|&score| score < 0.5), "{settled:?}");
}

#[test]
fn hears_a_gap_in_the_sound_as_silence_in_its_place() {
    // Its sound stops from 0.614 s to 1.014 s, the rest to 2 s on.
    let speech = heard("clip-sound-gap.mkv", 1).unwrap();
    let whole = (2.0 / FRAME) as usize;
    assert!(
        speech.scores.len().abs_diff(whole) <= 2,
        "{} frames for {whole}",
        speech.scores.len()
    );
}

#[test]
fn starts_from_where_the_media_starts() {
    let from_zero = heard("clip.mp4", 1).unwrap();
    let later = hear(&fixture("clip.mp4"), 1, -1.0, &AtomicBool::new(false)).unwrap();
    // A second in, as the media starts a second before the file's times.
    let second = (1.0 / FRAME) as usize;
    assert!(
        later.scores.len().abs_diff(from_zero.scores.len() + second) <= 1,
        "{} frames, and {} from the file's start",
        later.scores.len(),
        from_zero.scores.len()
    );
}

#[test]
fn turns_down_what_isnt_sound() {
    for (name, stream) in [("clip.mp4", 0), ("clip.mp4", 7), ("clip.srt", 0)] {
        assert!(heard(name, stream).is_err(), "{name} {stream}");
    }
    let missing = hear(
        &fixture("nothing-here.m4a"),
        0,
        0.0,
        &AtomicBool::new(false),
    );
    assert!(missing.is_err());
}

#[test]
fn stops_once_no_longer_wanted() {
    let stopped = hear(&fixture("tone.m4a"), 0, 0.0, &AtomicBool::new(true));
    assert!(stopped.is_err());
}

/// Sound that comes again over what's heard already, as a decoder's
/// frames can, is heard once; sound all heard already, not at all.
#[test]
fn hears_sound_that_comes_again_once() {
    let mut ear = Ear::new();
    let second = vec![0.0; RATE as usize];
    ear.hear(Some(0.0), &second);
    ear.hear(Some(0.5), &second);
    ear.hear(Some(0.0), &second);
    let heard = ear.speech.scores.len();
    let frames = (1.5 / FRAME) as usize;
    assert!(heard.abs_diff(frames) <= 1, "{heard} frames for {frames}");
}
