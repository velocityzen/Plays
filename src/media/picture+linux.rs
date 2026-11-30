//! Linux draws a frame as its Y'CbCr planes, which gpui converts.

pub use crate::media::yuv::YuvPicture as Frame;

impl Frame {
    /// What it is, as the console says.
    pub const KIND: &str = "Y'CbCr planes";

    pub fn id(&self) -> u64 {
        self.frame.id()
    }
}
