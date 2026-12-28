use std::sync::Arc;

use effects::Effects;
use ffmpeg::format::Sample;
use ffmpeg::format::sample::Type;
use ffmpeg::{ChannelLayout, frame};
use ffmpeg_next as ffmpeg;

use crate::audio::{AudioSource, SOURCE_CHANNELS};
use crate::decoder::audio::tests::{decoder, session, take};
use crate::decoder::shared::Shared;

/// How many samples each frame of `surround` has.
const FRAME: usize = 1024;
/// Where the boost, turned on or off, has long come or gone, in frames.
const TURNED: usize = 48_000 / 5;

/// The `index`th frame of sound in `layout` at `rate`, its `center`th channel
/// at 0.2, and the others at 0.1.
fn surround(layout: ChannelLayout, center: Option<usize>, rate: u32) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::F32(Type::Planar), FRAME, layout);
    frame.set_rate(rate);
    for channel in 0..frame.planes() {
        let level = if Some(channel) == center { 0.2 } else { 0.1 };
        frame.plane_mut::<f32>(channel).fill(level);
    }
    frame
}

/// What the mixer gets of `frames` of `frame`, the dialogue boost on where
/// `on` says so of each.
fn mixed(frame: &frame::Audio, frames: usize, on: impl Fn(usize) -> bool) -> Arc<AudioSource> {
    let (mut decoder, source) = decoder();
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    for index in 0..frames {
        source.set_effects(Effects {
            dialogue_boost: on(index),
            ..Effects::default()
        });
        take(&mut decoder, &session, frame);
    }
    decoder.finish(&session);
    source
}

/// The left samples `source` has queued, and whether each chunk is boosted.
fn queued(source: &AudioSource) -> (Vec<f32>, Vec<bool>) {
    let queue = source.queue.lock();
    let chunks = &queue.chunks;
    let left = chunks.iter().flat_map(|chunk| {
        let frames = chunk.samples.chunks(SOURCE_CHANNELS);
        frames.map(|frame| frame[0])
    });
    (
        left.collect(),
        chunks.iter().map(|chunk| chunk.boosted).collect(),
    )
}

#[test]
fn a_boost_adds_as_much_of_the_center_again() {
    let frame = surround(ChannelLayout::_5POINT1, Some(2), 48_000);
    let (plain, unmarked) = queued(&mixed(&frame, 20, |_| false));
    let (boosted, marked) = queued(&mixed(&frame, 20, |_| true));
    assert_eq!(plain.len(), boosted.len());
    assert!(unmarked.iter().all(|marked| !marked));
    assert!(marked.iter().all(|marked| *marked));
    // The front, and the center and the surround at 3 decibels less.
    let share = std::f32::consts::FRAC_1_SQRT_2;
    let want = 0.1 + share * 0.2 + share * 0.1;
    for (at, (plain, boosted)) in plain.iter().zip(&boosted).enumerate() {
        assert!((plain - want).abs() < 1e-5, "{plain} at {at}, not {want}");
        let more = boosted - plain;
        let center = share * 0.2;
        assert!((more - center).abs() < 1e-5, "{more} more, not {center}");
    }
}

/// It comes and goes without a click, and once gone, the sound is what it was
/// before, sample for sample.
#[test]
fn a_boost_turned_on_and_off_comes_and_goes_evenly() {
    let frame = surround(ChannelLayout::_5POINT1, Some(2), 48_000);
    let (plain, _) = queued(&mixed(&frame, 60, |_| false));
    let (heard, marked) = queued(&mixed(&frame, 60, |at| (20..40).contains(&at)));
    let most = heard.iter().copied().fold(0.0, f32::max);
    assert!(most > 1.2 * plain[0], "never louder than {most}");
    for (at, pair) in heard.windows(2).enumerate() {
        assert!((pair[1] - pair[0]).abs() < 1e-4, "a click at {at}");
    }
    assert_eq!(heard[..20 * FRAME], plain[..20 * FRAME]);
    let gone = 40 * FRAME + TURNED;
    assert_eq!(heard[gone..], plain[gone..]);
    assert!(!marked[0] && marked[30] && !marked[59]);
}

/// Resampled, the center has to stay in step with the mix it's added to,
/// also where the boost is turned on long after the sound started.
#[test]
fn a_boost_of_resampled_sound_stays_in_step_with_it() {
    let mut frame = surround(ChannelLayout::_5POINT1, None, 44_100);
    for channel in 0..frame.planes() {
        frame.plane_mut::<f32>(channel).fill(0.0);
    }
    for (at, sample) in frame.plane_mut::<f32>(2).iter_mut().enumerate() {
        // A whole number of periods in a frame.
        let turn = std::f32::consts::TAU * 16.0 * at as f32 / FRAME as f32;
        *sample = 0.4 * turn.sin();
    }
    let (plain, unmarked) = queued(&mixed(&frame, 40, |_| false));
    assert!(unmarked.iter().all(|marked| !marked));
    let (boosted, _) = queued(&mixed(&frame, 40, |at| at >= 10));
    assert_eq!(plain.len(), boosted.len());
    let whole = 40.0 * FRAME as f64 * 48_000.0 / 44_100.0;
    assert!((plain.len() as f64 - whole).abs() <= 1.0);
    // Only the center has sound, so all of it doubles.
    let from = 10 * FRAME * 48 / 44 + TURNED;
    for at in from..plain.len() {
        let (is, want) = (boosted[at], 2.0 * plain[at]);
        assert!((is - want).abs() < 1e-4, "{is}, not {want}, at {at}");
    }
}

/// Sound without a center channel isn't touched, be it on or off.
#[test]
fn sound_without_a_center_is_not_boosted() {
    for layout in [
        ChannelLayout::MONO,
        ChannelLayout::STEREO,
        ChannelLayout::QUAD,
    ] {
        let frame = surround(layout, None, 48_000);
        let (plain, _) = queued(&mixed(&frame, 5, |_| false));
        let (heard, marked) = queued(&mixed(&frame, 5, |_| true));
        assert_eq!(heard, plain);
        assert!(marked.iter().all(|marked| !marked));
    }
}
