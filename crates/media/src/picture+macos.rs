//! macOS draws a frame decoded on the GPU, or an HDR one uploaded there,
//! as the surface it is in.

pub use crate::videotoolbox::Surface as Frame;

impl Frame {
    /// What it is, as the console says.
    pub const KIND: &str = "GPU surface";

    /// The part of it its shot's picture fills, where Dolby Vision's level
    /// 5 says it has bars.
    pub fn active_area(&self) -> Option<hdr::ActiveArea> {
        self.shot_curve.as_ref().and_then(|curve| curve.active)
    }
}
