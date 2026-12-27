//! HDR frames for tests.
//!
//! The functions attach Dolby Vision, HDR10 and HDR10+ metadata to frames, in
//! the same form as FFmpeg does. The module needs the `testing` feature.

use ffmpeg_next::{ffi, frame};
use ffmpeg_safe::sys;

use crate::Reshaping;
pub use crate::shot::Block;

fn rational(num: i32, den: i32) -> ffi::AVRational {
    ffi::AVRational { num, den }
}

/// Returns the RPU of the first frame of a Dolby Vision profile 5 stream.
///
/// It has the default IPTPQc2 matrices, polynomials for luma, and a straight
/// line for each chroma component. The mastering display has a peak of 1000
/// nits.
pub fn profile5() -> (
    sys::RpuDataHeader,
    Box<sys::DataMapping>,
    sys::ColorMetadata,
) {
    // SAFETY: all-zero is valid for these plain structs.
    let mut header: sys::RpuDataHeader = unsafe { std::mem::zeroed() };
    header.coef_log2_denom = 23;
    header.bl_bit_depth = 10;
    // SAFETY: as for the header.
    let mut mapping: Box<sys::DataMapping> = Box::new(unsafe { std::mem::zeroed() });
    let luma = &mut mapping.curves[0];
    luma.num_pivots = 3;
    luma.pivots[..3].copy_from_slice(&[0, 512, 1023]);
    luma.poly_order[..2].copy_from_slice(&[1, 2]);
    luma.poly_coef[0] = [0, 1 << 23, 0];
    luma.poly_coef[1] = [1 << 21, 0, 1 << 22];
    for chroma in &mut mapping.curves[1..] {
        chroma.num_pivots = 2;
        chroma.pivots[..2].copy_from_slice(&[0, 1023]);
        chroma.poly_order[0] = 1;
        chroma.poly_coef[0] = [-649_193, 10_699_938, 0];
    }
    let m = |values: [i32; 9], den| values.map(|v| rational(v, den));
    let color = sys::ColorMetadata {
        dm_metadata_id: 0,
        scene_refresh_flag: 1,
        ycc_to_rgb_matrix: m([8192, 799, 1681, 8192, -933, 1091, 8192, 267, -5545], 8192),
        ycc_to_rgb_offset: [0, 1 << 27, 1 << 27].map(|v| rational(v, 1 << 28)),
        rgb_to_lms_matrix: m(
            [17081, -349, -349, -349, 17081, -349, -349, -349, 17081],
            16384,
        ),
        signal_eotf: 65535,
        signal_eotf_param0: 0,
        signal_eotf_param1: 0,
        signal_eotf_param2: 0,
        signal_bit_depth: 12,
        signal_color_space: 0,
        signal_chroma_format: 0,
        signal_full_range_flag: 1,
        // 0.005 and 1,000 nits.
        source_min_pq: 62,
        source_max_pq: 3079,
        source_diagonal: 42,
    };
    (header, mapping, color)
}

/// Returns the reshaping of [`profile5`].
pub fn reshaping() -> Reshaping {
    let (header, mapping, color) = profile5();
    Reshaping::new(&header, &mapping, &color).expect("profile 5's RPU reshapes")
}

/// Returns a reshaping that is as complex as that of a real stream, for
/// benchmarks.
///
/// Luma has all eight pieces, and each one is quadratic. Each chroma component
/// has one MMR piece of order 3. The curves are almost straight, like those of
/// a stream.
pub fn streamed_reshaping() -> Reshaping {
    let (header, mut mapping, color) = profile5();
    let one = 1i64 << header.coef_log2_denom;
    let luma = &mut mapping.curves[0];
    luma.num_pivots = 9;
    luma.pivots = std::array::from_fn(|i| (i * 1023 / 8) as u16);
    luma.poly_order = [2; 8];
    luma.poly_coef = [[0, one, one / 64]; 8];
    for chroma in &mut mapping.curves[1..] {
        chroma.mapping_idc[0] = sys::MAPPING_MMR;
        chroma.mmr_order[0] = 3;
        chroma.mmr_constant[0] = -one / 13;
        chroma.mmr_coef[0] = [[one / 512; 7]; 3];
    }
    mapping.curves[1].mmr_coef[0][0][1] = one * 5 / 4;
    mapping.curves[2].mmr_coef[0][0][2] = one * 5 / 4;
    Reshaping::new(&header, &mapping, &color).expect("the curves reshape")
}

/// The chroma signal that the curves of [`profile5`] convert to exactly
/// neutral.
///
/// It is a code divided by 2 to the power of 10.
pub const NEUTRAL: f32 = (0.5 + 649_193.0 / 8_388_608.0) / (10_699_938.0 / 8_388_608.0);

/// Attaches an RPU with these parts to `frame`, and a level 1 if `level1`
/// gives it.
///
/// # Panics
///
/// Panics if FFmpeg cannot allocate the metadata.
pub fn attach_rpu(
    frame: &mut frame::Video,
    header: &sys::RpuDataHeader,
    mapping: &sys::DataMapping,
    color: &sys::ColorMetadata,
    level1: Option<sys::DmLevel1>,
) {
    let blocks: Vec<_> = level1.map(Block::L1).into_iter().collect();
    attach_rpu_blocks(frame, header, mapping, color, &blocks);
}

/// Returns a level 2 block, which has the trims for one display.
///
/// `target_max_pq` is the peak of the display as a 12-bit PQ code. The other
/// values are the slope, offset, power, chroma weight and saturation gain, as
/// 12-bit codes.
pub fn level2(target_max_pq: u16, [slope, offset, power, chroma, saturation]: [u16; 5]) -> Block {
    Block::L2(sys::DmLevel2 {
        target_max_pq,
        trim_slope: slope,
        trim_offset: offset,
        trim_power: power,
        trim_chroma_weight: chroma,
        trim_saturation_gain: saturation,
        ms_weight: -1,
    })
}

/// Attaches an RPU with these parts and extension blocks to `frame`, in the
/// given order.
///
/// # Panics
///
/// Panics if FFmpeg cannot allocate the metadata, or if there are more blocks
/// than an RPU can have.
pub fn attach_rpu_blocks(
    frame: &mut frame::Video,
    header: &sys::RpuDataHeader,
    mapping: &sys::DataMapping,
    color: &sys::ColorMetadata,
    blocks: &[Block],
) {
    assert!(crate::shot::attach_rpu(
        frame, header, mapping, color, blocks
    ));
}

/// Attaches HDR10+ metadata with one window, for the whole picture, to
/// `frame`.
///
/// `maxscl` is the maximum of red, green and blue. Its unit is 10,000 nits
/// divided by 100,000, which is 0.1 nits.
///
/// # Panics
///
/// Panics if FFmpeg cannot allocate the metadata.
pub fn attach_hdr10_plus(frame: &mut frame::Video, maxscl: [i32; 3]) {
    let hdr_plus = ffmpeg_safe::add_hdr_plus(frame).expect("the memory");
    hdr_plus.itu_t_t35_country_code = 0xB5;
    hdr_plus.application_version = 1;
    hdr_plus.num_windows = 1;
    hdr_plus.params[0].maxscl = maxscl.map(|num| rational(num, 100_000));
}

/// Returns the size in bytes of the side data of this kind, or `None` if
/// `frame` has none.
pub fn side_data_size(frame: &frame::Video, kind: ffi::AVFrameSideDataType) -> Option<usize> {
    // SAFETY: the side data, if any, is the frame's, as long as it's
    // borrowed.
    unsafe {
        let side = ffi::av_frame_get_side_data(frame.as_ptr(), kind);
        (!side.is_null()).then(|| (*side).size)
    }
}

/// Attaches HDR10 metadata to `frame`.
///
/// `max_cll` is the brightness of the brightest pixel in nits. `display` has
/// the peak of the mastering display in nits, as a numerator and a
/// denominator. Its last value is whether the metadata marks the peak as
/// present. A value of `None` attaches nothing.
///
/// # Panics
///
/// Panics if FFmpeg cannot allocate the metadata.
pub fn attach_hdr10(
    frame: &mut frame::Video,
    max_cll: Option<u32>,
    display: Option<(i32, i32, bool)>,
) {
    let mut side = |kind, size| {
        // SAFETY: FFmpeg makes side data of the size asked for, or none.
        let side = unsafe { ffi::av_frame_new_side_data(frame.as_mut_ptr(), kind, size) };
        assert!(!side.is_null());
        // SAFETY: as above.
        unsafe { (*side).data }
    };
    if let Some(max_cll) = max_cll {
        let data = side(
            ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
            size_of::<sys::ContentLightLevel>(),
        );
        // SAFETY: the side data is as big as the struct, and aligned.
        unsafe {
            data.cast::<sys::ContentLightLevel>()
                .write(sys::ContentLightLevel {
                    max_cll,
                    max_fall: max_cll / 2,
                });
        }
    }
    if let Some((num, den, has_luminance)) = display {
        let data = side(
            ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
            size_of::<sys::MasteringDisplay>(),
        );
        // SAFETY: as above; all-zero is a valid display otherwise.
        unsafe {
            let mut mastering: sys::MasteringDisplay = std::mem::zeroed();
            mastering.max_luminance = ffi::AVRational { num, den };
            mastering.min_luminance = ffi::AVRational {
                num: 50,
                den: 10_000,
            };
            mastering.has_luminance = has_luminance.into();
            data.cast::<sys::MasteringDisplay>().write(mastering);
        }
    }
}
