use std::path::PathBuf;
use std::slice;

use ffmpeg::Rational;
use ffmpeg::media::Type;

use super::*;
use crate::mux::{Format, Muxer, OutStream};

/// A NAL unit of type `kind`.
fn unit(kind: u8, payload: &[u8]) -> Vec<u8> {
    [&[0x60 | kind], payload].concat()
}

/// A record whose packets' lengths have `length_size` bytes.
fn record(length_size: u8, sequence: &[&[u8]], picture: &[&[u8]]) -> Vec<u8> {
    let mut record = vec![1, 100, 0, 40, 0xfc | (length_size - 1)];
    for (mark, units) in [(0xe0, sequence), (0, picture)] {
        record.push(mark | units.len() as u8);
        for unit in units {
            record.extend((unit.len() as u16).to_be_bytes());
            record.extend(*unit);
        }
    }
    record
}

/// A packet of `units`, each after its length in `length_size` bytes.
fn sample(length_size: usize, units: &[Vec<u8>]) -> Vec<u8> {
    (units.iter())
        .flat_map(|unit| {
            let length = (unit.len() as u32).to_be_bytes();
            [&length[4 - length_size..], unit].concat()
        })
        .collect()
}

/// An open GOP's keyframe is given its stream's parameter sets, after its
/// delimiter if it starts with one, and is otherwise as it was.
#[test]
fn an_open_gops_keyframe_is_given_parameter_sets() {
    let (sps, pps) = (unit(SPS, &[1, 2, 3]), unit(PPS, &[4]));
    let (delimiter, sei) = (unit(DELIMITER, &[0x10]), unit(6, &[6, 1]));
    let slices = [unit(1, &[9; 300]), unit(1, &[8; 20])];
    for length_size in [2, 4] {
        let record = record(length_size, &[&sps], &[&pps, &pps]);
        let sets = ParameterSets::read(&record).expect("a record");
        let sample = |units: &[&[Vec<u8>]]| sample(length_size.into(), &units.concat());
        let all = [sps.clone(), pps.clone(), pps.clone()];
        for before in [&[][..], slice::from_ref(&delimiter)] {
            let after = [slice::from_ref(&sei), &slices].concat();
            let mut packet = Packet::copy(&sample(&[before, &after]));
            packet.set_pts(Some(7));
            packet.set_dts(Some(5));
            packet.set_duration(2);
            packet.set_flags(ffmpeg::packet::Flags::KEY);
            let given = sets.given(&packet).expect("it lacks them");
            assert_eq!(given.data().unwrap(), sample(&[before, &all, &after]));
            assert_eq!((given.pts(), given.dts()), (Some(7), Some(5)));
            assert!(given.is_key() && given.duration() == 2);
        }
        // One of the two isn't enough.
        let one = Packet::copy(&sample(&[slice::from_ref(&sps), &slices]));
        assert!(sets.given(&one).is_some());
    }
}

/// An IDR picture, which FFmpeg gives them, one that has them, and one that
/// can't be read are left as they are.
#[test]
fn a_keyframe_that_needs_no_parameter_sets_is_left_as_it_is() {
    let (sps, pps) = (unit(SPS, &[1]), unit(PPS, &[4]));
    let slice = unit(1, &[9; 30]);
    let sets = ParameterSets::read(&record(4, &[&sps], &[&pps])).unwrap();
    let left = |data: &[u8]| sets.given(&Packet::copy(data)).is_none();
    assert!(left(&sample(4, &[unit(IDR, &[9; 30])])));
    assert!(left(&sample(4, &[sps, pps, slice.clone()])));
    let whole = sample(4, &[slice]);
    assert!(!left(&whole));
    assert!(left(&whole[..whole.len() - 1]), "cut short");
    assert!(left(&sample(4, &[unit(6, &[1])])), "no picture");
    assert!(left(&sample(4, &[Vec::new()])), "an empty unit");
    assert!(sets.given(&Packet::empty()).is_none());
}

/// Extradata that is no record, isn't whole or has none gives none, nor
/// does one with a set too long for its packets' lengths.
#[test]
fn only_a_whole_record_gives_parameter_sets() {
    let (sps, pps) = (unit(SPS, &[1, 2, 3]), unit(PPS, &[4]));
    let whole = record(4, &[&sps], &[&pps]);
    for cut in 0..whole.len() {
        assert!(ParameterSets::read(&whole[..cut]).is_none(), "{cut}");
    }
    // What a high profile's has after them.
    assert!(ParameterSets::read(&[&whole[..], &[0xfd, 0xf8, 0xf8, 0]].concat()).is_some());
    assert!(ParameterSets::read(&record(4, &[], &[])).is_none());
    let annex_b = [&[0, 0, 0, 1][..], &sps, &[0, 0, 0, 1], &pps].concat();
    assert!(ParameterSets::read(&annex_b).is_none());
    let long = unit(SPS, &[7; 300]);
    assert!(ParameterSets::read(&record(1, &[&long], &[&pps])).is_none());
    assert!(ParameterSets::read(&record(2, &[&long], &[&pps])).is_some());
}

/// In MPEG-TS a keyframe that isn't an IDR picture has its stream's
/// parameter sets, in each segment that starts with one; MP4 has them in
/// its init segment alone.
#[test]
fn a_segment_starting_with_an_open_gop_has_its_parameter_sets() {
    crate::init();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let input = ffmpeg_safe::input_file(&fixtures.join("clip-chapters.mkv")).unwrap();
    let parameters = input.streams().best(Type::Video).unwrap().parameters();
    let segments = |format: Format| -> Vec<Vec<u8>> {
        let mut muxer = Muxer::new(
            format,
            &[OutStream {
                parameters: parameters.clone(),
                time_base: Rational::new(1, 1000),
                dolby_vision: false,
            }],
        )
        .unwrap();
        muxer.write_header().unwrap();
        (0..4)
            .step_by(2)
            .map(|n| {
                for (at, key) in [(n, true), (n + 1, false)] {
                    let mut packet = Packet::copy(&sample(4, &[unit(1, &[0xaa; 4000])]));
                    packet.set_pts(Some(at * 40));
                    packet.set_dts(Some(at * 40));
                    if key {
                        packet.set_flags(ffmpeg::packet::Flags::KEY);
                    }
                    muxer.write(packet, 0).unwrap();
                }
                muxer.cut().unwrap()
            })
            .collect()
    };
    for (n, segment) in segments(Format::Ts).iter().enumerate() {
        let path =
            std::env::temp_dir().join(format!("stream-server-avcc-{}-{n}.ts", std::process::id()));
        std::fs::write(&path, segment).unwrap();
        let mut input = ffmpeg_safe::input_file(&path).unwrap();
        let kinds: Vec<Vec<u8>> = (input.packets())
            .map(|(_, packet)| {
                ffmpeg_safe::nal_units(packet.data().unwrap())
                    .map(|unit| unit[0] & 0x1f)
                    .collect()
            })
            .collect();
        std::fs::remove_file(&path).ok();
        assert_eq!(
            kinds,
            [vec![DELIMITER, SPS, PPS, 1], vec![DELIMITER, 1]],
            "{n}"
        );
    }
    let sets = ParameterSets::of(&parameters).unwrap().units;
    for segment in segments(Format::Fmp4) {
        assert!(!segment.windows(sets.len()).any(|at| at == sets));
    }
}
