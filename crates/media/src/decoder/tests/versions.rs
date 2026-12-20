use std::time::Instant;

use super::*;
use crate::clock::Time;
use crate::decoder::hls::data_url;
use crate::decoder::segments::Ffmpeg;

/// What reads playlists, through FFmpeg.
fn fetching() -> Fetching {
    ffmpeg::init().unwrap();
    Fetching {
        network: Arc::new(Ffmpeg),
        time: Time::stepped(Instant::now()),
        ahead: Arc::new(|| 0.0),
        stop: Arc::new(|| false),
        control: Mutex::new(Control::new(vec![500_000], 0).unwrap()),
        name: "test".to_owned(),
    }
}

/// A playlist of two segments, ended if `ended`.
fn listing(ended: bool) -> String {
    let mut text = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n".to_owned();
    for number in 0..2 {
        text += &format!("#EXTINF:6,\nhttp://example.test/{number}.ts\n");
    }
    if ended {
        text += "#EXT-X-ENDLIST\n";
    }
    text
}

#[test]
fn a_version_s_playlist_that_ends_is_read_once() {
    let fetching = fetching();
    let mut playlists = Playlists::new();
    let url = data_url(&listing(true));
    let read = playlist(&fetching, &mut playlists, &url).unwrap();
    assert_eq!(read.segments.len(), 2);
    let again = playlist(&fetching, &mut playlists, &url).unwrap();
    assert!(Arc::ptr_eq(&read, &again), "kept");
}

#[test]
fn a_live_or_empty_playlist_is_not_switched_to() {
    let fetching = fetching();
    let mut playlists = Playlists::new();
    let empty = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-ENDLIST\n";
    for (text, says) in [
        (listing(false), "is live"),
        (empty.to_owned(), "lists no segments"),
        ("not a playlist".to_owned(), "isn't read"),
    ] {
        let err = playlist(&fetching, &mut playlists, &data_url(&text)).unwrap_err();
        assert!(format!("{err:#}").contains(says), "{err:#}");
    }
    assert!(playlists.is_empty(), "none kept");
}

#[test]
fn the_timeline_starts_where_picture_or_sound_starts_first() {
    use media::Type::{Audio, Data, Subtitle, Video};
    let starts = [
        (Video, Some(10.0)),
        (Audio, Some(9.5)),
        (Subtitle, Some(2.0)),
        (Data, Some(1.0)),
    ];
    assert_eq!(first_start(starts.into_iter()), 9.5);
    assert_eq!(
        first_start([(Video, None), (Audio, Some(3.0))].into_iter()),
        3.0
    );
    assert_eq!(
        first_start([(Subtitle, Some(2.0))].into_iter()),
        0.0,
        "none says"
    );
    assert_eq!(first_start(std::iter::empty()), 0.0);
}
