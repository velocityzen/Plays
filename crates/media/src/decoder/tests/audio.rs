use std::sync::atomic::AtomicU64;
use std::time::Instant;

use ffmpeg::util::format::sample::Type;

use super::*;
use crate::audio::Mixer;
use crate::clock::Clock;
use crate::decoder::MediaInfo;
use crate::decoder::shared::Shared;
use crate::testing::fixture;

/// A decoder of `tone.m4a`'s sound, resampling to 48 kHz into a source of
/// its own.
pub(in crate::decoder) fn decoder() -> (AudioDecoder, Arc<AudioSource>) {
    decoder_playing_at(48_000)
}

/// `decoder`, for a source the mixer plays at `rate`.
pub(super) fn decoder_playing_at(rate: u32) -> (AudioDecoder, Arc<AudioSource>) {
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        rate,
        1.0,
    ));
    (decoder_into(&source), source)
}

/// A decoder of `tone.m4a`'s sound, resampling into `source`.
fn decoder_into(source: &Arc<AudioSource>) -> AudioDecoder {
    let input = ffmpeg_safe::input_file(&fixture("tone.m4a")).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Audio).unwrap());
    AudioDecoder::new(&stream, Arc::clone(source)).unwrap()
}

/// `samples` of silence at `rate`, mono, 16-bit.
fn silence(samples: usize, rate: u32) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::I16(Type::Packed), samples, ChannelLayout::MONO);
    frame.set_rate(rate);
    frame.data_mut(0).fill(0);
    frame
}

/// The frequency of `sine`'s tone.
const TONE: f64 = 441.0;

/// A tone's samples at `rate`, from the `at`th: what's heard at once of a
/// sound that goes on.
fn wave(at: usize, rate: u32) -> f32 {
    (0.5 * (std::f64::consts::TAU * TONE * at as f64 / f64::from(rate)).sin()) as f32
}

/// `samples` of a tone that goes on, at `rate`, from its `from`th sample:
/// stereo, `f32`, each channel the same.
fn sine(samples: usize, rate: u32, from: usize) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::F32(Type::Packed), samples, ChannelLayout::STEREO);
    frame.set_rate(rate);
    let (data, _) = frame.data_mut(0).as_chunks_mut::<4>();
    let (pairs, _) = data.as_chunks_mut::<SOURCE_CHANNELS>();
    for (i, pair) in pairs.iter_mut().enumerate() {
        pair.fill(wave(from + i, rate).to_ne_bytes());
    }
    frame
}

/// Have `decoder` take `frame` as what it decoded next.
pub(in crate::decoder) fn take(
    decoder: &mut AudioDecoder,
    session: &Session,
    frame: &frame::Audio,
) {
    decoder.decoded = frame.clone();
    decoder.process(session).unwrap();
}

/// Decode `samples` of the tone as frames of an MP3's 1152 samples at
/// most, at 44.1 kHz, starting with its `from`th.
fn decode_tone(decoder: &mut AudioDecoder, session: &Session, from: usize, samples: usize) {
    let mut at = from;
    while at < from + samples {
        let size = 1152.min(from + samples - at);
        decoder.decoded = sine(size, 44_100, at);
        decoder.process(session).unwrap();
        at += size;
    }
}

pub(in crate::decoder) fn session(shared: &Arc<Shared>) -> Session<'_> {
    let serial = shared.serial();
    shared.reset_queues(serial);
    Session {
        shared,
        name: "test",
        serial,
        seek_target: None,
        seek_frame: None,
        settled: true,
        scrub: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    }
}

/// How many frames of sound `source` has queued.
pub(super) fn queued(source: &AudioSource) -> usize {
    let queue = source.queue.lock();
    let samples: usize = queue.chunks.iter().map(|chunk| chunk.samples.len()).sum();
    samples / SOURCE_CHANNELS
}

#[test]
fn a_frame_longer_than_any_plays_is_refused_before_it_is_resampled() {
    let (mut decoder, source) = decoder();
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    // Ten seconds at the least rate, resampled to 48 kHz, but for what
    // the resampler holds back.
    decoder.decoded = silence(10_000, MIN_RATE);
    decoder.process(&session).unwrap();
    let resampled = queued(&source);
    assert!((479_000..=480_000).contains(&resampled), "{resampled}");
    // A sample more, or a thousand seconds' worth, isn't.
    for samples in [10_001, 1_000_000] {
        decoder.decoded = silence(samples, MIN_RATE);
        assert!(decoder.process(&session).is_err(), "{samples}");
        assert_eq!(queued(&source), resampled);
    }
}

/// Whether there's room for more sound, and how soon there will be, is
/// known without the mixer's lock on its queue: room while less is queued
/// than it decodes ahead, none once more is, until as much has played.
#[test]
fn room_for_sound_is_known_without_the_queues_lock() {
    use crate::tests::read_while_held;
    let (decoder, source) = decoder();
    source.playing.store(true, Ordering::Relaxed);
    let room = || read_while_held(&source.queue, || decoder.has_room());
    let until = || read_while_held(&source.queue, || decoder.until_room()).unwrap();
    assert!(room());
    assert_eq!(until(), AUDIO_ROOM_WAIT);
    source.push(AudioChunk {
        pts: 0.0,
        samples: vec![0.0; 48_000 * 2],
        pos: 0,
        rate: 48_000,
        boosted: false,
        pauses: Vec::new(),
    });
    assert!(!room(), "a second queued");
    let wait = until().as_secs_f64();
    assert!((wait - (1.0 - AUDIO_QUEUE_SECONDS)).abs() < 1e-6, "{wait}");
    source.clear(1);
    assert!(room(), "cleared");
}

/// With pauses to skip, there's as much queued as plays for as long in one, but
/// it's asked for no sooner than it plays.
#[test]
fn more_is_queued_ahead_while_pauses_are_skipped() {
    let (decoder, source) = decoder();
    source.set_playing(true);
    let push = |seconds: usize| {
        source.push(AudioChunk {
            pts: 0.0,
            samples: vec![0.0; seconds * 48_000 * SOURCE_CHANNELS],
            pos: 0,
            rate: 48_000,
            boosted: false,
            pauses: Vec::new(),
        });
    };
    push(2);
    assert!(!decoder.has_room());
    source.set_effects(effects::Effects {
        skip_silence: true,
        ..effects::Effects::default()
    });
    assert!(decoder.has_room());
    push(2);
    assert!(!decoder.has_room());
    let wait = decoder.until_room().unwrap().as_secs_f64();
    let want = 4.0 - AUDIO_QUEUE_SECONDS * MAX_SPEED;
    assert!((wait - want).abs() < 1e-6, "{wait}");
}

/// The pauses that `source` has queued, as one where they go on.
fn pauses(source: &AudioSource) -> Vec<std::ops::Range<f64>> {
    let queue = source.queue.lock();
    let mut all: Vec<std::ops::Range<f64>> = Vec::new();
    for pause in queue.chunks.iter().flat_map(|chunk| &chunk.pauses) {
        match all.last_mut() {
            Some(last) if last.end == pause.start => last.end = pause.end,
            _ => all.push(pause.clone()),
        }
    }
    all
}

/// Its pauses are queued with it, whatever its effects: one that is turned on
/// later is heard at once. A live stream has none.
#[test]
fn its_pauses_are_queued_with_it_but_for_a_live_streams() {
    for live in [false, true] {
        let (mut decoder, source) = decoder();
        let shared = Arc::new(Shared::new(None, 1.0));
        shared.set_info(MediaInfo {
            live,
            ..MediaInfo::default()
        });
        let session = session(&shared);
        for index in 0..100 {
            decoder.decoded = if (20..60).contains(&index) {
                silence(2400, 48_000)
            } else {
                sine(2400, 48_000, index * 2400)
            };
            decoder.process(&session).unwrap();
        }
        let found = pauses(&source);
        assert_eq!(found.len(), usize::from(!live), "{found:?}");
        if let Some(pause) = found.first() {
            assert!((pause.start - 1.15).abs() < 0.011, "{pause:?}");
            assert!((pause.end - 2.85).abs() < 0.011, "{pause:?}");
        }
    }
}

/// Sound resampled to the rate it plays at is queued whole once its file
/// ends: what the resampler holds back of its last samples, which only
/// the sound after them lets it give, is queued then.
#[test]
fn sound_resampled_is_queued_whole_once_its_file_ends() {
    let (mut decoder, source) = decoder();
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let samples = 3 * 1152 + 500;
    decode_tone(&mut decoder, &session, 0, samples);
    let whole = samples as f64 * 48_000.0 / 44_100.0;
    let held = whole - queued(&source) as f64;
    assert!(held > 8.0, "only {held} frames held back");
    decoder.finish(&session);
    let resampled = queued(&source) as f64;
    assert!((resampled - whole).abs() <= 1.0, "{resampled} of {whole}");
}

/// A file's end queues nothing more where nothing was held back: sound at
/// the rate it plays at, which goes through as it is, nor sound before a
/// seek, which the resampler is let go of with.
#[test]
fn a_files_end_queues_nothing_more_where_nothing_is_held_back() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let (mut as_it_is, source) = decoder();
    as_it_is.decoded = sine(1152, 48_000, 0);
    as_it_is.process(&session).unwrap();
    assert_eq!(queued(&source), 1152);
    as_it_is.finish(&session);
    assert_eq!(queued(&source), 1152, "at the rate it plays at");

    let (mut resampled, source) = decoder();
    decode_tone(&mut resampled, &session, 0, 1152);
    let before = queued(&source);
    resampled.reset();
    resampled.finish(&session);
    assert_eq!(queued(&source), before, "sound from before a seek");
    // Nor a second time.
    decode_tone(&mut resampled, &session, 0, 1152);
    resampled.finish(&session);
    let after = queued(&source);
    resampled.finish(&session);
    assert_eq!(queued(&source), after, "twice");
}

/// Two files of one sound, resampled to the rate it plays at and mixed,
/// run into each other as one: the first's last samples are heard, and the
/// next's go on straight from them, with no jump where they meet.
#[test]
fn files_of_one_sound_resampled_run_into_each_other_as_one() {
    let mixer = Mixer::detached(48_000);
    // As a player decodes its file, into its source in the mixer.
    let file = || {
        let shared = Arc::new(Shared::new(Some(mixer.sample_rate()), 1.0));
        let source = Arc::clone(shared.audio().unwrap());
        mixer.add_source(Arc::clone(&source));
        (decoder_into(&source), shared, source)
    };
    let (mut first, first_shared, first_source) = file();
    let (mut next, next_shared, next_source) = file();
    *first_source.then.lock() = Some(Arc::clone(&next_source));
    first_source.playing.store(true, Ordering::Relaxed);
    // Split partway through a frame.
    let split = 9 * 1152 + 632;
    let rest = 4 * 1152;
    let first_session = session(&first_shared);
    decode_tone(&mut first, &first_session, 0, split);
    first.finish(&first_session);
    let next_session = session(&next_shared);
    decode_tone(&mut next, &next_session, split, rest);
    next.finish(&next_session);

    // All but the next's end, which nothing runs on from.
    let frames = (split + rest) * 48_000 / 44_100 - 100;
    let mut mix = vec![0.0; frames * SOURCE_CHANNELS];
    mixer.mix(&mut mix, 0.0, Instant::now());
    assert!(next_source.started_by_previous.load(Ordering::Relaxed));
    // Each of its samples as near the tone as it moves in a frame: each
    // file is resampled on its own, so the next's may be off by part of
    // one. A sample lost or added at the join is that far off.
    let frame = (0.5 * std::f64::consts::TAU * TONE / 48_000.0) as f32;
    let meets = split * 48_000 / 44_100;
    for at in 0..frames {
        let off = (mix[at * SOURCE_CHANNELS] - wave(at, 48_000)).abs();
        assert!(off < frame, "{off} off at {at}, where they meet at {meets}");
    }
}
