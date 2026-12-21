use security_framework::item::{ItemClass, ItemSearchOptions};

use crate::Keychain;

/// The label Keychain Access shows `account` kept as.
fn label(service: &str, account: &str) -> Option<String> {
    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(service)
        .account(account)
        .load_attributes(true)
        .search()
        .ok()?;
    found.first()?.simplify_dict()?.remove("labl")
}

/// What's kept as an account, deleted however the test ends.
struct Kept<'a>(&'a Keychain, &'a str);

impl Drop for Kept<'_> {
    fn drop(&mut self) {
        let _ = self.0.delete(self.1);
    }
}

/// A secret is shown in Keychain Access as the label it's kept with, and
/// what's kept again, as it's labelled since.
#[test]
fn a_secret_is_shown_as_its_label() {
    let service = "Plays tests";
    let account = format!("labelled {}", std::process::id());
    let keychain = Keychain::new(service);
    if let Err(err) = keychain.set(&account, "Plays: a test", "secret") {
        test_skipped::skip(
            test_skipped::Need::Keychain,
            &format!("can't keep a secret: {err}"),
        );
        return;
    }
    let kept = Kept(&keychain, &account);
    assert_eq!(label(service, &account).as_deref(), Some("Plays: a test"));
    keychain
        .set(&account, "Plays: a test, again", "again")
        .unwrap();
    assert_eq!(
        label(service, &account).as_deref(),
        Some("Plays: a test, again")
    );
    assert_eq!(keychain.get(&account), Ok(Some("again".into())));
    drop(kept);
    assert_eq!(label(service, &account), None, "deleted");
}
