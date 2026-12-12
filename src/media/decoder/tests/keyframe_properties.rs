use hegel::TestCase;
use hegel::generators as gs;

use super::tests::avc;
use super::*;
use crate::media::decoder::base_layer::tests::{sized, start_coded, unit};

/// A NAL unit of `codec` with its kind, its layer (HEVC's), and a body
/// with no zeros, as escaped units have no start code in them, nor end in
/// a zero.
#[hegel::composite]
fn nal_unit(tc: &TestCase, codec: Codec) -> (u8, u8, Vec<u8>) {
    let body = tc.draw(gs::vecs(gs::integers::<u8>().min_value(1)).max_size(20));
    match codec {
        Codec::H264 => (tc.draw(gs::integers::<u8>().max_value(31)), 0, body),
        Codec::Hevc => (
            tc.draw(gs::integers::<u8>().max_value(63)),
            tc.draw(gs::integers::<u8>().max_value(63)),
            body,
        ),
    }
}

/// Whatever NAL units a packet holds, framed either way, it starts afresh
/// just when its first slice of the base layer is an H.264 IDR's or an
/// HEVC IRAP's.
#[hegel::test]
fn a_packet_starts_afresh_just_when_its_first_slice_is_an_idrs_or_iraps(tc: TestCase) {
    let codec = if tc.draw(gs::booleans()) {
        Codec::H264
    } else {
        Codec::Hevc
    };
    let units = tc.draw(gs::vecs(nal_unit(codec)).max_size(8));
    let first = units.iter().find(|(kind, layer, _)| match codec {
        Codec::H264 => (1..=5).contains(kind),
        Codec::Hevc => *kind < 32 && *layer == 0,
    });
    let want = first.is_some_and(|(kind, _, _)| match codec {
        Codec::H264 => *kind == 5,
        Codec::Hevc => (16..=21).contains(kind),
    });
    let units: Vec<_> = units
        .iter()
        .map(|(kind, layer, body)| match codec {
            Codec::H264 => avc(*kind, body),
            Codec::Hevc => unit(*kind, *layer, body),
        })
        .collect();
    let framing = if tc.draw(gs::booleans()) {
        Framing::StartCodes
    } else {
        Framing::Sized(tc.draw(gs::integers::<usize>().min_value(1).max_value(4)))
    };
    let packet = match framing {
        Framing::Sized(bytes) => sized(&units, bytes),
        Framing::StartCodes => start_coded(&units),
    };
    assert_eq!(Keyframes { codec, framing }.starts_afresh(&packet), want);
}

/// Whatever it's given, it says, never failing.
#[hegel::test]
fn whatever_it_reads_it_says(tc: TestCase) {
    let data = tc.draw(gs::binary().max_size(200));
    for codec in [Codec::H264, Codec::Hevc] {
        for framing in [1, 2, 3, 4]
            .map(Framing::Sized)
            .into_iter()
            .chain([Framing::StartCodes])
        {
            Keyframes { codec, framing }.starts_afresh(&data);
        }
    }
}
