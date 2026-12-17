use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::tests::avc;
use super::*;
use crate::base_layer::properties::{body, framed_by};
use crate::base_layer::tests::{escaped, unit};
use crate::base_layer::{layer, units};

/// A NAL unit of `codec` with its kind, its layer (HEVC's), and any body,
/// escaped as a unit's is, so that start codes frame it too.
#[hegel::composite]
fn nal_unit(tc: &TestCase, codec: Codec) -> (u8, u8, Vec<u8>) {
    let body = escaped(&tc.draw(body(600)));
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
    let (framing, packet) = tc.draw(framed(units));
    assert_eq!(Keyframes { codec, framing }.starts_afresh(&packet), want);
}

/// Whatever it's given, framed any way, it says what the first slice of
/// the base layer among the units it reads is, as the specs number them:
/// whether it starts afresh, closes off those before it, and is referred
/// to. Of bytes it can't read as units, or units with no such slice, it
/// says that the picture neither starts afresh nor closes, and may be
/// referred to.
#[hegel::test]
fn whatever_it_reads_it_says_what_its_first_slice_is(tc: TestCase) {
    let codec = if tc.draw(gs::booleans()) {
        Codec::H264
    } else {
        Codec::Hevc
    };
    let (framing, data) = if tc.draw(gs::booleans()) {
        let units = tc.draw(gs::vecs(nal_unit(codec)).max_size(8));
        let units = (units.iter())
            .map(|(kind, layer, body)| match codec {
                Codec::H264 => avc(*kind, body),
                Codec::Hevc => unit(*kind, *layer, body),
            })
            .collect();
        tc.draw(framed(units))
    } else {
        let data = tc.draw(gs::binary().max_size(200));
        let framing = match tc.draw(gs::integers::<usize>().max_value(4)) {
            0 => Framing::StartCodes,
            bytes => Framing::Sized(bytes),
        };
        (framing, data)
    };
    let first = units(&data, framing).and_then(|units| {
        units.into_iter().find(|unit| match (codec, unit) {
            (Codec::H264, [header, ..]) => (1..=5).contains(&(header & 0x1f)),
            (Codec::Hevc, [header, ..]) => header >> 1 & 0x3f < 32 && layer(unit) == 0,
            (_, []) => false,
        })
    });
    let want = match (codec, first) {
        (_, None) => (false, false, true),
        (Codec::H264, Some(unit)) => {
            let idr = unit[0] & 0x1f == 5;
            (idr, idr, unit[0] >> 5 != 0)
        }
        (Codec::Hevc, Some(unit)) => {
            let kind = unit[0] >> 1 & 0x3f;
            let referred = kind >= 16 || kind % 2 == 1;
            (
                (16..=21).contains(&kind),
                (16..=20).contains(&kind),
                referred,
            )
        }
    };
    tc.event(if first.is_some() {
        "a slice"
    } else {
        "no slice"
    });
    let keyframes = Keyframes { codec, framing };
    let said = (
        keyframes.starts_afresh(&data),
        keyframes.closes(&data),
        keyframes.referred_to(&data),
    );
    assert_eq!(said, want, "{codec:?}, {framing:?}");
}

/// An H.264 NAL unit: its header, of any `nal_ref_idc` and kind but 0,
/// which no unit has, and any body, escaped.
#[hegel::composite]
fn avc_unit(tc: &TestCase) -> Vec<u8> {
    let header = tc.draw(gs::integers::<u8>().min_value(1).max_value(0x7f));
    let body = escaped(&tc.draw(body(600)));
    [vec![header], body].concat()
}

/// `units` after start codes of three bytes or four, or after sizes in as
/// many bytes as hold them, up to four.
#[hegel::composite]
fn framed(tc: &TestCase, units: Vec<Vec<u8>>) -> (Framing, Vec<u8>) {
    let start_codes = tc.draw(gs::booleans());
    tc.draw(framed_by(units, start_codes))
}

/// Whatever NAL units a packet holds, it closes off the pictures before
/// it just when its first slice of the base layer is an H.264 IDR's, or
/// an HEVC IDR's or BLA's.
#[hegel::test]
fn a_packet_closes_off_those_before_just_when_its_first_slice_is_an_idrs_or_blas(tc: TestCase) {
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
        Codec::Hevc => (16..=20).contains(kind),
    });
    let units: Vec<_> = units
        .iter()
        .map(|(kind, layer, body)| match codec {
            Codec::H264 => avc(*kind, body),
            Codec::Hevc => unit(*kind, *layer, body),
        })
        .collect();
    let (framing, packet) = tc.draw(framed(units));
    assert_eq!(Keyframes { codec, framing }.closes(&packet), want);
}

/// Whatever H.264 NAL units a packet holds, its picture is referred to
/// unless its first slice's `nal_ref_idc` is 0; with no slice, it may be.
#[hegel::test]
fn an_h264_packet_is_referred_to_unless_its_first_slices_nal_ref_idc_is_0(tc: TestCase) {
    let units = tc.draw(gs::vecs(avc_unit()).max_size(8));
    let first = units
        .iter()
        .find(|unit| (1..=5).contains(&(unit[0] & 0x1f)));
    let want = first.is_none_or(|unit| unit[0] >> 5 != 0);
    let (framing, packet) = tc.draw(framed(units));
    let keyframes = Keyframes {
        codec: Codec::H264,
        framing,
    };
    assert_eq!(keyframes.referred_to(&packet), want);
}

/// Whatever HEVC NAL units a packet holds, its picture is referred to
/// unless its first slice of the base layer is a sub-layer non-reference
/// one, of an even kind under 16; with no such slice, it may be.
#[hegel::test]
fn an_hevc_packet_is_referred_to_unless_its_first_slice_is_a_sub_layer_non_reference_ones(
    tc: TestCase,
) {
    let units = tc.draw(gs::vecs(nal_unit(Codec::Hevc)).max_size(8));
    let first = (units.iter()).find(|(kind, layer, _)| *kind < 32 && *layer == 0);
    let want = first.is_none_or(|(kind, _, _)| *kind >= 16 || kind % 2 == 1);
    let units: Vec<_> = (units.iter())
        .map(|(kind, layer, body)| unit(*kind, *layer, body))
        .collect();
    let (framing, packet) = tc.draw(framed(units));
    let keyframes = Keyframes {
        codec: Codec::Hevc,
        framing,
    };
    assert_eq!(keyframes.referred_to(&packet), want);
}

/// Whatever it reads, NAL units or not, a picture that closes off those
/// before it starts afresh too.
#[hegel::test]
fn whatever_it_reads_a_picture_that_closes_off_those_before_starts_afresh(tc: TestCase) {
    let codec = if tc.draw(gs::booleans()) {
        Codec::H264
    } else {
        Codec::Hevc
    };
    let (framing, data) = if tc.draw(gs::booleans()) {
        let units = tc.draw(gs::vecs(nal_unit(codec)).max_size(8));
        let units = (units.iter())
            .map(|(kind, layer, body)| match codec {
                Codec::H264 => avc(*kind, body),
                Codec::Hevc => unit(*kind, *layer, body),
            })
            .collect();
        tc.draw(framed(units))
    } else {
        let data = tc.draw(gs::binary().max_size(200));
        let framing = match tc.draw(gs::integers::<usize>().max_value(4)) {
            0 => Framing::StartCodes,
            bytes => Framing::Sized(bytes),
        };
        (framing, data)
    };
    let keyframes = Keyframes { codec, framing };
    if keyframes.closes(&data) {
        tc.event("closes");
        assert!(keyframes.starts_afresh(&data));
    }
}

/// Whatever a stream's codec and extradata, its keyframes are told for
/// H.264 and HEVC alone, its NAL units framed as FFmpeg tells: by sizes
/// where an `avcC` starts with 1, or an `hvcC` doesn't start as a start
/// code, else by start codes.
#[hegel::test]
fn keyframes_are_told_of_h264_and_hevc_alone_framed_as_ffmpeg_tells(tc: TestCase) {
    let id = tc.draw(gs::sampled_from(vec![
        codec::Id::H264,
        codec::Id::HEVC,
        codec::Id::AV1,
        codec::Id::MJPEG,
        codec::Id::None,
    ]));
    let extradata = tc.draw(hegel::one_of!(
        gs::binary().max_size(30),
        gs::binary()
            .max_size(30)
            .map(|rest| [vec![1, 0x64, 0, 0x1f], rest].concat()),
        gs::binary()
            .max_size(30)
            .map(|rest| [vec![0, 0, 0, 1], rest].concat())
    ));
    let mut parameters = codec::Parameters::new();
    // SAFETY: a plain number of parameters of our own.
    unsafe { (*parameters.as_mut_ptr()).codec_id = id.into() };
    let parameters = ffmpeg_safe::with_extradata(&parameters, &extradata).unwrap();
    let sized_by = |bytes: u8| Framing::Sized(usize::from(bytes & 3) + 1);
    let want = match (id, extradata.as_slice()) {
        (codec::Id::H264, [1, _, _, _, bytes, ..]) => Some((Codec::H264, sized_by(*bytes))),
        (codec::Id::H264, _) => Some((Codec::H264, Framing::StartCodes)),
        (codec::Id::HEVC, [a, b, c, _, ..]) if *a != 0 || *b != 0 || *c > 1 => {
            let bytes = extradata.get(21).copied().unwrap_or(3);
            Some((Codec::Hevc, sized_by(bytes)))
        }
        (codec::Id::HEVC, _) => Some((Codec::Hevc, Framing::StartCodes)),
        _ => None,
    };
    let told = Keyframes::of(&parameters).map(|keyframes| (keyframes.codec, keyframes.framing));
    assert_eq!(told, want, "{id:?}, {extradata:?}");
}

/// Whatever it reads, NAL units or not, an HEVC picture that starts afresh
/// is referred to: an IRAP's is no sub-layer non-reference one.
#[hegel::test]
fn whatever_it_reads_an_hevc_picture_that_starts_afresh_is_referred_to(tc: TestCase) {
    let (framing, data) = if tc.draw(gs::booleans()) {
        // Led, at times, by an IRAP's slice of the base layer.
        let irap = gs::integers::<u8>().min_value(16).max_value(23);
        let lead = tc.draw(gs::optional(irap));
        let units = tc.draw(gs::vecs(nal_unit(Codec::Hevc)).max_size(8));
        let units = (lead
            .map(|kind| (kind, 0, escaped(&[1])))
            .iter()
            .chain(&units))
        .map(|(kind, layer, body)| unit(*kind, *layer, body))
        .collect();
        tc.draw(framed(units))
    } else {
        let data = tc.draw(gs::binary().max_size(200));
        let framing = match tc.draw(gs::integers::<usize>().max_value(4)) {
            0 => Framing::StartCodes,
            bytes => Framing::Sized(bytes),
        };
        (framing, data)
    };
    let keyframes = Keyframes {
        codec: Codec::Hevc,
        framing,
    };
    if keyframes.starts_afresh(&data) {
        tc.event("starts afresh");
        assert!(keyframes.referred_to(&data));
    }
}
