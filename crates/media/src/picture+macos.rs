//! The frames that macOS draws: surfaces in the memory of the GPU.

pub use crate::videotoolbox::Surface as Frame;

impl Frame {
    /// The name of this kind of picture, for diagnostics.
    pub const KIND: &str = "GPU surface";

    /// Returns the part of the frame that is not black bars, as the Dolby
    /// Vision metadata of the shot describes it. Returns `None` if there is no
    /// such description.
    pub fn active_area(&self) -> Option<hdr::ActiveArea> {
        self.shot_curve.as_ref().and_then(|curve| curve.active)
    }
}
