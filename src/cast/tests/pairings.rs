use std::collections::HashMap;
use std::time::{Duration, Instant};

use airplay::PinPairing;
use airplay::fake::{FakeReceiver, Kind};

use super::*;

/// A keychain of the tests' own, which may refuse to keep anything.
#[derive(Default)]
struct TestKeys {
    kept: Mutex<HashMap<String, String>>,
    refusing: bool,
}

impl TestKeys {
    fn refusing() -> Arc<Self> {
        Arc::new(Self {
            refusing: true,
            ..Self::default()
        })
    }

    fn accounts(&self) -> Vec<String> {
        let mut accounts: Vec<_> = self.kept.lock().keys().cloned().collect();
        accounts.sort();
        accounts
    }

    /// Till `accounts` are those kept, as they're let go of off the
    /// thread.
    fn wait_for(&self, accounts: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.accounts() != accounts {
            assert!(Instant::now() < deadline, "{:?}", self.accounts());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Keys for TestKeys {
    fn get(&self, account: &str) -> Result<Option<String>, keychain::Error> {
        Ok(self.kept.lock().get(account).cloned())
    }

    fn set(&self, account: &str, _: &str, secret: &str) -> Result<(), keychain::Error> {
        if self.refusing {
            return Err(keychain::Error::new("the keychain is locked"));
        }
        self.kept
            .lock()
            .insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), keychain::Error> {
        self.kept.lock().remove(account);
        Ok(())
    }
}

/// Credentials from pairing with a fake TV.
fn credentials() -> Credentials {
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    PinPairing::start(&tv.device())
        .and_then(|pairing| pairing.finish("1234"))
        .expect("paired with the fake")
}

#[test]
fn pairings_are_saved_in_the_apps_folder_and_read_back() {
    let folder = Folder::for_test("airplay-pairings");
    let credentials = credentials();
    let pairings = Pairings::load(&folder, None);
    let sender = pairings.sender();
    assert_eq!(sender.name, "Plays");
    pairings.keep("TV2", "Bedroom", &credentials);
    pairings.keep("TV1", "living room", &credentials);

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
    Pairings::load(&folder, None).keep("TV1", "Living Room", &credentials());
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
fn a_broken_file_is_no_pairings_and_is_saved_over() {
    let folder = Folder::for_test("airplay-pairings-broken");
    let path = folder.file(FILE).unwrap();
    files::write_whole(&path, b"{ \"receivers\": ").unwrap();
    let pairings = Pairings::load(&folder, None);
    assert!(pairings.paired().is_empty());
    pairings.keep("TV1", "Den", &credentials());
    assert_eq!(Pairings::load(&folder, None).paired().len(), 1);
}

#[test]
fn without_a_folder_they_are_kept_while_the_app_runs() {
    let pairings = Pairings::load(&Folder::default(), None);
    let id = pairings.sender().id;
    assert_eq!(pairings.sender().id, id);
    pairings.keep("TV1", "Den", &credentials());
    assert!(pairings.credentials("TV1").is_some());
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
    pairings.keep("TV1", "Den", &credentials);
    assert_eq!(keys.accounts(), [credentials.id()]);
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(!file.contains(&secret_of(&credentials)), "{file}");
    assert!(file.contains("Den"), "{file}");

    let again = Pairings::load(&folder, Some(keys.clone()));
    assert_eq!(again.credentials("TV1"), Some(credentials));
    assert_eq!(again.paired(), [("TV1".to_owned(), "Den".to_owned())]);
}

/// A receiver forgotten, or paired with again, lets go of what the
/// keychain kept for it, not of what's kept since.
#[test]
fn what_the_keychain_kept_for_a_pairing_goes_with_it() {
    let folder = Folder::for_test("airplay-pairings-keychain-gone");
    let keys = Arc::new(TestKeys::default());
    let pairings = Pairings::load(&folder, Some(keys.clone()));
    let first = credentials();
    let again = credentials();
    let other = credentials();
    pairings.keep("TV1", "Den", &first);
    pairings.keep("TV2", "Bedroom", &other);
    pairings.keep("TV1", "Den", &again);
    let mut kept = [again.id(), other.id()];
    kept.sort_unstable();
    keys.wait_for(&kept);
    assert_eq!(pairings.credentials("TV1"), Some(again.clone()));
    // The same pairing kept again keeps it, as forgetting another shows.
    pairings.keep("TV2", "Bedroom", &other);

    pairings.forget("TV1");
    keys.wait_for(&[other.id()]);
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
    pairings.keep("TV1", "Den", &credentials);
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
    pairings.keep("TV1", "Den", &credentials());
    assert_eq!(Pairings::load(&folder, None).credentials("TV1"), None);
    keys.kept.lock().clear();
    assert_eq!(pairings.credentials("TV1"), None);
    assert_eq!(pairings.paired().len(), 1);
}
