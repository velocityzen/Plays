use super::*;
use crate::media::tempo::MAX_SPEED;

fn labels(reel: &Reel) -> Vec<&str> {
    reel.rows.iter().map(|row| row.label.as_str()).collect()
}

/// ] and [ roll a reel of the speeds that stops at either end.
#[test]
fn the_speed_reel_lists_the_speeds_and_has_ends() {
    let reel = speed_reel(1.5, Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "0.25×", "0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×", "3×", "4×"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (5, Roll::Forward, true));
    assert_eq!(speed_reel(MAX_SPEED, Roll::Still).at, SPEEDS.len() - 1);
    assert_eq!(speed_reel(f64::from(1.25f32), Roll::Still).at, 4);
}

/// A speed set that isn't one of them shows among them, where it goes.
#[test]
fn the_speed_reel_takes_in_a_speed_between() {
    let reel = speed_reel(f64::from(1.1f32), Roll::Still);
    assert_eq!(reel.rows.len(), SPEEDS.len() + 1);
    assert_eq!(reel.at, 4);
    assert_eq!(labels(&reel)[3..6], ["1×", "1.1×", "1.25×"]);
}
