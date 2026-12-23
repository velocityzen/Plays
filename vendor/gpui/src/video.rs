//! Plays: videos whose frames a window draws in layers of their own, off
//! the main thread, as each screen refresh comes, so the picture moves on
//! while the main thread is held up (see PLAYS.md).

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use core_video::pixel_buffer::CVPixelBuffer;
use hdr::{SceneCurve, ShotCurve, ToneCurve};

use crate::Background;

/// Where a video's frames come from, asked off the main thread.
pub trait VideoFeed: Send + Sync {
    /// The frame to show at `shows_at`, when what it's drawn for goes on
    /// screen, or now where that isn't known, ready to draw; none to keep
    /// the one shown.
    fn frame(&self, shows_at: Option<Instant>) -> Option<VideoFrame>;
}

/// A frame a `VideoFeed` hands over.
#[derive(Clone)]
pub struct VideoFrame {
    /// Which frame it is: the same each time it's handed over, another
    /// for another frame.
    pub id: u64,
    /// The frame, ready to draw.
    pub image_buffer: CVPixelBuffer,
    /// How to draw it.
    pub look: SurfaceLook,
}

/// Plays: the size of `DoviParams` in `shaders/hdr_video.metal`: six rows
/// of matrices, then three curves of three `float4`s and eight pieces of
/// seven.
pub const DOVI_PARAMS_SIZE: usize = 16 * (6 + 3 * (3 + 8 * 7));

/// Plays: how a surface is drawn, handed over with it, as its buffer is
/// read off the main thread, and may be another surface's too, so nothing
/// of a surface's own is attached to it.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceLook {
    /// The gamma it's drawn with (see PLAYS.md).
    pub gamma: f32,
    /// A Dolby Vision surface's reshaping, which makes it one: as
    /// `DoviParams` in `shaders/hdr_video.metal` has it.
    pub reshaping: Option<Arc<[u8; DOVI_PARAMS_SIZE]>>,
    /// The brightest an HDR surface's video gets, in nits, which tone
    /// mapping reaches the headroom at, if it's known.
    pub peak_nits: Option<f32>,
    /// HDR10+'s curve for an HDR surface's scene, if it's tone mapped by
    /// it.
    pub scene_curve: Option<SceneCurve>,
    /// Dolby Vision's curve for an HDR surface's shot, if it's tone mapped
    /// by it, before HDR10+'s.
    pub shot_curve: Option<ShotCurve>,
    /// Plays' curve, which an HDR surface is tone mapped by where neither
    /// of those maps it.
    pub tone_curve: ToneCurve,
}

impl Default for SurfaceLook {
    /// As its samples say, by Plays' first curve.
    fn default() -> Self {
        Self {
            gamma: 1.,
            reshaping: None,
            peak_nits: None,
            scene_curve: None,
            shot_curve: None,
            tone_curve: ToneCurve::default(),
        }
    }
}

/// A video painted with `Window::paint_video`: its frames, and what
/// they're drawn over where they aren't opaque.
#[derive(Clone)]
pub struct Video {
    /// Where its frames come from: the same one, frame after frame, for
    /// the same video.
    pub feed: Arc<dyn VideoFeed>,
    /// What it's drawn over; none for what's behind it.
    pub under: Option<Background>,
}

impl Video {
    /// Which video it is: its feed's.
    pub(crate) fn key(&self) -> usize {
        Arc::as_ptr(&self.feed) as *const () as usize
    }
}

impl fmt::Debug for Video {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Video")
            .field("key", &self.key())
            .field("under", &self.under)
            .finish()
    }
}
