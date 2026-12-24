//! Asking for what to play by its address: the URLs of streams, and the
//! paths of files and folders. `split` finds each address in what's typed
//! or pasted, `AddressForm` is the field that takes them, and
//! `AddressSheet` the form in a sheet over a window: Open URL's, and the
//! playlist window's Add URLs.

#[allow(clippy::module_inception)]
mod addresses;
mod form_view;
mod sheet_view;

pub use addresses::sources;
pub use form_view::{AddressEvent, bind_keys};
pub use sheet_view::{AddressSheet, Purpose};
