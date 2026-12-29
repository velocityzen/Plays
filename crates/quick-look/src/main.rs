//! The Quick Look extension of Plays.
//!
//! Finder shows a preview of a file when you press the space key. macOS runs
//! this program for the formats in its list, and the preview plays them with
//! the engine of Plays. `script/bundle-macos` puts the program into
//! `Plays.app`, with the list of the formats.
//!
//! macOS runs the program in a sandbox. It can only read the previewed file,
//! and it has no access to the settings and the data of Plays.

#[cfg(target_os = "macos")]
mod badge;
#[cfg(target_os = "macos")]
#[path = "controller+macos.rs"]
mod controller;
#[cfg(target_os = "macos")]
mod controls;
#[cfg(target_os = "macos")]
mod layout;
#[cfg(target_os = "macos")]
mod menus;
#[cfg(target_os = "macos")]
#[path = "overlay+macos.rs"]
mod overlay;
#[cfg(target_os = "macos")]
#[path = "panel+macos.rs"]
mod panel;
#[cfg(target_os = "macos")]
#[path = "popup+macos.rs"]
mod popup;
#[cfg(target_os = "macos")]
mod preview;
#[cfg(target_os = "macos")]
mod sound;
#[cfg(target_os = "macos")]
#[path = "view+macos.rs"]
mod view;
#[cfg(target_os = "macos")]
mod volume;

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    controller::run()
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("quick-look is an extension for macOS only");
    std::process::ExitCode::FAILURE
}
