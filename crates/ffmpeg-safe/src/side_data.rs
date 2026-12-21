//! Side data read as the struct FFmpeg keeps it as, checked to be as big as
//! one first: a stream's coded side data with [`coded`], a frame's with
//! [`frame`] (HDR10+'s too), a frame's Dolby Vision RPU with [`rpu`]. A
//! packet's, of any kind, as bytes: [`packet_side_data`] and
//! [`add_packet_side_data`]. A frame's HDR10+ and Dolby Vision metadata
//! made as FFmpeg makes them, as big as its structs, for the parts Plays
//! sets: [`add_hdr_plus`] and [`add_dovi_metadata`]. A frame's, or an
//! encoder's for the frames it's given, put as a struct: [`put_frame`] and
//! [`put_encoder`].

use std::ffi::c_int;
use std::ptr;

use ffmpeg_next::codec::packet::{Mut as _, Ref as _};
use ffmpeg_next::{Packet, codec, ffi, frame};

/// FFmpeg's structs in libavutil/mastering_display_metadata.h,
/// libavutil/hdr_dynamic_metadata.h, libavutil/dovi_meta.h and
/// libavutil/raw_color_params.h, the parts Plays reads, which the bindings
/// don't cover, or cover with enums not every number can be read as. Later
/// FFmpeg versions only add fields at the ends, and `AVDOVIMetadata` says
/// where each of its structs starts.
pub mod sys {
    use std::ffi::{c_int, c_uint};

    use ffmpeg_next::ffi::AVRational;

    /// `AV_DOVI_MAX_PIECES`.
    pub const MAX_PIECES: usize = 8;

    /// `AVMasteringDisplayMetadata`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MasteringDisplay {
        pub display_primaries: [[AVRational; 2]; 3],
        pub white_point: [AVRational; 2],
        pub min_luminance: AVRational,
        pub max_luminance: AVRational,
        pub has_primaries: c_int,
        pub has_luminance: c_int,
    }

    /// `AVContentLightMetadata`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ContentLightLevel {
        pub max_cll: c_uint,
        pub max_fall: c_uint,
    }

    /// `AVDOVIDecoderConfigurationRecord`, a stream's coded side data.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DoviConfiguration {
        pub dv_version_major: u8,
        pub dv_version_minor: u8,
        pub dv_profile: u8,
        pub dv_level: u8,
        pub rpu_present_flag: u8,
        pub el_present_flag: u8,
        pub bl_present_flag: u8,
        /// What the base layer is without its RPU: 0 nothing shown alone
        /// (IPT), 1 and 6 HDR10, 2 SDR, 4 HLG.
        pub dv_bl_signal_compatibility_id: u8,
        pub dv_md_compression: u8,
    }

    /// `AVDOVIMetadata`: where in its side data each part starts, and its
    /// extension blocks, `ext_block_size` bytes apart.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DoviMetadata {
        pub header_offset: usize,
        pub mapping_offset: usize,
        pub color_offset: usize,
        pub ext_block_offset: usize,
        pub ext_block_size: usize,
        pub num_ext_blocks: c_int,
    }

    /// `AV_DOVI_MAX_EXT_BLOCKS`.
    pub const MAX_EXT_BLOCKS: usize = 32;

    /// `AVDOVIDmData` holding level `T`'s part of its union, or the start
    /// of it.
    #[repr(C)]
    pub struct DmData<T> {
        pub level: u8,
        /// Where the union starts: after `level`, placed as the rationals
        /// of its other levels must be.
        union_at: [AVRational; 0],
        pub value: T,
    }

    impl<T: super::Level> DmData<T> {
        /// An extension block of `T`'s level.
        pub const fn new(value: T) -> Self {
            Self {
                level: T::LEVEL,
                union_at: [],
                value,
            }
        }
    }

    /// `AVDOVIDmLevel1`: a shot's darkest, brightest and average, as
    /// 12-bit PQ codes of each pixel's brightest channel.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel1 {
        pub min_pq: u16,
        pub max_pq: u16,
        pub avg_pq: u16,
    }

    /// `AVDOVIDmLevel2`: how a shot is trimmed for a display whose peak
    /// is `target_max_pq`, a 12-bit PQ code. Each trim is a 12-bit code,
    /// 2048 leaving it as it is.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel2 {
        pub target_max_pq: u16,
        pub trim_slope: u16,
        pub trim_offset: u16,
        pub trim_power: u16,
        pub trim_chroma_weight: u16,
        pub trim_saturation_gain: u16,
        pub ms_weight: i16,
    }

    /// `AVDOVIDmLevel3`: what to add to level 1's darkest, brightest and
    /// average, as 12-bit codes, 2048 adding nothing.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel3 {
        pub min_pq_offset: u16,
        pub max_pq_offset: u16,
        pub avg_pq_offset: u16,
    }

    /// `AVDOVIDmLevel5`: a shot's active area, how many pixels of bars
    /// are at each edge of the frame.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DmLevel5 {
        pub left_offset: u16,
        pub right_offset: u16,
        pub top_offset: u16,
        pub bottom_offset: u16,
    }

    /// `AVDOVIDmLevel6`: HDR10's static values, the mastering display's
    /// peak in nits and black in 0.0001 nits, and MaxCLL and MaxFALL in
    /// nits; 0 for any unknown.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DmLevel6 {
        pub max_luminance: u16,
        pub min_luminance: u16,
        pub max_cll: u16,
        pub max_fall: u16,
    }

    /// `AVDOVIDmLevel8`: level 2's trims for the display numbered
    /// `target_display_index`, and more.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel8 {
        pub target_display_index: u8,
        pub trim_slope: u16,
        pub trim_offset: u16,
        pub trim_power: u16,
        pub trim_chroma_weight: u16,
        pub trim_saturation_gain: u16,
        pub ms_weight: u16,
        pub target_mid_contrast: u16,
        pub clip_trim: u16,
        pub saturation_vector_field: [u8; 6],
        pub hue_vector_field: [u8; 6],
    }

    /// `AVDOVIDmLevel9`: the primaries of the display the video was
    /// mastered on, those Dolby's tools number `source_primary_index`, or,
    /// where it's 255, `source_display_primaries`: the white's, red's,
    /// green's and blue's x and y, each an `AVRational` (numerator, then
    /// denominator), the rest 0.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel9 {
        pub source_primary_index: u8,
        pub source_display_primaries: [[c_int; 2]; 8],
    }

    /// `AVDOVIDmLevel10`: the display numbered `target_display_index`, its
    /// black and peak as 12-bit PQ codes, and its primaries, numbered as
    /// level 9's are; for 255, its own, as level 9's own are: white's,
    /// then red's, green's and blue's x and y, each a rational.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel10 {
        pub target_display_index: u8,
        pub target_max_pq: u16,
        pub target_min_pq: u16,
        pub target_primary_index: u8,
        pub target_display_primaries: [[c_int; 2]; 8],
    }

    /// `AVDOVIDmLevel254`: which display management the RPU's metadata is
    /// for. FFmpeg finds it in every RPU of CM v4.0's metadata.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel254 {
        pub dm_mode: u8,
        pub dm_version_index: u8,
    }

    /// `AVDOVIRpuDataHeader`.
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RpuDataHeader {
        pub rpu_type: u8,
        pub rpu_format: u16,
        pub vdr_rpu_profile: u8,
        pub vdr_rpu_level: u8,
        pub chroma_resampling_explicit_filter_flag: u8,
        pub coef_data_type: u8,
        pub coef_log2_denom: u8,
        pub vdr_rpu_normalized_idc: u8,
        pub bl_video_full_range_flag: u8,
        pub bl_bit_depth: u8,
        pub el_bit_depth: u8,
        pub vdr_bit_depth: u8,
        pub spatial_resampling_filter_flag: u8,
        pub el_spatial_resampling_filter_flag: u8,
        pub disable_residual_flag: u8,
    }

    /// `AV_DOVI_MAPPING_MMR`; the other method is polynomial.
    pub const MAPPING_MMR: i32 = 1;

    /// `AVDOVIReshapingCurve`.
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ReshapingCurve {
        pub num_pivots: u8,
        pub pivots: [u16; MAX_PIECES + 1],
        pub mapping_idc: [i32; MAX_PIECES],
        pub poly_order: [u8; MAX_PIECES],
        pub poly_coef: [[i64; 3]; MAX_PIECES],
        pub mmr_order: [u8; MAX_PIECES],
        pub mmr_constant: [i64; MAX_PIECES],
        pub mmr_coef: [[[i64; 7]; 3]; MAX_PIECES],
    }

    /// `AV_DOVI_NLQ_LINEAR_DZ`, the one method of dequantizing.
    pub const NLQ_LINEAR_DZ: i32 = 0;

    /// `AVDOVINLQParams`: how a component's enhancement layer is
    /// dequantized, in fixed point with `coef_log2_denom` bits of fraction.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct NlqParams {
        pub nlq_offset: u16,
        pub vdr_in_max: u64,
        pub linear_deadzone_slope: u64,
        pub linear_deadzone_threshold: u64,
    }

    /// `AVDOVIDataMapping`.
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DataMapping {
        pub vdr_rpu_id: u8,
        pub mapping_color_space: u8,
        pub mapping_chroma_format_idc: u8,
        pub curves: [ReshapingCurve; 3],
        pub nlq_method_idc: i32,
        pub num_x_partitions: u32,
        pub num_y_partitions: u32,
        pub nlq: [NlqParams; 3],
        pub nlq_pivots: [u16; 2],
    }

    /// `AVDOVIColorMetadata`.
    #[repr(C)]
    pub struct ColorMetadata {
        pub dm_metadata_id: u8,
        pub scene_refresh_flag: u8,
        pub ycc_to_rgb_matrix: [AVRational; 9],
        pub ycc_to_rgb_offset: [AVRational; 3],
        pub rgb_to_lms_matrix: [AVRational; 9],
        pub signal_eotf: u16,
        pub signal_eotf_param0: u16,
        pub signal_eotf_param1: u16,
        pub signal_eotf_param2: u32,
        pub signal_bit_depth: u8,
        pub signal_color_space: u8,
        pub signal_chroma_format: u8,
        pub signal_full_range_flag: u8,
        /// The mastering display's black and peak, as 12-bit PQ codes.
        pub source_min_pq: u16,
        pub source_max_pq: u16,
        pub source_diagonal: u16,
    }

    /// `AVDynamicHDRPlus`, HDR10+'s (SMPTE ST 2094-40) metadata of a
    /// frame, as far as the display its curves were made for.
    #[repr(C)]
    pub struct DynamicHdrPlus {
        pub itu_t_t35_country_code: u8,
        pub application_version: u8,
        /// How many of `params` it gives, the first the whole picture.
        pub num_windows: u8,
        pub params: [HdrPlusParams; 3],
        /// The peak of the display its curves were made for, in nits.
        pub targeted_system_display_maximum_luminance: AVRational,
    }

    /// `AVHDRPlusColorTransformParams`: a window's brightness and the curve
    /// it's tone mapped by.
    #[repr(C)]
    pub struct HdrPlusParams {
        pub window_upper_left_corner_x: AVRational,
        pub window_upper_left_corner_y: AVRational,
        pub window_lower_right_corner_x: AVRational,
        pub window_lower_right_corner_y: AVRational,
        pub center_of_ellipse_x: u16,
        pub center_of_ellipse_y: u16,
        pub rotation_angle: u8,
        pub semimajor_axis_internal_ellipse: u16,
        pub semimajor_axis_external_ellipse: u16,
        pub semiminor_axis_external_ellipse: u16,
        pub overlap_process_option: c_int,
        /// The brightest of red, green and blue in it, each a part of
        /// 10,000 nits.
        pub maxscl: [AVRational; 3],
        pub average_maxrgb: AVRational,
        pub num_distribution_maxrgb_percentiles: u8,
        pub distribution_maxrgb: [HdrPlusPercentile; 15],
        pub fraction_bright_pixels: AVRational,
        pub tone_mapping_flag: u8,
        pub knee_point_x: AVRational,
        pub knee_point_y: AVRational,
        pub num_bezier_curve_anchors: u8,
        pub bezier_curve_anchors: [AVRational; 15],
        pub color_saturation_mapping_flag: u8,
        pub color_saturation_weight: AVRational,
    }

    /// `AVHDRPlusPercentile`.
    #[repr(C)]
    pub struct HdrPlusPercentile {
        pub percentage: u8,
        pub percentile: AVRational,
    }

    /// `AV_RAW_COLOR_PARAMS_PRORES_RAW`: a `RawColorParams`' `codec` is
    /// ProRes RAW's.
    pub const RAW_COLOR_PARAMS_PRORES_RAW: c_uint = 1;

    /// `AVRawColorParams` (libavutil/raw_color_params.h): how a frame of a
    /// camera's RAW codec becomes light. Its `codec` is a union, read as
    /// its biggest member, ProRes RAW's, which it is where `type_` says.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct RawColorParams {
        /// Which codec's `codec` is, as the number its enum is.
        pub type_: c_uint,
        /// The sensor's black and white, each a part of 65535.
        pub black_level: AVRational,
        pub white_level: AVRational,
        /// The white balance's color temperature in kelvin, or 0.
        pub wb_cct: u32,
        pub codec: ProResRawColorParams,
    }

    /// `AVProResRawColorParams`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ProResRawColorParams {
        /// Red's and blue's samples' white balance, before debayering;
        /// green's is 1.
        pub wb_red: AVRational,
        pub wb_blue: AVRational,
        /// From the camera's RGB, white balanced, to linear CIE 1931 XYZ
        /// relative to D65, a row an output.
        pub color_matrix: [[AVRational; 3]; 3],
        /// What the matrix's light is multiplied by to be the scene's: the
        /// headroom the camera kept for highlights.
        pub gain: AVRational,
    }
}

/// A struct FFmpeg keeps a stream's coded side data of `KIND` as.
///
/// # Safety
///
/// Side data of `KIND` must begin as a `Self`, and any bytes must make one:
/// it holds only numbers.
pub unsafe trait Coded: Copy {
    const KIND: ffi::AVPacketSideDataType;
}

/// A struct FFmpeg keeps a frame's side data of `KIND` as.
///
/// # Safety
///
/// As for [`Coded`].
pub unsafe trait Framed {
    const KIND: ffi::AVFrameSideDataType;
}

// SAFETY: each is all numbers, and FFmpeg keeps the side data named as it.
unsafe impl Coded for sys::MasteringDisplay {
    const KIND: ffi::AVPacketSideDataType =
        ffi::AVPacketSideDataType::AV_PKT_DATA_MASTERING_DISPLAY_METADATA;
}
// SAFETY: as above.
unsafe impl Coded for sys::ContentLightLevel {
    const KIND: ffi::AVPacketSideDataType =
        ffi::AVPacketSideDataType::AV_PKT_DATA_CONTENT_LIGHT_LEVEL;
}
// SAFETY: as above.
unsafe impl Coded for sys::DoviConfiguration {
    const KIND: ffi::AVPacketSideDataType = ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF;
}
// SAFETY: as above.
unsafe impl Coded for DisplayMatrix {
    const KIND: ffi::AVPacketSideDataType = ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX;
}
// SAFETY: as above.
unsafe impl Framed for sys::MasteringDisplay {
    const KIND: ffi::AVFrameSideDataType =
        ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA;
}
// SAFETY: as above.
unsafe impl Framed for sys::ContentLightLevel {
    const KIND: ffi::AVFrameSideDataType =
        ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL;
}
// SAFETY: as above.
unsafe impl Framed for sys::DynamicHdrPlus {
    const KIND: ffi::AVFrameSideDataType = ffi::AVFrameSideDataType::AV_FRAME_DATA_DYNAMIC_HDR_PLUS;
}
// SAFETY: as above, its enum read as a number.
unsafe impl Framed for sys::RawColorParams {
    const KIND: ffi::AVFrameSideDataType = ffi::AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS;
}

/// A level of Dolby Vision's display management metadata, as FFmpeg keeps
/// an extension block of it.
///
/// # Safety
///
/// An extension block of level `LEVEL` must hold a `Self` in its union, or
/// begin it with one, and any bytes must make one: it holds only numbers.
pub unsafe trait Level {
    const LEVEL: u8;
}

// SAFETY: each is the union's member of its level, or its start, and all
// numbers.
unsafe impl Level for sys::DmLevel1 {
    const LEVEL: u8 = 1;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel2 {
    const LEVEL: u8 = 2;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel3 {
    const LEVEL: u8 = 3;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel5 {
    const LEVEL: u8 = 5;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel6 {
    const LEVEL: u8 = 6;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel8 {
    const LEVEL: u8 = 8;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel9 {
    const LEVEL: u8 = 9;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel10 {
    const LEVEL: u8 = 10;
}
// SAFETY: as above.
unsafe impl Level for sys::DmLevel254 {
    const LEVEL: u8 = 254;
}

/// `parameters`' side data of `kind`, or null.
fn coded_side(
    parameters: &codec::Parameters,
    kind: ffi::AVPacketSideDataType,
) -> *const ffi::AVPacketSideData {
    // SAFETY: the parameters are valid while borrowed, and FFmpeg looks
    // only within their side data's count.
    unsafe {
        let raw = parameters.as_ptr();
        ffi::av_packet_side_data_get((*raw).coded_side_data, (*raw).nb_coded_side_data, kind)
    }
}

/// A copy of `parameters`' side data of `T`'s kind, if they have some as
/// big as a `T`.
pub fn coded<T: Coded>(parameters: &codec::Parameters) -> Option<T> {
    let side = coded_side(parameters, T::KIND);
    // SAFETY: side data stays valid while the parameters do; its size is
    // checked before it's read, unaligned, and any bytes make a `T`.
    unsafe {
        if side.is_null() || (*side).data.is_null() || (*side).size < size_of::<T>() {
            return None;
        }
        Some(ptr::read_unaligned((*side).data.cast::<T>()))
    }
}

/// Whether `parameters` have side data of `T`'s kind, as big as a `T` or
/// cut short.
pub fn has_coded<T: Coded>(parameters: &codec::Parameters) -> bool {
    !coded_side(parameters, T::KIND).is_null()
}

/// `frame`'s side data of `T`'s kind, if it has some as big as a `T`, and
/// placed as one must be.
pub fn frame<T: Framed>(frame: &frame::Video) -> Option<&T> {
    // SAFETY: side data stays valid as long as the frame, which the
    // reference borrows; its size and place are checked before it's read,
    // and any bytes make a `T`.
    unsafe {
        let side = ffi::av_frame_get_side_data(frame.as_ptr(), T::KIND);
        if side.is_null() {
            return None;
        }
        part((*side).data.cast_const(), (*side).size, 0)
    }
}

/// The `T` at `offset` in `size` bytes at `data`, if it's within them and
/// placed as a `T` must be.
///
/// # Safety
///
/// `data`, unless null, must be `size` bytes that stay as they are for
/// `'a`, and any bytes must make a `T`.
unsafe fn part<'a, T>(data: *const u8, size: usize, offset: usize) -> Option<&'a T> {
    let within = offset
        .checked_add(size_of::<T>())
        .is_some_and(|end| end <= size);
    if data.is_null() || !within {
        return None;
    }
    // SAFETY: within the bytes, as checked.
    let at = unsafe { data.add(offset) };
    // SAFETY: as the caller says, and placed as a `T`, as checked.
    at.cast::<T>()
        .is_aligned()
        .then(|| unsafe { &*at.cast::<T>() })
}

/// Each of `packet`'s side data: its kind, as FFmpeg numbers it, which the
/// bindings may not name, and its bytes.
pub fn packet_side_data(packet: &Packet) -> impl Iterator<Item = (u32, &[u8])> {
    // SAFETY: the packet is valid while borrowed, and FFmpeg keeps its side
    // data's count with it.
    let (sides, count) = unsafe {
        let raw = packet.as_ptr();
        (
            (*raw).side_data,
            usize::try_from((*raw).side_data_elems).unwrap_or(0),
        )
    };
    let count = if sides.is_null() { 0 } else { count };
    (0..count).map(move |index| {
        // SAFETY: within its count; the kind is read as the 32 bits a C
        // enum is, so one the bindings don't name is read soundly, and the
        // bytes are as many as FFmpeg says, valid while the packet is
        // borrowed.
        unsafe {
            let side = sides.add(index);
            let kind = ptr::addr_of!((*side).type_).cast::<u32>().read();
            let data = (*side).data;
            let bytes = if data.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(data, (*side).size)
            };
            (kind, bytes)
        }
    })
}

unsafe extern "C" {
    /// FFmpeg's `av_packet_new_side_data`, its kind declared as the `int` a
    /// C enum is passed as, so one the bindings don't name is passed
    /// soundly.
    #[link_name = "av_packet_new_side_data"]
    fn new_side_data(packet: *mut ffi::AVPacket, kind: c_int, size: usize) -> *mut u8;
    /// FFmpeg's `av_dynamic_hdr_plus_create_side_data`, which the bindings
    /// don't cover: a frame's HDR10+ side data, a whole `AVDynamicHDRPlus`,
    /// zeroed, or null.
    #[link_name = "av_dynamic_hdr_plus_create_side_data"]
    fn new_hdr_plus(frame: *mut ffi::AVFrame) -> *mut sys::DynamicHdrPlus;
    /// FFmpeg's `av_dovi_metadata_alloc`, which the bindings don't cover: a
    /// whole `AVDOVIMetadata`, zeroed, its parts placed in its `size`
    /// bytes, freed with `av_free`; or null.
    #[link_name = "av_dovi_metadata_alloc"]
    fn new_dovi_metadata(size: *mut usize) -> *mut sys::DoviMetadata;
}

/// Give `packet` side data of `kind`, as FFmpeg numbers it, a copy of
/// `bytes`, in place of any it has of that kind; whether FFmpeg took it,
/// as it doesn't with no memory, or a kind past what an `int` holds.
pub fn add_packet_side_data(packet: &mut Packet, kind: u32, bytes: &[u8]) -> bool {
    let Ok(kind) = c_int::try_from(kind) else {
        return false;
    };
    // SAFETY: the packet is ours; FFmpeg keeps any kind as a number, and
    // makes room for `bytes.len()` bytes or gives null.
    unsafe {
        let data = new_side_data(packet.as_mut_ptr(), kind, bytes.len());
        if data.is_null() {
            return false;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    }
    true
}

/// Give `frame` side data of `T`'s kind, `value`, in place of any it had.
/// False without memory.
pub fn put_frame<T: Framed + Copy>(frame: &mut frame::Video, value: T) -> bool {
    // SAFETY: the frame is valid while borrowed; FFmpeg makes the side data
    // as big as a `T`, aligned as its allocations are, and the frame owns
    // it.
    unsafe {
        let frame = frame.as_mut_ptr();
        ffi::av_frame_remove_side_data(frame, T::KIND);
        let side = ffi::av_frame_new_side_data(frame, T::KIND, size_of::<T>());
        if side.is_null() || (*side).data.is_null() {
            return false;
        }
        (*side).data.cast::<T>().write(value);
    }
    true
}

/// Take `frame`'s side data of `T`'s kind away, any it has.
pub fn remove_frame<T: Framed>(frame: &mut frame::Video) {
    // SAFETY: the frame is valid while borrowed, and FFmpeg frees what it
    // takes away.
    unsafe { ffi::av_frame_remove_side_data(frame.as_mut_ptr(), T::KIND) }
}

/// Give an encoder, not yet open, side data of `T`'s kind, `value`, for
/// the frames it's given: FFmpeg's `decoded_side_data`, which some
/// encoders read as they open, and take where a frame has none. False
/// without memory.
pub fn put_encoder<T: Framed + Copy>(
    encoder: &mut ffmpeg_next::encoder::video::Video,
    value: T,
) -> bool {
    // SAFETY: the context is valid while borrowed, and its side data is
    // FFmpeg's array, which it frees with the context; what FFmpeg makes
    // is as big as a `T`, aligned as its allocations are.
    unsafe {
        let context = encoder.as_mut_ptr();
        let side = ffi::av_frame_side_data_new(
            &raw mut (*context).decoded_side_data,
            &raw mut (*context).nb_decoded_side_data,
            T::KIND,
            size_of::<T>(),
            ffi::AV_FRAME_SIDE_DATA_FLAG_REPLACE.cast_unsigned(),
        );
        if side.is_null() || (*side).data.is_null() {
            return false;
        }
        (*side).data.cast::<T>().write(value);
    }
    true
}

/// Give `frame` HDR10+ side data as FFmpeg makes it, a whole
/// `AVDynamicHDRPlus`, zeroed: the start of it, as far as Plays sets it.
/// None without memory.
pub fn add_hdr_plus(frame: &mut frame::Video) -> Option<&mut sys::DynamicHdrPlus> {
    // SAFETY: the frame owns what FFmpeg makes, as long as the reference
    // borrows the frame; FFmpeg's struct starts as this one does, and
    // zeroed is one.
    unsafe { new_hdr_plus(frame.as_mut_ptr()).as_mut() }
}

/// Give `frame` Dolby Vision metadata as FFmpeg makes it, a whole
/// `AVDOVIMetadata`, zeroed, its parts where FFmpeg places them: where it
/// places them, and its bytes, which start with that. None without memory.
pub fn add_dovi_metadata(frame: &mut frame::Video) -> Option<(sys::DoviMetadata, &mut [u8])> {
    let mut size = 0;
    // SAFETY: FFmpeg's struct is `size` bytes, starting with where its
    // parts are; the buffer made of it frees it as FFmpeg allocated it,
    // once the frame, which takes it, is done with it, and the bytes are
    // the frame's as long as the slice borrows it. Not taken, the buffer
    // is still ours to let go of.
    unsafe {
        let metadata = new_dovi_metadata(&raw mut size);
        if metadata.is_null() {
            return None;
        }
        let placed = metadata.read();
        let mut buffer = ffi::av_buffer_create(
            metadata.cast(),
            size,
            Some(ffi::av_buffer_default_free),
            ptr::null_mut(),
            0,
        );
        if buffer.is_null() {
            ffi::av_free(metadata.cast());
            return None;
        }
        let side = ffi::av_frame_new_side_data_from_buf(
            frame.as_mut_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
            buffer,
        );
        if side.is_null() {
            ffi::av_buffer_unref(&raw mut buffer);
            return None;
        }
        let bytes = std::slice::from_raw_parts_mut((*side).data, (*side).size);
        Some((placed, bytes))
    }
}

/// A frame's Dolby Vision RPU as FFmpeg parsed it.
#[derive(Clone, Copy)]
pub struct Rpu<'a> {
    pub header: &'a sys::RpuDataHeader,
    pub mapping: &'a sys::DataMapping,
    pub color: &'a sys::ColorMetadata,
    /// Its shot's brightness, the first extension block of level 1, if it
    /// has one.
    pub level1: Option<&'a sys::DmLevel1>,
    /// Its side data, and where in it its extension blocks are.
    bytes: &'a [u8],
    metadata: &'a sys::DoviMetadata,
}

impl<'a> Rpu<'a> {
    /// Its extension blocks of `T`'s level, in order: those within its side
    /// data, of as many as it counts, up to the most an RPU has.
    pub fn blocks<T: Level + 'a>(&self) -> impl Iterator<Item = &'a T> + use<'a, T> {
        let (bytes, metadata) = (self.bytes, self.metadata);
        let count = usize::try_from(metadata.num_ext_blocks).unwrap_or(0);
        (0..count.min(sys::MAX_EXT_BLOCKS)).filter_map(move |index| {
            let offset = metadata
                .ext_block_size
                .checked_mul(index)?
                .checked_add(metadata.ext_block_offset)?;
            // SAFETY: the side data stays as it is while the frame is
            // borrowed, and any bytes make a block of `T`, as `Level`
            // says.
            let block = unsafe { part::<sys::DmData<T>>(bytes.as_ptr(), bytes.len(), offset)? };
            (block.level == T::LEVEL).then_some(&block.value)
        })
    }

    /// Its first extension block of `T`'s level.
    pub fn block<T: Level + 'a>(&self) -> Option<&'a T> {
        self.blocks().next()
    }
}

/// `frame`'s Dolby Vision RPU, if it has one each of whose parts is within
/// its side data; of its extension blocks, those within it.
pub fn rpu(frame: &frame::Video) -> Option<Rpu<'_>> {
    // SAFETY: side data stays valid as long as the frame, which the
    // references borrow; each part is checked to be within it, and placed
    // as it must be, before it is read, and each is all numbers.
    unsafe {
        let side = ffi::av_frame_get_side_data(
            frame.as_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
        );
        if side.is_null() || (*side).data.is_null() {
            return None;
        }
        let (data, size) = ((*side).data.cast_const(), (*side).size);
        let metadata = part::<sys::DoviMetadata>(data, size, 0)?;
        let mut rpu = Rpu {
            header: part(data, size, metadata.header_offset)?,
            mapping: part(data, size, metadata.mapping_offset)?,
            color: part(data, size, metadata.color_offset)?,
            level1: None,
            bytes: std::slice::from_raw_parts(data, size),
            metadata,
        };
        rpu.level1 = rpu.block();
        Some(rpu)
    }
}

/// FFmpeg's display matrix, of 16.16 fixed point numbers but for its last
/// column's 2.30. It takes a pixel (p, q) to (a p + c q, b p + d q), with
/// a, b, c, d its first two columns of its first two rows.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMatrix(pub [i32; 9]);

impl DisplayMatrix {
    /// The quarter turns clockwise, after mirroring left to right if so,
    /// nearest to what it asks. `None` where it squashes the picture flat.
    pub fn turns(&self) -> Option<(u8, bool)> {
        let fixed = |i: usize| f64::from(self.0[i]) / 65536.0;
        let wanted = [[fixed(0), fixed(3)], [fixed(1), fixed(4)]];
        if (wanted[0][0] * wanted[1][1] - wanted[0][1] * wanted[1][0]).abs() < 1e-6 {
            return None;
        }
        let likeness = |way: (u8, bool)| {
            let taken = takes(way);
            (0..2)
                .flat_map(|row| (0..2).map(move |column| (row, column)))
                .map(|(row, column)| taken[row][column] * wanted[row][column])
                .sum::<f64>()
        };
        (0..8)
            .map(|way| (way % 4, way >= 4))
            .max_by(|a, b| likeness(*a).total_cmp(&likeness(*b)))
    }
}

/// Where `turns` quarter turns clockwise, after mirroring if `mirrored`,
/// take a point, as `[[xx, xy], [yx, yy]]` (`x' = xx x + xy y`), with x to
/// the right and y down.
fn takes((turns, mirrored): (u8, bool)) -> [[f64; 2]; 2] {
    let sign = if mirrored { -1.0 } else { 1.0 };
    // A quarter turn clockwise takes (x, y) to (-y, x); mirroring first
    // negates x.
    match turns {
        0 => [[sign, 0.0], [0.0, 1.0]],
        1 => [[0.0, -1.0], [sign, 0.0]],
        2 => [[-sign, 0.0], [0.0, -1.0]],
        _ => [[0.0, 1.0], [-sign, 0.0]],
    }
}

/// What a stream's Dolby Vision configuration record says it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DolbyVision {
    pub profile: u8,
    pub level: u8,
    /// What its base layer shows as without Dolby Vision: 0 nothing else
    /// can show it (IPT), 1 HDR10, 2 SDR, 4 HLG, 6 a Blu-ray's HDR10.
    pub compatibility: u8,
    /// Its frames carry RPUs.
    pub rpu: bool,
    /// The second layer profile 7 adds detail with.
    pub enhancement: bool,
    /// The base layer: the picture players without Dolby Vision show.
    pub base: bool,
}

impl DolbyVision {
    /// What `parameters`' configuration record says, if they have a whole
    /// one.
    pub fn of(parameters: &codec::Parameters) -> Option<Self> {
        let record = coded::<sys::DoviConfiguration>(parameters)?;
        Some(Self {
            profile: record.dv_profile,
            level: record.dv_level,
            compatibility: record.dv_bl_signal_compatibility_id,
            rpu: record.rpu_present_flag != 0,
            enhancement: record.el_present_flag != 0,
            base: record.bl_present_flag != 0,
        })
    }

    /// Whether `parameters` have a configuration record, whole or cut
    /// short.
    pub fn is_tagged(parameters: &codec::Parameters) -> bool {
        has_coded::<sys::DoviConfiguration>(parameters)
    }

    /// Only an enhancement layer: a track of its own beside the base
    /// layer's, which never shows alone.
    pub fn is_layer_only(self) -> bool {
        self.enhancement && !self.base
    }
}

#[cfg(test)]
#[path = "tests/side_data.rs"]
mod tests;
