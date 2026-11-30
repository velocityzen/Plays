//! HDR pictures fitted to an SDR screen on the CPU, a row at a time: PQ
//! and HLG in BT.2020, as RGB48 from swscale, or Dolby Vision's IPT
//! reshaped, into 8-bit BGRA. Plays shares the rows out among its threads.
//!
//! A row goes a block of pixels at a time, each channel's apart, so the
//! compiler works out the matrix, the tone curve and the encoding's index
//! for four pixels at once; only the tables are read a pixel at a time. On
//! x86_64, built for SSE2's four, a row is built for AVX2's eight too, and
//! runs so where the CPU has them.

use crate::light::bt2020_luma;
use crate::tables::{nearest, unit};
use crate::{
    KNEE, REFERENCE_WHITE_NITS, Reshaping, Tables, Transfer, bt2020_to_bt709, srgb_encode,
};

/// Steps in the encoding table, enough that dark tones don't band.
const ENCODE_STEPS: usize = 16384;

/// Pixels worked out at once.
const BLOCK: usize = 8;

/// A block of pixels' light (or signals), each channel's apart.
type Block = [[f32; BLOCK]; 3];

/// Above the knee, to SDR white: the room the tone curve has.
const ROOM: f32 = 1.0 - KNEE;

/// Turns HDR pictures, as nonlinear BT.2020 RGB48 from swscale, into 8-bit
/// BGRA for an SDR screen.
pub struct ToneMapper {
    transfer: Transfer,
    tables: &'static Tables,
    /// Linear light in 0..=1 to an sRGB byte, with `gamma` applied.
    encode: Box<[u8; ENCODE_STEPS + 1]>,
    gamma: f32,
    /// The brightest pictures get, relative to SDR white, if it's known.
    peak: Option<f32>,
}

impl ToneMapper {
    pub fn new(transfer: Transfer) -> Self {
        Self {
            transfer,
            tables: Tables::get(),
            encode: Self::encode_table(1.0),
            gamma: 1.0,
            peak: None,
        }
    }

    #[inline]
    fn encode_table(gamma: f32) -> Box<[u8; ENCODE_STEPS + 1]> {
        let mut table: Box<[u8; ENCODE_STEPS + 1]> = vec![0; ENCODE_STEPS + 1]
            .into_boxed_slice()
            .try_into()
            .expect("a byte at each step");
        for (i, byte) in table.iter_mut().enumerate() {
            let signal = srgb_encode(i as f32 / ENCODE_STEPS as f32);
            // A gamma of 1 leaves it be, as `apply_gamma` would.
            let signal = if gamma == 1.0 {
                signal
            } else {
                apply_gamma(signal, gamma)
            };
            *byte = (signal * 255.0).round() as u8;
        }
        table
    }

    /// Fit pictures from now on to their video's peak, in nits
    /// (`peak_nits`), if it's known.
    pub fn set_peak(&mut self, nits: Option<f32>) {
        self.peak = nits.map(|nits| nits / REFERENCE_WHITE_NITS);
    }

    /// Apply `gamma` (see `apply_gamma`) to pictures from now on. For an
    /// SDR screen it comes after tone mapping, as on the GPU.
    pub fn set_gamma(&mut self, gamma: f32) {
        if gamma != self.gamma {
            self.encode = Self::encode_table(gamma);
            self.gamma = gamma;
        }
    }

    /// One pixel, from 16-bit nonlinear BT.2020 RGB to BGRA, as in a row.
    #[cfg(test)]
    fn pixel(&self, rgb: [u16; 3]) -> [u8; 4] {
        let [[r0, r1], [g0, g1], [b0, b1]] = rgb.map(u16::to_le_bytes);
        let mut bgra = [0; 4];
        self.row(&[r0, r1, g0, g1, b0, b1], &mut bgra);
        bgra
    }

    /// Linear light relative to SDR white, for a PQ signal in 0..=1.
    #[inline(always)]
    pub fn pq_light(&self, signal: f32) -> f32 {
        self.tables.pq_nits(signal) * (1.0 / REFERENCE_WHITE_NITS)
    }

    /// Linear BT.2020 light, relative to SDR white, to a BGRA pixel, as in
    /// a row.
    pub fn output(&self, light: [f32; 3]) -> [u8; 4] {
        let mut block = [[0.0; BLOCK]; 3];
        for (channel, light) in block.iter_mut().zip(light) {
            channel[0] = light;
        }
        let mut bgra = [[0; 4]; BLOCK];
        self.encode_block(&block, &mut bgra);
        bgra[0]
    }

    /// A row of RGB48LE pixels, 6 bytes each, into BGRA, as far as both go.
    pub fn row(&self, rgb48: &[u8], bgra: &mut [u8]) {
        #[cfg(target_arch = "x86_64")]
        if avx2() {
            // SAFETY: the CPU has AVX2 and FMA, which it's built for.
            return unsafe { self.row_avx2(rgb48, bgra) };
        }
        self.row_as_built(rgb48, bgra);
    }

    /// `row`, built for AVX2 and FMA.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn row_avx2(&self, rgb48: &[u8], bgra: &mut [u8]) {
        self.row_as_built(rgb48, bgra);
    }

    #[inline(always)]
    fn row_as_built(&self, rgb48: &[u8], bgra: &mut [u8]) {
        let (pixels, _) = rgb48.as_chunks::<6>();
        let (out, _) = bgra.as_chunks_mut::<4>();
        by_blocks([pixels], out, &Signals(self));
    }

    /// PQ signals to light relative to SDR white.
    #[inline(always)]
    fn pq_block(&self, signal: &Block) -> Block {
        let mut light = [[0.0; BLOCK]; 3];
        for (light, signal) in light.iter_mut().zip(signal) {
            for (light, &signal) in light.iter_mut().zip(signal) {
                *light = self.pq_light(signal);
            }
        }
        light
    }

    /// HLG signals to light relative to SDR white, on HLG's nominal
    /// display (`hlg_scene_to_nits`).
    #[inline(always)]
    fn hlg_block(&self, signal: &Block) -> Block {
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

    /// Linear BT.2020 light, relative to SDR white, to BGRA: in BT.709,
    /// under SDR white by the tone curve (`tone_map`), encoded as sRGB.
    #[inline(always)]
    fn encode_block(&self, light: &Block, out: &mut [[u8; 4]; BLOCK]) {
        match self.peak {
            Some(peak) => {
                // How many rooms past the knee the peak is: one if it fits.
                let white = ((peak - KNEE) / ROOM).max(1.0);
                let over = 1.0 / (white * white);
                self.encode_eased(light, out, |past| {
                    (past * (1.0 + past * over) / (1.0 + past)).min(1.0)
                });
            }
            None => self.encode_eased(light, out, |past| 1.0 - exp_neg(past)),
        }
    }

    /// As `encode_block`, the tone curve eased past the knee by `eased`,
    /// of how many rooms past it a pixel is (see `tone_curve`).
    #[inline(always)]
    fn encode_eased(&self, light: &Block, out: &mut [[u8; 4]; BLOCK], eased: impl Fn(f32) -> f32) {
        let mut index = [[0i32; BLOCK]; 3];
        for i in 0..BLOCK {
            let rgb = bt2020_to_bt709([light[0][i], light[1][i], light[2][i]]);
            let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
            let past = (brightest - KNEE) * (1.0 / ROOM);
            let scale = if brightest > KNEE {
                (KNEE + ROOM * eased(past)) / brightest
            } else {
                1.0
            };
            for (index, c) in index.iter_mut().zip(rgb) {
                index[i] = nearest(unit(c * scale) * ENCODE_STEPS as f32);
            }
        }
        for (i, out) in out.iter_mut().enumerate() {
            let byte = |c: usize| self.encode[index[c][i].clamp(0, ENCODE_STEPS as i32) as usize];
            *out = [byte(2), byte(1), byte(0), 255];
        }
    }

    /// A row of Dolby Vision's IPT, from its three 16-bit planes' rows
    /// (swscale's 4:4:4), reshaped by `reshaping` into BGRA, as far as all
    /// go. This is a PQ tone mapper.
    pub fn reshaped_row(&self, reshaping: &Reshaping, rows: [&[u8]; 3], bgra: &mut [u8]) {
        #[cfg(target_arch = "x86_64")]
        if avx2() {
            // SAFETY: the CPU has AVX2 and FMA, which it's built for.
            return unsafe { self.reshaped_row_avx2(reshaping, rows, bgra) };
        }
        self.reshaped_row_as_built(reshaping, rows, bgra);
    }

    /// `reshaped_row`, built for AVX2 and FMA.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn reshaped_row_avx2(&self, reshaping: &Reshaping, rows: [&[u8]; 3], bgra: &mut [u8]) {
        self.reshaped_row_as_built(reshaping, rows, bgra);
    }

    #[inline(always)]
    fn reshaped_row_as_built(&self, reshaping: &Reshaping, rows: [&[u8]; 3], bgra: &mut [u8]) {
        let planes = rows.map(|row| row.as_chunks::<2>().0);
        let (out, _) = bgra.as_chunks_mut::<4>();
        by_blocks(planes, out, &Reshaped(self, reshaping));
    }
}

/// Whether the CPU has AVX2 and FMA, x86-64-v3's vectors, which the rows
/// are built for as well as SSE2.
#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

/// A row's work on a block of pixels, from `K` inputs into BGRA: a method
/// inlined whole, where a closure needn't be, so a row built for wider
/// vectors has its blocks built for them too.
trait Kernel<I, const K: usize> {
    fn block(&self, inputs: [&[I; BLOCK]; K], out: &mut [[u8; 4]; BLOCK]);
}

/// RGB48LE pixels' signals, as the mapper's transfer has them.
struct Signals<'a>(&'a ToneMapper);

impl Kernel<[u8; 6], 1> for Signals<'_> {
    #[inline(always)]
    fn block(&self, [pixels]: [&[[u8; 6]; BLOCK]; 1], out: &mut [[u8; 4]; BLOCK]) {
        let mapper = self.0;
        let mut signal = [[0.0; BLOCK]; 3];
        for (i, pixel) in pixels.iter().enumerate() {
            for (c, channel) in signal.iter_mut().enumerate() {
                let code = u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]);
                channel[i] = f32::from(code) * (1.0 / 65535.0);
            }
        }
        let light = match mapper.transfer {
            Transfer::Pq => mapper.pq_block(&signal),
            Transfer::Hlg => mapper.hlg_block(&signal),
        };
        mapper.encode_block(&light, out);
    }
}

/// Dolby Vision's IPT, three planes of 16-bit samples, reshaped.
struct Reshaped<'a>(&'a ToneMapper, &'a Reshaping);

impl Kernel<[u8; 2], 3> for Reshaped<'_> {
    #[inline(always)]
    fn block(&self, planes: [&[[u8; 2]; BLOCK]; 3], out: &mut [[u8; 4]; BLOCK]) {
        let Self(mapper, reshaping) = *self;
        let mut samples = [[0.0; BLOCK]; 3];
        for (samples, plane) in samples.iter_mut().zip(planes) {
            for (s, &code) in samples.iter_mut().zip(plane) {
                // 16-bit samples hold the base layer's codes in their top
                // bits.
                *s = f32::from(u16::from_le_bytes(code)) * (1.0 / 65536.0);
            }
        }
        let mut lms = reshaping.lms_signals(samples);
        for lms in &mut lms {
            for lms in lms {
                *lms = mapper.pq_light(*lms);
            }
        }
        mapper.encode_block(&reshaping.lms_to_rgbs(lms), out);
    }
}

/// `kernel` over `inputs` and `out` a block of pixels at a time, as far as
/// all of them go: a short last block through copies, by the same call,
/// so the kernel's inlined once.
#[inline(always)]
fn by_blocks<I: Copy + Default, const K: usize>(
    inputs: [&[I]; K],
    out: &mut [[u8; 4]],
    kernel: &impl Kernel<I, K>,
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
    let mut last_out = [[0; 4]; BLOCK];
    for n in 0..whole + usize::from(!out_rest.is_empty()) {
        let (inputs, out) = if n < whole {
            (inputs.map(|(blocks, _)| &blocks[n]), &mut outs[n])
        } else {
            (last.each_ref(), &mut last_out)
        };
        kernel.block(inputs, out);
    }
    out_rest.copy_from_slice(&last_out[..out_rest.len()]);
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

/// Gamma bends an encoded signal between black and SDR white, which stay
/// put: `signal^(1/gamma)`. Above 1 lifts shadows and midtones, below 1
/// sinks them. Signals above white (HDR highlights) bend the same way.
pub fn apply_gamma(signal: f32, gamma: f32) -> f32 {
    signal.signum() * signal.abs().powf(1.0 / gamma)
}

#[cfg(test)]
#[path = "tests/mapper.rs"]
mod tests;
