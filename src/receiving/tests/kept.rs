use std::fs;

use super::*;
use crate::cast::pairings::tests::TestKeys;

fn sender(n: u8) -> Controller {
    Controller {
        id: format!("SENDER-{n}"),
        key: [n; 32],
    }
}

#[test]
fn its_key_and_the_senders_paired_with_are_kept_in_the_apps_folder() {
    let folder = Folder::for_test("receiving-kept");
    let kept = Kept::load(&folder, None);
    let identity = kept.identity().unwrap();
    kept.keep(&sender(1), None);
    kept.keep(&sender(2), None);

    let again = Kept::load(&folder, None);
    assert_eq!(again.identity().unwrap().secret(), identity.secret());
    assert_eq!(again.identity().unwrap().id(), identity.id());
    assert_eq!(again.senders(), [sender(1), sender(2)]);
    // Its id is the one its advert gives.
    assert_eq!(identity.id(), peers::id_of(&identity.public()));
}

#[test]
fn its_key_is_kept_in_the_keychain_not_the_file() {
    let folder = Folder::for_test("receiving-kept-keychain");
    let keys = Arc::new(TestKeys::default());
    let identity = Kept::load(&folder, Some(keys.clone())).identity().unwrap();
    assert_eq!(keys.accounts(), [ACCOUNT]);
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(!file.contains(&hex(&identity.secret())), "{file}");
    let again = Kept::load(&folder, Some(keys)).identity().unwrap();
    assert_eq!(again.secret(), identity.secret());
}

#[test]
fn where_the_keychain_wont_keep_its_key_the_file_does() {
    let folder = Folder::for_test("receiving-kept-refusing");
    let identity = Kept::load(&folder, Some(TestKeys::refusing()))
        .identity()
        .unwrap();
    let again = Kept::load(&folder, Some(TestKeys::refusing()))
        .identity()
        .unwrap();
    assert_eq!(again.secret(), identity.secret());
}

/// While the keychain doesn't give its key, as a locked one, that and the
/// senders stay kept, for once it does.
#[test]
fn a_keychain_that_fails_loses_no_key_and_no_sender() {
    let folder = Folder::for_test("receiving-kept-locked");
    let keys = Arc::new(TestKeys::default());
    let kept = Kept::load(&folder, Some(keys.clone()));
    let identity = kept.identity().unwrap();
    kept.keep(&sender(1), None);

    *keys.locked.lock() = true;
    let again = Kept::load(&folder, Some(keys.clone()));
    assert_eq!(
        again.identity().err().as_deref(),
        Some("the keychain is locked")
    );
    let without = Kept::load(&folder, None);
    assert!(without.identity().is_err(), "nor where it's not asked");
    for kept in [&again, &without] {
        assert_eq!(kept.senders(), [sender(1)]);
    }

    *keys.locked.lock() = false;
    for kept in [again, Kept::load(&folder, Some(keys))] {
        assert_eq!(kept.identity().unwrap().secret(), identity.secret());
        assert_eq!(kept.senders(), [sender(1)]);
    }
}

/// A key the keychain no longer has, or that is none, is made again, and
/// the senders paired with the one before pair again.
#[test]
fn a_key_lost_is_made_again_and_its_senders_let_go_of() {
    let folder = Folder::for_test("receiving-kept-lost");
    let keys = Arc::new(TestKeys::default());
    let kept = Kept::load(&folder, Some(keys.clone()));
    let identity = kept.identity().unwrap();
    kept.keep(&sender(1), None);
    keys.kept.lock().clear();

    let again = Kept::load(&folder, Some(keys.clone()));
    let other = again.identity().unwrap();
    assert_ne!(other.secret(), identity.secret());
    assert!(again.senders().is_empty());
    assert!(Kept::load(&folder, Some(keys.clone())).senders().is_empty());

    keys.kept.lock().insert(ACCOUNT.into(), "no key".into());
    let last = Kept::load(&folder, Some(keys)).identity().unwrap();
    assert_ne!(last.secret(), other.secret());
}

#[test]
fn a_broken_file_is_nothing_kept_and_is_kept_aside() {
    let folder = Folder::for_test("receiving-kept-broken");
    let path = folder.file(FILE).unwrap();
    crate::files::write_whole(&path, b"{ not json").unwrap();
    let kept = Kept::load(&folder, None);
    assert!(kept.senders().is_empty());
    let identity = kept.identity().unwrap();
    kept.keep(&sender(4), None);
    let again = Kept::load(&folder, None);
    assert_eq!(again.identity().unwrap().secret(), identity.secret());
    assert_eq!(again.senders(), [sender(4)]);
    let aside = crate::files::with_suffix(&path, ".bad");
    assert_eq!(fs::read(aside).unwrap(), b"{ not json");
}

#[test]
fn keys_that_arent_32_bytes_of_hex_are_none() {
    let folder = Folder::for_test("receiving-kept-bad-keys");
    let path = folder.file(FILE).unwrap();
    let text = format!(
        r#"{{"secret": "{}", "senders": {{"a": {{"key": "zz"}}, "b": {{"key": "{}"}}, "c": {{"key": "{}"}}}}}}"#,
        hex(&[1; 31]),
        hex(&[2; 33]),
        hex(&[3; 32])
    );
    crate::files::write_whole(&path, text.as_bytes()).unwrap();
    let kept = Kept::load(&folder, None);
    assert_eq!(
        kept.senders(),
        [Controller {
            id: "c".into(),
            key: [3; 32]
        }]
    );
    // A seed of 31 bytes is none: another is made.
    assert_ne!(kept.identity().unwrap().secret()[..31], [1; 31]);
}

#[test]
fn without_a_folder_nothing_is_written() {
    let kept = Kept::load(&Folder::default(), None);
    let identity = kept.identity().unwrap();
    kept.keep(&sender(5), None);
    assert_eq!(kept.senders(), [sender(5)]);
    assert_eq!(kept.identity().unwrap().secret(), identity.secret());
}

#[test]
fn a_sender_is_listed_by_the_name_it_connected_as_and_forgotten() {
    let folder = Folder::for_test("receiving-kept-named");
    let kept = Kept::load(&folder, None);
    let long = Controller {
        id: "0123456789abcdef".into(),
        key: [3; 32],
    };
    kept.keep(&sender(1), None);
    kept.keep(&sender(2), None);
    kept.keep(&long, None);
    kept.set_sender_name("SENDER-2", "Den");
    kept.set_sender_name("SENDER-9", "Never paired");
    assert_eq!(
        kept.senders_by_name(),
        [
            ("SENDER-2".to_owned(), "Den".to_owned()),
            ("0123456789abcdef".to_owned(), "Plays 01234567".to_owned()),
            ("SENDER-1".to_owned(), "Plays SENDER-1".to_owned()),
        ],
        "by name, one not connected yet by the start of its id"
    );
    assert_eq!(
        Kept::load(&folder, None).senders_by_name(),
        kept.senders_by_name(),
        "its name kept as it connects"
    );
    assert!(kept.forget(&long.id));
    let again = Kept::load(&folder, None);
    assert_eq!(
        again.senders_by_name(),
        kept.senders_by_name(),
        "kept by name"
    );

    assert!(again.forget("SENDER-2"));
    assert!(!again.forget("SENDER-2"), "once");
    assert_eq!(again.senders(), [sender(1)]);
    assert_eq!(Kept::load(&folder, None).senders(), [sender(1)]);
    // Paired again, it's named again as it connects.
    again.keep(&sender(2), None);
    assert_eq!(
        again.senders_by_name()[1],
        ("SENDER-2".to_owned(), "Plays SENDER-2".to_owned())
    );
}

#[test]
fn a_sender_paired_goes_by_the_name_it_said_till_it_connects() {
    let folder = Folder::for_test("receiving-kept-said");
    let kept = Kept::load(&folder, None);
    kept.keep(&sender(1), Some("Den"));
    kept.keep(&sender(2), None);
    let named = |kept: &Kept| -> Vec<String> {
        kept.senders_by_name()
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    };
    assert_eq!(named(&kept), ["Den", "Plays SENDER-2"]);
    assert_eq!(named(&Kept::load(&folder, None)), ["Den", "Plays SENDER-2"]);

    kept.set_sender_name("SENDER-1", "Kitchen");
    assert_eq!(named(&kept), ["Kitchen", "Plays SENDER-2"]);
}
