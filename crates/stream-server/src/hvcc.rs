//! Parameter sets for the header of HEVC video in fragmented MP4.
//!
//! Parameter sets are the settings that a decoder needs before the first
//! picture. An MP4 file with the tag `hev1` can have them only in its
//! pictures. The tags `hvc1` and `dvh1`, which Apple players need, require
//! them in the header (the hvcC record). For a copy into fragmented MP4, this
//! module adds those of the first keyframe to the header.

use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;

use crate::mux::Format;
use crate::plan::{Plan, VideoPlan};

/// Packets read for the first keyframe's parameter sets, at the most.
const READ_FOR_PARAMETER_SETS: usize = 1000;

/// The NAL unit types of HEVC's parameter sets: VPS, SPS and PPS.
const PARAMETER_SETS: [u8; 3] = [32, 33, 34];

/// An array of a record: its first byte (completeness and the type), and
/// its NAL units.
type Array<'a> = (u8, Vec<&'a [u8]>);

/// `record`'s NAL units' length size and its arrays; none where it isn't
/// one, or its arrays run past it.
fn read(record: &[u8]) -> Option<(usize, Vec<Array<'_>>)> {
    if record.len() < 23 || record[0] != 1 {
        return None;
    }
    let length_size = usize::from(record[21] & 3) + 1;
    let mut rest = &record[23..];
    let mut arrays = Vec::with_capacity(usize::from(record[22]));
    for _ in 0..record[22] {
        let (&[first, high, low], after) = rest.split_first_chunk::<3>()?;
        rest = after;
        let count = usize::from(u16::from_be_bytes([high, low]));
        let mut units = Vec::with_capacity(count.min(rest.len() / 2));
        for _ in 0..count {
            let (&length, after) = rest.split_first_chunk::<2>()?;
            let length = usize::from(u16::from_be_bytes(length));
            units.push(after.get(..length)?);
            rest = &after[length..];
        }
        arrays.push((first, units));
    }
    Some((length_size, arrays))
}

/// Whether `arrays` hold a NAL unit of type `kind`.
fn holds(arrays: &[Array<'_>], kind: u8) -> bool {
    arrays
        .iter()
        .any(|(first, units)| first & 0x3f == kind && !units.is_empty())
}

/// Whether `record` lacks a VPS, an SPS or a PPS: its stream carries them
/// in its samples alone. Not for what isn't a record.
pub(crate) fn lacks_parameter_sets(record: &[u8]) -> bool {
    read(record).is_some_and(|(_, arrays)| PARAMETER_SETS.iter().any(|&kind| !holds(&arrays, kind)))
}

/// The most parameter sets of a kind a stream has: their ids go to 15 for
/// VPS and SPS, and to 63 for PPS. More, in a sample, are from a broken or
/// hostile file, and each looked for among the rest would take for ever.
const MAX_PER_KIND: usize = 64;

/// `record` with the parameter sets it lacks from `sample`, a keyframe whose
/// NAL units each follow a length as the record says: those of the base
/// layer, each once, `MAX_PER_KIND` of each at most. None where it lacks
/// none, isn't a record, or the sample doesn't carry all it lacks.
pub(crate) fn completed(record: &[u8], sample: &[u8]) -> Option<Vec<u8>> {
    let (length_size, arrays) = read(record)?;
    let lacking: Vec<u8> = PARAMETER_SETS
        .into_iter()
        .filter(|&kind| !holds(&arrays, kind))
        .collect();
    if lacking.is_empty() {
        return None;
    }
    let mut found: Vec<Array<'_>> = lacking
        .iter()
        .map(|&kind| (0x80 | kind, Vec::new()))
        .collect();
    let mut rest = sample;
    while let Some((length, after)) = rest.split_at_checked(length_size) {
        let length = length
            .iter()
            .fold(0_usize, |sum, &byte| (sum << 8) | usize::from(byte));
        let Some(unit) = after.get(..length) else {
            break;
        };
        rest = &after[length..];
        // The type, and the layer, the base layer's being 0.
        let [header, layer, ..] = *unit else {
            continue;
        };
        let (kind, layer) = ((header >> 1) & 0x3f, ((header & 1) << 5) | (layer >> 3));
        if let Some((_, units)) = found.iter_mut().find(|(first, _)| first & 0x3f == kind)
            && layer == 0
            && units.len() < MAX_PER_KIND
            && !has(units, unit)
        {
            units.push(unit);
        }
    }
    if found.iter().any(|(_, units)| units.is_empty()) {
        return None;
    }
    // The parameter sets first, in order, then what else it has.
    let kept = arrays.into_iter().filter(|(_, units)| !units.is_empty());
    let mut all: Vec<Array<'_>> = found.into_iter().chain(kept).collect();
    all.sort_by_key(|(first, _)| {
        PARAMETER_SETS
            .iter()
            .position(|&kind| kind == first & 0x3f)
            .unwrap_or(PARAMETER_SETS.len())
    });
    let mut out = record[..22].to_vec();
    out.push(u8::try_from(all.len()).ok()?);
    for (first, units) in all {
        out.push(first);
        out.extend(u16::try_from(units.len()).ok()?.to_be_bytes());
        for unit in units {
            out.extend(u16::try_from(unit.len()).ok()?.to_be_bytes());
            out.extend(unit);
        }
    }
    Some(out)
}

/// Whether `units` has `unit`, compared with each.
fn has(units: &[&[u8]], unit: &[u8]) -> bool {
    #[cfg(test)]
    COMPARED.with(|compared| compared.set(compared.get() + units.len()));
    units.contains(&unit)
}

#[cfg(test)]
thread_local! {
    /// How many units the units found have been compared with.
    pub(crate) static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The copied HEVC video's record with the parameter sets its first
/// keyframe carries, where its own lacks them and it goes in fragmented
/// MP4, whose `hvc1` and `dvh1` say the record has them. Read from the
/// start, up to that keyframe.
pub(crate) fn of_copied(input: &mut Input, plan: &Plan) -> Option<Vec<u8>> {
    let Some(VideoPlan::Copy { stream, .. }) = plan.video else {
        return None;
    };
    let parameters = input.stream(stream)?.parameters();
    let record = ffmpeg_safe::extradata(&parameters).to_vec();
    if plan.format() != Format::Fmp4
        || parameters.id() != ffmpeg::codec::Id::HEVC
        || !lacks_parameter_sets(&record)
    {
        return None;
    }
    drop(parameters);
    let _ = input.seek(0, ..);
    let mut packet = ffmpeg::Packet::empty();
    for _ in 0..READ_FOR_PARAMETER_SETS {
        packet.read(input).ok()?;
        if packet.stream() == stream && packet.is_key() {
            return completed(&record, packet.data()?);
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/hvcc_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/hvcc_samples.rs"]
mod samples;
#[cfg(test)]
#[path = "tests/hvcc.rs"]
mod tests;
