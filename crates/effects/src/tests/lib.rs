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
    let skips = Effects {
        skip_silence: true,
        ..Effects::default()
    };
    let all = Effects {
        night_mode: true,
        dialogue_boost: true,
        same_loudness: true,
        equalizer: Equalizer::default(),
        skip_silence: true,
    };
    let none = Effects::default();
    for effects in [night, dialogue, same, skips, all] {
        assert_eq!(effects.or(none), effects);
        assert_eq!(none.or(effects), effects);
    }
    assert_eq!(night.or(dialogue).or(same).or(skips), all);
    assert_eq!(none.or(none), none);
}

/// Its own equalizer goes before the one from before, also for its bands, but
/// one that's off gives way to one that's on.
#[test]
fn an_equalizer_thats_on_is_taken_over_with_its_bands() {
    let equalizer = |on, gain| Effects {
        equalizer: Equalizer {
            on,
            bands: Bands::new([gain; BANDS]),
        },
        ..Effects::default()
    };
    let (own, before) = (equalizer(true, 3.0), equalizer(true, 6.0));
    assert_eq!(own.or(before), own);
    assert_eq!(Effects::default().or(before), before);
    assert_eq!(equalizer(false, 3.0).or(before), before);
    let off = equalizer(false, 6.0);
    assert_eq!(own.or(off), own);
    assert_eq!(equalizer(false, 3.0).or(off), equalizer(false, 3.0));
}
