//! Pictures read back from the Y'CbCr planes handed to the GPU.

use anyhow::Result;

use super::{Still, of_frame};
use crate::media::picture::Frame;

/// The picture in `frame`'s planes, as `shown` says.
pub fn shown(frame: &Frame, keep_hdr: bool) -> Result<Still> {
    of_frame(&frame.read()?, keep_hdr)
}
