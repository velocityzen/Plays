use super::*;

/// A NAL unit of type `kind` in `layer`, its header then `body`.
pub(super) fn unit(kind: u8, layer: u8, body: &[u8]) -> Vec<u8> {
    let mut unit = vec![(kind << 1) | (layer >> 5), ((layer & 0x1f) << 3) | 1];
    unit.extend(body);
    unit
}

/// A record whose units follow lengths of `length_size` bytes, of
/// `arrays`: each's first byte and units.
pub(super) fn record(length_size: u8, arrays: &[(u8, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut record = vec![1, 0x02, 0x20, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x99];
    record.extend([0xf0, 0, 0xfc, 0xfd, 0xfa, 0xfa, 0, 0]);
    record.push(0x0c | (length_size - 1));
    record.push(arrays.len() as u8);
    for (first, units) in arrays {
        record.push(*first);
        record.extend((units.len() as u16).to_be_bytes());
        for unit in units {
            record.extend((unit.len() as u16).to_be_bytes());
            record.extend(unit);
        }
    }
    record
}

/// A sample of `units`, each after a length of `length_size` bytes.
pub(super) fn sample(length_size: usize, units: &[Vec<u8>]) -> Vec<u8> {
    let mut sample = Vec::new();
    for unit in units {
        sample.extend(&(unit.len() as u32).to_be_bytes()[4 - length_size..]);
        sample.extend(unit);
    }
    sample
}

#[test]
fn a_record_lacks_parameter_sets_without_each_of_them() {
    let (vps, sps, pps) = (unit(32, 0, &[1]), unit(33, 0, &[2]), unit(34, 0, &[3]));
    let all = record(
        4,
        &[
            (0xa0, vec![vps.clone()]),
            (0xa1, vec![sps.clone()]),
            (0xa2, vec![pps]),
        ],
    );
    assert!(!lacks_parameter_sets(&all));
    assert!(lacks_parameter_sets(&record(4, &[])));
    // An array of one with nothing in it.
    let empty = record(4, &[(0xa0, vec![vps]), (0xa1, vec![sps]), (0xa2, vec![])]);
    assert!(lacks_parameter_sets(&empty));
    // Not a record: Annex B, too short, or its arrays running past it.
    assert!(!lacks_parameter_sets(&[0, 0, 0, 1, 0x40, 1]));
    let mut annex_b = vec![0, 0, 0, 1];
    annex_b.extend(unit(32, 0, &[0; 30]));
    assert!(!lacks_parameter_sets(&annex_b));
    assert!(!lacks_parameter_sets(&all[..22]));
    assert!(!lacks_parameter_sets(&all[..all.len() - 1]));
}

#[test]
fn completes_a_record_with_its_keyframes_parameter_sets() {
    // An SPS longer than a byte's length.
    let (vps, sps, pps) = (unit(32, 0, &[1]), unit(33, 0, &[2; 300]), unit(34, 0, &[3]));
    let keyframe = sample(
        4,
        &[
            vps.clone(),
            sps.clone(),
            // Each once, of the base layer alone.
            sps.clone(),
            unit(33, 1, &[9]),
            pps.clone(),
            unit(39, 0, &[4]),
            unit(19, 0, &[5, 5, 5]),
        ],
    );
    let lacking = record(4, &[]);
    assert_eq!(
        completed(&lacking, &keyframe),
        Some(record(
            4,
            &[
                (0xa0, vec![vps.clone()]),
                (0xa1, vec![sps.clone()]),
                (0xa2, vec![pps.clone()])
            ]
        ))
    );
    // What it has is kept, the parameter sets first.
    let sei = unit(39, 0, &[7]);
    let some = record(2, &[(0x27, vec![sei.clone()]), (0x21, vec![sps.clone()])]);
    let keyframe = sample(2, &[vps.clone(), unit(33, 0, &[8]), pps.clone()]);
    assert_eq!(
        completed(&some, &keyframe),
        Some(record(
            2,
            &[
                (0xa0, vec![vps.clone()]),
                (0x21, vec![sps.clone()]),
                (0xa2, vec![pps.clone()]),
                (0x27, vec![sei])
            ]
        ))
    );
}

#[test]
fn a_keyframe_of_ever_so_many_parameter_sets_gives_the_most_a_stream_has() {
    // Two hundred thousand picture parameter sets, each its own.
    let (vps, sps) = (unit(32, 0, &[1]), unit(33, 0, &[2]));
    let mut units = vec![vps, sps];
    units.extend((0..200_000_u32).map(|n| unit(34, 0, &n.to_be_bytes())));
    COMPARED.set(0);
    let completed = completed(&record(4, &[]), &sample(4, &units)).unwrap();
    // Each of the first 64 with those before it, and the rest with none,
    // not each with all those before it.
    assert_eq!(COMPARED.get(), (0..MOST_OF_A_KIND).sum::<usize>());
    let (_, arrays) = read(&completed).unwrap();
    let counts: Vec<usize> = arrays.iter().map(|(_, units)| units.len()).collect();
    assert_eq!(counts, [1, 1, MOST_OF_A_KIND]);
    assert_eq!(
        arrays[2].1[..2],
        [&units[2][..], &units[3][..]],
        "the first"
    );
}

#[test]
fn leaves_a_record_with_them_or_a_keyframe_without_them() {
    let (vps, sps, pps) = (unit(32, 0, &[1]), unit(33, 0, &[2]), unit(34, 0, &[3]));
    let keyframe = sample(4, &[vps.clone(), sps.clone(), pps.clone()]);
    let all = record(
        4,
        &[
            (0xa0, vec![vps.clone()]),
            (0xa1, vec![sps.clone()]),
            (0xa2, vec![pps]),
        ],
    );
    assert_eq!(completed(&all, &keyframe), None);
    let without_pps = sample(4, &[vps, sps]);
    assert_eq!(completed(&record(4, &[]), &without_pps), None);
    // A length past the sample ends it.
    let mut cut = keyframe.clone();
    cut.truncate(keyframe.len() - 1);
    assert_eq!(completed(&record(4, &[]), &cut), None);
    assert_eq!(completed(&[0, 0, 0, 1, 0x40, 1], &keyframe), None);
}
