//! Deinterlaces, deblocks and debands video on the GPU.
//!
//! Interlaced video stores two fields in each frame. A field has every second
//! row of a picture, and the two fields show different times. Deinterlacing
//! makes one complete frame from each field, which doubles the frame rate. The
//! method is the one of the FFmpeg filter `yadif`. It keeps the rows of both
//! fields where the picture does not move, and calculates the missing rows
//! where it moves.
//!
//! Older codecs encode each picture in blocks of 8 × 8 pixels. At low
//! bitrates, the edges of these blocks become visible. Deblocking smooths
//! them, in the same way as the loop filter of H.264.
//!
//! All codecs round the slow changes of a flat area, such as a wall or a sky,
//! to a few values. Patches and bands with visible edges are the result.
//! Debanding replaces a sample with the average of samples around it, but only
//! where they are all almost equal to it, and spreads the average over the
//! values that the video has.
//!
//! To filter a video:
//!
//! 1. Create a [`Filter`] with the [`Filters`] that you need.
//! 2. Give each frame and its time to [`Filter::push`], which returns the
//!    frames that are ready.
//! 3. At the end, take the last frames with [`Filter::finish`].
//!
//! Frames can be in main memory. On macOS, they can also be in the GPU memory
//! of VideoToolbox, and stay there. The shaders use Metal on macOS and Vulkan
//! on Linux.
//!
//! [`Layout`] describes how the samples of a frame are stored. It is public
//! because other code that reads frames on the GPU needs it too. On macOS,
//! there are also functions for the pixel buffers of VideoToolbox.
//!
//! # Examples
//!
//! ```
//! use ffmpeg_next::frame;
//! use filters::{Deband, Deblock, Filter, Filtered, Filters};
//!
//! /// Filters decoded frames, which come with their times in seconds.
//! fn filter_all(decoded: &[(frame::Video, f64)]) -> Vec<Filtered> {
//!     let filters = Filters {
//!         deinterlace: true,
//!         deblock: Deblock::Light,
//!         deband: Deband::Light,
//!     };
//!     let mut filter = Filter::new(filters, 1.0 / 25.0);
//!     let mut ready = Vec::new();
//!     for (frame, time) in decoded {
//!         ready.extend(filter.push(frame, *time));
//!     }
//!     ready.extend(filter.finish());
//!     ready
//! }
//!
//! assert!(filter_all(&[]).is_empty());
//! ```

mod filter;
mod layout;

pub use filter::{Filter, Filtered};
#[cfg(target_os = "macos")]
pub use filter::{buffer_layout, pixel_buffer, pixel_buffer_pool};
pub use layout::{Layout, Plane};

/// The filters to use. By default, all are off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Whether to make two frames from each frame that is marked as
    /// interlaced. Progressive frames, which are complete pictures, are not
    /// changed.
    pub deinterlace: bool,
    /// The strength of the deblocking.
    pub deblock: Deblock,
    /// The strength of the debanding.
    pub deband: Deband,
}

impl Filters {
    /// Returns `true` if at least one filter is on.
    pub fn any(self) -> bool {
        self.deinterlace || self.deblock != Deblock::Off || self.deband != Deband::Off
    }
}

/// The strength of the deblocking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deblock {
    /// No deblocking.
    #[default]
    Off,
    /// Changes the samples next to an edge only a little, as H.264 does for
    /// the edges inside a macroblock.
    Light,
    /// Averages three samples on each side of an edge if both sides are flat,
    /// as H.264 does for the edges of a macroblock. It also accepts larger
    /// steps as block edges.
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
    /// Returns the values for a plane with `bits` bits per sample, or `None`
    /// for [`Deblock::Off`].
    ///
    /// `chroma` is whether the plane contains chroma. The values are the ones
    /// that H.264 uses at the quantizer 36 for [`Deblock::Light`] and 42 for
    /// [`Deblock::Strong`].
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

/// The strength of the debanding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deband {
    /// No debanding.
    #[default]
    Off,
    /// Smooths steps of one value, in 8 bits, which most bands have.
    Light,
    /// Smooths steps of two values too, and looks further around each sample.
    /// Fine texture that is as faint can become smooth.
    Strong,
}

/// How far samples around one may be from it, as the shaders take it, for
/// it to become their average: a limit for each round, which looks further
/// than the one before, in quarters of a value; 0 for a round not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Bands {
    pub limits: [i32; 4],
}

impl Bands {
    /// Returns the limits for a plane with `bits` bits per sample, or `None`
    /// for [`Deband::Off`].
    pub fn of(deband: Deband, bits: u32) -> Option<Self> {
        let limits = match deband {
            Deband::Off => return None,
            Deband::Light => [6, 5, 4, 0],
            Deband::Strong => [12, 9, 7, 6],
        };
        Some(Self {
            limits: limits.map(|limit| limit << bits.saturating_sub(8)),
        })
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
