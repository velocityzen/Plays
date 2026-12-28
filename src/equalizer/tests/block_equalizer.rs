use hegel::TestCase;
use hegel::generators as gs;
use serde_json::json;

use super::*;
use media::{BANDS, MAX_BAND_GAIN};

fn bass(gain: f32) -> Bands {
    Bands::FLAT.with_gain(0, gain)
}

fn settings(on: bool) -> Equalizer {
    Equalizer {
        on,
        bands: bass(6.0),
    }
}

const OWN: BlockEqualizer = BlockEqualizer::On { bands: Bands::FLAT };

/// The one in Settings is for a block that has none of its own, on or off.
#[test]
fn the_one_in_settings_plays_only_without_one_of_its_own() {
    let follows = BlockEqualizer::default();
    let own = BlockEqualizer::On { bands: bass(-3.0) };
    for on in [true, false] {
        assert_eq!(follows.applied(settings(on)), settings(on));
        let applied = own.applied(settings(on));
        assert_eq!((applied.on, applied.bands), (true, bass(-3.0)));
        let applied = OWN.applied(settings(on));
        assert_eq!((applied.on, applied.bands), (true, Bands::FLAT), "flat too");
    }
    let off = follows.turned(false, settings(true));
    assert_eq!(off.applied(settings(true)), settings(false), "not on here");
}

/// A block turned off while Settings has none on is no exception once it has.
#[test]
fn a_block_turned_off_has_the_one_in_settings_once_that_is_on() {
    let own = BlockEqualizer::On { bands: bass(-3.0) };
    let off = own.turned(false, settings(false));
    let applied = off.applied(settings(false));
    assert_eq!(
        (applied.on, applied.bands),
        (false, bass(-3.0)),
        "its bands stay"
    );
    assert_eq!(off.applied(settings(true)), settings(true));
    assert_eq!(off.turned(true, settings(true)), own);

    // Turned off while it is on, it's off here.
    let off = own.turned(false, settings(true));
    assert!(!off.applied(settings(true)).on);
    assert_eq!(off.turned(true, settings(true)), own);
}

/// Without bands of its own, turned on it's what Settings say, or as they'd
/// have it if they had it on.
#[test]
fn turned_on_without_bands_of_its_own_it_has_those_of_settings() {
    let follows = BlockEqualizer::default();
    let on = follows.turned(true, settings(false));
    assert_eq!(on, BlockEqualizer::On { bands: bass(6.0) });
    let again = follows
        .turned(false, settings(true))
        .turned(true, settings(true));
    assert_eq!(again, follows, "back to the one in Settings");
}

#[test]
fn the_next_file_has_the_one_that_is_on_and_its_own_first() {
    let [own, other] = [3.0, -3.0].map(|gain| BlockEqualizer::On { bands: bass(gain) });
    let follows = BlockEqualizer::default();
    let off = BlockEqualizer::Off { bands: None };
    let kept = BlockEqualizer::AsInSettings {
        bands: Some(bass(1.0)),
    };
    for (file, before, next) in [
        (own, other, own),
        (own, off, own),
        (follows, other, other),
        (off, other, other),
        (kept, other, other),
        (follows, off, off),
        (kept, off, off),
        (off, follows, off),
        (kept, follows, kept),
        (follows, kept, kept),
        (follows, follows, follows),
    ] {
        assert_eq!(file.or(before), next, "{file:?} after {before:?}");
    }
}

/// One from another Plays is as that has it, whatever Settings say here.
#[test]
fn a_fixed_one_plays_whatever_settings_say() {
    for given in [true, false].map(|on| Equalizer {
        on,
        bands: bass(2.0),
    }) {
        for on in [true, false] {
            assert_eq!(BlockEqualizer::fixed(given).applied(settings(on)), given);
        }
    }
}

#[test]
fn it_is_saved_by_its_state() {
    let flat = [0.0; BANDS];
    for (equalizer, saved) in [
        (
            BlockEqualizer::default(),
            json!({"state": "as_in_settings"}),
        ),
        (OWN, json!({"state": "on", "bands": flat})),
        (BlockEqualizer::Off { bands: None }, json!({"state": "off"})),
        (
            BlockEqualizer::Off {
                bands: Some(Bands::FLAT),
            },
            json!({"state": "off", "bands": flat}),
        ),
    ] {
        assert_eq!(serde_json::to_value(equalizer).unwrap(), saved);
        let read: BlockEqualizer = serde_json::from_value(saved).unwrap();
        assert_eq!(read, equalizer);
    }
    for bad in [json!({"state": "on"}), json!({"state": "loud"}), json!({})] {
        assert!(serde_json::from_value::<BlockEqualizer>(bad).is_err());
    }
}

fn any_equalizer(tc: &TestCase) -> Equalizer {
    let gain = gs::integers::<i32>().min_value(-120).max_value(120);
    let gains = std::array::from_fn(|_| tc.draw(&gain) as f32 / 120. * MAX_BAND_GAIN);
    Equalizer {
        on: tc.draw(gs::booleans()),
        bands: Bands::new(gains),
    }
}

/// However it was turned before, turned on or off it is, and so is what
/// plays. Its own bands are never lost.
#[hegel::test]
fn turned_it_plays_as_turned(tc: TestCase) {
    let mut equalizer = BlockEqualizer::default();
    let mut own = None;
    for _ in 0..tc.draw(gs::integers::<u8>().max_value(12)) {
        let settings = any_equalizer(&tc);
        if tc.draw(gs::booleans()) {
            let bands = any_equalizer(&tc).bands;
            equalizer = BlockEqualizer::On { bands };
            own = Some(bands);
            continue;
        }
        let on = tc.draw(gs::booleans());
        equalizer = equalizer.turned(on, settings);
        let applied = equalizer.applied(settings);
        assert_eq!(applied.on, on);
        if on && own.is_none() {
            assert_eq!(applied.bands, settings.bands);
            // Settings had none on: it now has their bands as its own.
            if let BlockEqualizer::On { bands } = equalizer {
                own = Some(bands);
            }
        }
        if let Some(own) = own {
            assert_eq!(applied.bands, own);
        }
    }
}
