use ffmpeg::util::format::sample::Type;
use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::tests::{decoder, decoder_playing_at, queued, session};
use super::*;
use crate::media::decoder::shared::Shared;

/// The rate the source plays at, which sound is resampled to.
const PLAYS_AT: f64 = 48_000.0;

/// `samples` of a steady tone, mono, 16-bit, at `rate`, from `at`, in
/// samples.
fn tone(samples: usize, rate: u32, at: i64) -> frame::Audio {
    let mut frame = untimed(samples, rate);
    // SAFETY: the frame is ours, and its best-effort timestamp a plain
    // field, which is what's read as when it plays.
    unsafe { (*frame.as_mut_ptr()).best_effort_timestamp = at };
    frame
}

/// `tone`, without a time of its own, as some files' frames come.
fn untimed(samples: usize, rate: u32) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::I16(Type::Packed), samples, ChannelLayout::MONO);
    frame.set_rate(rate);
    for sample in frame.data_mut(0).as_chunks_mut::<2>().0 {
        *sample = 1000_i16.to_ne_bytes();
    }
    frame
}

/// What the resampler holds back of sound at `rate`, at most, in frames
/// at the rate it plays at: its filter's worth.
fn held(rate: u32) -> f64 {
    64.0 * PLAYS_AT / f64::from(rate) + 64.0
}

/// The times the chunks `source` has queued start at, and whether each is
/// silence, and how long, in frames.
fn chunks(source: &AudioSource) -> Vec<(f64, bool, usize)> {
    let queue = source.queue.lock();
    queue
        .chunks
        .iter()
        .map(|chunk| {
            let silent = chunk.samples.iter().all(|sample| *sample == 0.0);
            (chunk.pts, silent, chunk.samples.len() / SOURCE_CHANNELS)
        })
        .collect()
}

#[hegel::test]
fn sound_resampled_lasts_as_long_as_it_plays_each_frame_from_where_it_starts(tc: TestCase) {
    let rate = tc.draw(
        gs::integers::<u32>()
            .min_value(LEAST_RATE)
            .max_value(192_000),
    );
    // Each timed, or not, to go on from where the last ended.
    let frame = gs::tuples!(
        gs::integers::<usize>().min_value(1).max_value(4096),
        gs::booleans()
    );
    let frames = tc.draw(gs::vecs(frame).min_size(1).max_size(6));
    let (mut decoder, source) = decoder();
    decoder.time_base = 1.0 / f64::from(rate);
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut at = 0;
    let mut starts = Vec::new();
    for &(size, timed) in &frames {
        decoder.decoded = if timed {
            tone(size, rate, at)
        } else {
            untimed(size, rate)
        };
        decoder.process(&session).unwrap();
        starts.push(at as f64 * decoder.time_base);
        at += size as i64;
    }
    let played = at as f64 / f64::from(rate) * PLAYS_AT;
    let resampled = queued(&source) as f64;
    assert!(
        resampled <= played + frames.len() as f64 && resampled >= played - held(rate),
        "{resampled} of {played}"
    );
    // None silent, each where its frame starts, so none put in between.
    for (pts, silent, _) in chunks(&source) {
        assert!(!silent, "{pts}");
        let near = |start: &f64| (start - pts).abs() < 1e-9;
        assert!(starts.iter().any(near), "{pts} not in {starts:?}");
    }
}

#[hegel::test]
fn sound_resampled_is_queued_whole_once_it_ends_the_last_of_it_at_its_end(tc: TestCase) {
    let rate = tc.draw(
        gs::integers::<u32>()
            .min_value(LEAST_RATE)
            .max_value(192_000),
    );
    // A sound at least the resampler's filter long: it gives none of a
    // shorter one, under a millisecond at most rates, too short to hear.
    let filter = (held(rate) * f64::from(rate) / PLAYS_AT).ceil() as usize;
    let first = gs::integers::<usize>()
        .min_value(filter)
        .max_value(filter + 4096);
    let more = gs::integers::<usize>().min_value(1).max_value(4096);
    let sizes = [tc.draw(first)]
        .into_iter()
        .chain(tc.draw(gs::vecs(more).max_size(5)));
    let (mut decoder, source) = decoder();
    decoder.time_base = 1.0 / f64::from(rate);
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut at = 0;
    for size in sizes {
        decoder.decoded = tone(size, rate, at);
        decoder.process(&session).unwrap();
        at += size as i64;
    }
    decoder.finish(&session);
    let lasts = at as f64 / f64::from(rate);
    let played = lasts * PLAYS_AT;
    let resampled = queued(&source) as f64;
    assert!((resampled - played).abs() <= 1.0, "{resampled} of {played}");
    let (pts, _, frames) = *chunks(&source).last().unwrap();
    let end = pts + frames as f64 / PLAYS_AT;
    assert!(
        (end - lasts).abs() < 1e-9,
        "the last ends at {end} of {lasts}"
    );
}

#[hegel::test]
fn a_gap_in_the_sound_plays_as_silence_up_to_the_most_a_short_one_not(tc: TestCase) {
    let rate = tc.draw(
        gs::integers::<u32>()
            .min_value(LEAST_RATE)
            .max_value(192_000),
    );
    let plays_at = tc.draw(gs::sampled_from(vec![
        8000, 22_050, 44_100, 48_000, 96_000, 192_000,
    ]));
    // Gaps in samples: none, any up to past the most silence, and a sample
    // or two either side of the shortest that plays as silence.
    let shortest = (GAP * f64::from(rate)).round() as i64;
    let gap = hegel::one_of!(
        gs::just(0_i64),
        gs::integers::<i64>()
            .min_value(shortest - 2)
            .max_value(shortest + 2),
        gs::floats::<f64>()
            .min_value(0.001)
            .max_value(MOST_SILENCE * 1.5)
            .map(move |gap| (gap * f64::from(rate)) as i64),
    );
    let frame = gs::tuples!(gs::integers::<usize>().min_value(1).max_value(2048), gap);
    let frames = tc.draw(gs::vecs(frame).min_size(1).max_size(4));
    let (mut decoder, source) = decoder_playing_at(plays_at);
    decoder.time_base = 1.0 / f64::from(rate);
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut at = 0_i64;
    // Where each sound before a gap ended, the gap after, and what of it
    // plays as silence.
    let mut gaps = Vec::new();
    let mut end: Option<f64> = None;
    for &(size, gap) in &frames {
        at += gap;
        let pts = at as f64 * decoder.time_base;
        if let Some(end) = end {
            let silence = ((pts - end).min(MOST_SILENCE) * f64::from(plays_at)) as usize;
            gaps.push((end, pts - end, silence));
        }
        decoder.decoded = tone(size, rate, at);
        decoder.process(&session).unwrap();
        end = Some(pts + size as f64 / rate as f64);
        at += size as i64;
    }
    let chunks = chunks(&source);
    for (end, gap, silence) in gaps {
        let silent = chunks
            .iter()
            .find(|(pts, silent, _)| *pts == end && *silent);
        if gap > GAP {
            assert_eq!(silent.map(|chunk| chunk.2), Some(silence), "{gap} s");
        } else if gap > 0.0 {
            assert_eq!(silent, None, "{gap} s");
        }
    }
    assert!(
        chunks
            .iter()
            .all(|chunk| !chunk.1 || chunk.2 <= (MOST_SILENCE * f64::from(plays_at)) as usize)
    );
}

#[hegel::test]
fn sound_before_where_a_seek_went_is_left_out(tc: TestCase) {
    let rate = tc.draw(
        gs::integers::<u32>()
            .min_value(LEAST_RATE)
            .max_value(192_000),
    );
    let size = gs::integers::<usize>().min_value(1).max_value(4096);
    let sizes = tc.draw(gs::vecs(size).min_size(1).max_size(6));
    let total: usize = sizes.iter().sum();
    let lasts = total as f64 / f64::from(rate);
    let target = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(lasts));
    let (mut decoder, source) = decoder();
    decoder.time_base = 1.0 / f64::from(rate);
    let shared = Arc::new(Shared::new(None, 1.0));
    let mut session = session(&shared);
    session.seek_target = Some(target);
    let mut at = 0;
    for &size in &sizes {
        decoder.decoded = tone(size, rate, at);
        decoder.process(&session).unwrap();
        at += size as i64;
    }
    for (pts, _, _) in chunks(&source) {
        // A frame at the rate it plays at before at most, as it's cut.
        assert!(
            pts >= target - 1.0 / PLAYS_AT - 1e-9,
            "{pts} before {target}"
        );
    }
    // As much as plays after it, but for what the resampler holds back
    // of it, or brings of the frame before the one it's cut from, timed
    // as that one is.
    let after = (lasts - target) * PLAYS_AT;
    let resampled = queued(&source) as f64;
    assert!(
        (resampled - after).abs() <= held(rate) + 2.0 * sizes.len() as f64,
        "{resampled} of {after}"
    );
}
