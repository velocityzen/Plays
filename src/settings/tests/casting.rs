use super::*;
use crate::settings::Settings;

#[test]
fn every_protocol_looks_but_those_turned_off() {
    let settings = Settings::default();
    assert!(settings.casting.looks_with(Protocol::Dlna));
    let settings: Settings =
        serde_json::from_str(r#"{ "casting": { "look_with": { "DLNA": false } } }"#).unwrap();
    assert!(!settings.casting.looks_with(Protocol::Dlna));
    assert!(settings.casting.looks_with(Protocol::Chromecast));
}
