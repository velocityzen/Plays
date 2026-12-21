//! Plays: HDR video on Metal. A 10-bit surface, or ProRes RAW's mosaic, is
//! HDR: its color tags, and what Plays attaches to it, say how
//! `surface_hdr_fragment` and `surface_dovi_fragment` turn it into light and
//! tone map it under the screen's EDR headroom, which the layer asks for
//! only while HDR is on screen, and a Dolby Vision shot by its trims for the
//! screen's primaries, its colors squeezed into the screen's gamut.

use std::ptr;
use std::sync::Arc;

use cocoa::base::YES;
use core_foundation::base::TCFType;
use core_foundation::data::{CFData, CFDataRef};
use core_foundation::number::{CFNumber, CFNumberRef};
use core_foundation::string::{CFString, CFStringRef};
use core_video::{
    buffer::CVBufferGetAttachment,
    image_buffer::{
        CVColorPrimariesGetIntegerCodePointForString,
        CVTransferFunctionGetIntegerCodePointForString, CVYCbCrMatrixGetIntegerCodePointForString,
        kCVImageBufferColorPrimariesKey, kCVImageBufferTransferFunctionKey,
        kCVImageBufferYCbCrMatrixKey,
    },
    pixel_buffer::{
        CVPixelBuffer, kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
    },
};
use hdr::{
    GRADED_WHITE_NITS, GamutSqueeze, Primaries, REFERENCE_WHITE_NITS, SCENE_PARAMS,
    SHOT_DETAIL_PARAM, SHOT_PARAMS, TONE_PARAMS, WHOLE_PICTURE,
};
use objc::{msg_send, sel, sel_impl};

use super::MetalRenderer;

/// Plays: frames without an HDR surface before EDR is turned off again, so a
/// paused or briefly hidden HDR video doesn't make the screen ramp up and down.
const EDR_LINGER_FRAMES: u32 = 120;
/// Plays: the pixel buffer attachment (`CFData`) that holds a Dolby Vision
/// frame's reshaping, as `DoviParams` in `shaders/hdr_video.metal`. Plays
/// sets it.
const DOLBY_VISION_ATTACHMENT: &str = "PlaysDolbyVision";
/// Plays: the pixel buffer attachment (`CFNumber`) with the brightest an HDR
/// surface's video gets, in nits, which tone mapping reaches the headroom
/// at; unknown without it. Plays sets it.
const PEAK_ATTACHMENT: &str = "PlaysPeak";
/// AppKit's `NSDisplayGamutP3`, a screen that shows P3's colors.
const DISPLAY_GAMUT_P3: i64 = 2;

impl MetalRenderer {
    /// Plays: how bright the screen can go now, relative to SDR white, as
    /// last read.
    pub(crate) fn edr_headroom(&self) -> f32 {
        self.edr_headroom
    }

    /// Plays: the primaries of the screen, as last read.
    pub(crate) fn screen_primaries(&self) -> Primaries {
        self.screen_primaries
    }

    /// Plays: draw HDR surfaces for a screen that can go `headroom` times
    /// as bright as SDR white, of `primaries`, where it draws into a layer
    /// that isn't its own, whose screen it can't read.
    pub(crate) fn set_screen(&mut self, headroom: f32, primaries: Primaries) {
        self.edr_headroom = headroom;
        self.screen_primaries = primaries;
    }

    /// Reads the screen the window is on: its EDR headroom, how many times
    /// brighter than SDR white it can show right now, and its primaries,
    /// P3's where it shows them, BT.709's otherwise. Without a screen, 1
    /// and BT.709's.
    pub(super) fn read_screen(&mut self) {
        let screen = self.screen();
        if screen.is_null() {
            (self.edr_headroom, self.screen_primaries) = (1.0, Primaries::Bt709);
            return;
        }
        unsafe {
            let headroom: f64 = msg_send![screen, maximumExtendedDynamicRangeColorComponentValue];
            self.edr_headroom = (headroom as f32).max(1.0);
            let p3: cocoa::base::BOOL =
                msg_send![screen, canRepresentDisplayGamut: DISPLAY_GAMUT_P3];
            self.screen_primaries = if p3 == YES {
                Primaries::DisplayP3
            } else {
                Primaries::Bt709
            };
        }
    }

    /// The screen the window is on, or nil.
    fn screen(&self) -> cocoa::base::id {
        unsafe {
            // A layer-backed view is its layer's delegate.
            let view: cocoa::base::id = msg_send![self.layer(), delegate];
            if view.is_null() {
                return ptr::null_mut();
            }
            let responds: cocoa::base::BOOL = msg_send![view, respondsToSelector: sel!(window)];
            if responds != YES {
                return ptr::null_mut();
            }
            let window: cocoa::base::id = msg_send![view, window];
            if window.is_null() {
                return ptr::null_mut();
            }
            msg_send![window, screen]
        }
    }

    /// Ask for EDR while HDR video is on screen, and a little after. macOS
    /// only raises the headroom for layers that want it, and doing so costs
    /// power, so it's off otherwise.
    pub(super) fn update_edr(&mut self, has_hdr: bool) {
        let wants = match (has_hdr, self.frames_without_hdr) {
            (true, _) => {
                self.frames_without_hdr = Some(0);
                true
            }
            (false, Some(frames)) if frames < EDR_LINGER_FRAMES => {
                self.frames_without_hdr = Some(frames + 1);
                true
            }
            (false, _) => {
                self.frames_without_hdr = None;
                false
            }
        };
        let layer = self.window_layer();
        if layer.wants_extended_dynamic_range_content() != wants {
            layer.set_wants_extended_dynamic_range_content(wants);
        }
    }
}

/// Plays: whether a surface is HDR video, which comes as 10-bit YCbCr, or
/// as ProRes RAW's mosaic.
pub(crate) fn is_hdr(buffer: &CVPixelBuffer) -> bool {
    let format = buffer.get_pixel_format();
    format == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        || format == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
        || super::raw::params(buffer).is_some()
}

/// Plays: a Dolby Vision surface's reshaping, which `surface_dovi_fragment`
/// takes as it is. Checked against the size of `DoviParams`, the one thing
/// that can be checked here.
pub(super) fn dolby_vision_params(buffer: &CVPixelBuffer) -> Option<CFData> {
    attached_data(buffer, DOLBY_VISION_ATTACHMENT)
        .filter(|data| data.len() == DOVI_PARAMS_SIZE as isize)
}

/// Plays: the bytes Plays attached to a surface as `key`.
pub(super) fn attached_data(buffer: &CVPixelBuffer, key: &'static str) -> Option<CFData> {
    let key = CFString::from_static_string(key);
    let value = unsafe {
        CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            ptr::null_mut(),
        )
    };
    if value.is_null() {
        return None;
    }
    Some(unsafe { CFData::wrap_under_get_rule(value as CFDataRef) })
}

/// Plays: a positive number Plays attached to a surface as `key`.
fn attached_number(buffer: &CVPixelBuffer, key: &'static str) -> Option<f32> {
    let key = CFString::from_static_string(key);
    let value = unsafe {
        CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            ptr::null_mut(),
        )
    };
    if value.is_null() {
        return None;
    }
    let number = unsafe { CFNumber::wrap_under_get_rule(value as CFNumberRef) };
    number
        .to_f32()
        .filter(|number| number.is_finite() && *number > 0.)
}

/// Plays: the size of `DoviParams` in `shaders/hdr_video.metal`: six rows
/// of matrices, then three curves of three `float4`s and eight pieces of
/// seven.
const DOVI_PARAMS_SIZE: usize = 16 * (6 + 3 * (3 + 8 * 7));

/// Plays: how `surface_hdr_fragment` turns an HDR surface into light, read
/// from the color tags on its pixel buffer. Matches `HdrSurfaceParams` in
/// `shaders/hdr_video.metal`.
#[repr(C)]
pub(super) struct HdrSurfaceParams {
    /// Columns of a matrix from 16-bit texture samples (y, cb, cr, 1) to
    /// nonlinear R'G'B' in 0..1.
    ycbcr_to_rgb: [[f32; 4]; 4],
    /// Columns of a matrix from the video's linear RGB to BT.709/sRGB's.
    to_srgb_primaries: [[f32; 4]; 4],
    /// 1 for PQ, 2 for HLG, 0 for anything else (taken as BT.1886 SDR).
    transfer: u32,
    /// The screen's EDR headroom, bent by the surface's gamma: what tone
    /// mapping fits light under, which gamma then takes to the screen's.
    edr_headroom: f32,
    /// The brightest the video gets, in nits; 0 when it isn't known.
    peak_nits: f32,
    /// HDR10+'s curve for the scene fitted under the headroom, its degree 0
    /// without one (`SceneCurve::params`).
    scene_curve: [f32; SCENE_PARAMS],
    /// Dolby Vision's curve for the shot fitted under the headroom, by its
    /// trims for the screen's primaries, its first float 0 without one
    /// (`ShotFit::params`).
    shot_curve: [f32; SHOT_PARAMS],
    /// Plays' curve fitted under the headroom, which tone maps by neither
    /// (`ToneCurve::params`).
    tone_curve: [f32; TONE_PARAMS],
    /// The screen's SDR white in nits where the shot's colors are squeezed
    /// into the screen's gamut, by the texture of `gamut_squeeze`'s table;
    /// 0 where they aren't.
    gamut_white: f32,
    /// The part of its frames the shot's picture fills, which tone detail
    /// is held within (`ShotFit::picture`).
    picture: [f32; 4],
}

impl HdrSurfaceParams {
    /// For `buffer` drawn as `look` says on a screen whose EDR headroom is
    /// `edr_headroom`, of `screen_primaries`.
    pub(super) fn new(
        buffer: &CVPixelBuffer,
        look: &crate::SurfaceLook,
        edr_headroom: f32,
        screen_primaries: Primaries,
    ) -> Self {
        // ITU-T H.273 code points.
        let matrix = code_point(
            buffer,
            unsafe { kCVImageBufferYCbCrMatrixKey },
            |s| unsafe { CVYCbCrMatrixGetIntegerCodePointForString(s) },
        );
        let primaries = code_point(
            buffer,
            unsafe { kCVImageBufferColorPrimariesKey },
            |s| unsafe { CVColorPrimariesGetIntegerCodePointForString(s) },
        );
        let transfer = code_point(
            buffer,
            unsafe { kCVImageBufferTransferFunctionKey },
            |s| unsafe { CVTransferFunctionGetIntegerCodePointForString(s) },
        );
        let (kr, kb) = match matrix {
            Some(1) => (0.2126, 0.0722),
            Some(5) | Some(6) => (0.299, 0.114),
            _ => (0.2627, 0.0593),
        };
        let full_range =
            buffer.get_pixel_format() == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
        let headroom = bent_headroom(edr_headroom, look.gamma);
        let scene_curve = (look.scene_curve).map_or([0.; SCENE_PARAMS], |curve| {
            curve.params(headroom * REFERENCE_WHITE_NITS)
        });
        // Dolby's trims are graded with SDR white at 100 nits.
        let shot_fit = (look.shot_curve)
            .map(|curve| curve.fitted(headroom * GRADED_WHITE_NITS, screen_primaries));
        let shot_curve = shot_fit.map_or([0.; SHOT_PARAMS], |fit| fit.params());
        let gamut_white = match shot_fit {
            Some(fit) if gamut_squeeze(look, screen_primaries).is_some() => fit.white,
            _ => 0.,
        };
        let peak_nits = attached_number(buffer, PEAK_ATTACHMENT);
        let tone_curve = look.tone_curve.params(headroom, peak_nits);
        let identity = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ];
        Self {
            ycbcr_to_rgb: ycbcr_to_rgb(kr, kb, full_range),
            to_srgb_primaries: match primaries {
                Some(1) => identity,
                Some(12) => P3_TO_SRGB,
                _ => BT2020_TO_SRGB,
            },
            transfer: match transfer {
                Some(16) => 1,
                Some(18) => 2,
                _ => 0,
            },
            edr_headroom: headroom,
            peak_nits: peak_nits.unwrap_or(0.),
            scene_curve,
            shot_curve,
            tone_curve,
            gamut_white,
            picture: shot_fit.map_or(WHOLE_PICTURE, |fit| fit.picture),
        }
    }
}

impl HdrSurfaceParams {
    /// Dolby Vision's curve for the shot, fitted, as its fragment takes it.
    pub(super) fn shot_curve(&self) -> [f32; SHOT_PARAMS] {
        self.shot_curve
    }

    /// The shot's tone detail factor, 0 without any.
    pub(super) fn tone_detail(&self) -> f32 {
        self.shot_curve[SHOT_DETAIL_PARAM]
    }

    /// Keep none of the shot's tone detail, where it wasn't readied.
    pub(super) fn without_tone_detail(&mut self) {
        self.shot_curve[SHOT_DETAIL_PARAM] = 0.;
    }
}

/// Plays: how a surface's Dolby Vision shot squeezes its colors from the
/// gamut of the display it was mastered on into a screen's of
/// `screen_primaries`, if it does.
pub(super) fn gamut_squeeze(
    look: &crate::SurfaceLook,
    screen_primaries: Primaries,
) -> Option<Arc<GamutSqueeze>> {
    look.shot_curve?.squeeze(screen_primaries)
}

/// Plays: the headroom HDR is tone mapped under, for `gamma`, which bends
/// the encoded signal (`signal^(1/gamma)`), to take it to the screen's
/// `headroom`: that headroom encoded as extended sRGB, to the power of
/// gamma, and decoded again.
fn bent_headroom(headroom: f32, gamma: f32) -> f32 {
    if gamma == 1. {
        return headroom;
    }
    let encoded = (1.055 * headroom.powf(1. / 2.4) - 0.055).powf(gamma);
    ((encoded + 0.055) / 1.055).powf(2.4)
}

/// Plays: linear BT.2020 RGB to linear sRGB RGB, as matrix columns.
const BT2020_TO_SRGB: [[f32; 4]; 4] = [
    [1.660_491, -0.124_550, -0.018_151, 0.],
    [-0.587_641, 1.132_900, -0.100_579, 0.],
    [-0.072_850, -0.008_349, 1.118_730, 0.],
    [0., 0., 0., 1.],
];

/// Plays: linear Display P3 RGB to linear sRGB RGB, as matrix columns.
const P3_TO_SRGB: [[f32; 4]; 4] = [
    [1.224_940, -0.042_057, -0.019_638, 0.],
    [-0.224_940, 1.042_057, -0.078_636, 0.],
    [0., 0., 1.098_274, 0.],
    [0., 0., 0., 1.],
];

/// Plays: a pixel buffer's color tag as an ITU-T H.273 code point.
fn code_point(
    buffer: &CVPixelBuffer,
    key: CFStringRef,
    to_code_point: impl Fn(CFStringRef) -> i32,
) -> Option<i32> {
    let value =
        unsafe { CVBufferGetAttachment(buffer.as_concrete_TypeRef(), key, ptr::null_mut()) };
    (!value.is_null()).then(|| to_code_point(value as CFStringRef))
}

/// Plays: the matrix from 10-bit YCbCr, read as 16-bit unorm samples (the 10
/// bits are the top ones), to nonlinear R'G'B', for the given luma weights.
fn ycbcr_to_rgb(kr: f32, kb: f32, full_range: bool) -> [[f32; 4]; 4] {
    let kg = 1. - kr - kb;
    // A 16-bit sample of 10-bit code c reads as c * 64 / 65535.
    let to_code = 65535. / 64.;
    let (y_scale, y_offset, c_scale, c_offset) = if full_range {
        (to_code / 1023., 0., to_code / 1023., -512. / 1023.)
    } else {
        (to_code / 876., -64. / 876., to_code / 896., -512. / 896.)
    };
    let cb = [0., -2. * kb * (1. - kb) / kg, 2. * (1. - kb)];
    let cr = [2. * (1. - kr), -2. * kr * (1. - kr) / kg, 0.];
    let offset = |i: usize| y_offset + c_offset * (cb[i] + cr[i]);
    [
        [y_scale, y_scale, y_scale, 0.],
        [cb[0] * c_scale, cb[1] * c_scale, cb[2] * c_scale, 0.],
        [cr[0] * c_scale, cr[1] * c_scale, cr[2] * c_scale, 0.],
        [offset(0), offset(1), offset(2), 1.],
    ]
}

#[cfg(test)]
#[path = "tests/hdr_video.rs"]
mod tests;
