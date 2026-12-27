//! The layer into which the server draws subtitles.
//!
//! The layer has the size of the frames, or of the picture if the frame has
//! black borders. The server draws into it only when the subtitles change, and
//! blends it into each frame while they show. This happens on the GPU on
//! macOS, and on the CPU on other systems.

use std::sync::Arc;

use subtitles::Showing;
use subtitles::typeset::Typeset;

#[cfg(target_os = "macos")]
#[path = "layer+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "layer+linux.rs"]
mod os;

pub(crate) use os::Layer;

/// Frames, and what the CPU blends into them, to test a layer blended on
/// the GPU against.
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[path = "tests/layer.rs"]
pub(crate) mod tests;
#[cfg(target_os = "macos")]
pub(crate) use os::{Blend, Frames, Over};

/// What a layer holds: a display set's images, by the set's id, or text
/// showing.
#[derive(Clone)]
pub(crate) enum Drawn {
    Set(u64),
    Text(Showing),
}

impl Drawn {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Set(one), Self::Set(other)) => one == other,
            (Self::Text(one), Self::Text(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

/// Text to draw: what shows, and what lays it out and draws it as the app
/// does, on the picture the frames show.
pub(crate) struct Text<'a> {
    pub showing: Showing,
    pub typeset: &'a mut dyn Typeset,
}
