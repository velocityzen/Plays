//! The drawing of a player's frames outside the main thread, on macOS.
//!
//! The frames of a player are drawn in a layer of their own. A frame moves on
//! when the refresh of the screen that it belongs to is due. The video
//! therefore continues while the main thread is busy, for example while a menu
//! opens.

use std::sync::Arc;
#[cfg(any(test, feature = "testing", feature = "smoke"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use core_video::pixel_buffer::CVPixelBuffer;
use gpui::{SurfaceLook, VideoFeed, VideoFrame};
use parking_lot::Mutex;

use super::OnScreen;
use crate::decoder::Shared;
use crate::hdr::ToneMapping;
use crate::picture::{Frame, Picture};

/// The source of the frames for the video layer of a player.
///
/// It moves the player to each frame when that frame is due, as
/// [`Player::tick`](super::Player::tick) does.
pub struct PlayerFeed {
    shared: Arc<Shared>,
    on_screen: Arc<Mutex<OnScreen>>,
    /// How HDR is tone mapped, as last painted. Frames are readied to draw
    /// under it, one thread at a time, as that tags them.
    tone: Mutex<Option<ToneMapping>>,
    /// How many frames it's put on screen, between the player's ticks.
    /// Only tests and smoke runs count them.
    #[cfg(any(test, feature = "testing", feature = "smoke"))]
    moved_on: AtomicU64,
}

impl PlayerFeed {
    pub(super) fn new(shared: Arc<Shared>, on_screen: Arc<Mutex<OnScreen>>) -> Self {
        Self {
            shared,
            on_screen,
            tone: Mutex::new(None),
            #[cfg(any(test, feature = "testing", feature = "smoke"))]
            moved_on: AtomicU64::new(0),
        }
    }

    /// Returns the number of frames that were put on screen between the ticks
    /// of the player.
    #[cfg(any(test, feature = "testing", feature = "smoke"))]
    pub fn moved_on(&self) -> u64 {
        self.moved_on.load(Ordering::Relaxed)
    }

    /// Returns the pixel buffer of `frame`, and the settings to draw it with.
    ///
    /// HDR video is tone mapped with `tone`. The frames that are drawn after
    /// this call use `tone` too.
    pub fn for_drawing(&self, frame: &Frame, tone: ToneMapping) -> (CVPixelBuffer, SurfaceLook) {
        let mut drawn_by = self.tone.lock();
        *drawn_by = Some(tone);
        frame.for_drawing(tone)
    }
}

impl VideoFeed for PlayerFeed {
    fn frame(&self, shows_at: Option<Instant>) -> Option<VideoFrame> {
        if let Some(at) = shows_at {
            self.shared.note_refresh(at);
        }
        // Let go of once nothing's locked: the decode thread waits on the
        // queue, and freeing a picture can take a while.
        let mut passed = Vec::new();
        let mut on_screen = self.on_screen.lock();
        // A picture in memory is drawn as the window draws, and let go of
        // as it says.
        if let Some(Picture::Image(_)) = on_screen.current().map(|frame| &frame.picture) {
            return None;
        }
        let moved = on_screen.move_on(&self.shared, &mut passed, shows_at);
        #[cfg(any(test, feature = "testing", feature = "smoke"))]
        if moved.off.is_some() {
            self.moved_on.fetch_add(1, Ordering::Relaxed);
        }
        let now = self.shared.time().now();
        on_screen.note_between_ticks(moved, now);
        let gone = on_screen.let_go_of_gone(now);
        let frame = match on_screen.current().map(|frame| &frame.picture) {
            Some(Picture::Frame(frame)) => Some(frame.clone()),
            _ => None,
        };
        drop(on_screen);
        drop(passed);
        drop(gone);
        let frame = frame?;
        // Not painted yet: not drawn.
        let tone = self.tone.lock();
        let (image_buffer, look) = frame.for_drawing((*tone)?);
        Some(VideoFrame {
            id: frame.id(),
            image_buffer,
            look,
        })
    }
}

#[cfg(test)]
#[path = "tests/player+macos.rs"]
mod tests;
