use super::*;
use crate::controller::{Paired, Setup, Verify};
use crate::crypto::message_nonce;

/// Pair-setup with `pin`, as far as it goes.
fn pair(accessory: &mut Accessory, pin: &str) -> Result<(Paired, Outcome)> {
    let mut setup = Setup::new(pin);
    let (m2, _) = accessory.setup(&setup.m1())?;
    let (m4, _) = accessory.setup(&setup.m3(&m2)?)?;
    setup.m4(&m4)?;
    let (m6, outcome) = accessory.setup(&setup.m5()?)?;
    Ok((setup.m6(&m6)?, outcome))
}

/// Pair-verify of `paired` on a connection of its own: the secret, or why
/// not.
fn verify(accessory: &Accessory, paired: &Paired) -> Result<([u8; 32], Outcome)> {
    let mut verify = Verify::new(paired);
    let mut verifying = Verifying::default();
    let (m2, _) = accessory.verify(&mut verifying, &verify.m1())?;
    let (m4, outcome) = accessory.verify(&mut verifying, &verify.m3(&m2)?)?;
    Ok((verify.m4(&m4)?, outcome))
}

fn new(id: &str) -> Accessory {
    Accessory::new(Identity::new(id), Vec::new())
}

#[test]
fn a_pin_offered_pairs_once_and_the_controller_is_kept() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    assert!(accessory.has_pin());
    let (paired, outcome) = pair(&mut accessory, "2468").unwrap();
    let Outcome::Paired(controller) = outcome else {
        panic!("not paired: {outcome:?}");
    };
    assert_eq!(controller.id, paired.id);
    assert_eq!(accessory.paired(), [controller]);
    assert!(!accessory.has_pin(), "spent");

    let (secret, outcome) = verify(&accessory, &paired).unwrap();
    assert_eq!(
        outcome,
        Outcome::Secret {
            secret: secret.to_vec(),
            controller: Some(paired.id.clone()),
        }
    );

    let err = pair(&mut accessory, "2468").unwrap_err();
    assert_eq!(err, Error::pairing("it isn't taking pairings"));
}

#[test]
fn a_wrong_pin_spends_the_pin_so_the_right_one_after_it_is_refused() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    assert_eq!(pair(&mut accessory, "1111").unwrap_err(), Error::WrongPin);
    assert!(!accessory.has_pin());
    assert_eq!(
        pair(&mut accessory, "2468").unwrap_err(),
        Error::pairing("it isn't taking pairings")
    );
    assert!(accessory.paired().is_empty());

    accessory.offer_pin("1357");
    assert!(pair(&mut accessory, "1357").is_ok(), "a new PIN pairs");
}

#[test]
fn with_no_pin_shown_pair_setup_is_refused() {
    let mut accessory = new("receiver");
    assert_eq!(
        pair(&mut accessory, "0000").unwrap_err(),
        Error::pairing("it isn't taking pairings")
    );
    accessory.offer_pin("2468");
    accessory.withdraw_pin();
    assert_eq!(
        pair(&mut accessory, "2468").unwrap_err(),
        Error::pairing("it isn't taking pairings")
    );
}

/// The PIN taken is the one to show: a kept one through wrong tries, an
/// offered one till it's tried, and none once withdrawn.
#[test]
fn the_pin_taken_is_shown_till_spent_or_withdrawn() {
    let mut accessory = new("receiver");
    assert_eq!(accessory.pin(), None, "none offered yet");

    accessory.keep_pin("1234");
    assert_eq!(pair(&mut accessory, "0000").unwrap_err(), Error::WrongPin);
    assert_eq!(accessory.pin(), Some("1234"), "kept through a wrong try");

    accessory.offer_pin("2468");
    assert_eq!(accessory.pin(), Some("2468"));
    assert_eq!(pair(&mut accessory, "0000").unwrap_err(), Error::WrongPin);
    assert_eq!(accessory.pin(), None, "spent on its one try");

    accessory.keep_pin("1357");
    accessory.withdraw_pin();
    assert_eq!(accessory.pin(), None);
}

/// Transient pairing gives a session to anyone who knows its PIN, so it's
/// refused unless it was asked for.
#[test]
fn transient_pairing_is_refused_unless_taken() {
    let mut accessory = new("receiver");
    accessory.offer_pin("3939");
    let setup = Setup::transient("3939");
    let (m2, outcome) = accessory.setup(&setup.m1()).unwrap();
    assert_eq!(outcome, Outcome::Going);
    let refused = Tlv::decode(&m2).unwrap();
    assert_eq!(refused.get(Tag::Error), Some(&[code::UNAVAILABLE][..]));
    assert!(accessory.has_pin(), "the PIN shown isn't spent on it");
}

#[test]
fn a_pin_kept_pairs_as_often_as_its_tried() {
    let mut accessory = new("tv");
    accessory.keep_pin("1234");
    assert_eq!(pair(&mut accessory, "4321").unwrap_err(), Error::WrongPin);
    pair(&mut accessory, "1234").unwrap();
    pair(&mut accessory, "1234").unwrap();
    assert_eq!(accessory.paired().len(), 2);
}

#[test]
fn a_controller_forgotten_is_refused_by_pair_verify() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let (paired, _) = pair(&mut accessory, "2468").unwrap();
    assert!(accessory.forget(&paired.id));
    assert!(!accessory.forget(&paired.id), "only once");
    let err = verify(&accessory, &paired).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

/// What's kept of an accessory, its identity and who it paired with, makes
/// it again: those paired with before verify with it.
#[test]
fn an_accessory_made_again_from_what_it_kept_verifies_those_it_paired() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let (paired, _) = pair(&mut accessory, "2468").unwrap();
    let identity = Identity::from_secret("receiver", accessory.identity().secret());
    assert_eq!(identity.public(), accessory.identity().public());
    let again = Accessory::new(identity, accessory.paired().to_vec());
    assert!(verify(&again, &paired).is_ok());

    let stranger = Accessory::new(Identity::new("receiver"), accessory.paired().to_vec());
    let err = verify(&stranger, &paired).unwrap_err();
    assert!(matches!(err, Error::Unproven(_)), "another key: {err}");
}

/// One that keeps who it's paired with itself pairs and verifies without
/// an accessory: by the key it has for the id a controller names, looked
/// up once that's proven to be said by whoever it speaks with.
#[test]
fn a_controller_verifies_by_the_key_its_id_is_looked_up_by() {
    let identity = Identity::new("receiver");
    let mut pins = PinSetup::default();
    pins.offer_pin("2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = pins.setup(&identity, &setup.m1()).unwrap();
    let (m4, _) = pins.setup(&identity, &setup.m3(&m2).unwrap()).unwrap();
    setup.m4(&m4).unwrap();
    let (m6, outcome) = pins.setup(&identity, &setup.m5().unwrap()).unwrap();
    let paired = setup.m6(&m6).unwrap();
    let Outcome::Paired(controller) = outcome else {
        panic!("not paired: {outcome:?}");
    };
    assert!(!pins.has_pin(), "spent");

    let verify = |key: Option<[u8; 32]>| {
        let mut asked = Vec::new();
        let mut look = |id: &str| {
            asked.push(id.to_owned());
            key
        };
        let mut verify = Verify::new(&paired);
        let mut verifying = Verifying::default();
        let (m2, _) = identity
            .verify(&mut verifying, &verify.m1(), &mut look)
            .unwrap();
        let (m4, _) = identity
            .verify(&mut verifying, &verify.m3(&m2).unwrap(), &mut look)
            .unwrap();
        (verify.m4(&m4).map(drop), asked)
    };
    let named = vec![paired.id.clone()];
    assert_eq!(verify(Some(controller.key)), (Ok(()), named.clone()));
    let (forgotten, asked) = verify(None);
    assert!(
        matches!(forgotten, Err(Error::Forgotten(_))),
        "{forgotten:?}"
    );
    assert_eq!(asked, named, "asked for once");
    let (anothers, _) = verify(Some(Identity::new("another").public()));
    assert!(matches!(anothers, Err(Error::Forgotten(_))), "{anothers:?}");
}

/// Each connection verifies on its own, however their steps interleave.
#[test]
fn two_connections_verify_at_once() {
    let mut accessory = new("receiver");
    accessory.keep_pin("2468");
    let (first, _) = pair(&mut accessory, "2468").unwrap();
    let (second, _) = pair(&mut accessory, "2468").unwrap();
    let (mut one, mut two) = (Verify::new(&first), Verify::new(&second));
    let (mut on_one, mut on_two) = (Verifying::default(), Verifying::default());
    let (m2_one, _) = accessory.verify(&mut on_one, &one.m1()).unwrap();
    let (m2_two, _) = accessory.verify(&mut on_two, &two.m1()).unwrap();
    let (m4_two, by_two) = accessory
        .verify(&mut on_two, &two.m3(&m2_two).unwrap())
        .unwrap();
    let (m4_one, by_one) = accessory
        .verify(&mut on_one, &one.m3(&m2_one).unwrap())
        .unwrap();
    let (secret_one, secret_two) = (one.m4(&m4_one).unwrap(), two.m4(&m4_two).unwrap());
    assert_ne!(secret_one, secret_two);
    assert!(matches!(by_one, Outcome::Secret { controller: Some(id), .. } if id == first.id));
    assert!(matches!(by_two, Outcome::Secret { controller: Some(id), .. } if id == second.id));
}

#[test]
fn steps_before_their_turn_are_refused() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let m3 = Tlv::new()
        .byte(Tag::State, 3)
        .with(Tag::PublicKey, [1; 384])
        .with(Tag::Proof, [2; 64])
        .encode();
    assert!(matches!(accessory.setup(&m3), Err(Error::Protocol(_))));
    let m5 = Tlv::new()
        .byte(Tag::State, 5)
        .with(Tag::EncryptedData, [3; 40])
        .encode();
    assert!(matches!(accessory.setup(&m5), Err(Error::Protocol(_))));
    assert!(accessory.has_pin(), "nothing tried yet");

    let (m4, outcome) = accessory
        .verify(
            &mut Verifying::default(),
            &Tlv::new().byte(Tag::State, 3).encode(),
        )
        .unwrap();
    assert_eq!(outcome, Outcome::Going);
    assert!(Tlv::decode(&m4).unwrap().get(Tag::Error).is_some());
}

/// M5 that doesn't open, or isn't signed by the key it names, pairs no
/// one, and ends that pair-setup.
#[test]
fn a_controller_that_cant_prove_its_key_isnt_paired() {
    let mut accessory = new("receiver");
    accessory.keep_pin("2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, _) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    setup.m4(&m4).unwrap();
    let forged = Tlv::new()
        .byte(Tag::State, 5)
        .with(Tag::EncryptedData, [7; 120])
        .encode();
    let (m6, outcome) = accessory.setup(&forged).unwrap();
    assert_eq!(outcome, Outcome::Going);
    assert_eq!(setup.m6(&m6).unwrap_err(), Error::WrongPin);
    assert!(accessory.paired().is_empty());
    assert!(
        matches!(
            accessory.setup(&setup.m5().unwrap()),
            Err(Error::Protocol(_))
        ),
        "that pair-setup is over"
    );
}

/// A new PIN starts over what was under way with the one before.
#[test]
fn offering_another_pin_starts_pair_setup_over() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    accessory.offer_pin("1357");
    assert!(matches!(
        accessory.setup(&setup.m3(&m2).unwrap()),
        Err(Error::Protocol(_))
    ));
    assert!(accessory.has_pin(), "the new PIN isn't spent");
    assert!(pair(&mut accessory, "1357").is_ok());
}

#[test]
fn an_identity_is_never_shown_in_a_log_but_its_id() {
    let identity = Identity::new("receiver");
    let shown = format!("{identity:?}");
    assert!(shown.contains("receiver"), "{shown}");
    assert!(!shown.contains("signing"), "{shown}");
}

/// A controller that names one paired, but signs with another key, isn't
/// that one.
#[test]
fn a_controller_naming_one_paired_without_its_key_isnt_verified() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let (mut paired, _) = pair(&mut accessory, "2468").unwrap();
    paired.secret = [9; 32];
    let err = verify(&accessory, &paired).unwrap_err();
    assert!(matches!(err, Error::Forgotten(_)), "{err}");
}

/// M5 that names a key it isn't signed with pairs no one, though it's
/// sealed with the session's key.
#[test]
fn a_controller_whose_key_doesnt_sign_its_m5_isnt_paired() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, _) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    let key = setup.m4(&m4).unwrap();
    let inner = Tlv::new()
        .with(Tag::Identifier, b"someone")
        .with(Tag::PublicKey, Identity::new("someone").public())
        .with(Tag::Signature, [1; 64])
        .encode();
    let encrypt = crypto::derive(&key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
    let m5 = Tlv::new()
        .byte(Tag::State, 5)
        .with(
            Tag::EncryptedData,
            crypto::seal(&encrypt, message_nonce("PS-Msg05"), &[], &inner),
        )
        .encode();
    let (m6, outcome) = accessory.setup(&m5).unwrap();
    assert_eq!(outcome, Outcome::Going);
    assert!(Tlv::decode(&m6).unwrap().get(Tag::Error).is_some());
    assert!(accessory.paired().is_empty());
}

/// A PIN taken back ends the pair-setup it was being tried in.
#[test]
fn a_pin_withdrawn_ends_the_pair_setup_under_way() {
    let mut accessory = new("receiver");
    accessory.offer_pin("2468");
    let mut setup = Setup::new("2468");
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    accessory.withdraw_pin();
    assert!(matches!(
        accessory.setup(&setup.m3(&m2).unwrap()),
        Err(Error::Protocol(_))
    ));
    assert!(accessory.paired().is_empty());
}

/// After a wrong try, the right PIN against the same M2 is refused too:
/// each M2 takes one try, so a PIN kept can't be guessed against it.
#[test]
fn a_wrong_try_ends_the_pair_setup_it_was_in() {
    let mut accessory = new("tv");
    accessory.keep_pin("2468");
    let (mut wrong, mut right) = (Setup::new("1111"), Setup::new("2468"));
    let (m2, _) = accessory.setup(&wrong.m1()).unwrap();
    let (m4, _) = accessory.setup(&wrong.m3(&m2).unwrap()).unwrap();
    assert_eq!(wrong.m4(&m4).unwrap_err(), Error::WrongPin);
    assert!(matches!(
        accessory.setup(&right.m3(&m2).unwrap()),
        Err(Error::Protocol(_))
    ));
    assert!(accessory.paired().is_empty());
}
