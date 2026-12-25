use std::path::PathBuf;

use ffmpeg::Rational;
use ffmpeg::media::Type;

use super::*;
use crate::mux::{Format, Muxer, OutStream};

const VIDEO: usize = 0;
const SOUND: usize = 1;
/// How long a picture lasts here.
const FRAME: i64 = 40;

/// A packet of `stream`, shown at `pts` and decoded at `dts`.
pub(super) fn packet(stream: usize, pts: Option<i64>, dts: Option<i64>) -> Packet {
    let mut packet = Packet::copy(&[0; 4]);
    packet.set_stream(stream);
    packet.set_pts(pts);
    packet.set_dts(dts);
    packet
}

/// Pictures reordered by `reordered`, a frame every `FRAME`.
fn times(reordered: usize) -> DecodeTimes {
    DecodeTimes::new(VIDEO, reordered, Some(FRAME))
}

/// What's passed on of the video's packets, each shown and decoded as
/// `read` says, and of those after the last: when each is.
fn passed(mut times: DecodeTimes, read: &[(Option<i64>, Option<i64>)]) -> Vec<(i64, i64)> {
    let mut passed: Vec<Packet> = (read.iter())
        .flat_map(|(pts, dts)| times.pass(packet(VIDEO, *pts, *dts)))
        .collect();
    passed.extend(times.rest());
    (passed.iter())
        .map(|packet| (packet.pts().unwrap(), packet.dts().unwrap()))
        .collect()
}

/// A keyframe shown after pictures decoded after it, and the one after it
/// where two are reordered, are decoded before those, a picture's length
/// apart.
#[test]
fn pictures_with_no_time_are_decoded_before_the_first_with_one() {
    let read = [
        (Some(1000), None),
        (Some(920), Some(920)),
        (Some(960), Some(960)),
        (Some(1120), Some(1000)),
    ];
    let given = [(1000, 880), (920, 920), (960, 960), (1120, 1000)];
    assert_eq!(passed(times(1), &read), given);
    let read = [
        (Some(1000), None),
        (Some(920), None),
        (Some(880), Some(880)),
        (Some(960), Some(920)),
    ];
    let given = [(1000, 800), (920, 840), (880, 880), (960, 920)];
    assert_eq!(passed(times(2), &read), given);
    // Shown before all decoded after them, as where no GOP is open.
    let read = [
        (Some(0), None),
        (Some(120), None),
        (Some(40), Some(0)),
        (Some(80), Some(40)),
    ];
    let given = [(0, -80), (120, -40), (40, 0), (80, 40)];
    assert_eq!(passed(times(2), &read), given);
}

/// A keyframe said to be decoded as it shows, after or with those decoded
/// after it, as MPEG-2's is, is decoded before them; one said to be before
/// them is as it says.
#[test]
fn a_keyframe_said_to_be_decoded_after_the_next_is_decoded_before_it() {
    let after = [(Some(1000), Some(1000)), (Some(920), Some(920))];
    assert_eq!(passed(times(1), &after), [(1000, 880), (920, 920)]);
    let with = [(Some(1000), Some(1000)), (Some(1120), Some(1000))];
    assert_eq!(passed(times(1), &with), [(1000, 960), (1120, 1000)]);
    let before = [(Some(1000), Some(915)), (Some(960), Some(932))];
    assert_eq!(passed(times(2), &before), [(1000, 915), (960, 932)]);
}

/// Those that don't say when they show, as shown before a file starts, show
/// as they're decoded.
#[test]
fn pictures_with_no_time_at_all_show_as_theyre_decoded() {
    let read = [
        (Some(0), None),
        (None, None),
        (None, None),
        (Some(120), Some(0)),
    ];
    let given = [(0, -120), (-80, -80), (-40, -40), (120, 0)];
    assert_eq!(passed(times(1), &read), given);
}

/// Too few to know any's time, at the end, are decoded as they would be
/// with more after them.
#[test]
fn the_last_pictures_of_a_file_are_decoded_by_when_they_show() {
    assert_eq!(passed(times(2), &[(Some(1000), None)]), [(1000, 920)]);
    let read = [(Some(1000), None), (Some(1040), None)];
    assert_eq!(passed(times(2), &read), [(1000, 920), (1040, 960)]);
    let read = [(Some(1000), None), (Some(960), None)];
    assert_eq!(passed(times(2), &read), [(1000, 880), (960, 920)]);
    assert_eq!(passed(times(2), &[]), []);
}

/// Where nothing says how often pictures come, each lasts as long as it
/// says, or a tick.
#[test]
fn pictures_last_as_long_as_they_say_where_their_rate_isnt_known() {
    let given = |duration: i64| {
        let mut times = DecodeTimes::new(VIDEO, 1, None);
        let mut first = packet(VIDEO, Some(1000), None);
        first.set_duration(duration);
        assert!(times.pass(first).is_empty());
        let passed = times.pass(packet(VIDEO, Some(920), Some(920)));
        passed[0].dts().unwrap()
    };
    assert_eq!([33, 0, -5].map(given), [887, 919, 919]);
}

/// Sound before the first picture isn't held; that after it is, till a
/// picture's time is known, and passed on where it was read, its times left
/// as they are.
#[test]
fn whats_beside_pictures_held_stays_in_its_place() {
    let mut times = times(1);
    let sound = |at: i64| packet(SOUND, Some(at), None);
    let stream_and_time = |packets: Vec<Packet>| -> Vec<(usize, Option<i64>, Option<i64>)> {
        (packets.iter())
            .map(|packet| (packet.stream(), packet.pts(), packet.dts()))
            .collect()
    };
    let before = stream_and_time(times.pass(sound(1)));
    assert_eq!(before, [(SOUND, Some(1), None)]);
    assert!(times.pass(packet(VIDEO, Some(1000), None)).is_empty());
    assert!(times.pass(sound(2)).is_empty());
    let let_go = stream_and_time(times.pass(packet(VIDEO, Some(920), Some(920))));
    let expected = [
        (VIDEO, Some(1000), Some(880)),
        (SOUND, Some(2), None),
        (VIDEO, Some(920), Some(920)),
    ];
    assert_eq!(let_go, expected);
    assert_eq!(times.pass(sound(3)).len(), 1);
    assert!(times.rest().is_empty());
}

/// Only so much is held for a picture that stands still, or for ones that
/// never have a time; those after it follow it.
#[test]
fn a_picture_that_stands_still_holds_only_so_much() {
    let mut still = times(3);
    for shows in [1000, 1120] {
        assert!(still.pass(packet(VIDEO, Some(shows), None)).is_empty());
    }
    let sound = |n: usize| packet(SOUND, Some(n as i64), Some(n as i64));
    let held = (0..MOST_BESIDE)
        .find_map(|n| Some(still.pass(sound(n))).filter(|passed| !passed.is_empty()));
    let held = held.unwrap();
    assert_eq!(held.len(), 2 + MOST_BESIDE);
    assert_eq!((held[0].dts(), held[1].dts()), (Some(880), Some(920)));
    let after = [
        ((Some(9000), None), 960),
        ((Some(8960), Some(1000)), 1000),
        ((Some(9120), None), 1040),
    ];
    for ((pts, dts), decoded) in after {
        let passed = still.pass(packet(VIDEO, pts, dts));
        assert_eq!(passed[0].dts(), Some(decoded), "{pts:?}");
    }
    let mut never = times(1);
    let passed: Vec<usize> = (0..MOST_HELD + 1)
        .map(|_| never.pass(packet(VIDEO, None, None)).len())
        .collect();
    assert_eq!(passed[MOST_HELD - 2..], [0, MOST_HELD, 1]);
}

/// Times at either end of what a packet can have don't wrap round.
#[test]
fn times_at_the_ends_dont_wrap_round() {
    for at in [i64::MIN + 1, i64::MAX] {
        let read = [
            (Some(at), None),
            (Some(at), Some(at)),
            (Some(at), None),
            (Some(at), None),
        ];
        let mut times = times(16);
        let passed: usize = (read.iter())
            .map(|(pts, dts)| times.pass(packet(VIDEO, *pts, *dts)).len())
            .sum();
        assert_eq!(passed, 4, "{at}");
        let mut alone = DecodeTimes::new(VIDEO, 16, Some(i64::MAX));
        alone.pass(packet(VIDEO, Some(at), None));
        assert_eq!(alone.rest().len(), 1, "{at}");
    }
}

/// A stream whose pictures are shown as they come isn't held, nor one that
/// isn't there.
#[test]
fn only_reordered_pictures_are_given_times() {
    crate::init();
    let open = |name: &str| {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        ffmpeg_safe::input_file(&fixtures.join(name)).unwrap()
    };
    let reordered = open("clip-chapters.mkv");
    let video = reordered.streams().best(Type::Video).map(|it| it.index());
    let times = DecodeTimes::of(&reordered, video).expect("B-frames");
    assert_eq!((times.reordered, times.frame), (2, Some(40)));
    assert!(DecodeTimes::of(&reordered, None).is_none());
    assert!(DecodeTimes::of(&reordered, Some(99)).is_none());
    assert!(DecodeTimes::of(&open("clip-no-duration.mkv"), Some(0)).is_none());
}

/// An open GOP as FFmpeg reads it from Matroska is written as MPEG-TS and
/// as MP4, which refuse it as it's read.
#[test]
fn an_open_gop_read_from_matroska_is_written() {
    crate::init();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut input = ffmpeg_safe::input_file(&fixtures.join("clip-chapters.mkv")).unwrap();
    let stream = input.streams().best(Type::Video).unwrap();
    let (video, parameters) = (stream.index(), stream.parameters());
    let mut read: Vec<Packet> = (input.packets())
        .filter(|(stream, _)| stream.index() == video)
        .map(|(_, packet)| packet)
        .take(4)
        .collect();
    let times = [
        (1000, None),
        (920, None),
        (880, Some(880)),
        (960, Some(920)),
    ];
    for (packet, (pts, dts)) in read.iter_mut().zip(times) {
        packet.set_pts(Some(pts));
        packet.set_dts(dts);
    }
    let write = |format: Format, packets: Vec<Packet>| -> Result<Vec<u8>, crate::Error> {
        let mut muxer = Muxer::new(
            format,
            &[OutStream {
                parameters: parameters.clone(),
                time_base: Rational::new(1, 1000),
                dolby_vision: false,
            }],
        )?;
        muxer.write_header()?;
        for packet in packets {
            muxer.write(packet, 0)?;
        }
        muxer.cut()
    };
    for (name, format) in [("MPEG-TS", Format::Ts), ("MP4", Format::Fmp4)] {
        write(format, read.clone()).expect_err(name);
        let mut times = DecodeTimes::of(&input, Some(video)).unwrap();
        let given: Vec<Packet> = (read.iter().cloned())
            .flat_map(|packet| times.pass(packet))
            .collect();
        assert_eq!(given.len(), 4, "{name}");
        assert!(!write(format, given).expect(name).is_empty());
    }
}
