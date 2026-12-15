use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{record, sample, unit};
use super::*;

/// NAL unit types: the parameter sets, SEI and slices.
const KINDS: [u8; 6] = [32, 33, 34, 39, 19, 1];

#[hegel::test]
fn any_bytes_are_read_without_panicking(tc: TestCase) {
    let mut record = tc.draw(gs::binary().max_size(64));
    // Half the time it starts as a record does, so its arrays are read.
    if tc.draw(gs::booleans())
        && let Some(first) = record.first_mut()
    {
        *first = 1;
    }
    let sample = tc.draw(gs::binary().max_size(64));
    if let Some(out) = completed(&record, &sample) {
        assert!(lacks_parameter_sets(&record));
        assert!(!lacks_parameter_sets(&out), "{out:?}");
        assert_eq!(out[..22], record[..22]);
    }
}

/// A record completed holds the parameter sets it had, else the distinct
/// base layer ones the keyframe has, in order, then its other arrays as
/// they were; and is none where it had them all or the keyframe lacks one.
#[hegel::test]
fn a_completed_record_has_each_parameter_set_from_the_record_or_the_keyframe(tc: TestCase) {
    let length_size = tc.draw(gs::sampled_from(vec![1_u8, 2, 4]));
    let body = || gs::binary().max_size(6);
    let kind = || gs::sampled_from(KINDS.to_vec());
    let mut arrays = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        let kind = tc.draw(kind());
        let count = tc.draw(gs::integers::<usize>().max_value(2));
        let units = (0..count)
            .map(|_| unit(kind, 0, &tc.draw(body())))
            .collect();
        arrays.push((0x80 | kind, units));
    }
    let units: Vec<Vec<u8>> = (0..tc.draw(gs::integers::<usize>().max_value(8)))
        .map(|_| {
            // Six bits: the base layer often, the top bit alone, any.
            let layer = tc.draw(hegel::one_of!(
                gs::just(0_u8),
                gs::just(32),
                gs::integers::<u8>().max_value(63),
            ));
            unit(tc.draw(kind()), layer, &tc.draw(body()))
        })
        .collect();
    let given = record(length_size, &arrays);
    let out = completed(&given, &sample(usize::from(length_size), &units));

    let had = |kind: u8| -> Vec<Vec<u8>> {
        arrays
            .iter()
            .filter(|(first, _)| first & 0x3f == kind)
            .flat_map(|(_, units)| units.clone())
            .collect()
    };
    let in_keyframe = |kind: u8| -> Vec<Vec<u8>> {
        let mut found: Vec<Vec<u8>> = Vec::new();
        for unit in &units {
            let layer = ((unit[0] & 1) << 5) | (unit[1] >> 3);
            if (unit[0] >> 1) & 0x3f == kind && layer == 0 && !found.contains(unit) {
                found.push(unit.clone());
            }
        }
        found
    };
    let lacking: Vec<u8> = PARAMETER_SETS
        .into_iter()
        .filter(|&kind| had(kind).is_empty())
        .collect();
    if lacking.is_empty() || lacking.iter().any(|&kind| in_keyframe(kind).is_empty()) {
        assert_eq!(out, None);
        return;
    }
    let out = out.expect("completed");
    let (size, read_back) = read(&out).expect("a record");
    assert_eq!(size, usize::from(length_size));
    let mut expected: Vec<Vec<Vec<u8>>> = Vec::new();
    for kind in PARAMETER_SETS {
        if lacking.contains(&kind) {
            expected.push(in_keyframe(kind));
        }
        for (first, units) in &arrays {
            if first & 0x3f == kind && !units.is_empty() {
                expected.push(units.clone());
            }
        }
    }
    for (first, units) in &arrays {
        if !PARAMETER_SETS.contains(&(first & 0x3f)) && !units.is_empty() {
            expected.push(units.clone());
        }
    }
    let got: Vec<Vec<Vec<u8>>> = read_back
        .iter()
        .map(|(_, units)| units.iter().map(|unit| unit.to_vec()).collect())
        .collect();
    assert_eq!(got, expected);
}
