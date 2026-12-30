//! The Quick Look extensions of Plays.
//!
//! Finder shows a preview of a file when you press the space key. macOS runs
//! an extension for the formats in its list, and the preview plays them with
//! the engine of Plays.
//!
//! `Plays.app` has several extensions: one for the formats that macOS cannot
//! preview well, and one for each sound format that Plays previews only as its
//! default player. All of them load this library, and their program is `main.c`.
//! `script/bundle-macos` puts them into the app.
//!
//! macOS runs an extension in a sandbox. It can only read the previewed file,
//! and it has no access to the settings and the data of Plays.

#![cfg(target_os = "macos")]

mod badge;
#[path = "controller+macos.rs"]
mod controller;
mod controls;
mod layout;
mod menus;
#[path = "overlay+macos.rs"]
mod overlay;
#[path = "panel+macos.rs"]
mod panel;
#[path = "popup+macos.rs"]
mod popup;
mod preview;
mod sound;
#[path = "view+macos.rs"]
mod view;
mod volume;
