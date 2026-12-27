use hegel::TestCase;
use hegel::generators as gs;

use super::super::fitting::tests::modes;
use super::super::hooks::Fake;
use super::*;

const RATES: [f64; 6] = [60.0, 59.94, 50.0, 30.0, 24.0, 23.976];

/// Whatever two screens show, one after the other, with some rates refused,
/// both are back at their own rate once nothing is in full screen, and
/// nothing is left to change back.
#[hegel::test(test_cases = 300)]
fn the_screens_are_as_they_were_whatever_they_showed(tc: TestCase) {
    let mut matching = Matching::<Fake>::default();
    let screens = ["A", "B"];
    let mut own = Vec::new();
    for screen in screens {
        let rate = tc.draw(gs::sampled_from(RATES.to_vec()));
        matching.system.connect(screen, modes(&RATES, rate));
        for refused in RATES {
            // Its own it always takes.
            if refused != rate && tc.draw(gs::booleans()) {
                matching.system.refuse(screen, refused);
            }
        }
        own.push(rate);
    }
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(8)) {
        let mut shown = BTreeMap::new();
        for screen in screens {
            let shows = match tc.draw(gs::integers::<u8>().max_value(2)) {
                0 => continue,
                1 => Shows::Unknown,
                _ => Shows::Video(tc.draw(gs::floats::<f64>().min_value(0.1).max_value(130.0))),
            };
            shown.insert(screen.to_owned(), shows);
        }
        matching.follow(&shown);
        for (screen, own) in screens.iter().zip(&own) {
            let changed = matching.system.rate(screen) != *own;
            assert_eq!(changed, matching.system.kept().contains_key(*screen));
        }
    }
    matching.follow(&BTreeMap::new());
    for (screen, own) in screens.iter().zip(&own) {
        assert_eq!(matching.system.rate(screen), *own);
    }
    assert!(matching.system.kept().is_empty());
}
