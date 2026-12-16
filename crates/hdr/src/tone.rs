//! Brightness fitted under what a screen can show, its headroom over SDR
//! white: everything below half of it left alone, the rest
//! rolled off smoothly toward it, so nothing clips. How far goes by the
//! video's peak, where its metadata says what that is (`peak_nits`), its
//! scene's where HDR10+ says: up to it, the highlights spread over the room
//! left, and a video that fits under the headroom is left alone.

#[cfg(feature = "frames")]
use ffmpeg_next::frame;
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

#[cfg(feature = "frames")]
use crate::{HLG_PEAK_NITS, Transfer};
use crate::{KNEE, PQ_PEAK_NITS, REFERENCE_WHITE_NITS};

/// Brightness relative to SDR white, fitted under `headroom`: unchanged up
/// to the knee, then rolled off. With the video's `peak` (relative to SDR
/// white too) it reaches the headroom there, the highlights spread over the
/// room above the knee (Reinhard's curve with a white point), and a video
/// whose peak fits under the headroom is left alone; without, it eases
/// toward the headroom without reaching it. The slope is 1 on both sides of
/// the knee, so there is no visible seam.
pub fn tone_curve(x: f32, headroom: f32, peak: Option<f32>) -> f32 {
    reinhard(x, KNEE, headroom, peak)
}

/// As `tone_curve`, its knee at `share` of the headroom rather than three
/// quarters.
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

/// Fit a color's brightness under `headroom` without shifting its hue: the
/// brightest channel follows the tone curve and the others scale with it.
pub fn tone_map(rgb: [f32; 3], headroom: f32, peak: Option<f32>) -> [f32; 3] {
    let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
    if brightest <= 0.0 {
        return rgb;
    }
    let scale = tone_curve(brightest, headroom, peak) / brightest;
    rgb.map(|c| c * scale)
}

/// Give `frame` `nits` as its MaxCLL, the peak its video showed with or
/// was mastered at, for `peak_nits` to find again: false where there's no
/// memory for it.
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

/// The brightest `frame`'s video gets, in nits, as far as anything says.
/// HLG is always as on its nominal display. PQ's HDR10 metadata says: the
/// brightest pixel of the whole video (MaxCLL), or the peak of the display
/// it was mastered on, whichever is lower when it gives both; HDR10+ says
/// its scene's, when that's lower still. Dolby Vision's IPT says in its RPU
/// (`Reshaping::peak_nits`).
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

/// The brightest `frame`'s scene gets, in nits, as its HDR10+ says: the
/// brightest of red, green and blue over the whole picture.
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

/// `nits` as a scene's peak, unless it's none at all or over PQ's: then it
/// says nothing. Under SDR white, it's taken as SDR white, which the tone
/// curve takes alike, as no screen has less headroom.
pub fn scene_peak(nits: f32) -> Option<f32> {
    (nits > 0.0 && nits <= PQ_PEAK_NITS).then(|| nits.max(REFERENCE_WHITE_NITS))
}

/// The lower of two peaks, or either one, if they say.
#[cfg(feature = "frames")]
pub(crate) fn lower(peak: Option<f32>, other: Option<f32>) -> Option<f32> {
    [peak, other].into_iter().flatten().reduce(f32::min)
}

/// `nits` as a video's peak, unless it's under reference white or over
/// PQ's, which no video is mastered for: then it says nothing.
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
