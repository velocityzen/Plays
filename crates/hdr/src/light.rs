//! The signal curves and color primaries of HDR and SDR video.
//!
//! The functions convert PQ, HLG and sRGB signals to light and back, and
//! BT.2020 colors to BT.709 and back.

use crate::{
    BT709_TO_BT2020, BT2020_LUMA, BT2020_TO_BT709, HLG_A, HLG_B, HLG_C, HLG_GAMMA, HLG_PEAK_NITS,
    PQ_C1, PQ_C2, PQ_C3, PQ_M1, PQ_M2, PQ_PEAK_NITS, REFERENCE_WHITE_NITS, Transfer,
};

/// Converts a PQ signal from 0 to 1 to brightness in nits.
///
/// This is the EOTF (electro-optical transfer function) of SMPTE ST 2084. The
/// relative error is at most three millionths.
///
/// With `p` as the signal to the power of `1 / m2`, ST 2084 calculates the
/// light from `(p − c1) / (c2 − c3 p)`. For a bright signal, the two sides of
/// each difference are nearly equal, so `f32` loses precision. The function
/// therefore starts from `q = 1 − p`, because `1 − c1` and `c2 − c3` are
/// exact.
pub fn pq_to_nits(signal: f32) -> f32 {
    let q = -(signal.clamp(0.0, 1.0).ln() / PQ_M2).exp_m1();
    let light = ((1.0 - PQ_C1) - q).max(0.0) / ((PQ_C2 - PQ_C3) + PQ_C3 * q);
    PQ_PEAK_NITS * light.powf(1.0 / PQ_M1)
}

/// Converts brightness in nits to a PQ signal from 0 to 1.
///
/// This is the inverse of [`pq_to_nits`]. The error of the signal is at most
/// 3e-7.
///
/// With `y` as the relative light to the power of `m1`, ST 2084 raises `(c1 +
/// c2 y) / (1 + c3 y)` to the power of `m2`. The ratio is close to 1, where
/// `f32` rounds it too much, and the power makes the error larger. The
/// function therefore calculates how far the ratio is below 1, and corrects
/// the rounding after the power.
pub fn nits_to_pq(nits: f32) -> f32 {
    let y = (nits / PQ_PEAK_NITS).clamp(0.0, 1.0).powf(PQ_M1);
    let under = (1.0 - PQ_C1) * (1.0 - y) / (1.0 + PQ_C3 * y);
    let ratio = 1.0 - under;
    let lost = (1.0 - ratio) - under;
    ratio.powf(PQ_M2) * (1.0 + PQ_M2 * lost / ratio)
}

/// Converts an HLG signal to scene light, both from 0 to 1.
///
/// This is the inverse OETF (opto-electronic transfer function) of ITU-R
/// BT.2100. Scene light is the light in front of the camera.
pub fn hlg_to_scene(signal: f32) -> f32 {
    let e = signal.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// Converts scene light to an HLG signal, both from 0 to 1.
///
/// This is the OETF of ITU-R BT.2100, and the inverse of [`hlg_to_scene`].
pub fn scene_to_hlg(light: f32) -> f32 {
    let e = light.clamp(0.0, 1.0);
    if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        HLG_A * (12.0 * e - HLG_B).ln() + HLG_C
    }
}

#[inline(always)]
pub(crate) fn bt2020_luma(rgb: [f32; 3]) -> f32 {
    BT2020_LUMA[0] * rgb[0] + BT2020_LUMA[1] * rgb[1] + BT2020_LUMA[2] * rgb[2]
}

/// Converts HLG scene light to nits on the nominal HLG display.
///
/// This is the OOTF (opto-optical transfer function) of ITU-R BT.2100, for a
/// peak of [`HLG_PEAK_NITS`]. The scene light is linear BT.2020 RGB from 0 to
/// 1.
pub fn hlg_scene_to_nits(rgb: [f32; 3]) -> [f32; 3] {
    let gain = HLG_PEAK_NITS * bt2020_luma(rgb).max(0.0).powf(HLG_GAMMA - 1.0);
    rgb.map(|c| gain * c)
}

/// Converts nits on the nominal HLG display to HLG scene light.
///
/// This is the inverse of [`hlg_scene_to_nits`]. The input is linear BT.2020
/// RGB.
pub fn hlg_nits_to_scene(rgb: [f32; 3]) -> [f32; 3] {
    let luma = bt2020_luma(rgb) / HLG_PEAK_NITS;
    if luma <= 0.0 {
        return [0.0; 3];
    }
    let gain = luma.powf((1.0 - HLG_GAMMA) / HLG_GAMMA) / HLG_PEAK_NITS;
    rgb.map(|c| gain * c)
}

/// Converts linear BT.2020 RGB to linear BT.709 RGB, which sRGB also uses.
///
/// Colors outside BT.709 have negative values.
#[inline(always)]
pub fn bt2020_to_bt709(rgb: [f32; 3]) -> [f32; 3] {
    by_rows(&BT2020_TO_BT709, rgb)
}

/// Converts linear BT.709 RGB, which sRGB also uses, to linear BT.2020 RGB.
pub fn bt709_to_bt2020(rgb: [f32; 3]) -> [f32; 3] {
    by_rows(&BT709_TO_BT2020, rgb)
}

/// Multiplies a color by a matrix that is given by rows, such as
/// [`Primaries::to_bt2020`](crate::Primaries::to_bt2020).
#[inline(always)]
pub fn by_rows(matrix: &[[f32; 3]; 3], rgb: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])
}

/// Converts linear BT.2020 light to an HDR signal from 0 to 1.
///
/// The light is relative to SDR white, which becomes [`REFERENCE_WHITE_NITS`].
/// Negative values become 0.
pub fn encode(light: [f32; 3], transfer: Transfer) -> [f32; 3] {
    let nits = light.map(|c| c.max(0.0) * REFERENCE_WHITE_NITS);
    match transfer {
        Transfer::Pq => nits.map(nits_to_pq),
        Transfer::Hlg => hlg_nits_to_scene(nits).map(scene_to_hlg),
    }
}

/// Converts an HDR signal from 0 to 1 to linear light, relative to SDR white.
///
/// This is the inverse of [`encode`]. The light has the primaries of the
/// signal.
pub fn decode(signal: [f32; 3], transfer: Transfer) -> [f32; 3] {
    let nits = match transfer {
        Transfer::Pq => signal.map(pq_to_nits),
        Transfer::Hlg => hlg_scene_to_nits(signal.map(hlg_to_scene)),
    };
    nits.map(|nits| nits / REFERENCE_WHITE_NITS)
}

/// Converts an sRGB color to an HDR signal, with its white at HDR reference
/// white.
///
/// Use it for SDR graphics over HDR video, such as subtitles.
pub fn sdr_to_hdr(srgb: [f32; 3], transfer: Transfer) -> [f32; 3] {
    encode(bt709_to_bt2020(srgb.map(srgb_decode)), transfer)
}

/// Converts linear light to an sRGB signal, both from 0 to 1.
pub fn srgb_encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// Converts an sRGB signal to linear light, both from 0 to 1.
pub fn srgb_decode(signal: f32) -> f32 {
    if signal <= 0.040_45 {
        signal / 12.92
    } else {
        ((signal + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
#[path = "tests/light.rs"]
mod tests;
