use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Text a sender may name something: any XML can hold, and not blank.
#[hegel::composite]
fn text(tc: &TestCase) -> String {
    let text = tc.draw(gs::text().max_size(24));
    let kept: String = text
        .chars()
        .filter(|char| !char.is_control() && !matches!(char, '\u{fffe}' | '\u{ffff}'))
        .collect();
    let kept = kept.trim();
    match kept.is_empty() {
        true => "x".into(),
        false => kept.to_owned(),
    }
}

/// What a sender says of what it has a renderer play, a renderer reads.
#[hegel::test]
fn what_a_sender_says_a_renderer_reads(tc: TestCase) {
    let maybe = || tc.draw(gs::optional(text()));
    let media = Media {
        url: "http://192.0.2.1/media?a=1&b=<2>".into(),
        mime: "video/mp4".into(),
        features: None,
        kind: Kind::Video,
        title: maybe(),
        artist: maybe(),
        album: maybe(),
        album_artist: maybe(),
        cover: maybe().map(|url| Picture {
            url,
            png: true,
            size: None,
        }),
        subtitles: maybe().map(|url| Subtitles {
            url,
            mime: "text/srt".into(),
        }),
        duration: tc
            .draw(gs::optional(gs::integers::<u32>().max_value(400_000_000)))
            .map(|millis| f64::from(millis) / 1000.0),
        size: None,
    };
    let read = Described::read(&media.didl());
    if media.title.is_some() {
        assert_eq!(read.title, media.title);
    }
    assert_eq!(read.artist, media.artist);
    assert_eq!(read.album, media.album);
    assert_eq!(read.album_artist, media.album_artist);
    assert_eq!(read.cover, media.cover.map(|cover| cover.url));
    assert_eq!(read.subtitles, media.subtitles.map(|it| it.url));
    match (read.duration, media.duration) {
        (Some(read), Some(said)) => assert!((read - said).abs() < 0.001, "{read} of {said}"),
        (read, said) => assert_eq!(read, said),
    }
}

/// Whatever is given as metadata, it's read or left, without a panic.
#[hegel::test]
fn any_metadata_is_read_or_left(tc: TestCase) {
    let inside: String = tc.draw(gs::text().max_size(64));
    Described::read(&inside);
    Described::read(&format!("<DIDL-Lite><item>{inside}</item></DIDL-Lite>"));
}
