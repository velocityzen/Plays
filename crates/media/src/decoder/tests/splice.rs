use super::*;

const NEW_EXTRADATA: u32 = ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_NEW_EXTRADATA as u32;

fn packet(pts: Option<i64>, dts: Option<i64>) -> Packet {
    let mut packet = Packet::empty();
    packet.set_pts(pts);
    packet.set_dts(dts);
    packet.set_duration(100);
    packet
}

/// A packet of stream `stream` at `time`, 100 long.
fn at(stream: usize, time: i64) -> Packet {
    let mut packet = packet(Some(time), Some(time));
    packet.set_stream(stream);
    packet
}

/// A keyframe of stream `stream` at `time`, 100 long.
fn key(stream: usize, time: i64) -> Packet {
    let mut packet = at(stream, time);
    packet.set_flags(ffmpeg::packet::Flags::KEY);
    packet
}

/// A picture, subtitles and sound, each in 1/1000.
fn splice() -> Splice {
    let streams = vec![
        Stream {
            medium: media::Type::Video,
            id: codec::Id::H264,
            time_base: Rational::new(1, 1000),
            subtitles: false,
        },
        Stream {
            medium: media::Type::Subtitle,
            id: codec::Id::WEBVTT,
            time_base: Rational::new(1, 1000),
            subtitles: true,
        },
        Stream {
            medium: media::Type::Audio,
            id: codec::Id::AAC,
            time_base: Rational::new(1, 1000),
            subtitles: false,
        },
    ];
    let setups = vec![b"first".to_vec(), Vec::new(), b"sound".to_vec()];
    Splice::new(streams, setups)
}

fn new_setup(packet: &Packet) -> Option<Vec<u8>> {
    ffmpeg_safe::packet_side_data(packet)
        .find(|(kind, _)| *kind == NEW_EXTRADATA)
        .map(|(_, bytes)| bytes.to_vec())
}

fn time(packet: Option<Packet>) -> Option<i64> {
    packet.and_then(|packet| packet.pts())
}

/// The latest packet handed on started at 1000, and was 100 long.
const HANDED: Reach = Reach {
    start: 1000,
    half: 50,
};

#[test]
fn a_packet_within_half_the_last_ones_length_is_that_one_again() {
    for start in [900, 1000, 1001, 1049] {
        assert!(
            !HANDED.passed_by(&packet(Some(start), None), false),
            "{start}"
        );
    }
    for start in [1050, 1100, 5000] {
        assert!(
            HANDED.passed_by(&packet(Some(start), None), false),
            "{start}"
        );
    }
}

#[test]
fn a_subtitle_is_new_once_it_starts_later_at_all() {
    for start in [900, 1000] {
        assert!(
            !HANDED.passed_by(&packet(Some(start), None), true),
            "{start}"
        );
    }
    for start in [1001, 1049] {
        assert!(
            HANDED.passed_by(&packet(Some(start), None), true),
            "{start}"
        );
    }
}

#[test]
fn a_packet_is_placed_by_its_decoding_time_where_it_says_no_other() {
    assert!(!HANDED.passed_by(&packet(None, Some(1000)), false));
    assert!(HANDED.passed_by(&packet(None, Some(1100)), false));
    assert!(
        !HANDED.passed_by(&packet(Some(1000), Some(1100)), false),
        "its presentation time first"
    );
}

#[test]
fn a_packet_of_no_time_is_handed_on() {
    assert!(HANDED.passed_by(&packet(None, None), false));
    assert!(HANDED.passed_by(&packet(None, None), true));
}

#[test]
fn the_first_inputs_packets_are_handed_on_as_they_are() {
    let mut splice = splice();
    for time in [0, 100, 50, 200] {
        let handed = splice.handed(at(0, time)).expect("handed on");
        assert_eq!(handed.pts(), Some(time), "out of order too");
        assert_eq!(new_setup(&handed), None);
    }
    assert!(splice.handed(at(3, 0)).is_none(), "of no stream it has");
}

#[test]
fn after_a_switch_what_was_handed_on_is_left_out() {
    let mut splice = splice();
    for time in [0, 100, 200] {
        splice.handed(at(0, time));
    }
    splice.handed(at(1, 150));
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"first");
    splice.follow(1, Rational::new(1, 1000), &[]);
    assert_eq!(time(splice.handed(at(0, 100))), None);
    assert_eq!(time(splice.handed(at(0, 240))), None, "the last one again");
    assert_eq!(time(splice.handed(at(0, 300))), Some(300));
    assert_eq!(
        time(splice.handed(at(0, 250))),
        Some(250),
        "once it went on"
    );
    assert_eq!(time(splice.handed(at(1, 150))), None);
    assert_eq!(time(splice.handed(at(1, 151))), Some(151));
}

#[test]
fn a_switch_keeps_what_was_handed_on_from_every_input_before() {
    let mut splice = splice();
    splice.handed(at(0, 0));
    splice.switched();
    splice.handed(at(0, 100));
    splice.switched();
    assert_eq!(time(splice.handed(at(0, 100))), None);
    assert_eq!(time(splice.handed(at(0, 200))), Some(200));
}

#[test]
fn a_seek_hands_on_whatever_comes_next() {
    let mut splice = splice();
    splice.handed(at(0, 500));
    splice.switched();
    splice.seeked();
    assert_eq!(time(splice.handed(at(0, 0))), Some(0));
    splice.switched();
    assert_eq!(
        time(splice.handed(at(0, 0))),
        None,
        "what came after the seek"
    );
}

#[test]
fn an_input_of_other_time_bases_is_handed_on_in_the_firsts() {
    let mut splice = splice();
    splice.handed(at(0, 1000));
    splice.switched();
    splice.follow(0, Rational::new(1, 90_000), b"first");
    let mut packet = at(0, 99_000);
    packet.set_duration(9000);
    let handed = splice.handed(packet).expect("after what was handed on");
    assert_eq!(
        (handed.pts(), handed.dts(), handed.duration()),
        (Some(1100), Some(1100), 100)
    );
    assert_eq!(time(splice.handed(at(0, 90_000))), None, "1000 again");
}

#[test]
fn a_new_setup_comes_with_the_streams_next_packet() {
    let mut splice = splice();
    splice.handed(at(0, 0));
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"second");
    splice.follow(1, Rational::new(1, 1000), &[]);
    let dropped = splice.handed(at(0, 0));
    assert!(dropped.is_none());
    let first = splice.handed(at(0, 100)).unwrap();
    assert_eq!(new_setup(&first), Some(b"second".to_vec()));
    assert_eq!(new_setup(&splice.handed(at(0, 200)).unwrap()), None);
    assert_eq!(new_setup(&splice.handed(at(1, 200)).unwrap()), None);
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"second");
    assert_eq!(
        new_setup(&splice.handed(at(0, 300)).unwrap()),
        None,
        "the same"
    );
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"first");
    let back = splice.handed(at(0, 400)).unwrap();
    assert_eq!(
        new_setup(&back),
        Some(b"first".to_vec()),
        "back to the first"
    );
}

#[test]
fn a_pictures_new_setup_comes_with_each_keyframe_while_not_the_first_inputs() {
    let mut splice = splice();
    assert_eq!(new_setup(&splice.handed(key(0, 0)).unwrap()), None);
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"second");
    splice.follow(2, Rational::new(1, 1000), b"louder");
    let setups: Vec<Option<Vec<u8>>> = [key(0, 100), at(0, 133), key(0, 200), at(0, 233)]
        .into_iter()
        .map(|packet| new_setup(&splice.handed(packet).unwrap()))
        .collect();
    let second = Some(b"second".to_vec());
    assert_eq!(setups, [second.clone(), None, second, None]);
    let sound: Vec<Option<Vec<u8>>> = [key(2, 100), key(2, 121)]
        .into_iter()
        .map(|packet| new_setup(&splice.handed(packet).unwrap()))
        .collect();
    assert_eq!(sound, [Some(b"louder".to_vec()), None], "sound's once");
    splice.switched();
    splice.follow(0, Rational::new(1, 1000), b"first");
    let back = new_setup(&splice.handed(key(0, 300)).unwrap());
    assert_eq!(back, Some(b"first".to_vec()), "the first's again, once");
    assert_eq!(new_setup(&splice.handed(key(0, 400)).unwrap()), None);
}
