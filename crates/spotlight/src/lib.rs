//! The Spotlight importer of Plays.
//!
//! Spotlight runs an importer once for each new or changed file, and stores
//! what the importer says about it. The Get Info window of Finder shows this in
//! the section More Info. macOS has no importer of its own for MKV, WebM and
//! many other formats, so Finder shows nothing about them without Plays. The crate
//! `finder-details` has the texts.
//!
//! `script/bundle-macos` puts the library into `Plays.app` as a plug-in, with
//! the list of the formats, and the names and the order of the rows
//! (`resources/macos/schema.xml`).
//!
//! macOS runs the importer in a sandbox. It can only read the file, and not the
//! files next to it.

#[cfg(target_os = "macos")]
#[path = "plugin+macos.rs"]
mod plugin;
