//! The frames that Linux draws: Y'CbCr planes, which gpui converts when it
//! draws them.

pub use crate::yuv::YuvPicture as Frame;

impl Frame {
    /// The name of this kind of picture, for diagnostics.
    pub const KIND: &str = "Y'CbCr planes";

    /// Returns the id of the frame.
    pub fn id(&self) -> u64 {
        self.frame.id()
    }

    /// Returns the size of the planes in memory, in bytes.
    pub fn bytes(&self) -> usize {
        self.frame.planes().iter().map(Vec::len).sum()
    }

    /// Returns the part of the frame that is not black bars, as the Dolby
    /// Vision metadata of the shot describes it. Returns `None` if there is no
    /// such description.
    pub fn active_area(&self) -> Option<hdr::ActiveArea> {
        self.shot_curve.as_ref().and_then(|curve| curve.active)
    }
}
