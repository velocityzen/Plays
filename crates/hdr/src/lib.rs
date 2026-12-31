//! Converts HDR video to the light that a screen can show.
//!
//! HDR (high dynamic range) video is brighter and has more colors than most
//! screens can show. This crate decodes its signals, reads its metadata, and
//! fits its brightness and colors to a screen. It does this for a player, and
//! for a server that sends video to a TV.
//!
//! To convert pictures to SDR (standard dynamic range) on the CPU:
//!
//! 1. Read the signal curve of a frame with [`Transfer::of`], and create a
//!    [`ToneMapper`] for it.
//! 2. For each frame, give the metadata to the mapper: the peak from
//!    [`peak_nits`], the HDR10+ curve from [`SceneCurve::of`], and the Dolby
//!    Vision curve from [`ShotCurve::of`].
//! 3. Convert each row with [`ToneMapper::row`]. For Dolby Vision pictures in
//!    the IPT color space, read a [`Reshaping`] and use
//!    [`ToneMapper::reshaped_row`].
//!
//! A [`TvMapper`] does the same for a TV.
//!
//! To convert pictures on the GPU, compile the shader after a prelude from
//! [`shaders`]. The prelude has the same functions as this crate. Give it the
//! parameters from [`ToneCurve::params`], [`SceneCurve::params`] or
//! [`ShotFit::params`].
//!
//! # Units
//!
//! Absolute brightness is in nits (candela per square meter). Relative
//! brightness is a multiple of SDR white, which is [`REFERENCE_WHITE_NITS`]
//! unless the documentation of a function says otherwise. The headroom of a
//! screen is its peak relative to its SDR white.
//!
//! # Features
//!
//! - `frames` (default) reads and writes the metadata of FFmpeg frames, and
//!   adds the row mappers and Dolby Vision reshaping. Without it, the crate
//!   does not need FFmpeg.
//! - `testing` adds functions that create HDR frames for tests.
//!
//! # Examples
//!
//! ```
//! use hdr::{REFERENCE_WHITE_NITS, bt2020_to_bt709, pq_to_nits, srgb_encode, tone_map};
//!
//! // A pixel of an HDR10 video: BT.2020 RGB, coded in PQ.
//! let signal = [0.6, 0.5, 0.4];
//!
//! // Linear light, where 1.0 is SDR white.
//! let light = signal.map(|c| pq_to_nits(c) / REFERENCE_WHITE_NITS);
//! let light = bt2020_to_bt709(light);
//! assert!(light[0] > 1.0);
//!
//! // Fit it to an SDR screen, for a video with a peak of 1000 nits.
//! let peak = Some(1000.0 / REFERENCE_WHITE_NITS);
//! let fitted = tone_map(light, 1.0, peak);
//! assert!(fitted[0] < 1.0);
//!
//! let srgb = fitted.map(|c| srgb_encode(c.max(0.0)));
//! ```

mod constants;
mod curve;
#[cfg(feature = "frames")]
mod detail;
#[cfg(feature = "frames")]
mod dovi;
mod format;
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
pub use curve::{Fitted, MAX_ANCHORS, SCENE_PARAMS, SceneCurve};
#[cfg(feature = "frames")]
pub use dovi::{Reshaping, ShaderParams, hdr10_values, mastered_peak, rpu_peak};
pub use format::ColorFormat;
pub use gamut::{D65, Gamut, GamutSqueeze, HUES, INTENSITIES, Squeezes, primaries_code};
pub use light::{
    bt709_to_bt2020, bt2020_to_bt709, by_rows, decode, encode, hlg_nits_to_scene,
    hlg_scene_to_nits, hlg_to_scene, nits_to_pq, pq_to_nits, scene_to_hlg, sdr_to_hdr, srgb_decode,
    srgb_encode,
};
#[cfg(feature = "frames")]
pub use mapper::{ToneMapper, TvMapper, apply_gamma};
pub use profile::{Bt2390, Fit, TONE_PARAMS, ToneCurve, ToneMapping, UNKNOWN_PEAK_NITS};
pub use shot::{
    ActiveArea, CmVersion, DEFAULT_BLACK, GRADED_WHITE_NITS, MAX_TRIMS, Primaries,
    SHOT_DETAIL_PARAM, SHOT_PARAMS, ShotCurve, ShotFit, ShotShape, TRIM_VALUES, Trim,
    WHOLE_PICTURE, fit,
};
pub use tables::Tables;
#[cfg(feature = "frames")]
pub use tone::{attach_peak, hdr10_plus_peak, peak_nits};
pub use tone::{plausible_peak, reinhard, scene_peak, tone_curve, tone_map};

/// The signal curve of an HDR picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// PQ (SMPTE ST 2084), the curve of HDR10, HDR10+ and most Dolby Vision
    /// video.
    Pq,
    /// HLG (hybrid log-gamma, ARIB STD-B67), the curve of HDR broadcasts.
    Hlg,
}

impl Transfer {
    /// Returns the signal curve from the color tags of `frame`, or `None` for
    /// SDR.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        match Colors::of_frame(frame).transfer {
            TransferCharacteristic::SMPTE2084 => Some(Self::Pq),
            TransferCharacteristic::ARIB_STD_B67 => Some(Self::Hlg),
            _ => None,
        }
    }
}
