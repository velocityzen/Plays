use super::*;

/// The tests' own service, apart from Plays'.
const TESTS: &str = "Plays tests";

/// An account of this run's own.
fn account(name: &str) -> String {
    format!("{name} {}", std::process::id())
}

/// What's kept as an account, deleted however the test ends.
struct Kept<'a>(&'a Keychain, &'a str);

impl Drop for Kept<'_> {
    fn drop(&mut self) {
        let _ = self.0.delete(self.1);
    }
}

/// A secret is kept, read back, replaced and deleted, apart from other
/// accounts' and services'. Where the system has no keychain the tests
/// can keep secrets in, or it's locked, it says so.
#[test]
fn a_secret_is_kept_read_back_replaced_and_deleted() {
    let keychain = Keychain::new(TESTS);
    let account = account("kept");
    if let Err(err) = keychain.set(&account, "Plays' tests", "first") {
        test_skipped::skip(
            test_skipped::Need::Keychain,
            &format!("can't keep a secret: {err}"),
        );
        return;
    }
    let _kept = Kept(&keychain, &account);
    assert_eq!(keychain.get(&account), Ok(Some("first".into())));
    keychain.set(&account, "Plays' tests", "second").unwrap();
    assert_eq!(
        keychain.get(&account),
        Ok(Some("second".into())),
        "replaced"
    );
    let other = self::account("other");
    assert_eq!(keychain.get(&other), Ok(None), "another account's");
    let others = Keychain::new(format!("{TESTS}, others"));
    assert_eq!(others.get(&account), Ok(None), "another service's");
    assert_eq!(others.delete(&account), Ok(()), "none of its own to delete");
    assert_eq!(keychain.get(&account), Ok(Some("second".into())));

    keychain.delete(&account).unwrap();
    assert_eq!(keychain.get(&account), Ok(None), "deleted");
    assert_eq!(keychain.delete(&account), Ok(()), "none left to delete");
}
