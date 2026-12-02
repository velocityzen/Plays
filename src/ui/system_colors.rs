//! macOS's own colors, read from AppKit: the window background, label and
//! separator colors, the user's accent color and the system red.

pub use os::palette;

#[cfg(target_os = "macos")]
#[path = "system_colors+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "system_colors+linux.rs"]
mod os;
