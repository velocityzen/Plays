use super::*;
use crate::accessory::{Accessory, Identity, Outcome, Verifying};

fn going(outcome: Outcome) {
    assert_eq!(outcome, Outcome::Going, "done too soon");
}

fn secret(outcome: Outcome) -> Vec<u8> {
    match outcome {
        Outcome::Secret { secret, .. } => secret,
        outcome => panic!("no secret: {outcome:?}"),
    }
}

/// An accessory that takes `pin` however often it's tried.
fn accessory(id: &str, pin: &str) -> Accessory {
    let mut accessory = Accessory::new(Identity::new(id), Vec::new());
    accessory.keep_pin(pin);
    accessory
}

fn pair(accessory: &mut Accessory, pin: &str) -> Result<Paired> {
    let mut setup = Setup::new(pin);
    let (m2, outcome) = accessory.setup(&setup.m1())?;
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2)?)?;
    going(outcome);
    setup.m4(&m4)?;
    let (m6, _) = accessory.setup(&setup.m5()?)?;
    setup.m6(&m6)
}

#[test]
fn pairing_with_the_pin_then_verifying_gives_both_sides_the_same_secret() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut accessory, "1234").unwrap();
    assert_eq!(paired.accessory, "AA:BB:CC:DD:EE:FF");
    assert_eq!(paired.accessory_key, accessory.identity().public());
    assert_eq!(accessory.paired()[0].id, paired.id);

    let mut verify = Verify::new(&paired);
    let mut verifying = Verifying::default();
    let (m2, outcome) = accessory.verify(&mut verifying, &verify.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory
        .verify(&mut verifying, &verify.m3(&m2).unwrap())
        .unwrap();
    assert_eq!(verify.m4(&m4).unwrap().to_vec(), secret(outcome));
}

#[test]
fn a_wrong_pin_is_refused_as_such() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let err = pair(&mut accessory, "4321").unwrap_err();
    assert_eq!(err, Error::WrongPin);
    assert_eq!(err.to_string(), "the PIN is wrong");
    assert!(accessory.paired().is_empty());
}

/// `message` with the first byte of its proof changed.
fn forged(message: &[u8], state: u8) -> Vec<u8> {
    let tlv = Tlv::decode(message).unwrap();
    let mut proof = tlv.need(Tag::Proof).unwrap().to_vec();
    proof[0] ^= 1;
    let mut forged = Tlv::new().byte(Tag::State, state);
    if let Some(public) = tlv.get(Tag::PublicKey) {
        forged = forged.with(Tag::PublicKey, public);
    }
    forged.with(Tag::Proof, proof).encode()
}

#[test]
fn an_accessory_whose_proof_is_wrong_is_refused() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let mut setup = Setup::new("1234");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, _) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    let err = setup.m4(&forged(&m4, 4)).unwrap_err();
    assert!(err.to_string().contains("proof doesn't match"), "{err}");
    let tlv = Tlv::decode(&m4).unwrap();
    let proof = tlv.need(Tag::Proof).unwrap();
    let short = Tlv::new()
        .byte(Tag::State, 4)
        .with(Tag::Proof, &proof[..proof.len() - 1])
        .encode();
    assert!(setup.m4(&short).is_err(), "nor is one cut short");
    assert!(setup.m4(&m4).is_ok(), "the real one is taken");
}

#[test]
fn a_controller_whose_proof_is_wrong_is_refused() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let mut setup = Setup::new("1234");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, outcome) = accessory
        .setup(&forged(&setup.m3(&m2).unwrap(), 3))
        .unwrap();
    going(outcome);
    assert!(Tlv::decode(&m4).unwrap().get(Tag::Error).is_some());
    assert_eq!(setup.m4(&m4).unwrap_err(), Error::WrongPin);
}

#[test]
fn transient_pairing_gives_a_secret_after_four_steps() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    accessory.take_transient("3939");
    let mut setup = Setup::transient("3939");
    let (m2, outcome) = accessory.setup(&setup.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    assert_eq!(setup.m4(&m4).unwrap(), secret(outcome));
    assert!(accessory.paired().is_empty(), "nothing kept");
}

/// An accessory with a password takes it, and not the PIN everyone knows,
/// for a session; a wrong one is asked for again.
#[test]
fn transient_pairing_with_a_password_takes_only_that_password() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    accessory.take_transient("aaa");
    let mut setup = Setup::transient_with_password("aaa");
    let (m2, outcome) = accessory.setup(&setup.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    assert_eq!(setup.m4(&m4).unwrap(), secret(outcome));

    let mut wrong = Setup::transient_with_password("aab");
    let (m2, _) = accessory.setup(&wrong.m1()).unwrap();
    let (m4, _) = accessory.setup(&wrong.m3(&m2).unwrap()).unwrap();
    assert_eq!(wrong.m4(&m4).unwrap_err(), Error::NeedsPassword);

    let mut everyones = Setup::transient("3939");
    let (m2, _) = accessory.setup(&everyones.m1()).unwrap();
    let (m4, _) = accessory.setup(&everyones.m3(&m2).unwrap()).unwrap();
    assert_eq!(everyones.m4(&m4).unwrap_err(), Error::WrongPin);
}

#[test]
fn verifying_with_another_accessorys_pairing_fails() {
    let mut ours = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let mut other = accessory("11:22:33:44:55:66", "1234");
    let paired = pair(&mut ours, "1234").unwrap();
    pair(&mut other, "1234").unwrap();
    let mut verify = Verify::new(&paired);
    let (m2, _) = other
        .verify(&mut Verifying::default(), &verify.m1())
        .unwrap();
    let err = verify.m3(&m2).unwrap_err();
    assert!(matches!(err, Error::Unproven(_)), "{err}");
}

/// One signing with another key, as one reset does or another in its
/// place, isn't proven the one paired with.
#[test]
fn an_accessory_signing_with_another_key_isnt_proven_the_one_paired_with() {
    let mut ours = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut ours, "1234").unwrap();
    let reset = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let mut verify = Verify::new(&paired);
    let (m2, _) = reset
        .verify(&mut Verifying::default(), &verify.m1())
        .unwrap();
    let err = verify.m3(&m2).unwrap_err();
    assert!(matches!(err, Error::Unproven(_)), "{err}");
}

/// Busy, asking to wait or turning pairings away, an accessory hasn't
/// forgotten the controller it's asked to verify. Turning it down at M2,
/// before it signs, it proves nothing; at M4, it has forgotten it.
#[test]
fn an_accessory_turning_verifying_down_for_now_hasnt_forgotten() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut accessory, "1234").unwrap();
    let refused = |state: u8, code: u8| {
        Tlv::new()
            .byte(Tag::State, state)
            .byte(Tag::Error, code)
            .encode()
    };
    for code in [3, 4, 5, 6, 7] {
        let mut verify = Verify::new(&paired);
        let err = verify.m3(&refused(2, code)).unwrap_err();
        assert!(matches!(err, Error::Pairing(_)), "code {code} at M2: {err}");
        let err = verify.m4(&refused(4, code)).unwrap_err();
        assert!(matches!(err, Error::Pairing(_)), "code {code} at M4: {err}");
    }
    let err = Verify::new(&paired).m3(&refused(2, 2)).unwrap_err();
    assert!(matches!(err, Error::Unproven(_)), "code 2 at M2: {err}");
    let err = Verify::new(&paired).m4(&refused(4, 2)).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "code 2 at M4: {err}");
}

#[test]
fn an_accessory_doesnt_verify_a_controller_it_never_paired() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let mut paired = pair(&mut accessory, "1234").unwrap();
    paired.id = "someone else".into();
    let mut verify = Verify::new(&paired);
    let mut verifying = Verifying::default();
    let (m2, _) = accessory.verify(&mut verifying, &verify.m1()).unwrap();
    let (m4, outcome) = accessory
        .verify(&mut verifying, &verify.m3(&m2).unwrap())
        .unwrap();
    going(outcome);
    let err = verify.m4(&m4).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

/// Each pairing has an id and a key of its own.
#[test]
fn each_pairing_has_an_id_and_a_key_of_its_own() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let first = pair(&mut accessory, "1234").unwrap();
    let again = pair(&mut accessory, "1234").unwrap();
    assert_ne!(first.id, again.id);
    assert_ne!(first.secret, again.secret);
    assert!(!first.id.is_empty());
    assert_eq!(accessory.paired().len(), 2);
}

/// Steps given out of order are refused, not taken for others.
#[test]
fn steps_out_of_order_are_refused() {
    let setup = Setup::new("1234");
    assert!(matches!(setup.m5(), Err(Error::Protocol(_))));
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let err = setup.m6(&m2).unwrap_err();
    assert!(matches!(err, Error::Protocol(_)), "{err}");
}

#[test]
fn what_pairing_left_is_never_shown_in_a_log_but_its_ids() {
    let mut accessory = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut accessory, "1234").unwrap();
    let shown = format!("{paired:?}");
    assert!(shown.contains(&paired.id), "{shown}");
    assert!(shown.contains("AA:BB:CC:DD:EE:FF"), "{shown}");
    assert!(!shown.contains("secret"), "{shown}");
    assert!(!shown.contains(&format!("{:?}", paired.secret)), "{shown}");
}

/// One with the key paired with but another id isn't the one paired with.
#[test]
fn an_accessory_by_another_id_isnt_the_one_paired_with() {
    let mut ours = accessory("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut ours, "1234").unwrap();
    let renamed = Accessory::new(
        Identity::from_secret("11:22:33:44:55:66", ours.identity().secret()),
        ours.paired().to_vec(),
    );
    let mut verify = Verify::new(&paired);
    let (m2, _) = renamed
        .verify(&mut Verifying::default(), &verify.m1())
        .unwrap();
    let err = verify.m3(&m2).unwrap_err();
    assert_eq!(err, Error::unproven("it isn't the one paired with"));
}
