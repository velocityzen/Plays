use hegel::TestCase;
use hegel::generators as gs;

use super::tests::encoded_from;
use super::*;

/// Samples a second, and in a frame of AAC.
const RATE: f64 = 48_000.0;
const FRAME: i64 = 1024;

/// Sound re-encoded a tenth of a second at a time, each going on after a
/// gap of any length, none or hours: it's encoded in order, each gap up to
/// the most silence filled and past it left, so there's never more of it
/// than the sound and that silence, a frame each time it goes on; and past
/// it, it goes on where the sound does.
#[hegel::test(test_cases = 30)]
fn sound_going_on_after_any_gap_is_encoded_in_proportion_to_it(tc: TestCase) {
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
    let times = encoded_from(&from);
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{times:?}");
    let filled: f64 = gaps.iter().map(|gap| gap.min(MOST_SILENCE)).sum();
    let sound = 0.1 * from.len() as f64 + filled;
    let most = (sound * RATE / FRAME as f64).ceil() as usize + 2 * from.len() + 2;
    assert!(
        times.len() <= most,
        "{} packets, {most} at most, of gaps {gaps:?}",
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
