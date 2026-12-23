use std::fs;

use super::*;
use crate::cast::pairings::tests::TestKeys;

/// A pairing, as pairing with another Plays leaves one, `n` telling it
/// from others.
fn pairing(n: u8) -> Paired {
    Paired {
        id: format!("PAIRING-{n}"),
        secret: [n; 32],
        accessory: format!("{n:016x}"),
        accessory_key: [n.wrapping_add(1); 32],
    }
}

#[test]
fn pairings_are_saved_in_the_apps_folder_and_read_back() {
    let folder = Folder::for_test("plays-pairings");
    let pairings = PlaysPairings::load(&folder, None);
    pairings.keep("b", "Studio", &pairing(1));
    pairings.keep("a", "den", &pairing(2));

    let again = PlaysPairings::load(&folder, None);
    assert_eq!(again.paired("a"), Some(pairing(2)));
    assert_eq!(again.paired("b"), Some(pairing(1)));
    assert_eq!(again.paired("c"), None);
    assert_eq!(
        again.receivers(),
        [
            ("a".to_owned(), "den".to_owned()),
            ("b".to_owned(), "Studio".to_owned())
        ],
        "by name"
    );

    again.forget("a");
    let after = PlaysPairings::load(&folder, None);
    assert_eq!(after.paired("a"), None);
    assert_eq!(after.receivers().len(), 1);
}

#[test]
fn a_broken_file_is_no_pairings_and_is_kept_aside() {
    let folder = Folder::for_test("plays-pairings-broken");
    let path = folder.file(FILE).unwrap();
    crate::files::write_whole(&path, b"{ not json").unwrap();
    let pairings = PlaysPairings::load(&folder, None);
    assert!(pairings.receivers().is_empty());
    pairings.keep("a", "Den", &pairing(1));
    assert_eq!(
        PlaysPairings::load(&folder, None).paired("a"),
        Some(pairing(1))
    );
    let aside = crate::files::with_suffix(&path, ".bad");
    assert_eq!(std::fs::read(aside).unwrap(), b"{ not json");
}

#[test]
fn a_pairing_is_kept_in_the_keychain_not_the_file() {
    let folder = Folder::for_test("plays-pairings-keychain");
    let keys = Arc::new(TestKeys::default());
    let pairings = PlaysPairings::load(&folder, Some(keys.clone()));
    pairings.keep("a", "Den", &pairing(7));

    assert_eq!(keys.accounts(), ["PAIRING-7"]);
    assert_eq!(keys.labels.lock()["PAIRING-7"], "Plays: pairing with Den");
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(!file.contains(&hex(&[7; 32])), "{file}");
    let again = PlaysPairings::load(&folder, Some(keys.clone()));
    assert_eq!(again.paired("a"), Some(pairing(7)));
}

#[test]
fn where_the_keychain_wont_keep_it_the_file_does() {
    let folder = Folder::for_test("plays-pairings-keychain-refusing");
    PlaysPairings::load(&folder, Some(TestKeys::refusing())).keep("a", "Den", &pairing(3));
    let again = PlaysPairings::load(&folder, Some(TestKeys::refusing()));
    assert_eq!(again.paired("a"), Some(pairing(3)));
}

/// Paired with again, or forgotten, what the keychain kept for a pairing
/// goes with it, and what's kept since stays.
#[test]
fn what_the_keychain_kept_for_a_pairing_goes_with_it() {
    let folder = Folder::for_test("plays-pairings-keychain-gone");
    let keys = Arc::new(TestKeys::default());
    let pairings = PlaysPairings::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    pairings.keep("a", "Den", &pairing(1));
    pairings.keep("b", "Studio", &pairing(2));
    pairings.keep("a", "Den", &pairing(3));
    assert_eq!(keys.accounts(), ["PAIRING-2", "PAIRING-3"]);
    pairings.forget("a");
    assert_eq!(keys.accounts(), ["PAIRING-2"]);
    pairings.forget("a");
    assert_eq!(keys.accounts(), ["PAIRING-2"]);
}

/// Forgotten and told, a Plays is gone from what's kept at once; what
/// pairing with it left is told, from the keychain or the file, before
/// the keychain lets go of it. One never paired with is told nothing.
#[test]
fn a_plays_forgotten_and_told_is_told_what_pairing_left_then_let_go_of() {
    let folder = Folder::for_test("plays-pairings-forget-telling");
    let keys = Arc::new(TestKeys::default());
    let pairings = PlaysPairings::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    pairings.keep("a", "Den", &pairing(1));
    pairings.keep("b", "Studio", &pairing(2));
    /// Each pairing told, with what the keychain kept as it was.
    type Told = Arc<Mutex<Vec<(Paired, Vec<String>)>>>;
    let told: Told = Arc::new(Mutex::new(Vec::new()));
    let tell = |told: &Told| {
        let (told, keys) = (Arc::clone(told), keys.clone());
        move |paired| told.lock().push((paired, keys.accounts()))
    };
    pairings.forget_telling("a", tell(&told));
    assert_eq!(
        *told.lock(),
        [(
            pairing(1),
            vec!["PAIRING-1".to_owned(), "PAIRING-2".to_owned()]
        )],
        "told while the keychain kept it"
    );
    assert_eq!(keys.accounts(), ["PAIRING-2"]);
    assert_eq!(
        pairings.receivers(),
        [("b".to_owned(), "Studio".to_owned())]
    );
    let read = PlaysPairings::load(&folder, Some(keys.clone()));
    assert_eq!(read.receivers(), [("b".to_owned(), "Studio".to_owned())]);

    told.lock().clear();
    pairings.forget_telling("a", tell(&told));
    assert!(told.lock().is_empty(), "told of one not paired with");

    // Where the keychain wouldn't keep it, the file did.
    let folder = Folder::for_test("plays-pairings-forget-telling-file");
    let pairings =
        PlaysPairings::load(&folder, Some(TestKeys::refusing())).deleting_by(Spawner::Here);
    pairings.keep("c", "Attic", &pairing(3));
    pairings.forget_telling("c", tell(&told));
    assert_eq!(told.lock()[0].0, pairing(3));
    assert!(pairings.receivers().is_empty());
}

/// A pairing the keychain no longer has, or kept in a keychain this build
/// doesn't read, is none: it's paired with again.
#[test]
fn a_pairing_the_keychain_doesnt_give_is_none() {
    let folder = Folder::for_test("plays-pairings-keychain-lost");
    let keys = Arc::new(TestKeys::default());
    PlaysPairings::load(&folder, Some(keys.clone())).keep("a", "Den", &pairing(1));
    assert_eq!(PlaysPairings::load(&folder, None).paired("a"), None);
    keys.kept.lock().clear();
    assert_eq!(PlaysPairings::load(&folder, Some(keys)).paired("a"), None);
}

#[test]
fn a_pairing_is_read_back_as_written_and_nothing_else_is_one() {
    let paired = pairing(9);
    assert_eq!(from_text(&to_text(&paired)), Some(paired.clone()));
    let text = to_text(&paired);
    for broken in [
        String::new(),
        "{}".to_owned(),
        text.replace(&hex(&[9; 32]), "zz"),
        text.replace(&hex(&[10; 32]), &hex(&[10; 31])),
    ] {
        assert_eq!(from_text(&broken), None, "{broken}");
    }
}
