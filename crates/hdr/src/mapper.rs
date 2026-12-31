//! Conversion of HDR pictures on the CPU, one row at a time.
//!
//! [`ToneMapper`] makes 8-bit BGRA for an SDR screen. [`TvMapper`] makes
//! 16-bit RGB48 for a TV, in SDR or in HDR10. The input is RGB48 with PQ or
//! HLG signals, in BT.2020 unless the caller sets other primaries, or the three
//! planes of a Dolby Vision picture in IPT. Rows do not depend on each other,
//! so a caller can divide them among threads.
//!
//! A row is converted in blocks of pixels, with separate channels, so that the
//! compiler can use vector instructions. On x86_64, the code is also compiled
//! for AVX2 and FMA, and uses them if the CPU has them.

use crate::Squeezes;
use crate::curve::CurveTable;
use crate::detail::{Detail, DetailRows};
use crate::light::{bt2020_luma, by_rows};
use crate::profile::{Fit, LightTable};
use crate::shot::ShotTable;
use crate::tables::{nearest, unit};
use crate::{
    Primaries, REFERENCE_WHITE_NITS, Reshaping, SceneCurve, ShotCurve, TV_GAMMA, Tables, ToneCurve,
    Transfer, WHOLE_PICTURE, bt2020_to_bt709, srgb_encode,
};

/// Steps in the encoding tables, enough that dark tones don't band.
const ENCODE_STEPS: usize = 16384;

/// Pixels worked out at once.
const BLOCK: usize = 8;

/// A block of pixels' light (or signals), each channel's apart.
type Block = [[f32; BLOCK]; 3];

/// A block of pixels' tone detail: the blur at each, and the share each
/// keeps (`DetailRows::at`).
type DetailBlock = [[f32; BLOCK]; 2];

/// Converts HDR pictures to 8-bit BGRA for an SDR screen.
///
/// Set the peak and the curves of a picture first, and then convert its rows.
/// One of these curves applies, in this order:
///
/// 1. The Dolby Vision curve of the shot, from
///    [`set_shot_curve`](Self::set_shot_curve).
/// 2. The HDR10+ curve of the scene, from [`set_curve`](Self::set_curve), if
///    the scene is brighter than SDR white.
/// 3. The general curve, from [`set_tone_curve`](Self::set_tone_curve).
pub struct ToneMapper {
    transfer: Transfer,
    /// Those of the pictures' RGB.
    primaries: Primaries,
    tables: &'static Tables,
    /// Linear light in 0..=1 to an sRGB byte, with `gamma` applied.
    encode: Box<[u8; ENCODE_STEPS + 1]>,
    gamma: f32,
    /// The brightest pictures get, relative to SDR white, if it's known.
    peak: Option<f32>,
    /// HDR10+'s curve for the scene, which fits pictures if given.
    curve: Curve,
    /// Dolby Vision's curve for the shot, which fits pictures if given,
    /// before HDR10+'s.
    shot: Shot,
    /// Its own curve, which fits pictures by neither.
    own: OwnCurve,
    /// The tone detail of the picture whose rows it fits, where its shot
    /// has some.
    detail: Detail,
}

impl ToneMapper {
    /// Creates a mapper for pictures with the signal curve `transfer`.
    ///
    /// At first, the primaries are BT.2020, the general curve is
    /// [`ToneCurve::Reinhard`], the peak is not known, and the gamma is 1.
    pub fn new(transfer: Transfer) -> Self {
        Self {
            transfer,
            primaries: Primaries::Bt2020,
            tables: Tables::get(),
            encode: Self::encode_table(1.0),
            gamma: 1.0,
            peak: None,
            curve: Curve::default(),
            shot: Shot::default(),
            own: OwnCurve::default(),
            detail: Detail::default(),
        }
    }

    #[inline]
    fn encode_table(gamma: f32) -> Box<[u8; ENCODE_STEPS + 1]> {
        encode_table(|light| {
            let signal = srgb_encode(light);
            // A gamma of 1 leaves it be, as `apply_gamma` would.
            let signal = if gamma == 1.0 {
                signal
            } else {
                apply_gamma(signal, gamma)
            };
            (signal * 255.0).round() as u8
        })
    }

    /// Sets the primaries of the pictures.
    ///
    /// [`Primaries::of`] reads them from a frame. Dolby Vision pictures in IPT
    /// have none, so these have no effect on them.
    pub fn set_primaries(&mut self, primaries: Primaries) {
        self.primaries = primaries;
    }

    /// Sets the peak of the video in nits, or `None` if it is not known.
    ///
    /// The general curve uses it. [`peak_nits`](crate::peak_nits) reads it
    /// from a frame.
    pub fn set_peak(&mut self, nits: Option<f32>) {
        self.peak = nits.map(|nits| nits / REFERENCE_WHITE_NITS);
        self.own.set(self.own.curve, nits);
    }

    /// Sets the HDR10+ curve of the scene, or removes it with `None`.
    ///
    /// It replaces the general curve.
    pub fn set_curve(&mut self, curve: Option<&SceneCurve>) {
        self.curve.set(curve);
    }

    /// Sets the Dolby Vision curve of the shot, or removes it with `None`.
    ///
    /// It replaces the HDR10+ curve and the general curve, and includes the
    /// trims for an SDR screen. Call this function for each picture. It
    /// discards the tone detail of the picture before, so call
    /// [`ready_detail`](Self::ready_detail) after it.
    pub fn set_shot_curve(&mut self, curve: Option<&ShotCurve>) {
        self.shot.set(curve);
        self.detail.forget();
    }

    /// Sets the general curve, for pictures without a curve in their metadata.
    pub fn set_tone_curve(&mut self, curve: ToneCurve) {
        self.own.set(curve, self.own.peak);
    }

    /// Prepares the tone detail of a picture.
    ///
    /// Tone detail is the local contrast that Dolby Vision adds back after its
    /// tone curve. Call this function after
    /// [`set_shot_curve`](Self::set_shot_curve) and before [`row`](Self::row).
    /// If the curve has no tone detail, the rows get none.
    ///
    /// `rows(y)` returns the row `y` in the format of [`row`](Self::row). The
    /// function calls it from several threads, because it divides the work
    /// among the CPU cores.
    pub fn ready_detail<'a>(
        &mut self,
        width: usize,
        height: usize,
        rows: impl Fn(usize) -> &'a [u8] + Sync,
    ) {
        let signals = Signals::new(self.transfer, self.primaries, self.tables);
        ready(
            &mut self.detail,
            &self.shot,
            width,
            height,
            |out, shot, y| {
                let (pixels, _) = rows(y).as_chunks::<6>();
                run_blocks([pixels], out, &signals, &Differences(shot), None);
            },
        );
    }

    /// Prepares the tone detail of a Dolby Vision picture in IPT.
    ///
    /// This is the same as [`ready_detail`](Self::ready_detail), but for
    /// [`reshaped_row`](Self::reshaped_row). `rows(y)` returns the row `y` of
    /// each of the three planes.
    pub fn ready_reshaped_detail<'a>(
        &mut self,
        reshaping: &Reshaping,
        width: usize,
        height: usize,
        rows: impl Fn(usize) -> [&'a [u8]; 3] + Sync,
    ) {
        let reshaped = Reshaped {
            tables: self.tables,
            reshaping,
        };
        ready(
            &mut self.detail,
            &self.shot,
            width,
            height,
            |out, shot, y| {
                let planes = rows(y).map(|row| row.as_chunks::<2>().0);
                run_blocks(planes, out, &reshaped, &Differences(shot), None);
            },
        );
    }

    /// Sets the gamma adjustment, where 1 changes nothing.
    ///
    /// It applies after the tone curve. See [`apply_gamma`].
    pub fn set_gamma(&mut self, gamma: f32) {
        if gamma != self.gamma {
            self.encode = Self::encode_table(gamma);
            self.gamma = gamma;
        }
    }

    /// One pixel, from 16-bit nonlinear RGB to BGRA, as in a row.
    #[cfg(test)]
    fn pixel(&self, rgb: [u16; 3]) -> [u8; 4] {
        let [[r0, r1], [g0, g1], [b0, b1]] = rgb.map(u16::to_le_bytes);
        let mut bgra = [0; 4];
        self.row(0, &[r0, r1, g0, g1, b0, b1], &mut bgra);
        bgra
    }

    /// Converts a PQ signal from 0 to 1 to linear light relative to SDR white.
    #[inline(always)]
    pub fn pq_light(&self, signal: f32) -> f32 {
        pq_light(self.tables, signal)
    }

    /// Converts one color to a BGRA pixel, as in a row without tone detail.
    ///
    /// The color is linear BT.2020 light relative to SDR white.
    pub fn output(&self, light: [f32; 3]) -> [u8; 4] {
        let mut block = [[0.0; BLOCK]; 3];
        for (channel, light) in block.iter_mut().zip(light) {
            channel[0] = light;
        }
        let mut bgra = [[0; 4]; BLOCK];
        Srgb(self).encode(&block, None, &mut bgra);
        bgra[0]
    }

    /// Converts the row `y` of a picture to BGRA.
    ///
    /// `rgb48` has 6 bytes for each pixel: red, green and blue as 16-bit
    /// little-endian values. `bgra` has 4 bytes for each pixel. The conversion
    /// stops at the end of the shorter one.
    ///
    /// `y` selects the tone detail from [`ready_detail`](Self::ready_detail),
    /// if there is any.
    pub fn row(&self, y: usize, rgb48: &[u8], bgra: &mut [u8]) {
        let (pixels, _) = rgb48.as_chunks::<6>();
        let (out, _) = bgra.as_chunks_mut::<4>();
        let signals = Signals::new(self.transfer, self.primaries, self.tables);
        run_blocks([pixels], out, &signals, &Srgb(self), self.detail.rows(y));
    }

    /// Converts the row `y` of a Dolby Vision picture in IPT to BGRA.
    ///
    /// `rows` has the row from each of the three planes, with 16-bit
    /// little-endian samples and full chroma resolution (4:4:4). The
    /// conversion stops at the end of the shortest row. Dolby Vision always
    /// uses PQ here, so the signal curve of the mapper has no effect.
    ///
    /// `y` selects the tone detail from
    /// [`ready_reshaped_detail`](Self::ready_reshaped_detail), if there is
    /// any.
    pub fn reshaped_row(&self, reshaping: &Reshaping, y: usize, rows: [&[u8]; 3], bgra: &mut [u8]) {
        let planes = rows.map(|row| row.as_chunks::<2>().0);
        let (out, _) = bgra.as_chunks_mut::<4>();
        let reshaped = Reshaped {
            tables: self.tables,
            reshaping,
        };
        run_blocks(planes, out, &reshaped, &Srgb(self), self.detail.rows(y));
    }
}

/// Converts HDR pictures to 16-bit RGB48 for a TV.
///
/// For an SDR TV, the pictures get the same tone curves as in [`ToneMapper`].
/// They have BT.709 primaries and the signal curve of ITU-R BT.1886
/// ([`TV_GAMMA`]). For an HDR10 TV,
/// [`reshaped_hdr10_row`](Self::reshaped_hdr10_row) converts Dolby Vision
/// pictures to HDR10.
pub struct TvMapper {
    tables: &'static Tables,
    /// Those of the pictures' RGB.
    primaries: Primaries,
    /// Linear light in 0..=1 to a 16-bit BT.1886 sample.
    encode: Box<[u16; ENCODE_STEPS + 1]>,
    /// The brightest pictures get, relative to SDR white, if it's known.
    peak: Option<f32>,
    /// HDR10+'s curve for the scene, which fits pictures if given.
    curve: Curve,
    /// Dolby Vision's curve for the shot, which fits pictures if given,
    /// before HDR10+'s.
    shot: Shot,
    /// Its own curve, which fits pictures by neither.
    own: OwnCurve,
    /// The tone detail of the picture whose rows it fits, where its shot
    /// has some.
    detail: Detail,
}

impl Default for TvMapper {
    fn default() -> Self {
        Self::new()
    }
}

impl TvMapper {
    /// Creates a mapper.
    ///
    /// At first, the primaries are BT.2020, the general curve is
    /// [`ToneCurve::Reinhard`], and the peak is not known.
    pub fn new() -> Self {
        Self {
            tables: Tables::get(),
            primaries: Primaries::Bt2020,
            encode: encode_table(|light| (light.powf(1.0 / TV_GAMMA) * 65535.0).round() as u16),
            peak: None,
            curve: Curve::default(),
            shot: Shot::default(),
            own: OwnCurve::default(),
            detail: Detail::default(),
        }
    }

    /// Sets the primaries of the pictures.
    ///
    /// [`Primaries::of`] reads them from a frame. Dolby Vision pictures in IPT
    /// have none, so these have no effect on them.
    pub fn set_primaries(&mut self, primaries: Primaries) {
        self.primaries = primaries;
    }

    /// Sets the peak of the video in nits, or `None` if it is not known.
    ///
    /// The general curve uses it. [`peak_nits`](crate::peak_nits) reads it
    /// from a frame.
    pub fn set_peak(&mut self, nits: Option<f32>) {
        self.peak = nits.map(|nits| nits / REFERENCE_WHITE_NITS);
        self.own.set(self.own.curve, nits);
    }

    /// Sets the HDR10+ curve of the scene, or removes it with `None`.
    ///
    /// It replaces the general curve.
    pub fn set_curve(&mut self, curve: Option<&SceneCurve>) {
        self.curve.set(curve);
    }

    /// Sets the Dolby Vision curve of the shot, or removes it with `None`.
    ///
    /// It replaces the HDR10+ curve and the general curve, and includes the
    /// trims for an SDR TV. Call this function for each picture. It discards
    /// the tone detail of the picture before, so call
    /// [`ready_detail`](Self::ready_detail) after it.
    pub fn set_shot_curve(&mut self, curve: Option<&ShotCurve>) {
        self.shot.set(curve);
        self.detail.forget();
    }

    /// Prepares the tone detail of a picture with the signal curve `transfer`.
    ///
    /// Tone detail is the local contrast that Dolby Vision adds back after its
    /// tone curve. Call this function after
    /// [`set_shot_curve`](Self::set_shot_curve) and before [`row`](Self::row).
    /// If the curve has no tone detail, the rows get none.
    ///
    /// `rows(y)` returns the row `y` in the format of [`row`](Self::row). The
    /// function calls it from several threads, because it divides the work
    /// among the CPU cores.
    pub fn ready_detail<'a>(
        &mut self,
        transfer: Transfer,
        width: usize,
        height: usize,
        rows: impl Fn(usize) -> &'a [u8] + Sync,
    ) {
        let signals = Signals::new(transfer, self.primaries, self.tables);
        ready(
            &mut self.detail,
            &self.shot,
            width,
            height,
            |out, shot, y| {
                let (pixels, _) = rows(y).as_chunks::<6>();
                run_blocks([pixels], out, &signals, &Differences(shot), None);
            },
        );
    }

    /// Prepares the tone detail of a Dolby Vision picture in IPT.
    ///
    /// This is the same as [`ready_detail`](Self::ready_detail), but for
    /// [`reshaped_row`](Self::reshaped_row). `rows(y)` returns the row `y` of
    /// each of the three planes.
    pub fn ready_reshaped_detail<'a>(
        &mut self,
        reshaping: &Reshaping,
        width: usize,
        height: usize,
        rows: impl Fn(usize) -> [&'a [u8]; 3] + Sync,
    ) {
        let reshaped = Reshaped {
            tables: self.tables,
            reshaping,
        };
        ready(
            &mut self.detail,
            &self.shot,
            width,
            height,
            |out, shot, y| {
                let planes = rows(y).map(|row| row.as_chunks::<2>().0);
                run_blocks(planes, out, &reshaped, &Differences(shot), None);
            },
        );
    }

    /// Sets the general curve, for pictures without a curve in their metadata.
    pub fn set_tone_curve(&mut self, curve: ToneCurve) {
        self.own.set(curve, self.own.peak);
    }

    /// Converts the row `y` of a picture to SDR, in place.
    ///
    /// `transfer` is the signal curve of the picture. `rgb48` has 6 bytes for
    /// each pixel: red, green and blue as 16-bit little-endian values. Bytes
    /// after the last whole pixel do not change.
    ///
    /// `y` selects the tone detail from [`ready_detail`](Self::ready_detail),
    /// if there is any.
    pub fn row(&self, transfer: Transfer, y: usize, rgb48: &mut [u8]) {
        let (pixels, _) = rgb48.as_chunks_mut::<6>();
        let signals = Signals::new(transfer, self.primaries, self.tables);
        run_in_place(pixels, &signals, &Bt1886(self), self.detail.rows(y));
    }

    /// Converts the row `y` of a Dolby Vision picture in IPT to SDR.
    ///
    /// `rows` has the row from each of the three planes, with 16-bit
    /// little-endian samples and full chroma resolution (4:4:4). The
    /// conversion stops at the end of the shortest row.
    ///
    /// `y` selects the tone detail from
    /// [`ready_reshaped_detail`](Self::ready_reshaped_detail), if there is
    /// any.
    pub fn reshaped_row(
        &self,
        reshaping: &Reshaping,
        y: usize,
        rows: [&[u8]; 3],
        rgb48: &mut [u8],
    ) {
        let planes = rows.map(|row| row.as_chunks::<2>().0);
        let (out, _) = rgb48.as_chunks_mut::<6>();
        let reshaped = Reshaped {
            tables: self.tables,
            reshaping,
        };
        run_blocks(planes, out, &reshaped, &Bt1886(self), self.detail.rows(y));
    }

    /// Converts a row of a Dolby Vision picture in IPT to HDR10.
    ///
    /// The input is the same as for [`reshaped_row`](Self::reshaped_row). The
    /// output has BT.2020 primaries and PQ signals, with the brightness of the
    /// original.
    pub fn reshaped_hdr10_row(&self, reshaping: &Reshaping, rows: [&[u8]; 3], rgb48: &mut [u8]) {
        let planes = rows.map(|row| row.as_chunks::<2>().0);
        let (out, _) = rgb48.as_chunks_mut::<6>();
        let reshaped = Reshaped {
            tables: self.tables,
            reshaping,
        };
        run_blocks(planes, out, &reshaped, &Pq(self.tables), None);
    }
}

/// Ready `detail` for a picture fitted by `shot`'s curve, each row's
/// differences as `differences` writes them by its table, where it has tone
/// detail; else not ready for any.
fn ready(
    detail: &mut Detail,
    shot: &Shot,
    width: usize,
    height: usize,
    differences: impl Fn(&mut [f32], &ShotTable, usize) + Sync,
) {
    let picture = shot
        .curve
        .and_then(|curve| curve.active)
        .map_or(WHOLE_PICTURE, |active| active.edges());
    match shot.table.as_ref().filter(|table| table.detail() > 0.0) {
        Some(table) => detail.ready(width, height, picture, |y, out| {
            differences(out, table, y);
        }),
        None => detail.forget(),
    }
}

/// HDR10+'s curve for the scene a mapper fits pictures by, and its table
/// under SDR white, made again only when the curve changes.
#[derive(Default)]
struct Curve {
    curve: Option<SceneCurve>,
    /// None where there's no curve, or the scene fits under SDR white.
    table: Option<CurveTable>,
}

impl Curve {
    fn set(&mut self, curve: Option<&SceneCurve>) {
        if self.curve.as_ref() != curve {
            self.curve = curve.copied();
            self.table = curve.and_then(|curve| CurveTable::new(curve, 1.0));
        }
    }
}

/// Dolby Vision's curve for the shot a mapper fits pictures by, and its
/// table for an SDR screen, made again only when the curve changes.
#[derive(Default)]
struct Shot {
    curve: Option<ShotCurve>,
    table: Option<ShotTable>,
    /// The squeezes of its curves' mastering displays: a video's shots mostly
    /// have one.
    squeezes: Squeezes,
}

impl Shot {
    fn set(&mut self, curve: Option<&ShotCurve>) {
        if self.curve.as_ref() != curve {
            self.curve = curve.copied();
            self.table = curve.map(|curve| ShotTable::new(curve, &mut self.squeezes));
        }
    }
}

/// A mapper's own curve, which it fits pictures by where neither of their
/// video's does: Reinhard's past its knee, else looked up in a table for an
/// SDR screen, made again only when the curve or the video's peak changes.
struct OwnCurve {
    curve: ToneCurve,
    /// The video's peak, in nits, if it's known.
    peak: Option<f32>,
    /// Reinhard's knee: a share of SDR white.
    knee: f32,
    table: Option<LightTable>,
}

impl Default for OwnCurve {
    fn default() -> Self {
        Self {
            curve: ToneCurve::Reinhard,
            peak: None,
            knee: crate::KNEE,
            table: None,
        }
    }
}

impl OwnCurve {
    fn set(&mut self, curve: ToneCurve, peak: Option<f32>) {
        let table_changed = self.table.is_some() && peak != self.peak;
        if curve == self.curve && !table_changed {
            self.peak = peak;
            return;
        }
        self.curve = curve;
        self.peak = peak;
        match curve.fitted(1.0, peak) {
            Fit::Reinhard(knee) => {
                self.knee = knee;
                self.table = None;
            }
            Fit::Bt2390(fit) => self.table = Some(LightTable::new(|light| fit.light(light))),
            Fit::Shot(fit) => self.table = Some(LightTable::new(|light| fit.light(light))),
        }
    }
}

/// A table of what linear light in 0..=1 is encoded as, at each step.
fn encode_table<T: std::fmt::Debug>(encoded: impl Fn(f32) -> T) -> Box<[T; ENCODE_STEPS + 1]> {
    let table: Box<[T]> = (0..=ENCODE_STEPS)
        .map(|step| encoded(step as f32 / ENCODE_STEPS as f32))
        .collect();
    table.try_into().expect("a value at each step")
}

/// Linear light relative to SDR white, for a PQ signal in 0..=1.
#[inline(always)]
fn pq_light(tables: &Tables, signal: f32) -> f32 {
    tables.pq_nits(signal) * (1.0 / REFERENCE_WHITE_NITS)
}

/// Whether the CPU has AVX2 and FMA, x86-64-v3's vectors, which the rows
/// are built for as well as SSE2.
#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

/// A row's light, a block of pixels at a time, from `K` inputs: linear
/// BT.2020 light, relative to SDR white. A method inlined whole, where a
/// closure needn't be, so a row built for wider vectors has its blocks
/// built for them too.
trait Light<I, const K: usize> {
    fn light(&self, inputs: [&[I; BLOCK]; K]) -> Block;
}

/// RGB48LE pixels' signals, as `transfer` codes light.
struct Signals<'a> {
    transfer: Transfer,
    /// From their primaries to BT.2020's; none for BT.2020's own.
    to_bt2020: Option<&'static [[f32; 3]; 3]>,
    tables: &'a Tables,
}

impl<'a> Signals<'a> {
    fn new(transfer: Transfer, primaries: Primaries, tables: &'a Tables) -> Self {
        Self {
            transfer,
            to_bt2020: (primaries != Primaries::Bt2020).then(|| primaries.to_bt2020()),
            tables,
        }
    }

    /// PQ signals to light relative to SDR white.
    #[inline(always)]
    fn pq(&self, signal: &Block) -> Block {
        let mut light = [[0.0; BLOCK]; 3];
        for (light, signal) in light.iter_mut().zip(signal) {
            for (light, &signal) in light.iter_mut().zip(signal) {
                *light = pq_light(self.tables, signal);
            }
        }
        light
    }

    /// HLG signals to light relative to SDR white, on HLG's nominal
    /// display (`hlg_scene_to_nits`).
    #[inline(always)]
    fn hlg(&self, signal: &Block) -> Block {
        let mut scene = [[0.0; BLOCK]; 3];
        for (scene, signal) in scene.iter_mut().zip(signal) {
            for (scene, &signal) in scene.iter_mut().zip(signal) {
                *scene = self.tables.hlg_scene(signal);
            }
        }
        let mut light = [[0.0; BLOCK]; 3];
        for i in 0..BLOCK {
            let luma = bt2020_luma([scene[0][i], scene[1][i], scene[2][i]]);
            let gain = self.tables.hlg_gain(luma) * (1.0 / REFERENCE_WHITE_NITS);
            for (light, scene) in light.iter_mut().zip(&scene) {
                light[i] = scene[i] * gain;
            }
        }
        light
    }
}

impl Light<[u8; 6], 1> for Signals<'_> {
    #[inline(always)]
    fn light(&self, [pixels]: [&[[u8; 6]; BLOCK]; 1]) -> Block {
        let mut signal = [[0.0; BLOCK]; 3];
        for (i, pixel) in pixels.iter().enumerate() {
            for (c, channel) in signal.iter_mut().enumerate() {
                let code = u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]);
                channel[i] = f32::from(code) * (1.0 / 65535.0);
            }
        }
        let mut light = match self.transfer {
            Transfer::Pq => self.pq(&signal),
            Transfer::Hlg => self.hlg(&signal),
        };
        if let Some(matrix) = self.to_bt2020 {
            for i in 0..BLOCK {
                let rgb = by_rows(matrix, [light[0][i], light[1][i], light[2][i]]);
                for (light, c) in light.iter_mut().zip(rgb) {
                    light[i] = c;
                }
            }
        }
        light
    }
}

/// Dolby Vision's IPT, three planes of 16-bit samples, reshaped.
struct Reshaped<'a> {
    tables: &'a Tables,
    reshaping: &'a Reshaping,
}

impl Light<[u8; 2], 3> for Reshaped<'_> {
    #[inline(always)]
    fn light(&self, planes: [&[[u8; 2]; BLOCK]; 3]) -> Block {
        let mut samples = [[0.0; BLOCK]; 3];
        for (samples, plane) in samples.iter_mut().zip(planes) {
            for (s, &code) in samples.iter_mut().zip(plane) {
                // 16-bit samples hold the base layer's codes in their top
                // bits.
                *s = f32::from(u16::from_le_bytes(code)) * (1.0 / 65536.0);
            }
        }
        let mut lms = self.reshaping.lms_signals(samples);
        for lms in &mut lms {
            for lms in lms {
                *lms = pq_light(self.tables, *lms);
            }
        }
        self.reshaping.lms_to_rgbs(lms)
    }
}

/// How a row's light is written out, a block of pixels at a time.
trait Encoding {
    /// A pixel, written.
    type Pixel: Copy + Default;

    /// `light` written into `out`, by `detail` where it has tone detail.
    fn encode(&self, light: &Block, detail: Option<&DetailBlock>, out: &mut [Self::Pixel; BLOCK]);
}

/// For an SDR screen: fitted to SDR, as BGRA by the mapper's sRGB table.
struct Srgb<'a>(&'a ToneMapper);

impl Encoding for Srgb<'_> {
    type Pixel = [u8; 4];

    #[inline(always)]
    fn encode(&self, light: &Block, detail: Option<&DetailBlock>, out: &mut [[u8; 4]; BLOCK]) {
        let mapper = self.0;
        let steps = fitted(
            light,
            mapper.peak,
            &mapper.curve,
            &mapper.shot,
            &mapper.own,
            detail,
        );
        for (i, out) in out.iter_mut().enumerate() {
            let byte = |c: usize| self.0.encode[steps[c][i].clamp(0, ENCODE_STEPS as i32) as usize];
            *out = [byte(2), byte(1), byte(0), 255];
        }
    }
}

/// For an SDR TV: fitted to SDR, as RGB48LE by the mapper's BT.1886
/// table.
struct Bt1886<'a>(&'a TvMapper);

impl Encoding for Bt1886<'_> {
    type Pixel = [u8; 6];

    #[inline(always)]
    fn encode(&self, light: &Block, detail: Option<&DetailBlock>, out: &mut [[u8; 6]; BLOCK]) {
        let mapper = self.0;
        let steps = fitted(
            light,
            mapper.peak,
            &mapper.curve,
            &mapper.shot,
            &mapper.own,
            detail,
        );
        for (i, out) in out.iter_mut().enumerate() {
            let sample = |c: usize| {
                self.0.encode[steps[c][i].clamp(0, ENCODE_STEPS as i32) as usize].to_le_bytes()
            };
            let ([r0, r1], [g0, g1], [b0, b1]) = (sample(0), sample(1), sample(2));
            *out = [r0, r1, g0, g1, b0, b1];
        }
    }
}

/// For an HDR10 TV: as it is, RGB48LE in BT.2020's primaries, coded in PQ.
struct Pq<'a>(&'a Tables);

impl Encoding for Pq<'_> {
    type Pixel = [u8; 6];

    #[inline(always)]
    fn encode(&self, light: &Block, _: Option<&DetailBlock>, out: &mut [[u8; 6]; BLOCK]) {
        let mut codes = [[0u16; BLOCK]; 3];
        for (codes, light) in codes.iter_mut().zip(light) {
            for (code, &light) in codes.iter_mut().zip(light) {
                let signal = self.0.pq_signal(light * REFERENCE_WHITE_NITS);
                *code = nearest(signal * 65535.0).clamp(0, 65535) as u16;
            }
        }
        for (i, out) in out.iter_mut().enumerate() {
            let ([r0, r1], [g0, g1], [b0, b1]) = (
                codes[0][i].to_le_bytes(),
                codes[1][i].to_le_bytes(),
                codes[2][i].to_le_bytes(),
            );
            *out = [r0, r1, g0, g1, b0, b1];
        }
    }
}

/// For tone detail: how far a shot's curve takes each pixel's brightest
/// channel down, in PQ (`ShotTable::difference`).
struct Differences<'a>(&'a ShotTable);

impl Encoding for Differences<'_> {
    type Pixel = f32;

    #[inline(always)]
    fn encode(&self, light: &Block, _: Option<&DetailBlock>, out: &mut [f32; BLOCK]) {
        for (i, out) in out.iter_mut().enumerate() {
            *out = (self.0).difference(bt2020_to_bt709([light[0][i], light[1][i], light[2][i]]));
        }
    }
}

/// Linear BT.2020 light, relative to SDR white, fitted to SDR: in BT.709,
/// by Dolby Vision's `shot` curve, if given, with tone detail by `detail`,
/// else under SDR white by
/// HDR10+'s `curve` for the scene, if given, or by its `own` curve: looked
/// up in its table, or Reinhard's (`reinhard`) to the video's `peak`; as
/// each channel's step in an encoding table.
#[inline(always)]
fn fitted(
    light: &Block,
    peak: Option<f32>,
    curve: &Curve,
    shot: &Shot,
    own: &OwnCurve,
    detail: Option<&DetailBlock>,
) -> [[i32; BLOCK]; 3] {
    if let Some(shot) = &shot.table {
        return shot_curved(light, shot, detail);
    }
    if let Some(curve) = &curve.table {
        return looked_up(light, |brightest| curve.tone(brightest));
    }
    if let Some(table) = &own.table {
        return looked_up(light, |brightest| table.tone(brightest));
    }
    let knee = own.knee;
    let room = 1.0 - knee;
    match peak {
        Some(peak) => {
            // How many rooms past the knee the peak is: one if it fits.
            let white = ((peak - knee) / room).max(1.0);
            let over = 1.0 / (white * white);
            eased(light, knee, |past| {
                (past * (1.0 + past * over) / (1.0 + past)).min(1.0)
            })
        }
        None => eased(light, knee, |past| 1.0 - exp_neg(past)),
    }
}

/// As `fitted`, Reinhard's curve eased past `knee` by `eased`, of how many
/// rooms past it a pixel is (see `reinhard`).
#[inline(always)]
fn eased(light: &Block, knee: f32, eased: impl Fn(f32) -> f32) -> [[i32; BLOCK]; 3] {
    let room = 1.0 - knee;
    let per_room = 1.0 / room;
    let mut steps = [[0i32; BLOCK]; 3];
    for i in 0..BLOCK {
        let rgb = bt2020_to_bt709([light[0][i], light[1][i], light[2][i]]);
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        let past = (brightest - knee) * per_room;
        let scale = if brightest > knee {
            (knee + room * eased(past)) / brightest
        } else {
            1.0
        };
        for (steps, c) in steps.iter_mut().zip(rgb) {
            steps[i] = nearest(unit(c * scale) * ENCODE_STEPS as f32);
        }
    }
    steps
}

/// As `fitted`, by a mapper's own curve or HDR10+'s for the scene: the
/// brightest channel looked up in its table by `tone`, the others scaled
/// with it.
#[inline(always)]
fn looked_up(light: &Block, tone: impl Fn(f32) -> f32) -> [[i32; BLOCK]; 3] {
    let mut steps = [[0i32; BLOCK]; 3];
    for i in 0..BLOCK {
        let rgb = bt2020_to_bt709([light[0][i], light[1][i], light[2][i]]);
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        let scale = if brightest > 0.0 {
            tone(brightest) / brightest
        } else {
            1.0
        };
        for (steps, c) in steps.iter_mut().zip(rgb) {
            steps[i] = nearest(unit(c * scale) * ENCODE_STEPS as f32);
        }
    }
    steps
}

/// As `fitted`, by Dolby Vision's curve for the shot and its trims, with
/// tone detail by `detail`.
#[inline(always)]
fn shot_curved(light: &Block, shot: &ShotTable, detail: Option<&DetailBlock>) -> [[i32; BLOCK]; 3] {
    let mut steps = [[0i32; BLOCK]; 3];
    for i in 0..BLOCK {
        let detail = detail.map_or([0.0; 2], |[blurred, kept]| [blurred[i], kept[i]]);
        let rgb = shot.tone(
            bt2020_to_bt709([light[0][i], light[1][i], light[2][i]]),
            detail,
        );
        for (steps, c) in steps.iter_mut().zip(rgb) {
            steps[i] = nearest(unit(c) * ENCODE_STEPS as f32);
        }
    }
    steps
}

/// `light` of `inputs` encoded into `out`, as far as all of them go, by
/// the row's tone detail `detail` (see `by_blocks`): on x86_64 built for
/// AVX2 and FMA too, and run so where the CPU has them.
#[inline(always)]
fn run_blocks<I: Copy + Default, const K: usize, E: Encoding>(
    inputs: [&[I]; K],
    out: &mut [E::Pixel],
    light: &impl Light<I, K>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU has AVX2 and FMA, which it's built for.
        return unsafe { by_blocks_avx2(inputs, out, light, encoding, detail) };
    }
    by_blocks(inputs, out, light, encoding, detail);
}

/// `by_blocks`, built for AVX2 and FMA.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn by_blocks_avx2<I: Copy + Default, const K: usize, E: Encoding>(
    inputs: [&[I]; K],
    out: &mut [E::Pixel],
    light: &impl Light<I, K>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    by_blocks(inputs, out, light, encoding, detail);
}

/// `light` of `pixels` encoded over them, by the row's tone detail
/// `detail` (see `in_place`): on x86_64 built for AVX2 and FMA too, and
/// run so where the CPU has them.
#[inline(always)]
fn run_in_place<P: Copy + Default, E: Encoding<Pixel = P>>(
    pixels: &mut [P],
    light: &impl Light<P, 1>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU has AVX2 and FMA, which it's built for.
        return unsafe { in_place_avx2(pixels, light, encoding, detail) };
    }
    in_place(pixels, light, encoding, detail);
}

/// `in_place`, built for AVX2 and FMA.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn in_place_avx2<P: Copy + Default, E: Encoding<Pixel = P>>(
    pixels: &mut [P],
    light: &impl Light<P, 1>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    in_place(pixels, light, encoding, detail);
}

/// The tone detail of the block of pixels from `x` of a row: none where
/// the row has none.
#[inline(always)]
fn detail_block(detail: Option<DetailRows>, x: usize) -> Option<DetailBlock> {
    detail.map(|rows| {
        let mut block = [[0.0; BLOCK]; 2];
        for i in 0..BLOCK {
            [block[0][i], block[1][i]] = rows.at(x + i);
        }
        block
    })
}

/// `light` of `inputs` encoded into `out` a block of pixels at a time, as
/// far as all of them go, by the row's tone detail `detail`: a short last
/// block through copies, by the same calls, so they're inlined once.
#[inline(always)]
fn by_blocks<I: Copy + Default, const K: usize, E: Encoding>(
    inputs: [&[I]; K],
    out: &mut [E::Pixel],
    light: &impl Light<I, K>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    let len = inputs
        .iter()
        .fold(out.len(), |len, input| len.min(input.len()));
    let (outs, out_rest) = out[..len].as_chunks_mut::<BLOCK>();
    let whole = outs.len();
    let inputs = inputs.map(|input| {
        let (blocks, rest) = input[..len].as_chunks::<BLOCK>();
        (&blocks[..whole], rest)
    });
    let last = inputs.map(|(_, rest)| {
        let mut last = [I::default(); BLOCK];
        last[..rest.len()].copy_from_slice(rest);
        last
    });
    let mut last_out = [E::Pixel::default(); BLOCK];
    for n in 0..whole + usize::from(!out_rest.is_empty()) {
        let (inputs, out) = if n < whole {
            (inputs.map(|(blocks, _)| &blocks[n]), &mut outs[n])
        } else {
            (last.each_ref(), &mut last_out)
        };
        let detail = detail_block(detail, n * BLOCK);
        encoding.encode(&light.light(inputs), detail.as_ref(), out);
    }
    out_rest.copy_from_slice(&last_out[..out_rest.len()]);
}

/// `light` of `pixels` encoded over them a block at a time, each block's
/// light worked out before it's written over, by the row's tone detail
/// `detail`: a short last block through a copy, by the same calls, so
/// they're inlined once.
#[inline(always)]
fn in_place<P: Copy + Default, E: Encoding<Pixel = P>>(
    pixels: &mut [P],
    light: &impl Light<P, 1>,
    encoding: &E,
    detail: Option<DetailRows>,
) {
    let (blocks, rest) = pixels.as_chunks_mut::<BLOCK>();
    let mut last = [P::default(); BLOCK];
    last[..rest.len()].copy_from_slice(rest);
    let short = (!rest.is_empty()).then_some(&mut last);
    for (n, block) in blocks.iter_mut().chain(short).enumerate() {
        let light = light.light([block]);
        let detail = detail_block(detail, n * BLOCK);
        encoding.encode(&light, detail.as_ref(), block);
    }
    rest.copy_from_slice(&last[..rest.len()]);
}

/// e^-x for x of 0 and up, within about 2·10⁻⁷: plain arithmetic, which
/// the compiler works out four at a time, where `exp` is a call.
#[inline(always)]
fn exp_neg(x: f32) -> f32 {
    // 2^t, as 2^n · 2^f: n whole, f within a half of 0.
    let t = (-x * std::f32::consts::LOG2_E).clamp(-125.0, 0.0);
    let n = nearest(t);
    let f = t - n as f32;
    // 2^f's Taylor series, to f⁶.
    let power = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5
                + f * (0.055_504_11
                    + f * (0.009_618_129 + f * (0.001_333_355_8 + f * 0.000_154_035_3)))));
    power * f32::from_bits(((n + 127) as u32) << 23)
}

/// Applies a gamma adjustment to an encoded signal.
///
/// The result is `signal^(1/gamma)`. A gamma above 1 makes shadows and
/// midtones brighter, and a gamma below 1 makes them darker. Black and SDR
/// white do not change. The same formula applies to signals above SDR white.
pub fn apply_gamma(signal: f32, gamma: f32) -> f32 {
    signal.signum() * signal.abs().powf(1.0 / gamma)
}

#[cfg(test)]
#[path = "tests/mapper.rs"]
mod tests;
