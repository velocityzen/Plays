//! Linux draws a frame as its Y'CbCr planes, which gpui converts.

pub use crate::yuv::YuvPicture as Frame;

impl Frame {
    /// What it is, as the console says.
    pub const KIND: &str = "Y'CbCr planes";

    pub fn id(&self) -> u64 {
        self.frame.id()
    }

    /// How many bytes its planes take.
    pub fn bytes(&self) -> usize {
        self.frame.planes().iter().map(Vec::len).sum()
    }

    /// The part of it its shot's picture fills, where Dolby Vision's level
    /// 5 says it has bars.
    pub fn active_area(&self) -> Option<hdr::ActiveArea> {
        self.shot_curve.as_ref().and_then(|curve| curve.active)
    }
}
