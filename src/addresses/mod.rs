//! The sheet that asks for the addresses of files and streams: URLs, and paths
//! of files and folders.
//!
//! A player window shows it for Open URLs, and a playlist window shows it for
//! Add URLs.
//!
//! [`sources`] reads the addresses in a text. [`AddressSheet`] shows a form
//! over a window, in which the user types them.

#[allow(clippy::module_inception)]
mod addresses;
mod form_view;
mod sheet_view;

pub use addresses::sources;
pub use form_view::{AddressEvent, bind_keys};
pub use sheet_view::{AddressSheet, Purpose};
