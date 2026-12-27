use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Pictures shown 0 to n, each with any bytes of pairs, read in the order
/// they're decoded in: any, where packets say when they're decoded; where
/// they don't, any among as many as are held and one more at a time.
#[hegel::test]
fn gives_each_pictures_pairs_once_in_the_order_they_show(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().max_value(40));
    let with_dts = tc.draw(gs::booleans());
    let mut decoded: Vec<usize> = (0..count).collect();
    let mut start = 0;
    while start < count {
        let run = if with_dts {
            count
        } else {
            tc.draw(gs::integers::<usize>().min_value(1).max_value(HELD + 1))
                .min(count - start)
        };
        let keys = tc.draw(gs::vecs(gs::integers::<u32>()).min_size(run).max_size(run));
        decoded[start..start + run].sort_by_key(|&at| keys[at - start]);
        start += run;
    }
    let pairs: Vec<Vec<u8>> = decoded
        .iter()
        .map(|_| {
            // Often more than are kept.
            tc.draw(hegel::one_of!(
                gs::binary().max_size(120),
                gs::binary().min_size(MAX_PAIRS * 3 - 6).max_size(120),
            ))
        })
        .collect();
    let mut ordered = Ordered::default();
    let mut given = Vec::new();
    for (at, &shows) in decoded.iter().enumerate() {
        // Decoded no later than it, nor any decoded after it, shows.
        let dts = decoded[at..]
            .iter()
            .min()
            .map(|&dts| dts as i64)
            .filter(|_| with_dts);
        ordered.push((Some(shows as i64), dts), &pairs[at], |pts, pairs| {
            given.push((pts, pairs.to_vec()));
        });
    }
    ordered.finish(|pts, pairs| given.push((pts, pairs.to_vec())));
    // Each picture's whole pairs, as many as are kept.
    let mut wanted: Vec<(i64, Vec<u8>)> = decoded
        .iter()
        .zip(&pairs)
        .filter(|(_, pairs)| !pairs.is_empty())
        .map(|(&shows, pairs)| {
            let kept = pairs.len().min(MAX_PAIRS * 3) / 3 * 3;
            (shows as i64, pairs[..kept].to_vec())
        })
        .collect();
    wanted.sort();
    assert_eq!(given, wanted);
}
