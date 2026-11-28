use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn gives_each_pictures_pairs_once_in_the_order_they_show(tc: TestCase) {
    // When each picture shows, in the order they're decoded: 0 to n, in
    // any order, some with pairs.
    let keys = tc.draw(gs::vecs(gs::integers::<u32>()).max_size(40));
    let mut decoded: Vec<usize> = (0..keys.len()).collect();
    decoded.sort_by_key(|&at| keys[at]);
    let paired: Vec<bool> = decoded.iter().map(|_| tc.draw(gs::booleans())).collect();
    let mut ordered = Ordered::default();
    let mut given = Vec::new();
    for (at, &shows) in decoded.iter().enumerate() {
        // Decoded no later than it, nor any decoded after it, shows.
        let dts = decoded[at..].iter().min().map(|&dts| dts as i64);
        let pairs = [0xFC, shows as u8, 0];
        let pairs = if paired[at] { &pairs[..] } else { &[] };
        ordered.push((Some(shows as i64), dts), pairs, |pts, pairs| {
            given.push((pts, pairs.to_vec()));
        });
    }
    ordered.finish(|pts, pairs| given.push((pts, pairs.to_vec())));
    let mut wanted: Vec<(i64, Vec<u8>)> = decoded
        .iter()
        .zip(&paired)
        .filter(|(_, paired)| **paired)
        .map(|(&shows, _)| (shows as i64, vec![0xFC, shows as u8, 0]))
        .collect();
    wanted.sort();
    assert_eq!(given, wanted);
}
