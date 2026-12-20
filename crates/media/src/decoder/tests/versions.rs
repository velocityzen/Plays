use std::time::{Duration, Instant};

use super::*;
use crate::clock::Time;
use crate::decoder::hls::data_url;
use crate::decoder::segments::Ffmpeg;

/// What reads playlists, through FFmpeg, on a time the test steps.
fn fetching() -> Fetching {
    ffmpeg::init().unwrap();
    Fetching {
        network: Arc::new(Ffmpeg),
        time: Time::stepped(Instant::now()),
        ahead: Arc::new(|| 0.0),
        stop: Arc::new(|| false),
        wait: Arc::new(|_| {}),
        control: Mutex::new(Control::new(vec![500_000], 0).unwrap()),
        name: "test".to_owned(),
    }
}

/// A playlist of two segments of 6 s, the first numbered `sequence`,
/// ended if `ended`.
fn listing(sequence: u64, ended: bool) -> String {
    lasting(sequence, &[6.0, 6.0], ended)
}

/// A playlist whose segments, the first numbered `sequence`, last
/// `lengths`, ended if `ended`.
fn lasting(sequence: u64, lengths: &[f64], ended: bool) -> String {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n");
    for (number, seconds) in (sequence..).zip(lengths) {
        text += &format!("#EXTINF:{seconds},\nhttp://example.test/{number}.ts\n");
    }
    if ended {
        text += "#EXT-X-ENDLIST\n";
    }
    text
}

#[test]
fn a_version_s_playlist_that_ends_is_read_once() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let url = data_url(&listing(0, true));
    let read = playlists.get(&fetching, &url, None).unwrap();
    let starts: Vec<f64> = read.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [0.0, 6.0], "on its own timeline");
    fetching.time.step(Duration::from_secs(3600));
    let again = playlists
        .get(&fetching, &url, Some(Duration::ZERO))
        .unwrap();
    assert!(Arc::ptr_eq(&read, &again), "kept");
}

#[test]
fn a_live_playlist_is_read_again_once_as_old_as_its_last_segment_is_long() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let url = data_url(&listing(0, false));
    let read = playlists.get(&fetching, &url, None).unwrap();
    let at = playlists.read_at(&url).unwrap();
    fetching.time.step(Duration::from_millis(5900));
    let kept = playlists.get(&fetching, &url, None).unwrap();
    assert!(Arc::ptr_eq(&read, &kept), "younger than 6 s: kept");
    assert!(
        !Arc::ptr_eq(
            &read,
            &playlists
                .get(&fetching, &url, Some(Duration::from_secs(5)))
                .unwrap()
        ),
        "older than asked for: read again"
    );
    fetching.time.step(Duration::from_millis(100));
    let again = playlists.get(&fetching, &url, None).unwrap();
    assert!(!Arc::ptr_eq(&kept, &again), "read again");
    assert_eq!(*again, *read, "on the same timeline");
    assert!(playlists.read_at(&url).unwrap() > at);
}

#[test]
fn another_live_playlist_is_placed_by_the_one_read_last() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    playlists
        .get(&fetching, &data_url(&listing(4, false)), None)
        .unwrap();
    let other = playlists
        .get(&fetching, &data_url(&listing(5, false)), None)
        .unwrap();
    let starts: Vec<f64> = other.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(
        starts,
        [6.0, 12.0],
        "5 starts where it did in the one before"
    );
    let ended = playlists
        .get(&fetching, &data_url(&listing(6, true)), None)
        .unwrap();
    assert_eq!(
        ended.segments[0].start, 12.0,
        "by the one read last: as the stream ends, it keeps its timeline"
    );
    let after = playlists
        .get(&fetching, &data_url(&listing(7, true)), None)
        .unwrap();
    assert_eq!(after.segments[0].start, 18.0, "after it ended too");
}

#[test]
fn a_playlist_read_first_after_the_stream_ended_is_placed_by_the_one_that_ended() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let mut get = |text: String| playlists.get(&fetching, &data_url(&text), None).unwrap();
    get(lasting(4, &[6.0, 6.0], false));
    let ended = get(lasting(5, &[6.0, 2.0], true));
    let starts: Vec<f64> = ended.segments.iter().map(|segment| segment.start).collect();
    assert_eq!(starts, [6.0, 12.0], "5 starts where it did");
    let after = get(lasting(7, &[6.0], true));
    assert_eq!(
        after.segments[0].start, 14.0,
        "after the 2 s of the last one, which ended"
    );
}

#[test]
fn an_empty_or_unreadable_playlist_is_not_switched_to() {
    let fetching = fetching();
    let mut playlists = Playlists::default();
    let empty = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-ENDLIST\n";
    for (text, says) in [
        (empty.to_owned(), "lists no segments"),
        ("not a playlist".to_owned(), "isn't read"),
    ] {
        let err = playlists
            .get(&fetching, &data_url(&text), None)
            .unwrap_err();
        assert!(format!("{err:#}").contains(says), "{err:#}");
    }
    assert!(
        playlists.read.is_empty() && playlists.last.is_none(),
        "none kept"
    );
}

#[test]
fn a_live_playlist_is_kept_half_a_second_to_a_minute() {
    let length = |seconds: f64| {
        let text = format!("#EXTM3U\n#EXTINF:{seconds},\na.ts\n");
        let base = Url::parse("http://example.test/").unwrap();
        reload_after(&MediaPlaylist::parse(&text, &base).unwrap())
    };
    assert_eq!(length(4.0), Duration::from_secs(4));
    assert_eq!(length(0.0), Duration::from_millis(500));
    assert_eq!(length(-3.0), Duration::from_millis(500));
    assert_eq!(length(1e300), Duration::from_secs(60));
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
