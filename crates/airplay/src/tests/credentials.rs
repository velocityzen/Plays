use pairing::{Accessory, Identity, Setup};

use super::*;

/// What pairing with a receiver that takes `pin` leaves.
fn pair(pin: &str) -> Credentials {
    let mut accessory = Accessory::new(Identity::new("AA:BB:CC:DD:EE:FF"), Vec::new());
    accessory.keep_pin(pin);
    let mut setup = Setup::new(pin);
    let (m2, _) = accessory.setup(&setup.m1()).unwrap();
    let (m4, _) = accessory.setup(&setup.m3(&m2).unwrap()).unwrap();
    setup.m4(&m4).unwrap();
    let (m6, _) = accessory.setup(&setup.m5().unwrap()).unwrap();
    Credentials::paired(setup.m6(&m6).unwrap())
}

#[test]
fn credentials_come_back_from_their_text() {
    let credentials = pair("1234");
    let text = credentials.to_text();
    assert_eq!(Credentials::from_text(&text), Some(credentials));
    assert_eq!(Credentials::from_text("ab:cd"), None);
    assert_eq!(Credentials::from_text(&format!("{text}:00")), None);
}

/// The code a receiver showed goes with the credentials while they're held,
/// and is never kept as text, nor shown in a log.
#[test]
fn the_code_a_receiver_showed_is_never_kept_as_text_nor_shown() {
    let paired = pair("1234");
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
    let first = pair("1234");
    let again = pair("1234");
    assert_ne!(first.id(), again.id());
    assert!(!first.id().is_empty());
    let read = Credentials::from_text(&first.to_text()).unwrap();
    assert_eq!(read.id(), first.id());
}
