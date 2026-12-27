//! The colors of macOS, read from AppKit.
//!
//! These are the colors for the window background, labels and separators, the
//! accent color of the user, and the system red.

pub use os::palette;

#[cfg(target_os = "macos")]
#[path = "system_colors+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "system_colors+linux.rs"]
mod os;
