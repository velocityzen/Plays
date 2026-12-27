//! The channel layout of a sound frame, as an independent copy.
//!
//! The `ChannelLayout` of `ffmpeg-next` is a plain copy of the C struct. For a
//! layout with an unusual channel order, the struct points to memory of the
//! frame. That memory becomes invalid when the frame is used again.

use std::ffi::{CStr, c_char};
use std::fmt;
use std::mem::MaybeUninit;

use ffmpeg_next::{ChannelLayout, ffi, frame};

/// A channel layout that owns its memory.
///
/// It stays valid after the frame that it came from is dropped. Two layouts
/// are equal if FFmpeg considers them the same. The debug output is the name
/// that FFmpeg gives the layout, such as `stereo`.
pub struct Layout(ffi::AVChannelLayout);

// SAFETY: the layout, and the map an uncommon one has, are this one's alone.
unsafe impl Send for Layout {}
// SAFETY: shared, it is only read.
unsafe impl Sync for Layout {}

impl Layout {
    /// Copies the layout of `frame`.
    ///
    /// A decoder can leave the layout unspecified, but a resampler needs one.
    /// In that case, this function first sets the layout of the frame to the
    /// usual one for its number of channels.
    ///
    /// # Panics
    ///
    /// Panics if there is no memory for the copy.
    pub fn of(frame: &mut frame::Audio) -> Self {
        // SAFETY: the frame is valid, and its layout its own to replace.
        unsafe {
            let layout = &mut (*frame.as_mut_ptr()).ch_layout;
            if layout.order == ffi::AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
                let channels = layout.nb_channels;
                ffi::av_channel_layout_uninit(layout);
                ffi::av_channel_layout_default(layout, channels);
            }
            Self::copy(layout)
        }
    }

    /// # Safety
    /// `layout` is valid.
    unsafe fn copy(layout: &ffi::AVChannelLayout) -> Self {
        // Zeroed is an empty layout, which copying into first uninits.
        let mut own = MaybeUninit::<ffi::AVChannelLayout>::zeroed();
        // SAFETY: both are valid layouts.
        let copied = unsafe { ffi::av_channel_layout_copy(own.as_mut_ptr(), layout) };
        assert!(copied >= 0, "no memory to copy a channel layout");
        // SAFETY: copied in.
        Self(unsafe { own.assume_init() })
    }

    /// This layout for an FFmpeg call that copies it, as making a
    /// resampler does. ffmpeg-next keeps what it's given as it is, and
    /// that points into this one, so whatever keeps it keeps this too, as
    /// a `Resampler` does.
    pub(crate) fn lent(&self) -> ChannelLayout {
        ChannelLayout::from(self.0)
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        // SAFETY: the layout is this one's own, freed once.
        unsafe { ffi::av_channel_layout_uninit(&mut self.0) };
    }
}

impl PartialEq for Layout {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: both are valid. 0 is the same; 1 not, and less an error.
        unsafe { ffi::av_channel_layout_compare(&self.0, &other.0) == 0 }
    }
}

impl Eq for Layout {}

/// FFmpeg's name for it, as `stereo` or `2 channels (FR+FL)`.
impl fmt::Debug for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut name = [0 as c_char; 128];
        // SAFETY: the layout is valid, and the buffer as long as said.
        let written =
            unsafe { ffi::av_channel_layout_describe(&self.0, name.as_mut_ptr(), name.len()) };
        if written < 0 {
            return f.write_str("?");
        }
        // SAFETY: FFmpeg ends it with a nul, within the buffer.
        let name = unsafe { CStr::from_ptr(name.as_ptr()) };
        f.write_str(&name.to_string_lossy())
    }
}

#[cfg(test)]
#[path = "tests/layout.rs"]
pub(crate) mod tests;
