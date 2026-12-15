use std::sync::atomic::AtomicU64;

use ffmpeg::util::format::sample::Type;

use super::*;
use crate::media::clock::Clock;
use crate::media::decoder::shared::Shared;
use crate::testing::fixture;

/// A decoder of `tone.m4a`'s sound, resampling to 48 kHz into a source of
/// its own.
pub(super) fn decoder() -> (AudioDecoder, Arc<AudioSource>) {
    decoder_playing_at(48_000)
}

/// `decoder`, for a source the mixer plays at `rate`.
pub(super) fn decoder_playing_at(rate: u32) -> (AudioDecoder, Arc<AudioSource>) {
    let input = ffmpeg_safe::input_file(&fixture("tone.m4a")).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Audio).unwrap());
    let source = Arc::new(AudioSource::new(
        Arc::new(Clock::new()),
        Arc::new(AtomicU64::new(0)),
        rate,
        1.0,
    ));
    let decoder = AudioDecoder::new(&stream, Arc::clone(&source)).unwrap();
    (decoder, source)
}

/// `samples` of silence at `rate`, mono, 16-bit.
fn silence(samples: usize, rate: u32) -> frame::Audio {
    let mut frame = frame::Audio::new(Sample::I16(Type::Packed), samples, ChannelLayout::MONO);
    frame.set_rate(rate);
    frame.data_mut(0).fill(0);
    frame
}

pub(super) fn session(shared: &Arc<Shared>) -> Session<'_> {
    let serial = shared.serial();
    shared.reset_queues(serial);
    Session {
        shared,
        name: "test",
        serial,
        seek_target: None,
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
    decoder.decoded = silence(10_000, LEAST_RATE);
    decoder.process(&session).unwrap();
    let resampled = queued(&source);
    assert!((479_000..=480_000).contains(&resampled), "{resampled}");
    // A sample more, or a thousand seconds' worth, isn't.
    for samples in [10_001, 1_000_000] {
        decoder.decoded = silence(samples, LEAST_RATE);
        assert!(decoder.process(&session).is_err(), "{samples}");
        assert_eq!(queued(&source), resampled);
    }
}

/// Whether there's room for more sound, and how soon there will be, is
/// known without the mixer's lock on its queue: room while less is queued
/// than it decodes ahead, none once more is, until as much has played.
#[test]
fn room_for_sound_is_known_without_the_queues_lock() {
    use crate::media::tests::read_while_held;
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
    });
    assert!(!room(), "a second queued");
    let wait = until().as_secs_f64();
    assert!((wait - (1.0 - AUDIO_QUEUE_SECONDS)).abs() < 1e-6, "{wait}");
    source.clear(1);
    assert!(room(), "cleared");
}
