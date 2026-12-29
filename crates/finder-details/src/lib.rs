//! What Finder shows about a video or a song in the section More Info of its
//! Get Info window.
//!
//! Finder takes the details from Spotlight, which gets them in one of two ways:
//!
//! - The Spotlight importer of Plays returns the [`attributes`] of the formats
//!   that macOS cannot read, such as MKV.
//! - macOS reads MP4, QuickTime, 3GP and MPEG files itself and never asks another
//!   importer. [`store`] writes the details of such a file into the extended
//!   attributes of the file, where Spotlight finds them too.
//!
//! The crate is empty on other systems.

#[cfg(target_os = "macos")]
mod attributes;
#[cfg(target_os = "macos")]
#[path = "store+macos.rs"]
mod store;

#[cfg(target_os = "macos")]
pub use attributes::{Attribute, Value, attributes};
#[cfg(target_os = "macos")]
pub use store::{Stored, can_store, store};
