//! Video cleaned up on the GPU before anything scales it, for a player and
//! a stream server alike (`Filter`):
//!
//! - deinterlaced, motion-adaptively, as FFmpeg's yadif does: each field
//!   its own picture, at twice the frame rate, still parts keeping both
//!   fields' rows and moving parts made from one field's
//! - deblocked, the edges of the 8 × 8 blocks older codecs leave at low
//!   bitrates smoothed, as H.264's loop filter smooths them, lightly or
//!   strongly
//!
//! Frames go in and come out as FFmpeg's: in memory, or on macOS in the
//! IOSurface pixel buffers VideoToolbox decodes into, which stay on the
//! GPU. The shaders are Metal's (`filter.metal`) and Blade's
//! (`filter.wgsl`), each doing the same integer sums as yadif and the
//! loop filter, sample for sample.
//!
//! How a frame's samples lie in its planes (`Layout`), in memory or, on
//! macOS, in a pixel buffer (`buffer_layout`), is had by the stream
//! server's conversion too.

mod filter;
mod layout;

pub use filter::{Filter, Filtered};
#[cfg(target_os = "macos")]
pub use filter::{buffer_layout, pixel_buffer, pixel_buffer_pool};
pub use layout::{Layout, Plane};

/// What's done to frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Whether frames marked interlaced are deinterlaced, each field its
    /// own frame. Frames marked progressive pass as they are.
    pub deinterlace: bool,
    pub deblock: Deblock,
}

impl Filters {
    /// Whether they do anything.
    pub fn any(self) -> bool {
        self.deinterlace || self.deblock != Deblock::Off
    }
}

/// How hard blocks' edges are smoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deblock {
    #[default]
    Off,
    /// The samples either side of an edge only nudged, as H.264 filters
    /// the edges inside a macroblock.
    Light,
    /// Three samples either side averaged, where both sides are flat, as
    /// H.264 filters a macroblock's own edges, at a step twice as big.
    Strong,
}

/// How a block edge is smoothed, as the shaders take it, its levels for
/// samples of `bits`: steps across an edge under `alpha`, with steps
/// beside it under `beta`, are blocking, not the picture's own edges;
/// `tc0` is how far a sample's moved at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Edges {
    pub alpha: i32,
    pub beta: i32,
    pub tc0: i32,
    /// 1 to average three samples either side (two for chroma's one),
    /// 0 to nudge one or two.
    pub strong: i32,
    /// 1 for chroma's samples, of which only the nearest are changed.
    pub chroma: i32,
    /// The largest value a sample takes.
    pub most: i32,
}

impl Edges {
    /// `deblock`'s, for a plane of `bits` samples, chroma's or not; None
    /// for `Off`. The levels are H.264's at a quantizer of 36 (`Light`)
    /// and 42 (`Strong`), scaled up past 8 bits as H.264's are.
    pub fn of(deblock: Deblock, bits: u32, chroma: bool) -> Option<Self> {
        let (alpha, beta, tc0, strong) = match deblock {
            Deblock::Off => return None,
            Deblock::Light => (50, 11, 2, 0),
            Deblock::Strong => (101, 14, 3, 1),
        };
        let scale = 1 << bits.saturating_sub(8);
        Some(Self {
            alpha: alpha * scale,
            beta: beta * scale,
            tc0: tc0 * scale,
            strong,
            chroma: i32::from(chroma),
            most: (1 << bits) - 1,
        })
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
