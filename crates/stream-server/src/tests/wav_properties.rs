use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Sound of any kind and length either goes in no WAV, or in one with room
/// for all of it and no more than a sample besides, its lengths as they are
/// in 32 bits, of a rate players take and no better than the sound is.
#[hegel::test(test_cases = 500)]
fn a_wav_holds_all_of_its_sound_and_says_so(tc: TestCase) {
    let channels = tc.draw(gs::integers::<u16>().max_value(8));
    let rate = tc.draw(hegel::one_of!(
        gs::sampled_from(RATES.to_vec()),
        gs::integers::<u32>()
    ));
    let deep = tc.draw(gs::booleans());
    // To a day, by the millisecond.
    let duration = f64::from(tc.draw(gs::integers::<u32>().max_value(86_400_000))) / 1000.0;
    let Some(pcm) = Pcm::fitting(channels, rate, deep, duration) else {
        // Nothing there, or too long for the least there is of it.
        let least = f64::from(channels.max(1)) * 2.0 * 44_100.0;
        assert!(duration == 0.0 || duration * least * 1.1 > MAX_DATA as f64);
        return;
    };
    assert_eq!(pcm.channels, channels.max(1));
    assert!(RATES.contains(&pcm.rate));
    assert!(pcm.rate <= rate || pcm.rate == USUAL_RATE);
    assert!(pcm.bits == 16 || deep && pcm.bits == 24);

    let wav = Wav {
        pcm,
        data: pcm.data(duration).unwrap(),
    };
    let samples = wav.data / pcm.block();
    assert_eq!(wav.data % pcm.block(), 0, "whole samples");
    assert_eq!(wav.data % 2, 0, "nothing after it");
    let over = samples as f64 - duration * f64::from(pcm.rate);
    assert!((-1e-3..2.001).contains(&over), "{over} samples over");

    let header = wav.header();
    let length = |at: usize| {
        let bytes = header[at..at + 4].try_into().unwrap();
        u64::from(u32::from_le_bytes(bytes))
    };
    assert_eq!(length(4), wav.len() - 8);
    assert_eq!(length(header.len() - 4), wav.data);
}
