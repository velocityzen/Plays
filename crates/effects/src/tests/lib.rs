use super::*;

#[test]
fn effects_take_over_those_that_were_on_before() {
    let night = Effects {
        night_mode: true,
        ..Effects::default()
    };
    let dialogue = Effects {
        dialogue_boost: true,
        ..Effects::default()
    };
    let same = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    let all = Effects {
        night_mode: true,
        dialogue_boost: true,
        same_loudness: true,
    };
    let none = Effects::default();
    for effects in [night, dialogue, same, all] {
        assert_eq!(effects.or(none), effects);
        assert_eq!(none.or(effects), effects);
        assert!(!effects.is_none());
    }
    assert_eq!(night.or(dialogue).or(same), all);
    assert!(none.or(none).is_none());
}
