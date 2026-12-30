use serde_json::json;

use super::*;
use crate::fake::zone;

fn scale(volume: Value) -> Option<Scale> {
    Output::read(&json!({"output_id": "o", "display_name": "O", "volume": volume}))
        .unwrap()
        .volume
        .unwrap()
        .scale
}

fn names(zones: &Zones) -> Vec<String> {
    zones.all().into_iter().map(|zone| zone.name).collect()
}

#[test]
fn zones_come_change_and_go() {
    let mut zones = Zones::default();
    let (den, attic) = (zone("1", "den", "a", 20.0), zone("2", "Attic", "b", 5.0));
    assert!(zones.take(&json!({"zones": [den, attic]}), true));
    assert_eq!(names(&zones), ["Attic", "den"]);
    let louder = zone("1", "Den", "a", 30.0);
    let bath = zone("3", "Bath", "c", 1.0);
    let changed = json!({
        "zones_removed": ["2", "9"],
        "zones_added": [bath],
        "zones_changed": [louder],
    });
    assert!(zones.take(&changed, false));
    assert_eq!(names(&zones), ["Bath", "Den"]);
    let volume = zones.get("1").unwrap().outputs[0].volume.unwrap();
    assert_eq!(volume.scale.unwrap().value, 30.0);
    assert!(zones.take(&json!({"zones": []}), true));
    assert_eq!(names(&zones), [""; 0]);
}

#[test]
fn a_zone_without_an_id_or_a_name_isnt_one() {
    let mut zones = Zones::default();
    let nonsense = json!({"zones": [
        {"zone_id": "1"},
        {"display_name": "Den"},
        {"zone_id": "", "display_name": "Den"},
        7,
        {"zone_id": "2", "display_name": "Attic", "outputs": [{"output_id": "b"}, null]},
    ]});
    assert!(zones.take(&nonsense, true));
    assert_eq!(names(&zones), ["Attic"]);
    assert_eq!(zones.get("2").unwrap().outputs, []);
    let seek = json!({"zones_seek_changed": [{"zone_id": "2"}]});
    assert!(!zones.take(&seek, false), "none changed");
    assert!(!zones.take(&json!("nonsense"), false));
    assert_eq!(names(&zones), ["Attic"]);
}

#[test]
fn no_more_zones_are_kept_than_a_house_has() {
    let many: Vec<Value> = (0..MAX_ZONES + 10)
        .map(|at| zone(&at.to_string(), "Zone", "o", 1.0))
        .collect();
    let mut zones = Zones::default();
    zones.take(&json!({"zones": many}), true);
    assert_eq!(zones.all().len(), MAX_ZONES);
    zones.take(
        &json!({"zones_changed": [zone("0", "New", "o", 1.0)]}),
        false,
    );
    assert_eq!(zones.get("0").unwrap().name, "New");
}

#[test]
fn a_volume_goes_no_louder_than_the_user_lets_it_in_roon() {
    let scale = scale(json!({
        "min": 0, "max": 100, "value": 20, "step": 1,
        "hard_limit_min": 0, "hard_limit_max": 80, "soft_limit": 50,
    }))
    .unwrap();
    assert_eq!((scale.min, scale.max), (0.0, 50.0));
    assert_eq!(scale.level(), 0.4);
    assert_eq!(scale.value_at(1.0), 50.0);
    assert_eq!(scale.value_at(7.0), 50.0);
    assert_eq!(scale.value_at(0.333), 17.0, "on a step");
}

/// Roon's own limits hold too, and a step isn't past them.
#[test]
fn a_volume_stays_within_all_of_roons_limits() {
    let limited = scale(json!({
        "min": 0, "max": 100, "value": 20, "step": 4,
        "hard_limit_min": 10, "hard_limit_max": 80, "soft_limit": 90,
    }))
    .unwrap();
    assert_eq!((limited.min, limited.max), (10.0, 80.0));
    assert_eq!(limited.value_at(0.0), 10.0);
    assert_eq!(limited.value_at(1.0), 80.0, "not the 82 of its steps");
}

#[test]
fn one_in_decibels_goes_from_its_quietest() {
    let scale = scale(json!({"min": -80.0, "max": 0.0, "value": -20.0, "step": 0.5})).unwrap();
    assert_eq!(scale.level(), 0.75);
    assert_eq!(scale.value_at(0.0), -80.0);
    assert_eq!(scale.value_at(0.751), -20.0);
}

#[test]
fn one_that_doesnt_say_where_it_is_has_no_scale() {
    for volume in [
        json!({"type": "incremental"}),
        json!({"min": 0, "max": 100}),
        json!({"min": 5, "max": 5, "value": 5}),
        json!({"min": 0, "max": 100, "soft_limit": -1, "value": 5}),
        json!({"min": "0", "max": 100, "value": 5}),
    ] {
        assert_eq!(scale(volume.clone()), None, "{volume}");
    }
}

#[test]
fn an_output_roon_cant_turn_down_has_no_volume() {
    let output = Output::read(&json!({"output_id": "o", "display_name": "O"}));
    assert_eq!(output.unwrap().volume, None);
}
