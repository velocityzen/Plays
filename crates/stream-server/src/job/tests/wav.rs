use super::*;
use crate::job::tests::tone_in;
use crate::{AudioCodec, CastRequest, Container, Profile};

/// What of a WAV is sent of bytes `from` to `to`, `made` told to make it.
fn sent(from: u64, to: u64, made: impl FnOnce(&mut Part)) -> Vec<u8> {
    let stream = Arc::new(Stream::holding(usize::MAX));
    let (sending, chunks) = channel(stream);
    let mut part = Part {
        sending,
        chunk: Vec::new(),
        at: 0,
        from,
        to,
    };
    made(&mut part);
    part.send();
    drop(part);
    chunks.flatten().collect()
}

#[test]
fn only_what_is_asked_for_is_sent() {
    let whole = |part: &mut Part| {
        for bytes in [&[1, 2, 3][..], &[4], &[5, 6, 7]] {
            if !part.put(bytes) {
                break;
            }
        }
    };
    assert_eq!(sent(0, 7, whole), [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(sent(2, 5, whole), [3, 4, 5]);
    assert_eq!(sent(1, 2, whole), [2], "within what's put at once");
    assert_eq!(sent(6, 7, whole), [7]);
}

#[test]
fn no_more_is_wanted_past_the_end() {
    sent(1, 5, |part| {
        assert!(part.put(&[0; 4]));
        assert!(!part.put(&[0; 1]), "the last of it");
    });
}

/// Silence is made only within what's asked for: an hour of it before
/// costs nothing.
#[test]
fn silence_fills_to_where_sound_is() {
    let gap = |part: &mut Part| {
        part.put(&[1]);
        assert!(part.silence(3));
        assert_eq!(part.at, 3);
        part.put(&[2]);
    };
    assert_eq!(sent(0, 4, gap), [1, 0, 0, 2]);
    assert_eq!(sent(2, 4, gap), [0, 2]);

    let far = 1 << 40;
    let after = sent(far, far + 10_000, |part| {
        part.silence(far + 20_000);
    });
    assert_eq!(after, vec![0; 10_000]);
}

/// Not opened at all, a source that can't be read leaves the header, which
/// its length is told by, and nothing after it.
#[test]
fn media_that_cannot_be_read_ends_what_is_sent() {
    let (mut media, _) = tone_in(None);
    let made = crate::wav::Wav::of(&media.plan, &media.info).unwrap();
    media.source = crate::Source::File("no such file.m4a".into());
    let stream = Arc::new(Stream::holding(usize::MAX));
    let chunks = wav(Arc::new(media), made, (0, made.len()), stream);
    assert!(chunks.flatten().count() <= made.header().len());
}

/// The tone of a second as a WAV of what's left of it by `seconds`, taken to
/// start at `start` and to last `seconds`: its samples, of 16 bits on one
/// channel, from sample `from`.
fn tone(start: f64, seconds: f64, from: usize) -> Vec<i16> {
    let (mut media, _) = tone_in(None);
    let profile = Profile {
        files: Vec::new(),
        hls: None,
        sound_stream: vec![Container::Wav],
        audio: vec![AudioCodec::Pcm],
        ..Profile::default()
    };
    let request = CastRequest::new(media.source.clone(), profile);
    media.plan = crate::plan::plan(&media.info, &request).unwrap();
    media.info.start = start;
    media.info.duration = Some(seconds);
    let made = crate::wav::Wav::of(&media.plan, &media.info).unwrap();
    let from = (made.header().len() + from * 2) as u64;
    let stream = Arc::new(Stream::holding(usize::MAX));
    let chunks = wav(Arc::new(media), made, (from, made.len() - from), stream);
    let bytes: Vec<u8> = chunks.flatten().collect();
    let (samples, _) = bytes.as_chunks();
    samples.iter().map(|two| i16::from_le_bytes(*two)).collect()
}

const SECOND: usize = 48_000;

#[test]
fn sound_that_ends_before_the_media_is_silent_to_its_end() {
    let long = tone(0.0, 2.0, 0);
    assert_eq!(long.len(), 2 * SECOND);
    assert!(long[..SECOND / 2].iter().any(|sample| *sample != 0));
    assert!(long[SECOND * 3 / 2..].iter().all(|sample| *sample == 0));
}

#[test]
fn sound_is_counted_from_where_the_media_starts() {
    let whole = tone(0.0, 1.0, 0);
    let half = tone(0.5, 0.5, 0);
    assert!(half == whole[SECOND / 2..], "its second half");
    assert!(tone(0.5, 0.5, 1_000) == whole[SECOND / 2 + 1_000..]);
}

/// Longer than what's filled with silence as it's encoded.
#[test]
fn sound_that_starts_long_after_the_media_does_is_in_its_place() {
    let whole = tone(0.0, 1.0, 0);
    let late = tone(-11.0, 12.0, 0);
    assert_eq!(late.len(), 12 * SECOND);
    assert!(late[..11 * SECOND].iter().all(|sample| *sample == 0));
    assert!(late[11 * SECOND..] == whole, "and then all of it");
}
