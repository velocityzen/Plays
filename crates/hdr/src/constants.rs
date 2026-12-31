//! The constants of HDR light and color.
//!
//! The build script also writes them into the shader preludes of
//! [`shaders`](crate::shaders), so that the CPU and the GPU use the same
//! values.

/// The brightness of HDR reference white, in nits (ITU-R BT.2408).
///
/// This crate shows it as SDR white. A nit is one candela per square meter.
pub const REFERENCE_WHITE_NITS: f32 = 203.0;
/// The peak of the nominal HLG display, in nits (ITU-R BT.2100).
///
/// HLG (hybrid log-gamma) is rendered for this display, which sets
/// [`HLG_GAMMA`].
pub const HLG_PEAK_NITS: f32 = 1000.0;
/// The system gamma of HLG on a display with a peak of [`HLG_PEAK_NITS`].
pub const HLG_GAMMA: f32 = 1.2;
/// The exponent that a TV uses to decode SDR signals (ITU-R BT.1886).
pub const TV_GAMMA: f32 = 2.4;
/// The start of the roll-off in the Reinhard curve, as a share of the
/// headroom.
///
/// Brightness below it does not change. The headroom is the peak of the screen
/// relative to its SDR white.
pub const KNEE: f32 = 0.5;
/// The highest brightness that PQ can code, in nits.
///
/// PQ (perceptual quantizer) is the signal curve of HDR10 and Dolby Vision.
pub const PQ_PEAK_NITS: f32 = 10000.0;

/// The constant m1 of PQ (SMPTE ST 2084).
pub const PQ_M1: f32 = 2610.0 / 16384.0;
/// The constant m2 of PQ (SMPTE ST 2084).
pub const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
/// The constant c1 of PQ (SMPTE ST 2084).
pub const PQ_C1: f32 = 3424.0 / 4096.0;
/// The constant c2 of PQ (SMPTE ST 2084).
pub const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
/// The constant c3 of PQ (SMPTE ST 2084).
pub const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;
/// The constant a of the HLG signal curve (ITU-R BT.2100).
pub const HLG_A: f32 = 0.178_832_77;
/// The constant b of the HLG signal curve (ITU-R BT.2100).
pub const HLG_B: f32 = 1.0 - 4.0 * HLG_A;
/// The constant c of the HLG signal curve (ITU-R BT.2100).
pub const HLG_C: f32 = 0.559_910_7;
/// The weights of red, green and blue in BT.2020 luma.
pub const BT2020_LUMA: [f32; 3] = [0.2627, 0.6780, 0.0593];
/// The weights of red, green and blue in BT.709 luma.
pub const BT709_LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The matrix from linear BT.2020 RGB to linear BT.709 RGB, by rows.
///
/// sRGB has the same primaries as BT.709.
pub const BT2020_TO_BT709: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_850],
    [-0.124_550, 1.1329, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_73],
];
/// The matrix from linear BT.709 RGB to linear BT.2020 RGB, by rows (ITU-R
/// BT.2087).
pub const BT709_TO_BT2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];
/// The matrix from linear P3 RGB with a D65 white, as in Display P3, to linear
/// BT.2020 RGB, by rows.
pub const P3_TO_BT2020: [[f32; 3]; 3] = [
    [0.753_833, 0.198_597, 0.047_570],
    [0.045_744, 0.941_777, 0.012_479],
    [-0.001_210, 0.017_602, 0.983_609],
];
/// The matrix from linear P3 RGB with a D65 white to linear BT.709 RGB, by
/// rows.
pub const P3_TO_BT709: [[f32; 3]; 3] = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_638, -0.078_636, 1.098_274],
];

/// The matrix from linear BT.709 RGB to linear LMS, by rows.
///
/// LMS is the cone response space that ITU-R BT.2100 uses for ICtCp. This
/// matrix applies [`BT709_TO_BT2020`] first, and then the BT.2100 matrix from
/// BT.2020 RGB to LMS.
pub const BT709_TO_LMS: [[f32; 3]; 3] = [
    [0.295_809_2, 0.623_101, 0.081_089_13],
    [0.156_248_74, 0.727_325_4, 0.116_425_03],
    [0.035_135_25, 0.156_574_42, 0.808_289_36],
];
/// The matrix from linear LMS (ITU-R BT.2100) to linear BT.709 RGB, by rows.
///
/// It is the inverse of [`BT709_TO_LMS`].
pub const LMS_TO_BT709: [[f32; 3]; 3] = [
    [6.173_362_6, -5.320_38, 0.147_017_65],
    [-1.324_31, 2.560_225_4, -0.235_914_43],
    [-0.011_817_644, -0.264_671_68, 1.276_489_3],
];
/// The matrix from PQ-coded LMS to ICtCp, by rows (ITU-R BT.2100).
///
/// ICtCp describes a color as an intensity (I) and two chroma values (Ct and
/// Cp).
pub const LMS_TO_ICTCP: [[f32; 3]; 3] = [
    [0.5, 0.5, 0.0],
    [6610.0 / 4096.0, -13613.0 / 4096.0, 7003.0 / 4096.0],
    [17933.0 / 4096.0, -17390.0 / 4096.0, -543.0 / 4096.0],
];
/// The matrix from ICtCp to PQ-coded LMS, by rows.
///
/// It is the inverse of [`LMS_TO_ICTCP`].
pub const ICTCP_TO_LMS: [[f32; 3]; 3] = [
    [1.0, 0.008_609_037, 0.111_029_625],
    [1.0, -0.008_609_037, -0.111_029_625],
    [1.0, 0.560_031_34, -0.320_627_18],
];
/// The hues that the six-vector trims of Dolby Vision apply to, in radians.
///
/// They are the ICtCp hues, `atan2(Cp, Ct)`, of BT.709 red, yellow, green,
/// cyan, blue and magenta at an SDR white of 100 nits. The angle increases
/// from each hue to the next, and wraps from π to −π.
pub const SIX_VECTOR_HUES: [f32; 6] = [
    1.947_971, 2.990_98, -2.964_056, -1.644_523, -0.527_129, 0.462_999,
];
/// The weights of the tone detail blur along a row.
///
/// Tone detail is the local contrast that Dolby Vision adds back after tone
/// mapping (US 9,961,237). The weights are a Gaussian with a σ of 2 pixels,
/// from the center to 5 pixels on either side. The full kernel, with both
/// sides, adds up to 1.
pub const DETAIL_ACROSS: [f32; 6] = [
    0.200_565_41,
    0.176_998_36,
    0.121_649_07,
    0.065_114_06,
    0.027_143_577,
    0.008_812_229,
];
/// The weights of the tone detail blur along a column.
///
/// They are a Gaussian with a σ of 2 pixels, from the center to 2 pixels on
/// either side. The full kernel, with both sides, adds up to 1.
pub const DETAIL_DOWN: [f32; 3] = [0.251_379_13, 0.221_841_29, 0.152_469_14];
/// The weight of the blur slopes in the edge mask of tone detail.
///
/// A pixel where the weighted slope reaches 1 is an edge, and gets no tone
/// detail. The patent US 9,961,237 calls this weight `WMSE`.
pub const DETAIL_EDGES: f32 = 4.0;

/// The start of the gamut squeeze, as a share of the way from gray to the edge
/// of the screen gamut.
///
/// The way is measured as ICtCp chroma, at the intensity and hue of the color.
/// Colors closer to gray do not change. See
/// [`GamutSqueeze`](crate::GamutSqueeze).
pub const SQUEEZE_FROM: f32 = 0.8;
/// The number of intensities in the table of a
/// [`GamutSqueeze`](crate::GamutSqueeze).
///
/// Shaders read the table as a texture with this height.
pub const GAMUT_INTENSITIES: f32 = 32.0;
/// The number of hues in the table of a [`GamutSqueeze`](crate::GamutSqueeze).
///
/// Shaders read the table as a texture with this width. Half as many hues cut
/// off the steep peak of the screen gamut at pure blue, and remove too much
/// color from it.
pub const GAMUT_HUES: f32 = 256.0;
