//! Stills from the Y'CbCr planes that gpui uploads to the GPU.

use anyhow::Result;

use super::{Still, of_frame};
use crate::picture::Frame;

/// Copies the picture that `frame` shows, as
/// [`still::shown`](crate::still::shown) describes.
///
/// # Errors
///
/// Returns an error if the planes cannot be read or converted.
pub fn shown(frame: &Frame, keep_hdr: bool) -> Result<Still> {
    of_frame(&frame.read()?, keep_hdr)
}

/// Copies the samples of `frame` to main memory, as
/// [`still::read_back`](crate::still::read_back) describes.
///
/// # Errors
///
/// Returns an error if the planes cannot be read.
pub fn read_back(frame: &Frame) -> Result<Option<ffmpeg_next::frame::Video>> {
    frame.read().map(Some)
}
