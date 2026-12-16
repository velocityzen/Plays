use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::controller::{Paired, Setup, Verify};

fn pair(accessory: &mut Accessory, pin: &str) -> Result<Paired> {
    let mut setup = Setup::new(pin);
    let (m2, _) = accessory.setup(&setup.m1())?;
    let (m4, _) = accessory.setup(&setup.m3(&m2)?)?;
    setup.m4(&m4)?;
    let (m6, _) = accessory.setup(&setup.m5()?)?;
    setup.m6(&m6)
}

/// A PIN of digits, sometimes the one shown.
#[hegel::composite]
fn pins(tc: &TestCase) -> (String, String) {
    let shown = tc.draw(gs::from_regex("[0-9]{4,8}").fullmatch(true));
    let typed = if tc.draw(gs::booleans()) {
        shown.clone()
    } else {
        tc.draw(gs::from_regex("[0-9]{4,8}").fullmatch(true))
    };
    (shown, typed)
}

/// Whatever the PIN, the one shown pairs and any other is refused; either
/// way it's spent, and the one paired, only, verifies.
#[hegel::test(test_cases = 40)]
fn only_the_pin_shown_pairs_and_only_once(tc: TestCase) {
    let (shown, typed) = tc.draw(pins());
    let mut accessory = Accessory::new(Identity::new("receiver"), Vec::new());
    accessory.offer_pin(&shown);
    let paired = pair(&mut accessory, &typed);
    assert!(!accessory.has_pin());
    assert_eq!(paired.is_ok(), typed == shown, "{shown} typed as {typed}");
    match paired {
        Ok(paired) => {
            assert_eq!(accessory.paired().len(), 1);
            let mut verify = Verify::new(&paired);
            let mut verifying = Verifying::default();
            let (m2, _) = accessory.verify(&mut verifying, &verify.m1()).unwrap();
            let (m4, _) = accessory
                .verify(&mut verifying, &verify.m3(&m2).unwrap())
                .unwrap();
            assert!(verify.m4(&m4).is_ok());
        }
        Err(err) => {
            assert_eq!(err, Error::WrongPin);
            assert!(accessory.paired().is_empty());
        }
    }
    assert!(pair(&mut accessory, &shown).is_err(), "spent");
}
