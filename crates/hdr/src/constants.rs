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

/// Linear BT.709 (sRGB) RGB to BT.2100's LMS, by rows: BT.2020's to LMS
/// (ICtCp's) after `BT709_TO_BT2020`.
pub const BT709_TO_LMS: [[f32; 3]; 3] = [
    [0.295_809_2, 0.623_101, 0.081_089_13],
    [0.156_248_74, 0.727_325_4, 0.116_425_03],
    [0.035_135_25, 0.156_574_42, 0.808_289_36],
];
/// BT.2100's LMS to linear BT.709 (sRGB) RGB, by rows: `BT709_TO_LMS`'s
/// inverse.
pub const LMS_TO_BT709: [[f32; 3]; 3] = [
    [6.173_362_6, -5.320_38, 0.147_017_65],
    [-1.324_31, 2.560_225_4, -0.235_914_43],
    [-0.011_817_644, -0.264_671_68, 1.276_489_3],
];
/// PQ-encoded LMS to ICtCp, by rows (BT.2100).
pub const LMS_TO_ICTCP: [[f32; 3]; 3] = [
    [0.5, 0.5, 0.0],
    [6610.0 / 4096.0, -13613.0 / 4096.0, 7003.0 / 4096.0],
    [17933.0 / 4096.0, -17390.0 / 4096.0, -543.0 / 4096.0],
];
/// ICtCp to PQ-encoded LMS, by rows: `LMS_TO_ICTCP`'s inverse.
pub const ICTCP_TO_LMS: [[f32; 3]; 3] = [
    [1.0, 0.008_609_037, 0.111_029_625],
    [1.0, -0.008_609_037, -0.111_029_625],
    [1.0, 0.560_031_34, -0.320_627_18],
];
/// The hues in ICtCp, `atan2(Cp, Ct)` in radians, of BT.709's red, yellow,
/// green, cyan, blue and magenta at Dolby's 100-nit SDR white, which
/// Dolby Vision's six-vector trims are for: each a turn further round than
/// the one before.
pub const SIX_VECTOR_HUES: [f32; 6] = [
    1.947_971, 2.990_98, -2.964_056, -1.644_523, -0.527_129, 0.462_999,
];
/// Tone detail's blur of how a picture's fitting flattened it (US
/// 9,961,237): a Gaussian's weights of σ 2 pixels, from a pixel out, across
/// a row to 5 pixels either side, and down a column to 2, each summing to 1.
pub const DETAIL_ACROSS: [f32; 6] = [
    0.200_565_41,
    0.176_998_36,
    0.121_649_07,
    0.065_114_06,
    0.027_143_577,
    0.008_812_229,
];
pub const DETAIL_DOWN: [f32; 3] = [0.251_379_13, 0.221_841_29, 0.152_469_14];
/// Tone detail's edge mask: its weight of the blur's slopes, past which a
/// pixel is an edge and keeps none of it (the patent's WMSE).
pub const DETAIL_EDGES: f32 = 4.0;

/// How far a color goes toward the edge of a screen's gamut, as a share of
/// the edge's chroma in ICtCp at its intensity and hue, before it's
/// squeezed in from a mastering display's wider gamut (`gamut`).
pub const SQUEEZE_FROM: f32 = 0.8;
/// The intensities and hues in a gamut squeeze's table (`gamut`), which
/// the shaders read as a texture that many texels down and across. The
/// screen's edge has a steep peak at its pure blue, which half as many hues
/// cut off, and took more of that blue's color than of red's or green's.
pub const GAMUT_INTENSITIES: f32 = 32.0;
pub const GAMUT_HUES: f32 = 256.0;
