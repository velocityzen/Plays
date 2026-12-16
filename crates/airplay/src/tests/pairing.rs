use super::receiver::{Accessory, Outcome};
use super::*;

fn secret(outcome: Outcome) -> Vec<u8> {
    match outcome {
        Outcome::Secret(secret) => secret,
        Outcome::Going => panic!("no secret yet"),
    }
}

fn going(outcome: Outcome) {
    assert!(matches!(outcome, Outcome::Going), "a secret too soon");
}

/// What pairing with `accessory` with `pin` left, for pair-verify.
fn paired(accessory: &mut Accessory, pin: &str) -> Paired {
    pair(accessory, pin)
        .unwrap()
        .pairing()
        .expect("a pairing")
        .clone()
}

fn pair(accessory: &mut Accessory, pin: &str) -> Result<Credentials> {
    let mut setup = Setup::new(pin);
    let (m2, outcome) = accessory.setup(&setup.m1())?;
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2)?)?;
    going(outcome);
    setup.m4(&m4)?;
    let (m6, outcome) = accessory.setup(&setup.m5()?)?;
    going(outcome);
    setup.m6(&m6)
}

#[test]
fn pairing_with_the_pin_then_verifying_gives_both_sides_the_same_secret() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let credentials = paired(&mut accessory, "1234");
    assert_eq!(credentials.receiver, "AA:BB:CC:DD:EE:FF");
    assert_eq!(accessory.paired(), std::slice::from_ref(&credentials.id));

    let mut verify = Verify::new(&credentials);
    let (m2, outcome) = accessory.verify(&verify.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory.verify(&verify.m3(&m2).unwrap()).unwrap();
    assert_eq!(verify.m4(&m4).unwrap().to_vec(), secret(outcome));
}

#[test]
fn a_wrong_pin_is_refused_as_such() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let err = pair(&mut accessory, "4321").unwrap_err();
    assert!(matches!(err, Error::Pairing(_)), "{err}");
    assert!(err.to_string().contains("PIN is wrong"), "{err}");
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
fn a_receiver_whose_proof_is_wrong_is_refused() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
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
fn a_sender_whose_proof_is_wrong_is_refused() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let mut setup = Setup::new("1234");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, outcome) = accessory
        .setup(&forged(&setup.m3(&m2).unwrap(), 3))
        .unwrap();
    going(outcome);
    assert!(Tlv::decode(&m4).unwrap().get(Tag::Error).is_some());
    let err = setup.m4(&m4).unwrap_err();
    assert!(matches!(err, Error::Pairing(_)), "{err}");
    assert!(err.to_string().contains("PIN is wrong"), "{err}");
}

#[test]
fn transient_pairing_gives_a_secret_after_four_steps() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let mut setup = Setup::transient();
    let (m2, outcome) = accessory.setup(&setup.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    assert_eq!(setup.m4(&m4).unwrap(), secret(outcome));
    assert!(accessory.paired().is_empty(), "nothing kept");
}

/// A receiver with a password takes it, and not the PIN everyone knows,
/// for a session; a wrong one is asked for again.
#[test]
fn transient_pairing_with_a_password_takes_only_that_password() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    accessory.set_password("aaa");
    let mut setup = Setup::transient_with_password("aaa");
    let (m2, outcome) = accessory.setup(&setup.m1()).unwrap();
    going(outcome);
    let (m4, outcome) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    assert_eq!(setup.m4(&m4).unwrap(), secret(outcome));

    let mut wrong = Setup::transient_with_password("aab");
    let (m2, _) = accessory.setup(&wrong.m1()).unwrap();
    let (m4, _) = accessory.setup(&wrong.m3(&m2).unwrap()).unwrap();
    let err = wrong.m4(&m4).unwrap_err();
    assert!(matches!(err, Error::NeedsPassword), "{err}");

    let mut everyones = Setup::transient();
    let (m2, _) = accessory.setup(&everyones.m1()).unwrap();
    let (m4, _) = accessory.setup(&everyones.m3(&m2).unwrap()).unwrap();
    let err = everyones.m4(&m4).unwrap_err();
    assert!(err.to_string().contains("PIN is wrong"), "{err}");
}

#[test]
fn verifying_with_another_receivers_credentials_fails() {
    let mut ours = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let mut other = Accessory::new("11:22:33:44:55:66", "1234");
    let credentials = paired(&mut ours, "1234");
    pair(&mut other, "1234").unwrap();
    let mut verify = Verify::new(&credentials);
    let (m2, _) = other.verify(&verify.m1()).unwrap();
    let err = verify.m3(&m2).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

#[test]
fn a_receiver_signing_with_another_key_is_taken_for_one_reset() {
    let mut ours = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let credentials = paired(&mut ours, "1234");
    let mut reset = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let mut verify = Verify::new(&credentials);
    let (m2, _) = reset.verify(&verify.m1()).unwrap();
    let err = verify.m3(&m2).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

/// Busy, asking to wait or turning pairings away, a receiver hasn't
/// forgotten the one it's asked to verify.
#[test]
fn a_receiver_turning_verifying_down_for_now_hasnt_forgotten() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let credentials = paired(&mut accessory, "1234");
    let refused = |state: u8, code: u8| {
        Tlv::new()
            .byte(Tag::State, state)
            .byte(Tag::Error, code)
            .encode()
    };
    for code in [3, 4, 5, 6, 7] {
        let mut verify = Verify::new(&credentials);
        let err = verify.m3(&refused(2, code)).unwrap_err();
        assert!(matches!(err, Error::Pairing(_)), "code {code} at M2: {err}");
        let err = verify.m4(&refused(4, code)).unwrap_err();
        assert!(matches!(err, Error::Pairing(_)), "code {code} at M4: {err}");
    }
    let err = Verify::new(&credentials).m3(&refused(2, 2)).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "code 2 at M2: {err}");
    let err = Verify::new(&credentials).m4(&refused(4, 2)).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "code 2 at M4: {err}");
}

#[test]
fn a_receiver_doesnt_verify_a_sender_it_never_paired() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let mut credentials = paired(&mut accessory, "1234");
    credentials.id = "someone else".into();
    let mut verify = Verify::new(&credentials);
    let (m2, _) = accessory.verify(&verify.m1()).unwrap();
    let (m4, outcome) = accessory.verify(&verify.m3(&m2).unwrap()).unwrap();
    going(outcome);
    let err = verify.m4(&m4).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

#[test]
fn credentials_come_back_from_their_text() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let credentials = pair(&mut accessory, "1234").unwrap();
    let text = credentials.to_text();
    assert_eq!(Credentials::from_text(&text), Some(credentials));
    assert_eq!(Credentials::from_text("ab:cd"), None);
    assert_eq!(Credentials::from_text(&format!("{text}:00")), None);
}

/// The code a receiver showed goes with the credentials while they're held,
/// and is never kept as text, nor shown in a log.
#[test]
fn the_code_a_receiver_showed_is_never_kept_as_text_nor_shown() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let paired = pair(&mut accessory, "1234").unwrap();
    assert_eq!(paired.code(), None);
    let coded = paired.clone().with_code("6268");
    assert_eq!(coded.code(), Some("6268"));
    assert_eq!(coded.to_text(), paired.to_text());
    let read = Credentials::from_text(&coded.to_text()).unwrap();
    assert_eq!(read.code(), None);
    assert_eq!(read, paired);
    assert_eq!(format!("{coded:?}"), format!("{paired:?}"));
}

/// A password comes back from its text, any characters in it, with an id
/// of its own each time; and is never shown in a log.
#[test]
fn a_password_comes_back_from_its_text_and_is_never_shown() {
    for password in ["aaa", "", "a:b c", "пароль 中 😀"] {
        let credentials = Credentials::password(password);
        assert!(credentials.is_password());
        assert_eq!(credentials.digest(), Some(password));
        assert_eq!(credentials.code(), None);
        let text = credentials.to_text();
        assert!(text.starts_with("password:"), "{text}");
        let read = Credentials::from_text(&text).unwrap();
        assert_eq!(read, credentials);
        assert_eq!(read.id(), credentials.id());
        assert_eq!(credentials.clone().with_code("1234"), credentials);
        assert!(!format!("{credentials:?}").contains(&format!("{password:?}")));
    }
    assert_ne!(
        Credentials::password("aaa").id(),
        Credentials::password("aaa").id()
    );
}

#[test]
fn text_that_isnt_a_password_is_none() {
    for text in [
        "password:",
        "password:6964",
        "password:6964:zz",
        "password:6964:616161:00",
        "password:ff:616161",
    ] {
        assert_eq!(Credentials::from_text(text), None, "{text}");
    }
}

/// Each pairing has an id of its own, which its text keeps.
#[test]
fn each_pairing_has_an_id_of_its_own() {
    let mut accessory = Accessory::new("AA:BB:CC:DD:EE:FF", "1234");
    let first = pair(&mut accessory, "1234").unwrap();
    let again = pair(&mut accessory, "1234").unwrap();
    assert_ne!(first.id(), again.id());
    assert!(!first.id().is_empty());
    let read = Credentials::from_text(&first.to_text()).unwrap();
    assert_eq!(read.id(), first.id());
}
