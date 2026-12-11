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
fn every_scenario_has_its_own_name() {
    let names: Vec<_> = Scenario::ALL
        .iter()
        .map(|scenario| scenario.name())
        .collect();
    assert_eq!(names, ["click", "drag", "hold-seek", "hold-step"]);
    for scenario in Scenario::ALL {
        let value = scenario.to_possible_value().unwrap();
        assert_eq!(value.get_name(), scenario.name());
    }
}

#[test]
fn a_key_held_presses_once_then_each_repeat() {
    assert_eq!(held_presses(), 127);
}
