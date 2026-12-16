//! The constants of HDR's light, which the build script writes into the
//! shaders' preludes (`shaders`) too, so the GPU has them as they are here.

/// HDR reference white (BT.2408), shown as SDR white.
pub const REFERENCE_WHITE_NITS: f32 = 203.0;
/// The display HLG is rendered for (BT.2100's nominal 1000 nits), which
/// sets its system gamma of 1.2.
pub const HLG_PEAK_NITS: f32 = 1000.0;
pub const HLG_GAMMA: f32 = 1.2;
/// The power a TV decodes SDR with (BT.1886).
pub const TV_GAMMA: f32 = 2.4;
/// Brightness below this share of the headroom is left alone by Reinhard's
/// curve.
pub const KNEE: f32 = 0.5;
/// PQ's peak, which no video is mastered over.
pub const PQ_PEAK_NITS: f32 = 10000.0;

/// PQ's constants (SMPTE ST 2084).
pub const PQ_M1: f32 = 2610.0 / 16384.0;
pub const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
pub const PQ_C1: f32 = 3424.0 / 4096.0;
pub const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
pub const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;
/// HLG's OETF constants (BT.2100).
pub const HLG_A: f32 = 0.178_832_77;
pub const HLG_B: f32 = 1.0 - 4.0 * HLG_A;
pub const HLG_C: f32 = 0.559_910_7;
/// BT.2020's luma weights of R, G and B.
pub const BT2020_LUMA: [f32; 3] = [0.2627, 0.6780, 0.0593];
/// BT.709's luma weights of R, G and B, which a shot's saturation is
/// measured against.
pub const BT709_LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Linear BT.2020 RGB to linear BT.709 (sRGB) RGB, by rows.
pub const BT2020_TO_BT709: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_850],
    [-0.124_550, 1.1329, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_73],
];
/// Linear BT.709 (sRGB) RGB to linear BT.2020 RGB (BT.2087), by rows.
pub const BT709_TO_BT2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];
