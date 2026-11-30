//! HDR pictures fitted to an SDR screen on the CPU, a row at a time: PQ
//! and HLG in BT.2020, as RGB48 from swscale, or Dolby Vision's IPT
//! reshaped, into 8-bit BGRA. Plays shares the rows out among its threads.

use crate::{
    REFERENCE_WHITE_NITS, Reshaping, Tables, Transfer, bt2020_to_bt709, hlg_scene_to_nits,
    srgb_encode, tone_map,
};

/// Steps in the encoding table, enough that dark tones don't band.
const ENCODE_STEPS: usize = 16384;

/// Turns HDR pictures, as nonlinear BT.2020 RGB48 from swscale, into 8-bit
/// BGRA for an SDR screen.
pub struct ToneMapper {
    transfer: Transfer,
    tables: &'static Tables,
    /// Linear light in 0..=1 to an sRGB byte, with `gamma` applied.
    encode: Vec<u8>,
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

    fn encode_table(gamma: f32) -> Vec<u8> {
        (0..=ENCODE_STEPS)
            .map(|i| {
                let signal = srgb_encode(i as f32 / ENCODE_STEPS as f32);
                (apply_gamma(signal, gamma) * 255.0).round() as u8
            })
            .collect()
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

    /// One pixel, from 16-bit nonlinear BT.2020 RGB to BGRA.
    pub(crate) fn pixel(&self, rgb: [u16; 3]) -> [u8; 4] {
        let signal = rgb.map(|c| f32::from(c) / 65535.0);
        let nits = match self.transfer {
            Transfer::Pq => signal.map(|signal| self.tables.pq_nits(signal)),
            Transfer::Hlg => hlg_scene_to_nits(signal.map(|signal| self.tables.hlg_scene(signal))),
        };
        self.output(nits.map(|nits| nits / REFERENCE_WHITE_NITS))
    }

    /// Linear light relative to SDR white, for a PQ signal in 0..=1.
    pub fn pq_light(&self, signal: f32) -> f32 {
        self.tables.pq_nits(signal) / REFERENCE_WHITE_NITS
    }

    /// Linear BT.2020 light, relative to SDR white, to a BGRA pixel.
    pub fn output(&self, light: [f32; 3]) -> [u8; 4] {
        let [r, g, b] = tone_map(bt2020_to_bt709(light), 1.0, self.peak);
        let encode = |c: f32| self.encode[(c.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize];
        [encode(b), encode(g), encode(r), 255]
    }

    /// A row of RGB48LE pixels, 6 bytes each, into BGRA, as far as both go.
    pub fn row(&self, rgb48: &[u8], bgra: &mut [u8]) {
        let (pixels, _) = rgb48.as_chunks::<6>();
        let (outs, _) = bgra.as_chunks_mut::<4>();
        for (pixel, out) in pixels.iter().zip(outs) {
            let sample = |i: usize| u16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]);
            *out = self.pixel([sample(0), sample(1), sample(2)]);
        }
    }

    /// A row of Dolby Vision's IPT, from its three 16-bit planes' rows
    /// (swscale's 4:4:4), reshaped by `reshaping` into BGRA, a pixel for
    /// each of `bgra`'s. This is a PQ tone mapper.
    pub fn reshaped_row(&self, reshaping: &Reshaping, rows: [&[u8]; 3], bgra: &mut [u8]) {
        let (out, _) = bgra.as_chunks_mut::<4>();
        for (x, out) in out.iter_mut().enumerate() {
            // 16-bit samples hold the base layer's codes in their top bits.
            let samples = rows
                .map(|row| f32::from(u16::from_le_bytes([row[2 * x], row[2 * x + 1]])) / 65536.0);
            let lms = reshaping
                .lms_signal(samples)
                .map(|signal| self.pq_light(signal));
            *out = self.output(reshaping.lms_to_rgb(lms));
        }
    }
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
