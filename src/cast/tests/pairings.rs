use std::collections::HashMap;
use std::fs;

use airplay::PinPairing;
use airplay::fake::{FakeReceiver, Kind};

use super::*;

/// A keychain of the tests' own, which may refuse to keep anything.
#[derive(Default)]
pub(crate) struct TestKeys {
    pub(crate) kept: Mutex<HashMap<String, String>>,
    /// What each is called in the keychain.
    pub(crate) labels: Mutex<HashMap<String, String>>,
    refusing: bool,
    /// Whether it gives nothing while it's set, as one that's locked.
    pub(crate) locked: Mutex<bool>,
    /// Where a delete stops, once it's noted the thread it's on.
    deleting: Mutex<Option<Arc<crate::testing::Gate>>>,
    deleted_on: Mutex<Option<std::thread::ThreadId>>,
}

impl TestKeys {
    pub(crate) fn refusing() -> Arc<Self> {
        Arc::new(Self {
            refusing: true,
            ..Self::default()
        })
    }

    pub(crate) fn accounts(&self) -> Vec<String> {
        let mut accounts: Vec<_> = self.kept.lock().keys().cloned().collect();
        accounts.sort();
        accounts
    }
}

impl Keys for TestKeys {
    fn get(&self, account: &str) -> Result<Option<String>, keychain::Error> {
        if *self.locked.lock() {
            return Err(keychain::Error::new("the keychain is locked"));
        }
        Ok(self.kept.lock().get(account).cloned())
    }

    fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), keychain::Error> {
        if self.refusing {
            return Err(keychain::Error::new("the keychain is locked"));
        }
        self.labels
            .lock()
            .insert(account.to_owned(), label.to_owned());
        self.kept
            .lock()
            .insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), keychain::Error> {
        self.kept.lock().remove(account);
        *self.deleted_on.lock() = Some(std::thread::current().id());
        let gate = self.deleting.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
        Ok(())
    }
}

/// What pairing with a fake TV left, with the code it showed.
fn paired() -> Credentials {
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    PinPairing::start(&tv.device())
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired with the fake")
}

/// Credentials from pairing with a fake TV, as they're read back: without
/// the code it showed.
fn credentials() -> Credentials {
    Credentials::from_text(&paired().to_text()).unwrap()
}

#[test]
fn pairings_are_saved_in_the_apps_folder_and_read_back() {
    let folder = Folder::for_test("airplay-pairings");
    let credentials = credentials();
    let pairings = Pairings::load(&folder, None);
    let sender = pairings.sender();
    assert_eq!(sender.name, "Plays");
    pairings.keep("TV2", "Bedroom", Said::default(), &credentials);
    pairings.keep("TV1", "living room", Said::default(), &credentials);

    let again = Pairings::load(&folder, None);
    assert_eq!(again.sender().id, sender.id, "known again by the same id");
    assert_eq!(again.credentials("TV1"), Some(credentials.clone()));
    assert_eq!(again.credentials("TV3"), None);
    assert_eq!(
        again.paired(),
        [
            ("TV2".to_owned(), "Bedroom".to_owned()),
            ("TV1".to_owned(), "living room".to_owned())
        ],
        "by name"
    );

    again.forget("TV2");
    let after = Pairings::load(&folder, None);
    assert_eq!(after.credentials("TV2"), None);
    assert_eq!(after.paired().len(), 1);
}

#[gpui::test]
fn a_receiver_forgotten_is_saved_off_the_ui_thread_for_its_owner_alone(
    cx: &mut gpui::TestAppContext,
) {
    let folder = Folder::for_test("airplay-pairings-soon");
    let path = folder.file(FILE).unwrap();
    Pairings::load(&folder, None).keep("TV1", "Living Room", Said::default(), &credentials());
    let pairings = cx.update(|cx| Pairings::load(&folder, None).saved_by(Saver::of(cx)));
    assert_eq!(pairings.paired().len(), 1);
    fs::remove_file(&path).unwrap();
    pairings.forget("TV1");
    assert!(pairings.paired().is_empty(), "forgotten at once");
    assert!(!path.exists(), "saved off the UI thread");
    cx.run_until_parked();
    assert!(path.exists());
    assert!(Pairings::load(&folder, None).paired().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_broken_file_is_no_pairings_and_is_kept_aside() {
    let folder = Folder::for_test("airplay-pairings-broken");
    let path = folder.file(FILE).unwrap();
    files::write_whole(&path, b"{ \"receivers\": ").unwrap();
    let pairings = Pairings::load(&folder, None);
    assert!(pairings.paired().is_empty());
    pairings.keep("TV1", "Den", Said::default(), &credentials());
    assert_eq!(Pairings::load(&folder, None).paired().len(), 1);
    let aside = files::with_suffix(&path, ".bad");
    assert_eq!(fs::read(aside).unwrap(), b"{ \"receivers\": ");
}

#[test]
fn without_a_folder_they_are_kept_while_the_app_runs() {
    let pairings = Pairings::load(&Folder::default(), None);
    let id = pairings.sender().id;
    assert_eq!(pairings.sender().id, id);
    pairings.keep("TV1", "Den", Said::default(), &credentials());
    assert!(pairings.credentials("TV1").is_some());
}

/// The code a receiver showed goes with its credentials while the app runs,
/// and goes with the receiver forgotten or paired with again.
#[test]
fn the_code_a_receiver_showed_is_kept_while_the_app_runs() {
    let folder = Folder::for_test("airplay-pairings-codes");
    let pairings = Pairings::load(&folder, None);
    let paired = paired();
    assert_eq!(paired.code(), Some("1234"));
    pairings.keep("TV1", "Den", Said::default(), &paired);
    pairings.keep("TV2", "Bedroom", Said::default(), &paired);
    assert_eq!(pairings.credentials("TV1"), Some(paired.clone()));
    let read = Pairings::load(&folder, None).credentials("TV1").unwrap();
    assert_eq!(read.code(), None, "not saved");

    let without = Credentials::from_text(&paired.to_text()).unwrap();
    pairings.keep("TV1", "Den", Said::default(), &without);
    assert_eq!(pairings.credentials("TV1"), Some(without.clone()));
    pairings.forget("TV2");
    pairings.keep("TV2", "Bedroom", Said::default(), &without);
    assert_eq!(pairings.credentials("TV2"), Some(without));
}

/// The key Plays proves itself with, in its credentials' text.
fn secret_of(credentials: &Credentials) -> String {
    credentials.to_text().split(':').nth(1).unwrap().to_owned()
}

/// Credentials are kept in the keychain, as the pairing's own id, not in
/// the file, and read back from there.
#[test]
fn credentials_are_kept_in_the_keychain_not_the_file() {
    let folder = Folder::for_test("airplay-pairings-keychain");
    let keys = Arc::new(TestKeys::default());
    let credentials = credentials();
    let pairings = Pairings::load(&folder, Some(keys.clone()));
    pairings.keep("TV1", "Den", Said::default(), &credentials);
    assert_eq!(keys.accounts(), [credentials.id()]);
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(!file.contains(&secret_of(&credentials)), "{file}");
    assert!(file.contains("Den"), "{file}");

    let again = Pairings::load(&folder, Some(keys.clone()));
    assert_eq!(again.credentials("TV1"), Some(credentials));
    assert_eq!(again.paired(), [("TV1".to_owned(), "Den".to_owned())]);
}

/// A password is kept in the keychain, called so, never in the file, and
/// goes with the receiver; where the keychain won't keep it, the file does.
#[test]
fn a_password_is_kept_in_the_keychain_and_goes_with_the_receiver() {
    let folder = Folder::for_test("airplay-pairings-password");
    let keys = Arc::new(TestKeys::default());
    let password = Credentials::password("secret words");
    let pairings = Pairings::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    pairings.keep("TV1", "Den", Said::default(), &password);
    assert_eq!(keys.accounts(), [password.id()]);
    assert_eq!(
        keys.labels.lock().get(password.id()).map(String::as_str),
        Some("Plays: AirPlay password for Den")
    );
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    // "secret words", as its text has it.
    assert!(!file.contains("73656372657420776f726473"), "{file}");
    let again = Pairings::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    assert_eq!(again.credentials("TV1"), Some(password.clone()));
    again.forget("TV1");
    assert!(keys.accounts().is_empty());

    let refused = Folder::for_test("airplay-pairings-password-file");
    Pairings::load(&refused, Some(TestKeys::refusing())).keep(
        "TV1",
        "Den",
        Said::default(),
        &password,
    );
    let read = Pairings::load(&refused, None);
    assert_eq!(read.credentials("TV1"), Some(password));
}

/// What each receiver asks for, its PIN or its password, is kept with it
/// in the file, so it's known without the keychain, after a restart too.
#[test]
fn what_a_receiver_asks_for_is_kept_with_it() {
    let folder = Folder::for_test("airplay-pairings-asks");
    let keys = Arc::new(TestKeys::default());
    let pairings = Pairings::load(&folder, Some(keys.clone()));
    pairings.keep("TV1", "Den", Said::default(), &credentials());
    pairings.keep(
        "TV2",
        "Bedroom",
        Said::default(),
        &Credentials::password("aaa"),
    );
    let asks = |pairings: &Pairings| ["TV1", "TV2", "TV3"].map(|id| pairings.asks(id));
    assert_eq!(asks(&pairings), [Asks::Pin, Asks::Password, Asks::Pin]);
    let again = Pairings::load(&folder, Some(TestKeys::refusing()));
    assert_eq!(asks(&again), [Asks::Pin, Asks::Password, Asks::Pin]);

    again.keep("TV2", "Bedroom", Said::default(), &credentials());
    assert_eq!(again.asks("TV2"), Asks::Pin, "paired with since");
}

/// A receiver forgotten, or paired with again, lets go of what the
/// keychain kept for it, not of what's kept since.
#[test]
fn what_the_keychain_kept_for_a_pairing_goes_with_it() {
    let folder = Folder::for_test("airplay-pairings-keychain-gone");
    let keys = Arc::new(TestKeys::default());
    let pairings = Pairings::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    let first = credentials();
    let again = credentials();
    let other = credentials();
    pairings.keep("TV1", "Den", Said::default(), &first);
    pairings.keep("TV2", "Bedroom", Said::default(), &other);
    pairings.keep("TV1", "Den", Said::default(), &again);
    let mut kept = [again.id(), other.id()];
    kept.sort_unstable();
    assert_eq!(keys.accounts(), kept, "the first let go of at once");
    assert_eq!(pairings.credentials("TV1"), Some(again.clone()));
    // The same pairing kept again keeps it, as forgetting another shows.
    pairings.keep("TV2", "Bedroom", Said::default(), &other);

    pairings.forget("TV1");
    assert_eq!(keys.accounts(), [other.id()]);
    assert_eq!(pairings.credentials("TV1"), None);
    assert_eq!(pairings.credentials("TV2"), Some(other));
}

/// Where the keychain won't keep them, credentials are kept in the file,
/// as before there was one, and read back from there.
#[test]
fn where_the_keychain_wont_keep_them_they_are_kept_in_the_file() {
    let folder = Folder::for_test("airplay-pairings-keychain-refusing");
    let credentials = credentials();
    let pairings = Pairings::load(&folder, Some(TestKeys::refusing()));
    pairings.keep("TV1", "Den", Said::default(), &credentials);
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(file.contains(&secret_of(&credentials)), "{file}");
    let again = Pairings::load(&folder, Some(TestKeys::refusing()));
    assert_eq!(again.credentials("TV1"), Some(credentials.clone()));
    // Forgotten, with nothing in the keychain to let go of.
    again.forget("TV1");
    assert_eq!(Pairings::load(&folder, None).credentials("TV1"), None);
}

/// Credentials the keychain no longer has, or that are kept in a keychain
/// not used here, as a debug build's, are none: the receiver is paired
/// with again, and still listed till then.
#[test]
fn credentials_the_keychain_doesnt_give_are_none() {
    let folder = Folder::for_test("airplay-pairings-keychain-lost");
    let keys = Arc::new(TestKeys::default());
    let pairings = Pairings::load(&folder, Some(keys.clone()));
    pairings.keep("TV1", "Den", Said::default(), &credentials());
    assert_eq!(Pairings::load(&folder, None).credentials("TV1"), None);
    keys.kept.lock().clear();
    assert_eq!(pairings.credentials("TV1"), None);
    assert_eq!(pairings.paired().len(), 1);
}

/// As the app has it, what the keychain kept is deleted on a thread of its
/// own, as the keychain may ask the user first.
#[test]
fn what_the_keychain_kept_is_deleted_on_a_thread_of_its_own() {
    let folder = Folder::for_test("airplay-pairings-keychain-thread");
    let keys = Arc::new(TestKeys::default());
    let pairings = Pairings::load(&folder, Some(keys.clone()));
    let credentials = credentials();
    pairings.keep("TV1", "Den", Said::default(), &credentials);
    assert_eq!(keys.accounts(), [credentials.id()]);
    let deleted = Arc::new(crate::testing::Gate::default());
    *keys.deleting.lock() = Some(Arc::clone(&deleted));
    pairings.forget("TV1");
    deleted.wait_reached(1);
    assert_ne!(
        *keys.deleted_on.lock(),
        Some(std::thread::current().id()),
        "deleted off this thread"
    );
    deleted.open();
}

/// A password kept without what its receiver said of itself, as before
/// that was kept, isn't given to it: it's asked for again, and kept then
/// with what it says. A pairing goes to it either way.
#[test]
fn a_password_kept_without_what_its_receiver_said_isnt_given_till_kept_again() {
    let tv = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let device = tv.device();
    let folder = Folder::for_test("airplay-pairings-unsaid");
    let password = Credentials::password("aaa");
    let kept = serde_json::json!({ "receivers": { &device.id: {
        "name": "Den",
        "credentials": password.to_text(),
        "password": true,
    } } });
    files::write_whole(&folder.file(FILE).unwrap(), kept.to_string().as_bytes()).unwrap();
    let pairings = Pairings::load(&folder, None);
    assert_eq!(pairings.credentials(&device.id), Some(password.clone()));
    assert_eq!(pairings.credentials_for(&device), None, "asked for again");
    pairings.keep(&device.id, "Den", Said::of(&device), &password);
    assert_eq!(pairings.credentials_for(&device), Some(password));

    let paired = credentials();
    pairings.keep(&device.id, "Den", Said::default(), &paired);
    let mut other = device.clone();
    other.public_key = Some([7; 32]);
    assert_eq!(pairings.credentials_for(&other), Some(paired), "a pairing");
}
