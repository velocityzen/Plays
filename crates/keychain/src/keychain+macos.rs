//! macOS's keychain: each secret a generic password, its service and
//! account the keychain's own.

use core_foundation::data::CFData;
use security_framework::item::{
    self, ItemClass, ItemSearchOptions, ItemUpdateOptions, ItemUpdateValue,
};
use security_framework::passwords::{self, PasswordOptions};

use crate::Error;

/// errSecItemNotFound.
const NOT_FOUND: i32 = -25300;

pub(crate) fn get(service: &str, account: &str) -> Result<Option<String>, Error> {
    match passwords::generic_password(PasswordOptions::new_generic_password(service, account)) {
        Ok(secret) => String::from_utf8(secret)
            .map(Some)
            .map_err(|_| Error::new("what's kept isn't text")),
        Err(err) if err.code() == NOT_FOUND => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// What's kept replaced, its label with it, or else added: replacing by
/// the label too, as `set_generic_password_options` does, finds nothing
/// kept with another.
pub(crate) fn set(service: &str, account: &str, label: &str, secret: &str) -> Result<(), Error> {
    let mut kept = ItemSearchOptions::new();
    kept.class(ItemClass::generic_password())
        .service(service)
        .account(account);
    let mut update = ItemUpdateOptions::new();
    update
        .set_value(ItemUpdateValue::Data(CFData::from_buffer(
            secret.as_bytes(),
        )))
        .set_label(label);
    match item::update_item(&kept, &update) {
        Err(err) if err.code() == NOT_FOUND => {
            let mut options = PasswordOptions::new_generic_password(service, account);
            options.set_label(label);
            Ok(passwords::set_generic_password_options(
                secret.as_bytes(),
                options,
            )?)
        }
        updated => Ok(updated?),
    }
}

pub(crate) fn delete(service: &str, account: &str) -> Result<(), Error> {
    match passwords::delete_generic_password(service, account) {
        Err(err) if err.code() != NOT_FOUND => Err(err.into()),
        _ => Ok(()),
    }
}

impl From<security_framework::base::Error> for Error {
    fn from(err: security_framework::base::Error) -> Self {
        Self::new(format!("the keychain: {err}"))
    }
}

#[cfg(test)]
#[path = "tests/keychain+macos.rs"]
mod tests;
