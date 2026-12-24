use super::*;

fn info(pairs: &[(&str, Value)]) -> Dictionary {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

#[test]
fn reads_what_the_tv_says_it_is_doing() {
    let playing = info(&[
        ("duration", 120.0.into()),
        ("position", 12.5.into()),
        ("rate", 1.0.into()),
        ("readyToPlay", true.into()),
    ]);
    assert_eq!(
        read_playback_info(&playing, false),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 12.5,
            duration: Some(120.0),
            loaded: None,
        }
    );
    let mut paused = playing.clone();
    paused.insert("rate".into(), 0.0.into());
    assert_eq!(
        read_playback_info(&paused, true).state,
        PlaybackState::Paused
    );
    let mut stalled = playing.clone();
    stalled.insert("playbackBufferEmpty".into(), true.into());
    assert_eq!(
        read_playback_info(&stalled, true).state,
        PlaybackState::Loading
    );
    let mut at_end = paused;
    at_end.insert("position".into(), 119.8.into());
    assert_eq!(
        read_playback_info(&at_end, true).state,
        PlaybackState::Ended
    );
}

#[test]
fn saying_nothing_is_loading_before_it_played_and_the_end_after() {
    assert_eq!(
        read_playback_info(&Dictionary::new(), false).state,
        PlaybackState::Loading
    );
    assert_eq!(
        read_playback_info(&Dictionary::new(), true).state,
        PlaybackState::Ended
    );
    let not_ready = info(&[("duration", 60.0.into()), ("readyToPlay", false.into())]);
    assert_eq!(
        read_playback_info(&not_ready, false).state,
        PlaybackState::Loading
    );
}

/// The item last given.
const ITEM: &str = "6C2A2E71-0D44-4F4B-8B7E-6F0D5E9A1C3B";

/// A time as commands say it: `value` over `timescale`, with `flags`.
fn cm(value: i64, timescale: i64, flags: i64) -> Value {
    info(&[
        ("value", value.into()),
        ("timescale", timescale.into()),
        ("flags", flags.into()),
        ("epoch", 0.into()),
    ])
    .into()
}

#[test]
fn times_go_to_the_millisecond_and_are_read_only_when_valid() {
    assert_eq!(time(12.5), cm(12_500, 1000, 1));
    assert_eq!(seconds(Some(&time(0.0004))), Some(0.0));
    assert_eq!(
        seconds(Some(&cm(5_026_218_701, 1_000_000_000, 1))),
        Some(5.026_218_701)
    );
    // Rounded, as durations are.
    assert_eq!(seconds(Some(&cm(1_800_011, 1000, 3))), Some(1800.011));
    assert_eq!(seconds(Some(&cm(5, 1, 0))), None, "not valid");
    for flags in [0x05, 0x09, 0x11] {
        assert_eq!(
            seconds(Some(&cm(5, 1, flags))),
            None,
            "infinite or indefinite: {flags}"
        );
    }
    assert_eq!(seconds(Some(&cm(5, 0, 1))), None, "no timescale");
    assert_eq!(seconds(Some(&Value::Real(5.0))), None);
    assert_eq!(seconds(None), None);
}

#[test]
fn reads_what_the_queue_says_it_is_doing() {
    let playing = info(&[
        ("duration", cm(120, 1, 1)),
        ("position", cm(12_500, 1000, 1)),
        ("rate", 1.0.into()),
        ("readyToPlay", true.into()),
        ("playbackState", "playing".into()),
    ]);
    assert_eq!(
        read_queue_info(&playing, ITEM),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 12.5,
            duration: Some(120.0),
            loaded: None,
        }
    );
    let with = |key: &str, value: Value| {
        let mut info = playing.clone();
        info.insert(key.into(), value);
        read_queue_info(&info, ITEM).state
    };
    assert_eq!(
        with("playbackState", "paused".into()),
        PlaybackState::Paused
    );
    assert_eq!(
        with("playbackState", "loading".into()),
        PlaybackState::Loading
    );
    assert_eq!(
        with("playbackBufferEmpty", true.into()),
        PlaybackState::Loading
    );
    assert_eq!(
        with("playbackBufferEmpty", false.into()),
        PlaybackState::Playing
    );
    assert_eq!(
        with("playbackState", "stopped".into()),
        PlaybackState::Ended
    );
    let mut at_end = playing.clone();
    at_end.insert("playbackState".into(), "paused".into());
    at_end.insert("position".into(), cm(119_600, 1000, 1));
    assert_eq!(read_queue_info(&at_end, ITEM).state, PlaybackState::Ended);
    at_end.insert("position".into(), cm(119_400, 1000, 1));
    assert_eq!(read_queue_info(&at_end, ITEM).state, PlaybackState::Paused);
}

#[test]
fn what_the_queue_wasnt_ready_to_play_is_loading_whatever_it_says() {
    // As when what it was given doesn't come: paused, and never ready.
    let waiting = info(&[
        ("readyToPlay", false.into()),
        ("playbackState", "paused".into()),
    ]);
    assert_eq!(
        read_queue_info(&waiting, ITEM).state,
        PlaybackState::Loading
    );
    let nothing = info(&[]);
    assert_eq!(
        read_queue_info(&nothing, ITEM),
        PlaybackInfo {
            state: PlaybackState::Loading,
            position: 0.0,
            duration: None,
            loaded: None,
        }
    );
    let ended = info(&[("playbackState", "stopped".into())]);
    assert_eq!(read_queue_info(&ended, ITEM).state, PlaybackState::Ended);
}

#[test]
fn what_the_queue_says_of_the_item_before_is_loading_the_one_given() {
    let of = |uuid: &str| {
        info(&[
            ("item", info(&[("uuid", uuid.into())]).into()),
            ("readyToPlay", true.into()),
            ("playbackState", "stopped".into()),
        ])
    };
    assert_eq!(read_queue_info(&of(ITEM), ITEM).state, PlaybackState::Ended);
    assert_eq!(
        read_queue_info(&of("1F0B7C55-2D1E-4E0A-9C11-0A5B3D2E4F60"), ITEM),
        PlaybackInfo {
            state: PlaybackState::Loading,
            position: 0.0,
            duration: None,
            loaded: None,
        }
    );
}

/// tvOS holds an item set still before it was ready as loading, though
/// it's ready and still: only that, of the item given, is held.
#[test]
fn the_queue_holds_an_item_ready_and_still_as_loading() {
    let of = |uuid: &str, pairs: &[(&str, Value)]| {
        let mut said = info(&[
            ("item", info(&[("uuid", uuid.into())]).into()),
            ("readyToPlay", true.into()),
            ("playbackState", "loading".into()),
            ("rate", 0.0.into()),
        ]);
        said.extend(info(pairs));
        said
    };
    // As Beamer, an Apple TV 4K, answered, ten seconds in.
    assert!(held_loading(&of(ITEM, &[]), ITEM));
    let other = "1F0B7C55-2D1E-4E0A-9C11-0A5B3D2E4F60";
    assert!(!held_loading(&of(other, &[]), ITEM), "another item");
    let not_ready = of(ITEM, &[("readyToPlay", false.into())]);
    assert!(!held_loading(&not_ready, ITEM));
    let going = of(ITEM, &[("rate", 1.0.into())]);
    assert!(!held_loading(&going, ITEM), "set going, it's loading more");
    let paused = of(ITEM, &[("playbackState", "paused".into())]);
    assert!(!held_loading(&paused, ITEM));
    assert!(!held_loading(&info(&[]), ITEM), "saying nothing");
}

/// An Apple TV 3 says its buffer is empty all the while it plays, and that
/// it's likely to keep up: it's playing. Saying it won't keep up, it's
/// waiting for more.
#[test]
fn a_tv_saying_its_buffer_is_empty_and_it_keeps_up_is_playing() {
    // What an Apple TV 3 answered, six seconds into an HLS stream.
    let playing = info(&[
        ("duration", 1800.0.into()),
        (
            "loadedTimeRanges",
            Value::Array(vec![
                info(&[
                    ("duration", 19.969_160_997_732_427.into()),
                    ("start", 0.0.into()),
                ])
                .into(),
            ]),
        ),
        ("playbackBufferEmpty", true.into()),
        ("playbackBufferFull", false.into()),
        ("playbackLikelyToKeepUp", true.into()),
        ("position", 2.801_289_581.into()),
        ("rate", 1.0.into()),
        ("readyToPlay", true.into()),
        ("readyToPlayMs", 3222.into()),
        ("stallCount", 0.into()),
        ("uuid", "09DB3E02-7285-4B7D-B9EA-B67327257CAA".into()),
    ]);
    assert_eq!(
        read_playback_info(&playing, true),
        PlaybackInfo {
            state: PlaybackState::Playing,
            position: 2.801_289_581,
            duration: Some(1800.0),
            loaded: Some(19.969_160_997_732_427),
        }
    );
    let mut stalled = playing.clone();
    stalled.insert("playbackLikelyToKeepUp".into(), false.into());
    assert_eq!(
        read_playback_info(&stalled, true).state,
        PlaybackState::Loading
    );
    // Paused, it's paused, whether it would keep up or not.
    for keeps_up in [true, false] {
        let mut paused = playing.clone();
        paused.insert("rate".into(), 0.0.into());
        paused.insert("playbackLikelyToKeepUp".into(), keeps_up.into());
        assert_eq!(
            read_playback_info(&paused, true).state,
            PlaybackState::Paused
        );
    }
}

/// What an Apple TV 4K's queue answered, set still ten seconds into an HLS
/// stream: its ranges are of times, as all it says there is.
#[test]
fn the_queue_says_what_it_loaded_in_times() {
    let range = |start: Value, duration: Value| -> Value {
        info(&[("start", start), ("duration", duration)]).into()
    };
    let answer = info(&[
        ("item", info(&[("uuid", ITEM.into())]).into()),
        ("duration", cm(110_110, 1000, 1)),
        ("position", cm(10_000, 1000, 1)),
        ("rate", 0.0.into()),
        ("readyToPlay", true.into()),
        ("playbackState", "loading".into()),
        ("playbackBufferEmpty", false.into()),
        ("playbackBufferFull", false.into()),
        ("playbackLikelyToKeepUp", true.into()),
        (
            "loadedTimeRanges",
            Value::Array(vec![range(
                cm(2_160_000, 360_000, 1),
                cm(6_486_480, 360_000, 1),
            )]),
        ),
        (
            "seekableTimeRanges",
            Value::Array(vec![range(cm(0, 1000, 1), cm(110_110, 1000, 1))]),
        ),
        ("stallCount", 0.into()),
    ]);
    assert_eq!(
        read_queue_info(&answer, ITEM),
        PlaybackInfo {
            state: PlaybackState::Loading,
            position: 10.0,
            duration: Some(110.11),
            loaded: Some(24.018),
        }
    );
    let other = "1F0B7C55-2D1E-4E0A-9C11-0A5B3D2E4F60";
    assert_eq!(
        read_queue_info(&answer, other).loaded,
        None,
        "another item's"
    );
    // Neither way of saying a time is read as the other.
    assert_eq!(read_playback_info(&answer, true).loaded, None);
    let mut indefinite = answer.clone();
    indefinite.insert(
        "loadedTimeRanges".into(),
        Value::Array(vec![range(cm(0, 1000, 1), cm(0, 0, 0x11))]),
    );
    assert_eq!(read_queue_info(&indefinite, ITEM).loaded, None);
}

/// `/playback-info`'s ranges, each a start and a duration.
fn ranges(ranges: &[(f64, f64)]) -> Value {
    let ranges = ranges
        .iter()
        .map(|&(start, duration)| {
            info(&[("start", start.into()), ("duration", duration.into())]).into()
        })
        .collect();
    Value::Array(ranges)
}

/// How far it's loaded on from ten seconds in, saying `loaded`.
fn loaded_from_ten(loaded: Value) -> Option<f64> {
    loaded_from(10.0, &info(&[("loadedTimeRanges", loaded)]), number)
}

#[test]
fn its_loaded_on_to_the_end_of_the_ranges_from_where_it_is() {
    assert_eq!(loaded_from_ten(ranges(&[(0.0, 40.0)])), Some(40.0));
    assert_eq!(loaded_from_ten(ranges(&[(10.0, 5.0)])), Some(15.0));
    let apart = [(60.0, 5.0), (8.0, 4.0), (0.0, 3.0)];
    assert_eq!(loaded_from_ten(ranges(&apart)), Some(12.0), "to the gap");
    let touching = [(20.0, 5.0), (8.0, 12.0)];
    assert_eq!(loaded_from_ten(ranges(&touching)), Some(25.0));
    let within = [(0.0, 30.0), (12.0, 2.0)];
    assert_eq!(loaded_from_ten(ranges(&within)), Some(30.0));
    // A whole number of seconds may be said as an integer.
    let whole = info(&[("start", 0.into()), ("duration", 30.into())]);
    assert_eq!(
        loaded_from_ten(Value::Array(vec![whole.into()])),
        Some(30.0)
    );
}

#[test]
fn ranges_that_say_nothing_of_where_it_is_are_no_loading_ahead() {
    for (of, said) in [
        ("none", vec![]),
        ("behind it", vec![(0.0, 9.0)]),
        ("up to it", vec![(0.0, 10.0)]),
        ("past it", vec![(11.0, 5.0)]),
        ("no length", vec![(10.0, 0.0)]),
        ("a length back", vec![(15.0, -10.0)]),
        ("not a number", vec![(f64::NAN, 40.0), (0.0, f64::NAN)]),
        ("endless", vec![(0.0, f64::INFINITY)]),
        ("since ever", vec![(f64::NEG_INFINITY, 40.0)]),
    ] {
        assert_eq!(loaded_from_ten(ranges(&said)), None, "{of}");
    }
    // One of no use leaves the others.
    let some = [(f64::NAN, 1.0), (0.0, 40.0), (0.0, f64::INFINITY)];
    assert_eq!(loaded_from_ten(ranges(&some)), Some(40.0));
}

#[test]
fn what_isnt_ranges_is_no_loading_ahead() {
    for said in [
        Value::Boolean(true),
        "0-40".into(),
        info(&[("start", 0.0.into()), ("duration", 40.0.into())]).into(),
        Value::Array(vec![40.0.into(), Value::Array(vec![])]),
        Value::Array(vec![info(&[("start", 0.0.into())]).into()]),
        Value::Array(vec![info(&[("duration", 40.0.into())]).into()]),
        Value::Array(vec![
            info(&[("start", "0".into()), ("duration", 40.0.into())]).into(),
        ]),
    ] {
        assert_eq!(loaded_from_ten(said.clone()), None, "{said:?}");
    }
    assert_eq!(loaded_from(10.0, &info(&[]), number), None);
}

#[test]
fn a_url_is_logged_as_its_scheme_host_and_port() {
    let cases = [
        (
            "http://192.168.1.20:49152/aBcD/master.m3u8?1",
            "http://192.168.1.20:49152",
        ),
        (
            "http://[fe80::1%25en0]:7000/x",
            "http://[fe80::1%25en0]:7000",
        ),
        ("https://example.com", "https://example.com"),
        ("https://example.com?token=secret", "https://example.com"),
        ("https://example.com#part", "https://example.com"),
    ];
    for (url, logged) in cases {
        assert_eq!(origin(url).as_deref(), Some(logged), "{url}");
    }
}

#[test]
fn a_urls_user_and_password_are_not_logged() {
    assert_eq!(
        origin("https://me:p@ss@example.com:8443/film.mp4").as_deref(),
        Some("https://example.com:8443")
    );
}

#[test]
fn what_has_no_scheme_or_host_is_not_logged_as_a_url() {
    for url in [
        "",
        "example.com/film.mp4",
        "://example.com",
        "http://",
        "http:///film.mp4",
    ] {
        assert_eq!(origin(url), None, "{url:?}");
    }
}

#[test]
fn what_a_tv_first_says_is_news() {
    assert!(news(None, PlaybackState::Playing, &Dictionary::new()));
}

#[test]
fn a_tv_saying_more_while_it_loads_is_news_and_saying_the_same_is_not() {
    let loading = info(&[("readyToPlay", false.into())]);
    let before = (PlaybackState::Loading, loading.clone());
    assert!(!news(Some(&before), PlaybackState::Loading, &loading));
    let mut more = loading;
    more.insert("playbackBufferEmpty".into(), true.into());
    assert!(news(Some(&before), PlaybackState::Loading, &more));
}

#[test]
fn a_playing_tvs_moving_position_is_not_news_but_another_state_is() {
    let at = |position: f64| info(&[("position", position.into()), ("rate", 1.0.into())]);
    let before = (PlaybackState::Playing, at(1.0));
    assert!(!news(Some(&before), PlaybackState::Playing, &at(2.0)));
    assert!(news(Some(&before), PlaybackState::Paused, &at(2.0)));
    assert!(news(Some(&before), PlaybackState::Loading, &at(2.0)));
}
