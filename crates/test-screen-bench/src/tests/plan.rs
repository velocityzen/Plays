use super::*;

#[test]
fn clicks_stay_on_the_bar_each_far_from_the_last() {
    assert!(CLICKS.iter().all(|&part| part > 0.0 && part < 1.0));
    for pair in CLICKS.windows(2) {
        assert!((pair[1] - pair[0]).abs() >= 0.2, "{pair:?}");
    }
}

#[test]
fn drags_stay_on_the_bar() {
    let (from, to, _) = SWEEP;
    let parts = [from, to, SWEEP_BACK.0];
    assert!(
        parts
            .iter()
            .chain(&DRAGS)
            .all(|&part| (0.0..=1.0).contains(&part))
    );
}

#[test]
fn a_sweep_moves_evenly_and_stops_at_its_end() {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(close(along(0.2, 0.6, 0.0, 2.0), 0.2));
    assert!(close(along(0.2, 0.6, 1.0, 2.0), 0.4));
    assert!(close(along(0.2, 0.6, 2.0, 2.0), 0.6));
    assert!(close(along(0.2, 0.6, 9.0, 2.0), 0.6));
    assert!(close(along(0.2, 0.6, -1.0, 2.0), 0.2));
    assert!(close(along(0.9, 0.3, 3.0, 2.0), 0.3));
}

#[test]
fn hovering_sweeps_back_and_forth_along_the_bar() {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let (from, to, seconds) = HOVER_SWEEP;
    assert!(close(back_and_forth(0.2, 0.6, 0.0, 2.0), 0.2));
    assert!(close(back_and_forth(0.2, 0.6, 1.0, 2.0), 0.4));
    assert!(close(back_and_forth(0.2, 0.6, 3.0, 2.0), 0.4));
    assert!(close(back_and_forth(0.2, 0.6, 3.5, 2.0), 0.3));
    assert!(close(back_and_forth(0.2, 0.6, 4.5, 2.0), 0.3));
    assert!(close(back_and_forth(0.2, 0.6, -1.0, 2.0), 0.2));
    for step in 0..100 {
        let at = back_and_forth(from, to, f64::from(step) * 0.1, seconds);
        assert!((from..=to).contains(&at), "{at}");
    }
    assert_eq!(HOVERED.speed, 1.0);
    assert_eq!(HOVERED.presses, 0);
}

#[test]
fn every_scenario_has_its_own_name() {
    let names: Vec<_> = Scenario::ALL
        .iter()
        .map(|scenario| scenario.name())
        .collect();
    assert_eq!(
        names,
        [
            "click",
            "drag",
            "hold-seek",
            "hold-step",
            "hold-back",
            "play",
            "hover",
            "memory"
        ]
    );
    for scenario in Scenario::ALL {
        let value = scenario.to_possible_value().unwrap();
        assert_eq!(value.get_name(), scenario.name());
    }
}

#[test]
fn a_key_held_presses_once_then_each_repeat() {
    assert_eq!(held_presses(), 127);
}

#[test]
fn each_speed_plays_as_long_as_the_clip_lets_it() {
    // A long clip: each speed for the most.
    assert_eq!(play_seconds(600.0, 1.0), Some(PLAY_SECONDS));
    assert_eq!(play_seconds(600.0, 4.0), Some(PLAY_SECONDS));
    // A 30 s clip: 4× reaches its end sooner, from near its start, settled
    // first, short of its last second.
    let seconds = play_seconds(30.0, 4.0).unwrap();
    assert!((seconds - ((30.0 * (1.0 - PLAY_FROM) - 1.0) / 4.0 - PLAY_SETTLE)).abs() < 1e-9);
    let played = 30.0 * PLAY_FROM + 4.0 * (PLAY_SETTLE + seconds);
    assert!(played <= 29.0 + 1e-9, "{played}");
    assert_eq!(play_seconds(30.0, 2.0), Some(PLAY_SECONDS));
}

#[test]
fn a_clip_too_short_for_a_speed_isnt_played_at_it() {
    assert_eq!(play_seconds(10.0, 4.0), None);
    assert_eq!(play_seconds(0.0, 1.0), None);
    assert_eq!(play_seconds(600.0, 0.0), None);
    assert_eq!(play_seconds(600.0, -1.0), None);
}

#[test]
fn a_speed_is_read_with_its_presses() {
    assert_eq!(
        speed("2=4").unwrap(),
        Speed {
            speed: 2.0,
            presses: 4
        }
    );
    assert_eq!(
        speed(" 0.5 = 0 ").unwrap(),
        Speed {
            speed: 0.5,
            presses: 0
        }
    );
}

#[test]
fn a_speed_not_written_so_is_refused() {
    for value in [
        "", "2", "2=", "=4", "x=1", "2=-1", "2=1.5", "0=1", "-2=1", "inf=1", "NaN=1",
    ] {
        assert!(speed(value).is_err(), "{value}");
    }
}

#[test]
fn memory_is_read_busy_then_settled_and_its_drag_stays_on_the_bar() {
    assert!(MEMORY_AFTER.windows(2).all(|pair| pair[0] < pair[1]));
    let (from, to, seconds) = MEMORY_DRAG;
    assert!((0.0..=1.0).contains(&from) && (0.0..=1.0).contains(&to));
    assert!(seconds > 0.0);
}

/// A clip `seconds` long, ten frames a second, every frame unlike the one
/// before from `busy` seconds in.
fn clip(seconds: u32, busy: u32) -> Clip {
    use crate::reference::Frame;
    use crate::thumb::{CELLS, COLUMNS, ROWS, Thumb};
    let stripe = |column: usize| {
        let mut cells = [20; CELLS];
        for row in 0..ROWS {
            cells[row * COLUMNS + column] = 200;
            cells[row * COLUMNS + (column + 7) % COLUMNS] = 90 + 10 * row as u8;
        }
        Thumb(cells)
    };
    Clip {
        aspect: 16.0 / 9.0,
        frames: (0..=seconds * 10)
            .map(|index| Frame {
                time: f64::from(index) / 10.0,
                keyframe: index % 10 == 0,
                thumb: stripe(if index < busy * 10 {
                    0
                } else {
                    (index % 16) as usize
                }),
            })
            .collect(),
    }
}

#[test]
fn each_speed_plays_its_busiest_stretch_as_long_as_it_can() {
    let speeds = [
        Speed {
            speed: 1.0,
            presses: 0,
        },
        Speed {
            speed: 4.0,
            presses: 6,
        },
    ];
    let clip = clip(300, 200);
    let stretches = stretches(&speeds, &clip);
    assert_eq!(stretches.len(), 2);
    for stretch in &stretches {
        assert_eq!(stretch.seconds, PLAY_SECONDS);
        // Played from where it's busy, and over by the end.
        assert!(stretch.from * 300.0 >= 199.9, "{stretch:?}");
        let end = stretch.from * 300.0 + stretch.speed.speed * (PLAY_SETTLE + stretch.seconds);
        assert!(end <= 299.0 + 1e-9, "{stretch:?}");
    }
}

#[test]
fn a_speed_a_clip_is_too_short_for_has_no_stretch() {
    let speeds = [
        Speed {
            speed: 1.0,
            presses: 0,
        },
        Speed {
            speed: 4.0,
            presses: 6,
        },
    ];
    let short = stretches(&speeds, &clip(12, 0));
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].speed.speed, 1.0);
    // Still throughout: from the earliest.
    let still = stretches(&speeds[..1], &clip(60, 61));
    assert_eq!(still[0].from, PLAY_FROM);
    assert!(stretches(&speeds, &clip(0, 0)).is_empty());
}

#[test]
fn the_keys_that_step_are_held_from_halfway_along_the_bar_the_rest_from_where_it_paused() {
    for scenario in Scenario::ALL {
        let from = scenario.held_from();
        match scenario {
            Scenario::HoldStep | Scenario::HoldBack => {
                assert_eq!(from, Some(0.5), "{}", scenario.name());
            }
            _ => assert_eq!(from, None, "{}", scenario.name()),
        }
    }
}
