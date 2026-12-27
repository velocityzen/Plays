//! The Reinhard tone curve, and the peak brightness of video.
//!
//! The headroom of a screen is its peak relative to its SDR white. The curve
//! does not change brightness below half of the headroom. It compresses the
//! rest smoothly, so that nothing clips. The result depends on the peak of the
//! video, which [`peak_nits`] reads from the metadata.

#[cfg(feature = "frames")]
use ffmpeg_next::frame;
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

#[cfg(feature = "frames")]
use crate::{HLG_PEAK_NITS, Transfer};
use crate::{KNEE, PQ_PEAK_NITS, REFERENCE_WHITE_NITS};

/// Fits a brightness under `headroom` with the Reinhard curve.
///
/// All values are relative to SDR white. Brightness up to [`KNEE`] of the
/// headroom does not change. The slope is 1 on both sides of that point, so
/// there is no visible step.
///
/// With a `peak`, the curve reaches the headroom at the peak of the video. A
/// video with a peak under the headroom does not change. Without a `peak`, the
/// curve comes closer to the headroom but does not reach it.
pub fn tone_curve(x: f32, headroom: f32, peak: Option<f32>) -> f32 {
    reinhard(x, KNEE, headroom, peak)
}

/// Fits a brightness under `headroom` with a curve that starts at `share` of
/// the headroom.
///
/// [`tone_curve`] does the same with a share of [`KNEE`].
pub fn reinhard(x: f32, share: f32, headroom: f32, peak: Option<f32>) -> f32 {
    let knee = share * headroom;
    if x <= knee {
        return x;
    }
    let room = headroom - knee;
    let past = (x - knee) / room;
    let eased = match peak {
        Some(peak) => {
            // How many rooms past the knee the peak is: one if it fits.
            let white = ((peak - knee) / room).max(1.0);
            (past * (1.0 + past / (white * white)) / (1.0 + past)).min(1.0)
        }
        None => 1.0 - (-past).exp(),
    };
    knee + room * eased
}

/// Fits the brightness of a linear RGB color under `headroom`, without a
/// change of hue.
///
/// The brightest channel follows [`tone_curve`], and the other channels scale
/// with it.
pub fn tone_map(rgb: [f32; 3], headroom: f32, peak: Option<f32>) -> [f32; 3] {
    let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
    if brightest <= 0.0 {
        return rgb;
    }
    let scale = tone_curve(brightest, headroom, peak) / brightest;
    rgb.map(|c| c * scale)
}

/// Writes a peak brightness in nits to `frame`, as the `MaxCLL` value of
/// HDR10.
///
/// [`peak_nits`] can then read it again. Returns `false` if FFmpeg cannot
/// allocate the metadata.
#[cfg(feature = "frames")]
pub fn attach_peak(frame: &mut frame::Video, nits: f32) -> bool {
    // SAFETY: the side data FFmpeg makes for the frame is as big as asked,
    // and this kind is `ContentLightLevel`.
    unsafe {
        let side = ffmpeg_next::ffi::av_frame_new_side_data(
            frame.as_mut_ptr(),
            ffmpeg_next::ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
            size_of::<sys::ContentLightLevel>(),
        );
        if side.is_null() || (*side).data.is_null() {
            return false;
        }
        (*side)
            .data
            .cast::<sys::ContentLightLevel>()
            .write(sys::ContentLightLevel {
                max_cll: nits.round() as u32,
                max_fall: 0,
            });
    }
    true
}

/// Returns the peak brightness of the video of `frame`, in nits.
///
/// For HLG, this is [`HLG_PEAK_NITS`]. For PQ, it is the lowest of these
/// values that the metadata gives:
///
/// - `MaxCLL`, which is the brightest pixel of the whole video.
/// - The peak of the mastering display, on which the video was graded.
/// - The peak of the scene from HDR10+.
///
/// Returns `None` for SDR, or if the metadata gives no plausible value. This
/// function does not read Dolby Vision metadata. Use
/// [`Reshaping::peak_nits`](crate::Reshaping::peak_nits) for that.
#[cfg(feature = "frames")]
pub fn peak_nits(frame: &frame::Video) -> Option<f32> {
    match Transfer::of(frame)? {
        Transfer::Hlg => Some(HLG_PEAK_NITS),
        Transfer::Pq => {
            let light = ffmpeg_safe::frame::<sys::ContentLightLevel>(frame);
            let display = ffmpeg_safe::frame::<sys::MasteringDisplay>(frame);
            let brightest = light.map(|light| light.max_cll as f32);
            // Over nothing, a peak is no number, which isn't plausible.
            let mastered = display
                .filter(|display| display.has_luminance != 0)
                .map(|display| display.max_luminance.num as f32 / display.max_luminance.den as f32);
            let video = [brightest, mastered]
                .into_iter()
                .flatten()
                .filter_map(plausible_peak)
                .reduce(f32::min);
            lower(video, hdr10_plus_peak(frame))
        }
    }
}

/// Returns the peak of the scene from the HDR10+ metadata of `frame`, in nits.
///
/// It is the maximum of red, green and blue over the whole picture, with the
/// limits of [`scene_peak`]. Returns `None` if the metadata does not give it.
#[cfg(feature = "frames")]
pub fn hdr10_plus_peak(frame: &frame::Video) -> Option<f32> {
    let hdr_plus = ffmpeg_safe::frame::<sys::DynamicHdrPlus>(frame)?;
    let brightest = hdr_plus.params[0]
        .maxscl
        .iter()
        .map(|scl| scl.num as f32 / scl.den as f32)
        .reduce(f32::max)?;
    scene_peak(brightest * PQ_PEAK_NITS)
}

/// Returns `nits` as the peak of a scene, or `None` if the value is not valid.
///
/// A valid value is above 0 and not above [`PQ_PEAK_NITS`]. A value below
/// [`REFERENCE_WHITE_NITS`] becomes that value, because no screen has less
/// headroom than SDR white.
pub fn scene_peak(nits: f32) -> Option<f32> {
    (nits > 0.0 && nits <= PQ_PEAK_NITS).then(|| nits.max(REFERENCE_WHITE_NITS))
}

/// The lower of two peaks, or either one, if they say.
#[cfg(feature = "frames")]
pub(crate) fn lower(peak: Option<f32>, other: Option<f32>) -> Option<f32> {
    [peak, other].into_iter().flatten().reduce(f32::min)
}

/// Returns `nits` as the peak of a video, or `None` if the value is not
/// plausible.
///
/// A plausible value is from [`REFERENCE_WHITE_NITS`] to [`PQ_PEAK_NITS`].
pub fn plausible_peak(nits: f32) -> Option<f32> {
    (REFERENCE_WHITE_NITS..=PQ_PEAK_NITS)
        .contains(&nits)
        .then_some(nits)
}

#[cfg(test)]
#[path = "tests/tone.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/tone_properties.rs"]
mod properties;
