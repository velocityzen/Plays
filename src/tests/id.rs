use std::collections::HashSet;

use super::*;

#[test]
fn ids_are_never_given_twice_and_end_differently() {
    let ids: Vec<Id> = (0..10_000).map(|_| Id::next()).collect();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
    // Spread over every u32: nearly all start with a digit other than 0.
    let spread_out = ids.iter().filter(|id| id.0 >> 28 != 0).count();
    assert!(spread_out > ids.len() / 2, "{spread_out} of {}", ids.len());
    // Counted one after another, yet a few last digits tell them apart.
    let ends: HashSet<String> = (1..=16)
        .map(|n| Id(spread(n)).to_string()[5..].to_owned())
        .collect();
    assert_eq!(ends.len(), 16);
    assert_eq!(Id(0x3fa9_c2d1).to_string(), "3fa9c2d1");
    assert_eq!(Id(7).to_string(), "00000007");
}
