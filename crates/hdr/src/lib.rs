//! HDR video's light, for a player and a stream server alike:
//!
//! - PQ (HDR10) and HLG both ways, BT.2020's and BT.709's primaries, sRGB
//!   (`light`), and by table (`tables`)
//! - brightness fitted under a screen's headroom, by the video's peak or
//!   its scene's (`tone`), by HDR10+'s curve for the scene (`curve`), by
//!   Dolby Vision's for the shot and its trims (`shot`), or by one of
//!   its own curves (`profile`)
//! - colors squeezed from the gamut of the display Dolby Vision was
//!   mastered on into a screen's (`gamut`)
//! - Dolby Vision's IPT reshaped by its RPU (`dovi`)
//! - pictures fitted to an SDR screen, a row of BGRA at a time, or to an
//!   SDR TV, or Dolby Vision's reshaped into HDR10, a row of RGB48 at a time
//!   (`mapper`)
//! - the same light, curves and reshaping for the GPU: preludes for Metal's
//!   and WGSL's shaders, made of the constants here and the shaders'
//!   functions (`shaders`)
//!
//! Brightness is measured against SDR white: HDR's reference white of 203
//! nits (ITU-R BT.2408) lands there.
//!
//! Without the `frames` feature, on by default, it has no FFmpeg: no
//! metadata read from frames or put on them, no Dolby Vision reshaping and
//! no tone mapping of rows, but the light, the curves fitted to a screen and
//! the preludes, as gpui takes them.

mod constants;
mod curve;
#[cfg(feature = "frames")]
mod detail;
#[cfg(feature = "frames")]
mod dovi;
mod gamut;
mod light;
#[cfg(feature = "frames")]
mod mapper;
mod profile;
pub mod shaders;
mod shot;
mod tables;
mod tone;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;

#[cfg(feature = "frames")]
use ffmpeg_next::frame;
#[cfg(feature = "frames")]
use ffmpeg_next::util::color::TransferCharacteristic;
#[cfg(feature = "frames")]
use ffmpeg_safe::Colors;

pub use constants::*;
pub use curve::{Fitted, MOST_ANCHORS, SCENE_PARAMS, SceneCurve};
#[cfg(feature = "frames")]
pub use dovi::{Reshaping, ShaderParams, hdr10_values, mastered_peak, rpu_peak};
pub use gamut::{D65, Gamut, GamutSqueeze, HUES, INTENSITIES, primaries_code};
pub use light::{
    bt709_to_bt2020, bt2020_to_bt709, encode, hlg_nits_to_scene, hlg_scene_to_nits, hlg_to_scene,
    nits_to_pq, pq_to_nits, scene_to_hlg, sdr_to_hdr, srgb_decode, srgb_encode,
};
#[cfg(feature = "frames")]
pub use mapper::{ToneMapper, TvMapper, apply_gamma};
pub use profile::{Bt2390, Fit, TONE_PARAMS, ToneCurve, ToneMapping, UNKNOWN_PEAK_NITS};
pub use shot::{
    ActiveArea, CmVersion, DEFAULT_BLACK, GRADED_WHITE_NITS, MOST_TRIMS, Primaries,
    SHOT_DETAIL_PARAM, SHOT_PARAMS, ShotCurve, ShotFit, ShotShape, TRIM_VALUES, Trim,
    WHOLE_PICTURE, fit,
};
pub use tables::Tables;
#[cfg(feature = "frames")]
pub use tone::{attach_peak, hdr10_plus_peak, peak_nits};
pub use tone::{plausible_peak, reinhard, scene_peak, tone_curve, tone_map};

/// How an HDR picture codes light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// SMPTE ST 2084: HDR10, HDR10+ and most Dolby Vision.
    Pq,
    /// Hybrid log-gamma (ARIB STD-B67), used by broadcasters.
    Hlg,
}

impl Transfer {
    /// `frame`'s, as its tags say, or `None` for SDR.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        match Colors::of_frame(frame).transfer {
            TransferCharacteristic::SMPTE2084 => Some(Self::Pq),
            TransferCharacteristic::ARIB_STD_B67 => Some(Self::Hlg),
            _ => None,
        }
    }
}
