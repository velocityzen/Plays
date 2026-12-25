use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A few bytes, small ones often, as lengths and types are.
#[hegel::composite]
fn bytes(tc: &TestCase, most: usize) -> Vec<u8> {
    let count = tc.draw(gs::integers::<usize>().max_value(most));
    (0..count)
        .map(|_| {
            tc.draw(hegel::one_of!(
                gs::integers::<u8>().max_value(9),
                gs::integers::<u8>()
            ))
        })
        .collect()
}

/// Whatever a record and a keyframe hold, reading them doesn't panic, and a
/// keyframe given parameter sets has every byte it had, in their order, and
/// isn't given them again.
#[hegel::test(test_cases = 500)]
fn whatever_a_keyframe_holds_it_keeps(tc: TestCase) {
    let mut record = vec![1, 100, 0, 40, tc.draw(gs::integers::<u8>().max_value(3)), 1];
    record.extend(tc.draw(bytes(24)));
    let read = ParameterSets::read(&record);
    let length_size = usize::from(record[4]) + 1;
    let sets = read.unwrap_or_else(|| {
        let set = |kind: u8| [&vec![0; length_size - 1][..], &[1, kind]].concat();
        ParameterSets {
            length_size,
            units: [set(SPS), set(PPS)].concat(),
        }
    });
    let data = tc.draw(bytes(40));
    let packet = Packet::copy(&data);
    let Some(given) = sets.given(&packet) else {
        return;
    };
    let given = given.data().unwrap();
    let at = sets.place(&data).unwrap();
    assert_eq!(given[..at], data[..at]);
    assert_eq!(given[at..at + sets.units.len()], sets.units);
    assert_eq!(given[at + sets.units.len()..], data[at..]);
}
