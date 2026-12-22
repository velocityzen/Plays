//! What a sender has a device load, the device reads back.

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Text a sender may say, not blank, as it's read: trimmed.
#[hegel::composite]
fn text(tc: &TestCase) -> String {
    let text = tc.draw(gs::text().max_size(24));
    match text.trim() {
        "" => "x".into(),
        text => text.to_owned(),
    }
}

#[hegel::composite]
fn track(tc: &TestCase) -> TextTrack {
    TextTrack {
        id: tc.draw(gs::integers::<u32>()),
        url: tc.draw(text()),
        content_type: tc.draw(text()),
        name: tc.draw(text()),
        language: tc.draw(gs::optional(text())),
    }
}

#[hegel::composite]
fn media(tc: &TestCase) -> Media {
    let maybe = || tc.draw(gs::optional(text()));
    let title = maybe();
    let song = tc.draw(gs::booleans()).then(|| Song {
        artist: maybe(),
        album: maybe(),
        album_artist: maybe(),
    });
    let sides = || tc.draw(gs::integers::<u32>());
    Media {
        url: tc.draw(text()),
        content_type: tc.draw(text()),
        stream_type: match tc.draw(gs::booleans()) {
            true => StreamType::Live,
            false => StreamType::Buffered,
        },
        title,
        song,
        cover: maybe().map(|url| Image {
            url,
            size: tc.draw(gs::booleans()).then(|| (sides(), sides())),
        }),
        duration: tc
            .draw(gs::optional(
                gs::integers::<u32>().min_value(1).max_value(400_000_000),
            ))
            .map(|millis| f64::from(millis) / 1000.0),
        text_tracks: tc.draw(gs::vecs(track()).max_size(3)),
        hls_segments: tc.draw(gs::sampled_from(vec![
            None,
            Some(HlsSegments::Ts),
            Some(HlsSegments::Fmp4),
        ])),
    }
}

#[hegel::test]
fn what_a_sender_has_it_load_a_device_reads(tc: TestCase) {
    let media = tc.draw(media());
    assert_eq!(Media::read(&media.json(None)), Some(media));
}

/// Whatever else a sender says for its media, it's read or it's none,
/// with a URL if it's read.
#[hegel::test]
fn whatever_a_sender_says_is_read_or_is_none(tc: TestCase) {
    let any = || {
        let text = tc.draw(gs::text().max_size(8));
        let number = tc.draw(gs::integers::<i64>());
        tc.draw(gs::sampled_from(vec![
            Value::Null,
            json!(text),
            json!(number),
            json!([number, text]),
            json!({"url": text, "type": "TEXT", "title": number}),
        ]))
    };
    let said = json!({
        "contentId": any(),
        "contentUrl": any(),
        "contentType": any(),
        "duration": any(),
        "metadata": any(),
        "tracks": [any(), any()],
        "hlsSegmentFormat": any(),
    });
    if let Some(media) = Media::read(&said) {
        assert!(!media.url.is_empty());
    }
}
