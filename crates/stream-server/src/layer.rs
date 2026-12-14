//! What a cast's subtitles are drawn into before they're blended into its
//! frames: a layer the frames' size, or the picture's where it's fitted in
//! them, bars around it, in their colors, drawn again only when what shows
//! changes, and blended into each frame while it shows. On macOS
//! it's drawn and blended on the GPU (`layer+macos.rs`): text by gpui's
//! renderer, as the player paints it, a display set's images scaled from
//! their indices and palette, and blended into the pixel buffer each frame
//! goes to VideoToolbox in. Elsewhere it's drawn and blended on the CPU
//! (`layer+linux.rs`, `blend`).

use std::sync::Arc;

use gpui::{SharedString, TextSystem, WindowTextSystem};
use subtitles::render::{CueLayout, Places};
use subtitles::{Showing, SubtitleStyle};

use crate::text::Picture;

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

/// Text to draw: what shows, laid out as the app lays it out, on the
/// picture the frames show.
pub(crate) struct Text<'a> {
    pub showing: Showing,
    pub style: &'a SubtitleStyle,
    pub font: &'a SharedString,
    pub picture: &'a Picture,
    /// Where an ASS track's lines that collide went.
    pub places: &'a mut Places,
    pub text_system: &'a WindowTextSystem,
    /// What rasterizes its glyphs, for gpui's renderer.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fonts: &'a Arc<TextSystem>,
}

impl Text<'_> {
    /// Its cues, laid out on its picture as the app lays them out.
    pub fn layout(&mut self) -> CueLayout<'_> {
        CueLayout {
            cues: &self.showing,
            style: self.style,
            font: self.font,
            framing: Some(self.picture),
            places: self.places,
            text_system: self.text_system,
        }
    }
}
