use hegel::TestCase;
use hegel::generators as gs;

use super::tests::encoded_from;
use super::*;

/// Samples a second, and in a frame of AAC.
const RATE: f64 = 48_000.0;
const FRAME: i64 = 1024;

/// Sound at any common rate re-encoded a tenth of a second at a time, each
/// going on after a gap of any length, none or hours: it's encoded in
/// order, each gap up to the most silence filled and past it left, so
/// there's as much of it as the sound and that silence, a frame more each
/// time it goes on; and past it, it goes on where the sound does.
#[hegel::test(test_cases = 30)]
fn sound_going_on_after_any_gap_is_encoded_in_proportion_to_it(tc: TestCase) {
    let rate = tc.draw(gs::sampled_from(vec![22_050, 44_100, 48_000]));
    // Often about as long as the most silence filled, else up to two hours.
    let gaps: Vec<f64> = (0..tc.draw(gs::integers::<usize>().max_value(5)))
        .map(|_| {
            let most = if tc.draw(gs::booleans()) {
                MOST_SILENCE * 1.5
            } else {
                7200.0
            };
            tc.draw(gs::floats::<f64>().min_value(0.0).max_value(most))
        })
        .collect();
    let mut from = vec![0.0];
    for gap in &gaps {
        from.push(from.last().unwrap() + 0.1 + gap);
    }
    let times = encoded_from(&from, rate);
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{times:?}");
    // Where the sound reaches is known to within the resampler's delay, a
    // few samples: a gap that close to the most silence may be filled or
    // left. A gap shorter than the most drift may be made up by stretching
    // the sound after it, which may not be done by its end.
    let (least, most) = gaps.iter().fold((0.0, 0.0), |(least, most), &gap| {
        if gap < MOST_SILENCE - MAX_DRIFT {
            (least + gap - MAX_DRIFT, most + gap)
        } else if gap <= MOST_SILENCE + MAX_DRIFT {
            (least, most + gap)
        } else {
            (least, most)
        }
    });
    let sound = 0.1 * from.len() as f64;
    let packets = |seconds: f64| seconds * RATE / FRAME as f64;
    let (least, most) = (
        packets(sound + least).floor() as usize,
        packets(sound + most).ceil() as usize + 2 * from.len() + 2,
    );
    assert!(
        (least..=most).contains(&times.len()),
        "{} packets, {least} to {most}, at {rate} Hz, of gaps {gaps:?}",
        times.len()
    );
    for (gap, &start) in gaps.iter().zip(&from[1..]) {
        if *gap > MOST_SILENCE + 0.1 {
            let at = (start * RATE) as i64;
            assert!(
                times.iter().any(|&time| (time - at).abs() <= FRAME),
                "none near {at} after a gap of {gap}: {times:?}"
            );
        }
    }
}
