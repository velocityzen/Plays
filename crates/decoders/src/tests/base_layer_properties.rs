use hegel::TestCase;
use hegel::generators::{self as gs, Generator, PrintableGenerator};

use super::tests::{escaped, record, sized, start_coded, start_coded_by, unit};
use super::*;

/// Any body of a NAL unit, `most` bytes long at most: a short one, or a
/// long one, longer than a size of one byte holds where `most` lets it be.
pub(crate) fn body(most: usize) -> impl PrintableGenerator<Vec<u8>> {
    hegel::one_of!(
        gs::binary().max_size(most.min(40)),
        gs::binary().min_size(most.min(254)).max_size(most)
    )
}

/// `units` after start codes, each of three bytes or four, where
/// `start_codes`. Else each after its size, in as many bytes as hold the
/// longest's, up to four.
#[hegel::composite]
pub(crate) fn framed_by(
    tc: &TestCase,
    units: Vec<Vec<u8>>,
    start_codes: bool,
) -> (Framing, Vec<u8>) {
    if start_codes {
        let three = tc.draw(
            gs::vecs(gs::booleans())
                .min_size(units.len())
                .max_size(units.len()),
        );
        (Framing::StartCodes, start_coded_by(&units, &three))
    } else {
        let longest = units.iter().map(Vec::len).max().unwrap_or(0);
        let fewest = (1..=4).find(|&bytes| longest < 1 << (8 * bytes)).unwrap();
        let bytes = tc.draw(gs::integers::<usize>().min_value(fewest).max_value(4));
        (Framing::Sized(bytes), sized(&units, bytes))
    }
}

/// NAL units of any kind and layer, with any bodies, escaped where
/// they're to follow start codes, as a unit's is.
#[hegel::composite]
fn nal_units(tc: &TestCase, start_codes: bool) -> Vec<Vec<u8>> {
    let one = hegel::tuples!(
        gs::integers::<u8>().max_value(63),
        gs::integers::<u8>().max_value(63),
        body(600)
    )
    .map(move |(kind, layer, body)| {
        let body = if start_codes { escaped(&body) } else { body };
        unit(kind, layer, &body)
    });
    tc.draw(gs::vecs(one).max_size(8))
}

#[hegel::test]
fn a_packets_base_layer_is_its_units_of_layer_0_in_their_order(tc: TestCase) {
    let start_codes = tc.draw(gs::booleans());
    let units = tc.draw(nal_units(start_codes));
    let (framing, data) = tc.draw(framed_by(units.clone(), start_codes));
    // Written again after four-byte start codes, or sizes as they were.
    let frame = |units: &[Vec<u8>]| match framing {
        Framing::Sized(bytes) => sized(units, bytes),
        Framing::StartCodes => start_coded(units),
    };
    let kept: Vec<_> = units.iter().filter(|u| layer(u) == 0).cloned().collect();
    let want = (kept.len() < units.len()).then(|| frame(&kept));
    if units.iter().any(|unit| unit.len() > 255) {
        tc.event("a size of more than a byte");
    }
    assert_eq!(base_units(&data, framing), want);
}

#[hegel::test]
fn whatever_it_reads_it_leaves_the_base_layer_alone(tc: TestCase) {
    let data = tc.draw(gs::binary().max_size(300));
    let bytes = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    for framing in [Framing::Sized(bytes), Framing::StartCodes] {
        if let Some(base) = base_units(&data, framing) {
            let units = units(&base, framing).unwrap();
            assert!(units.iter().all(|unit| layer(unit) == 0), "{units:?}");
            assert_eq!(base_units(&base, framing), None, "nothing more to take");
        }
    }
    if let Some(base) = base_record(&data) {
        assert_eq!(Framing::of(&base), Framing::of(&data));
        assert_eq!(base_record(&base), None, "nothing more to take");
    }
}

/// Arrays of NAL units for an `hvcC`: each a kind, and units of any layer
/// with any bodies.
#[hegel::composite]
fn arrays(tc: &TestCase) -> Vec<(u8, Vec<Vec<u8>>)> {
    let one = hegel::tuples!(
        gs::integers::<u8>().max_value(63),
        gs::vecs(hegel::tuples!(
            gs::integers::<u8>().max_value(63),
            gs::binary().max_size(12)
        ))
        .max_size(4)
    )
    .map(|(kind, units)| {
        let units = (units.into_iter())
            .map(|(layer, body)| unit(kind, layer, &body))
            .collect();
        (kind, units)
    });
    tc.draw(gs::vecs(one).max_size(6))
}

/// Whatever arrays an `hvcC` has, and whatever follows them, its base
/// layer's is the same `hvcC` with the units of other layers left out, and
/// the arrays that leaves empty: none where it has none of those.
#[hegel::test]
fn an_hvccs_base_layer_is_it_without_the_other_layers_units(tc: TestCase) {
    let arrays = tc.draw(arrays());
    let after = tc.draw(gs::binary().max_size(8));
    let with = |arrays: &[(u8, Vec<Vec<u8>>)]| [record(arrays), after.clone()].concat();
    let kept: Vec<_> = (arrays.iter())
        .map(|(kind, units)| {
            let units = units.iter().filter(|u| layer(u) == 0).cloned().collect();
            (*kind, units)
        })
        .filter(|(_, units): &(u8, Vec<Vec<u8>>)| !units.is_empty())
        .collect();
    let others = (arrays.iter()).any(|(_, units)| units.iter().any(|u| layer(u) != 0));
    let want = others.then(|| with(&kept));
    assert_eq!(base_record(&with(&arrays)), want);
}

/// An `hvcC` with units of another layer, cut short anywhere before the
/// end of its arrays, isn't whole, and has no base layer's.
#[hegel::test]
fn an_hvcc_cut_short_has_no_base_layers(tc: TestCase) {
    let mut arrays = tc.draw(arrays());
    let at = tc.draw(gs::integers::<usize>().max_value(arrays.len()));
    arrays.insert(at, (32, vec![unit(32, 1, &[7])]));
    let whole = record(&arrays);
    assert!(base_record(&whole).is_some(), "whole");
    let cut = tc.draw(gs::integers::<usize>().max_value(whole.len() - 1));
    assert_eq!(base_record(&whole[..cut]), None);
}

/// NAL units sized in one to four bytes are read back as they were; the
/// data cut short reads as the units before the cut where it falls
/// between two, and not at all where it falls within one.
#[hegel::test]
fn sized_units_are_read_back_as_they_were_and_cut_within_one_not_at_all(tc: TestCase) {
    let bytes = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    // As long as `bytes` hold, and at times longer than one does.
    let most = if bytes == 1 { 255 } else { 600 };
    let given = tc.draw(gs::vecs(body(most)).max_size(8));
    if given.iter().any(|unit| unit.len() > 255) {
        tc.event("a size of more than a byte");
    }
    let data = sized(&given, bytes);
    let framing = Framing::Sized(bytes);
    assert_eq!(
        units(&data, framing),
        Some(given.iter().map(Vec::as_slice).collect())
    );
    let cut = tc.draw(gs::integers::<usize>().max_value(data.len()));
    let mut at = 0;
    let mut before = Vec::new();
    for unit in &given {
        if at == cut {
            break;
        }
        at += bytes + unit.len();
        before.push(unit.as_slice());
    }
    let want = (at == cut).then_some(before);
    assert_eq!(units(&data[..cut], framing), want);
}

/// NAL units after start codes of three bytes or four, any bodies escaped
/// as a unit's are, are read back as they were.
#[hegel::test]
fn units_after_start_codes_are_read_back_as_they_were(tc: TestCase) {
    let unit = hegel::one_of!(
        gs::binary().min_size(1).max_size(40),
        gs::binary().min_size(254).max_size(600)
    )
    .map(|body| escaped(&body));
    let given = tc.draw(gs::vecs(unit).max_size(8));
    let (_, data) = tc.draw(framed_by(given.clone(), true));
    let read = units(&data, Framing::StartCodes);
    assert_eq!(read, Some(given.iter().map(Vec::as_slice).collect()));
}

/// A packet kept to its base layer has its NAL units of layer 0 alone,
/// and its times, flags, stream and place in the file as they were.
#[hegel::test]
fn a_packet_kept_to_its_base_layer_keeps_its_times_flags_and_stream(tc: TestCase) {
    let start_codes = tc.draw(gs::booleans());
    let units = tc.draw(nal_units(start_codes));
    let (framing, data) = tc.draw(framed_by(units, start_codes));
    let mut packet = Packet::copy(&data);
    packet.set_pts(tc.draw(gs::optional(gs::integers::<i64>())));
    packet.set_dts(tc.draw(gs::optional(gs::integers::<i64>())));
    packet.set_duration(tc.draw(gs::integers::<i64>()));
    packet.set_stream(tc.draw(gs::integers::<i32>().min_value(0)) as usize);
    packet.set_position(tc.draw(gs::integers::<isize>()));
    let (flags, num, den) = tc.draw(hegel::tuples!(
        gs::integers::<i32>(),
        gs::integers::<i32>(),
        gs::integers::<i32>()
    ));
    // SAFETY: plain numbers of a packet of our own.
    unsafe {
        let raw = packet.as_mut_ptr();
        (*raw).flags = flags;
        (*raw).time_base = ffmpeg::ffi::AVRational { num, den };
    }
    let kept = BaseLayer { framing }.packet(&packet);
    let Some(base) = base_units(&data, framing) else {
        assert!(kept.is_none(), "nothing to leave out");
        return;
    };
    let kept = kept.expect("kept to its base layer");
    assert_eq!(kept.data().unwrap_or_default(), base.as_slice());
    let said = |packet: &Packet| {
        // SAFETY: reading fields of a valid packet.
        let (flags, time_base) = unsafe {
            let raw = packet.as_ptr();
            ((*raw).flags, ((*raw).time_base.num, (*raw).time_base.den))
        };
        (
            packet.pts(),
            packet.dts(),
            packet.duration(),
            packet.stream(),
            packet.position(),
            flags,
            time_base,
        )
    };
    assert_eq!(said(&kept), said(&packet));
}

/// Parameters of a stream of `id` with `extradata`.
fn with(id: codec::Id, extradata: &[u8]) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: a plain number of parameters of our own.
    unsafe { (*parameters.as_mut_ptr()).codec_id = id.into() };
    ffmpeg_safe::with_extradata(&parameters, extradata).unwrap()
}

/// Whatever extradata a stream has, an `hvcC` of any arrays or any bytes:
/// it's kept to its base layer just where it's HEVC with units of another
/// layer, its parameters then with the base layer's extradata, framed as
/// its own, with nothing more to take.
#[hegel::test]
fn whatever_its_extradata_a_stream_is_kept_to_its_base_layer_just_where_it_has_another(
    tc: TestCase,
) {
    let id = tc.draw(gs::sampled_from(vec![codec::Id::HEVC, codec::Id::H264]));
    let extradata = if tc.draw(gs::booleans()) {
        record(&tc.draw(arrays()))
    } else {
        tc.draw(gs::binary().max_size(120))
    };
    let parameters = with(id, &extradata);
    let framing = Framing::of(&extradata);
    let want = match framing {
        Framing::Sized(_) => base_record(&extradata),
        Framing::StartCodes => base_units(&extradata, framing),
    }
    .filter(|_| id == codec::Id::HEVC);
    let Some((base, kept)) = BaseLayer::of(&parameters) else {
        assert_eq!(want, None);
        return;
    };
    tc.event("kept to its base layer");
    assert_eq!(Some(ffmpeg_safe::extradata(&kept)), want.as_deref());
    assert_eq!(base.framing, framing);
    assert_eq!(kept.id(), codec::Id::HEVC);
    assert!(BaseLayer::of(&kept).is_none(), "nothing more to take");
}
