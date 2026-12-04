use super::*;

#[test]
fn faster_and_slower_go_through_the_speeds_and_stop_at_their_ends() {
    let mut up = vec![MIN_SPEED];
    while *up.last().unwrap() < MAX_SPEED {
        up.push(next_speed(*up.last().unwrap(), true));
    }
    assert_eq!(up, SPEEDS);
    assert_eq!(next_speed(MAX_SPEED, true), MAX_SPEED);
    let mut down = vec![MAX_SPEED];
    while *down.last().unwrap() > MIN_SPEED {
        down.push(next_speed(*down.last().unwrap(), false));
    }
    down.reverse();
    assert_eq!(down, SPEEDS);
    assert_eq!(next_speed(MIN_SPEED, false), MIN_SPEED);
}

#[test]
fn from_between_two_speeds_they_go_to_the_next_either_way() {
    assert_eq!(next_speed(1.1, true), 1.25);
    assert_eq!(next_speed(1.1, false), 1.0);
    assert_eq!(next_speed(2.5, true), 3.0);
    assert_eq!(next_speed(2.5, false), 2.0);
    // What a speed kept as `f32` reads back as is that speed.
    assert_eq!(next_speed(f64::from(1.25f32), true), 1.5);
}

#[test]
fn a_speed_says_how_many_times_as_fast() {
    assert_eq!(speed_text(1.0), "1×");
    assert_eq!(speed_text(0.25), "0.25×");
    assert_eq!(speed_text(1.5), "1.5×");
    assert_eq!(speed_text(f64::from(1.1f32)), "1.1×");
}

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
