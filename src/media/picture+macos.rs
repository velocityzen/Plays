//! macOS draws a frame decoded on the GPU, or an HDR one uploaded there,
//! as the surface it is in.

pub use crate::media::videotoolbox::Surface as Frame;

impl Frame {
    /// What it is, as the console says.
    pub const KIND: &str = "GPU surface";
}
