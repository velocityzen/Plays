//! The side data of streams, packets and frames.
//!
//! Side data is metadata that FFmpeg attaches to media, such as HDR metadata.
//! It is a block of bytes of a certain kind, and many kinds contain a C
//! struct. This module checks the size of the block before it reads the
//! struct:
//!
//! - `coded` reads the side data of a stream.
//! - `frame` reads the side data of a frame, and `rpu` reads its Dolby Vision
//!   metadata.
//! - `packet_side_data` and `add_packet_side_data` read and write the bytes of
//!   a packet.
//! - `put_frame` and `put_encoder` write a struct to a frame or an encoder.
//! - `add_hdr_plus` and `add_dovi_metadata` create the metadata of HDR10+ and
//!   Dolby Vision.

use std::ffi::c_int;
use std::ptr;

use ffmpeg_next::codec::packet::{Mut as _, Ref as _};
use ffmpeg_next::{Packet, codec, ffi, frame};

/// The C structs of FFmpeg that hold side data, with the parts that Plays
/// reads.
///
/// The Rust bindings of FFmpeg do not have these structs, or use enums that do
/// not cover every number. The definitions come from these headers of
/// `libavutil`: `mastering_display_metadata.h`, `hdr_dynamic_metadata.h`,
/// `dovi_meta.h`, `raw_color_params.h`, `spherical.h` and `stereo3d.h`. Newer
/// versions of FFmpeg only add fields at the end of a struct. [`DoviMetadata`](sys::DoviMetadata) says
/// where each struct of Dolby Vision starts.
///
/// An `AVRational` is a fraction with a numerator and a denominator. PQ is the
/// transfer function of HDR10 and Dolby Vision, for luminance up to 10,000
/// nits. A 12-bit PQ code is a number from 0 to 4095. An RPU is the Dolby
/// Vision metadata of one frame. Its fields have the names of the
/// specification ETSI GS CCM 001.
pub mod sys {
    use std::ffi::{c_int, c_uint};

    use ffmpeg_next::ffi::AVRational;

    /// The maximum number of pieces in a [`ReshapingCurve`]
    /// (`AV_DOVI_MAX_PIECES`).
    pub const MAX_PIECES: usize = 8;

    /// The color volume of the display that the video was mastered on
    /// (`AVMasteringDisplayMetadata`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MasteringDisplay {
        /// The CIE 1931 x and y coordinates of the red, green and blue
        /// primaries.
        pub display_primaries: [[AVRational; 2]; 3],
        /// The CIE 1931 x and y coordinates of the white point.
        pub white_point: [AVRational; 2],
        /// The minimum luminance of the display in nits.
        pub min_luminance: AVRational,
        /// The maximum luminance of the display in nits.
        pub max_luminance: AVRational,
        /// Not 0 if the primaries and the white point are set.
        pub has_primaries: c_int,
        /// Not 0 if the minimum and maximum luminance are set.
        pub has_luminance: c_int,
    }

    /// The light level of the video (`AVContentLightMetadata`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ContentLightLevel {
        /// The luminance of the brightest pixel in the video in nits (MaxCLL).
        pub max_cll: c_uint,
        /// The highest average luminance of a frame in nits (MaxFALL).
        pub max_fall: c_uint,
    }

    /// How the picture covers a sphere around the viewer
    /// (`AVSphericalMapping`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SphericalMapping {
        /// The projection, as a number of `AVSphericalProjection`.
        pub projection: c_int,
        /// The rotation around the up vector in degrees, with 16 fraction
        /// bits. This field and the next two turn the sphere after the picture
        /// is on it: first yaw, then pitch, then roll.
        ///
        /// A positive value turns the front of the sphere to the left. The
        /// comment in `spherical.h` says "right", but FFmpeg copies the number
        /// from the file, and the format has it to the left.
        pub yaw: i32,
        /// The rotation around the right vector. A positive value turns the
        /// front upwards.
        pub pitch: i32,
        /// The rotation around the forward vector. A positive value turns the
        /// picture counterclockwise, as the viewer sees it, and not as
        /// `spherical.h` says.
        pub roll: i32,
        /// The distance from the left edge of the whole sphere to the picture,
        /// with 32 fraction bits. Only a tile has the four distances.
        pub bound_left: u32,
        /// The distance from the top edge.
        pub bound_top: u32,
        /// The distance from the right edge.
        pub bound_right: u32,
        /// The distance from the bottom edge.
        pub bound_bottom: u32,
        /// The number of pixels to leave out at each edge of a face of a cube
        /// map.
        pub padding: u32,
    }

    /// How the pictures for two eyes are packed in a frame (the start of
    /// `AVStereo3D`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Stereo3D {
        /// The packing, as a number of `AVStereo3DType`.
        pub kind: c_int,
        /// Bit 0 is set if the picture for the right eye comes first.
        pub flags: c_int,
    }

    /// The Dolby Vision configuration of a stream
    /// (`AVDOVIDecoderConfigurationRecord`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DoviConfiguration {
        /// The major version of Dolby Vision that the stream complies with.
        pub dv_version_major: u8,
        /// The minor version of Dolby Vision that the stream complies with.
        pub dv_version_minor: u8,
        /// The Dolby Vision profile.
        pub dv_profile: u8,
        /// The Dolby Vision level.
        pub dv_level: u8,
        /// Not 0 if the stream contains RPUs.
        pub rpu_present_flag: u8,
        /// Not 0 if the stream contains an enhancement layer.
        pub el_present_flag: u8,
        /// Not 0 if the stream contains a base layer.
        pub bl_present_flag: u8,
        /// The format of the base layer for players without Dolby Vision.
        ///
        /// The value is 1 or 6 for HDR10, 2 for SDR, and 4 for HLG. It is 0 if
        /// the base layer cannot be shown without its RPUs.
        pub dv_bl_signal_compatibility_id: u8,
        /// The compression method of the metadata, as a number of
        /// `AVDOVICompression`. It is 0 for no compression.
        pub dv_md_compression: u8,
    }

    /// The start of the Dolby Vision side data of a frame (`AVDOVIMetadata`).
    ///
    /// It says where each part is. All offsets are in bytes from the start of
    /// the side data.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DoviMetadata {
        /// The offset of the [`RpuDataHeader`].
        pub header_offset: usize,
        /// The offset of the [`DataMapping`].
        pub mapping_offset: usize,
        /// The offset of the [`ColorMetadata`].
        pub color_offset: usize,
        /// The offset of the first extension block, which is a [`DmData`].
        pub ext_block_offset: usize,
        /// The number of bytes from the start of one extension block to the
        /// next.
        pub ext_block_size: usize,
        /// The number of extension blocks. The maximum is [`MAX_EXT_BLOCKS`].
        pub num_ext_blocks: c_int,
    }

    /// The maximum number of extension blocks in an RPU
    /// (`AV_DOVI_MAX_EXT_BLOCKS`).
    pub const MAX_EXT_BLOCKS: usize = 32;

    /// An extension block of an RPU (`AVDOVIDmData`), which holds display
    /// management metadata.
    ///
    /// In C, the data is a union with one member for each level. `T` is the
    /// member of one level, or the first part of it.
    #[repr(C)]
    pub struct DmData<T> {
        /// The level, which says what `value` contains.
        pub level: u8,
        /// Where the union starts: after `level`, placed as the rationals
        /// of its other levels must be.
        union_at: [AVRational; 0],
        /// The metadata of this level.
        pub value: T,
    }

    impl<T: super::Level> DmData<T> {
        /// Creates an extension block with the level of `T`.
        pub const fn new(value: T) -> Self {
            Self {
                level: T::LEVEL,
                union_at: [],
                value,
            }
        }
    }

    /// The brightness of a shot (`AVDOVIDmLevel1`).
    ///
    /// Each value is a 12-bit PQ code. For each pixel, only its brightest
    /// color channel counts.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel1 {
        /// The darkest value in the shot.
        pub min_pq: u16,
        /// The brightest value in the shot.
        pub max_pq: u16,
        /// The average value of the shot.
        pub avg_pq: u16,
    }

    /// The corrections of a shot for a target display (`AVDOVIDmLevel2`).
    ///
    /// A trim is a correction that a colorist made. It is a 12-bit code, where
    /// 2048 means no change.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel2 {
        /// The peak luminance of the target display, as a 12-bit PQ code.
        pub target_max_pq: u16,
        /// The trim of the slope of the tone curve.
        pub trim_slope: u16,
        /// The trim of the offset of the tone curve.
        pub trim_offset: u16,
        /// The trim of the power of the tone curve.
        pub trim_power: u16,
        /// The trim of the chroma weight.
        pub trim_chroma_weight: u16,
        /// The trim of the saturation gain.
        pub trim_saturation_gain: u16,
        /// The amount of local contrast to restore, in units of 1/4096.
        pub ms_weight: i16,
    }

    /// Corrections of the values in [`DmLevel1`] (`AVDOVIDmLevel3`).
    ///
    /// Each value is a 12-bit code, where 2048 means no change.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel3 {
        /// The correction of the darkest value.
        pub min_pq_offset: u16,
        /// The correction of the brightest value.
        pub max_pq_offset: u16,
        /// The correction of the average value.
        pub avg_pq_offset: u16,
    }

    /// The active area of a shot (`AVDOVIDmLevel5`), as the size of the black
    /// bars around it.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DmLevel5 {
        /// The width of the left bar in pixels.
        pub left_offset: u16,
        /// The width of the right bar in pixels.
        pub right_offset: u16,
        /// The height of the top bar in pixels.
        pub top_offset: u16,
        /// The height of the bottom bar in pixels.
        pub bottom_offset: u16,
    }

    /// The static HDR10 metadata of the video (`AVDOVIDmLevel6`). A value of 0
    /// means unknown.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DmLevel6 {
        /// The peak luminance of the mastering display in nits.
        pub max_luminance: u16,
        /// The minimum luminance of the mastering display in units of 0.0001
        /// nits.
        pub min_luminance: u16,
        /// The luminance of the brightest pixel in the video in nits (MaxCLL).
        pub max_cll: u16,
        /// The highest average luminance of a frame in nits (MaxFALL).
        pub max_fall: u16,
    }

    /// The corrections of a shot for a numbered target display
    /// (`AVDOVIDmLevel8`).
    ///
    /// This is an extended version of [`DmLevel2`]. Each trim is a 12-bit
    /// code, where 2048 means no change.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel8 {
        /// The number of the target display. A [`DmLevel10`] with the same
        /// number describes it.
        pub target_display_index: u8,
        /// The trim of the slope of the tone curve.
        pub trim_slope: u16,
        /// The trim of the offset of the tone curve.
        pub trim_offset: u16,
        /// The trim of the power of the tone curve.
        pub trim_power: u16,
        /// The trim of the chroma weight.
        pub trim_chroma_weight: u16,
        /// The trim of the saturation gain.
        pub trim_saturation_gain: u16,
        /// The amount of local contrast to restore, in units of 1/4096.
        pub ms_weight: u16,
        /// The trim of the contrast in the middle tones.
        pub target_mid_contrast: u16,
        /// The trim of the clipping of bright areas.
        pub clip_trim: u16,
        /// The saturation changes for red, yellow, green, cyan, blue and
        /// magenta. Each is an 8-bit code, where 128 means no change.
        pub saturation_vector_field: [u8; 6],
        /// The hue changes for red, yellow, green, cyan, blue and magenta.
        /// Each is an 8-bit code, where 128 means no change.
        pub hue_vector_field: [u8; 6],
    }

    /// The color primaries of the mastering display (`AVDOVIDmLevel9`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel9 {
        /// The number that Dolby gives the primaries. The value 255 means that
        /// `source_display_primaries` contains them.
        pub source_primary_index: u8,
        /// The x and y coordinates of white, red, green and blue, in this
        /// order.
        ///
        /// Each coordinate is a fraction, with the numerator first and then
        /// the denominator. The values are 0 if `source_primary_index` is not
        /// 255.
        pub source_display_primaries: [[c_int; 2]; 8],
    }

    /// The description of a target display (`AVDOVIDmLevel10`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel10 {
        /// The number of the display. A [`DmLevel8`] refers to it.
        pub target_display_index: u8,
        /// The peak luminance of the display, as a 12-bit PQ code.
        pub target_max_pq: u16,
        /// The minimum luminance of the display, as a 12-bit PQ code.
        pub target_min_pq: u16,
        /// The number that Dolby gives the primaries of the display. The value
        /// 255 means that `target_display_primaries` contains them.
        pub target_primary_index: u8,
        /// The x and y coordinates of white, red, green and blue, in the same
        /// form as [`DmLevel9::source_display_primaries`].
        pub target_display_primaries: [[c_int; 2]; 8],
    }

    /// The version of the display management that the metadata is made for
    /// (`AVDOVIDmLevel254`).
    ///
    /// Every RPU with metadata of version 4.0 of Dolby's content mapping (CM
    /// v4.0) contains this level.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DmLevel254 {
        /// The mode of the display management.
        pub dm_mode: u8,
        /// The number of the version.
        pub dm_version_index: u8,
    }

    /// The header of an RPU (`AVDOVIRpuDataHeader`).
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RpuDataHeader {
        /// The type of the RPU.
        pub rpu_type: u8,
        /// The format of the RPU.
        pub rpu_format: u16,
        /// The profile of the RPU.
        pub vdr_rpu_profile: u8,
        /// The level of the RPU.
        pub vdr_rpu_level: u8,
        /// Not 0 if the RPU specifies a filter for the resampling of chroma.
        pub chroma_resampling_explicit_filter_flag: u8,
        /// The type of the coefficients in the bitstream. FFmpeg always
        /// converts them to fixed point.
        pub coef_data_type: u8,
        /// The number of fraction bits in the fixed-point coefficients.
        pub coef_log2_denom: u8,
        /// The value of `vdr_rpu_normalized_idc` in the bitstream.
        pub vdr_rpu_normalized_idc: u8,
        /// Not 0 if the base layer uses the full range of sample values.
        pub bl_video_full_range_flag: u8,
        /// The bit depth of the base layer, from 8 to 16.
        pub bl_bit_depth: u8,
        /// The bit depth of the enhancement layer, from 8 to 16.
        pub el_bit_depth: u8,
        /// The bit depth of the reconstructed picture, from 8 to 16.
        pub vdr_bit_depth: u8,
        /// The value of `spatial_resampling_filter_flag` in the bitstream.
        pub spatial_resampling_filter_flag: u8,
        /// The value of `el_spatial_resampling_filter_flag` in the bitstream.
        pub el_spatial_resampling_filter_flag: u8,
        /// 1 if the RPU gives no residual to add from an enhancement layer, or
        /// 0.
        pub disable_residual_flag: u8,
    }

    /// The mapping method that uses multivariate multiple regression
    /// (`AV_DOVI_MAPPING_MMR`). The other method, 0, uses polynomials.
    pub const MAPPING_MMR: i32 = 1;

    /// The curve that maps the samples of one component of the base layer
    /// (`AVDOVIReshapingCurve`).
    ///
    /// The curve has one piece between each two adjacent pivots. All
    /// coefficients are fixed-point numbers with
    /// [`RpuDataHeader::coef_log2_denom`] fraction bits.
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ReshapingCurve {
        /// The number of pivots, from 2 to 9.
        pub num_pivots: u8,
        /// The pivots in ascending order, as sample values of the base layer.
        pub pivots: [u16; MAX_PIECES + 1],
        /// The mapping method of each piece: 0 for polynomial, or
        /// [`MAPPING_MMR`].
        pub mapping_idc: [i32; MAX_PIECES],
        /// The order of the polynomial of each piece, 1 or 2.
        pub poly_order: [u8; MAX_PIECES],
        /// The polynomial coefficients of each piece, for x⁰, x¹ and x².
        pub poly_coef: [[i64; 3]; MAX_PIECES],
        /// The order of the regression of each piece, from 1 to 3.
        pub mmr_order: [u8; MAX_PIECES],
        /// The constant term of the regression of each piece.
        pub mmr_constant: [i64; MAX_PIECES],
        /// The regression coefficients of each piece, with seven for each
        /// order.
        pub mmr_coef: [[[i64; 7]; 3]; MAX_PIECES],
    }

    /// The method that dequantizes linearly with a dead zone
    /// (`AV_DOVI_NLQ_LINEAR_DZ`). It is the only method.
    pub const NLQ_LINEAR_DZ: i32 = 0;

    /// The parameters that dequantize one component of the enhancement layer
    /// (`AVDOVINLQParams`).
    ///
    /// The values are fixed-point numbers with
    /// [`RpuDataHeader::coef_log2_denom`] fraction bits.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct NlqParams {
        /// The sample value of the enhancement layer that means a residual of
        /// 0.
        pub nlq_offset: u16,
        /// The value of `vdr_in_max` in the bitstream, which limits the
        /// residual.
        pub vdr_in_max: u64,
        /// The slope of the linear part.
        pub linear_deadzone_slope: u64,
        /// The size of the dead zone.
        pub linear_deadzone_threshold: u64,
    }

    /// The mapping from the coded layers to the reconstructed picture
    /// (`AVDOVIDataMapping`).
    #[repr(C)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct DataMapping {
        /// The id of the RPU.
        pub vdr_rpu_id: u8,
        /// The color space of the mapping. The value 0 means Y'CbCr.
        pub mapping_color_space: u8,
        /// The chroma format of the mapping.
        pub mapping_chroma_format_idc: u8,
        /// The curve of each component.
        pub curves: [ReshapingCurve; 3],
        /// The method that dequantizes the enhancement layer:
        /// [`NLQ_LINEAR_DZ`], or -1 for none.
        pub nlq_method_idc: i32,
        /// The number of partitions across the picture.
        pub num_x_partitions: u32,
        /// The number of partitions down the picture.
        pub num_y_partitions: u32,
        /// The dequantization parameters of each component.
        pub nlq: [NlqParams; 3],
        /// The pivots of the dequantization.
        pub nlq_pivots: [u16; 2],
    }

    /// The color properties of a frame with Dolby Vision
    /// (`AVDOVIColorMetadata`).
    ///
    /// The matrices replace the ones of the color tags of the frame. They are
    /// stored row by row.
    #[repr(C)]
    pub struct ColorMetadata {
        /// The id of the display management metadata.
        pub dm_metadata_id: u8,
        /// Not 0 if a new scene starts with this frame.
        pub scene_refresh_flag: u8,
        /// The first matrix. It applies to the PQ values, before they are
        /// converted to linear light.
        pub ycc_to_rgb_matrix: [AVRational; 9],
        /// The neutral value of each component. Subtract it before the first
        /// matrix.
        pub ycc_to_rgb_offset: [AVRational; 3],
        /// The second matrix. It applies to linear light, and gives LMS (cone
        /// response) values.
        pub rgb_to_lms_matrix: [AVRational; 9],
        /// The number of the transfer function of the signal.
        pub signal_eotf: u16,
        /// The first parameter of the transfer function.
        pub signal_eotf_param0: u16,
        /// The second parameter of the transfer function.
        pub signal_eotf_param1: u16,
        /// The third parameter of the transfer function.
        pub signal_eotf_param2: u32,
        /// The bit depth of the signal.
        pub signal_bit_depth: u8,
        /// The number of the color space of the signal.
        pub signal_color_space: u8,
        /// The number of the chroma format of the signal.
        pub signal_chroma_format: u8,
        /// The number of the value range of the signal, from 0 to 3.
        pub signal_full_range_flag: u8,
        /// The minimum luminance of the mastering display, as a 12-bit PQ
        /// code.
        pub source_min_pq: u16,
        /// The peak luminance of the mastering display, as a 12-bit PQ code.
        pub source_max_pq: u16,
        /// The diagonal of the mastering display in inches.
        pub source_diagonal: u16,
    }

    /// The HDR10+ metadata of a frame (`AVDynamicHDRPlus`), as defined in
    /// SMPTE ST 2094-40.
    ///
    /// This struct contains only the first fields of the C struct, up to the
    /// peak luminance of the target display.
    #[repr(C)]
    pub struct DynamicHdrPlus {
        /// The ITU-T T.35 country code. It is always 0xB5.
        pub itu_t_t35_country_code: u8,
        /// The version of the application. It is 1 for HDR10+.
        pub application_version: u8,
        /// The number of windows in `params`, from 1 to 3. The first window is
        /// the whole picture.
        pub num_windows: u8,
        /// The parameters of each window. Only the first `num_windows` entries
        /// are valid.
        pub params: [HdrPlusParams; 3],
        /// The peak luminance in nits of the display that the tone curves are
        /// made for.
        pub targeted_system_display_maximum_luminance: AVRational,
    }

    /// The brightness and the tone curve of one window
    /// (`AVHDRPlusColorTransformParams`).
    ///
    /// A window is a rectangle, whose corners are fractions of the picture
    /// size from 0 to 1. An ellipse can select pixels in it.
    #[repr(C)]
    pub struct HdrPlusParams {
        /// The left edge of the window. It is 0 for the first window.
        pub window_upper_left_corner_x: AVRational,
        /// The top edge of the window. It is 0 for the first window.
        pub window_upper_left_corner_y: AVRational,
        /// The right edge of the window. It is 1 for the first window.
        pub window_lower_right_corner_x: AVRational,
        /// The bottom edge of the window. It is 1 for the first window.
        pub window_lower_right_corner_y: AVRational,
        /// The horizontal center of the ellipses in pixels.
        pub center_of_ellipse_x: u16,
        /// The vertical center of the ellipses in pixels.
        pub center_of_ellipse_y: u16,
        /// The clockwise rotation of the ellipses in degrees, from 0 to 180.
        pub rotation_angle: u8,
        /// The semi-major axis of the inner ellipse in pixels.
        pub semimajor_axis_internal_ellipse: u16,
        /// The semi-major axis of the outer ellipse in pixels.
        pub semimajor_axis_external_ellipse: u16,
        /// The semi-minor axis of the outer ellipse in pixels.
        pub semiminor_axis_external_ellipse: u16,
        /// The way to combine overlapping ellipses: 0 for a weighted average,
        /// 1 for layers.
        pub overlap_process_option: c_int,
        /// The maximum of red, green and blue in the window. Each value is
        /// linear light, as a fraction of 10,000 nits.
        pub maxscl: [AVRational; 3],
        /// The average over the pixels of the brightest color channel, as a
        /// fraction of 10,000 nits.
        pub average_maxrgb: AVRational,
        /// The number of valid entries in `distribution_maxrgb`. The maximum
        /// is 15.
        pub num_distribution_maxrgb_percentiles: u8,
        /// The distribution of the brightest color channel of the pixels.
        pub distribution_maxrgb: [HdrPlusPercentile; 15],
        /// The fraction of the selected pixels that contains the brightest
        /// pixel, from 0 to 1.
        pub fraction_bright_pixels: AVRational,
        /// 1 if the window has a tone curve, or 0.
        pub tone_mapping_flag: u8,
        /// The input value of the point where the tone curve changes from a
        /// line to a Bézier curve, from 0 to 1.
        pub knee_point_x: AVRational,
        /// The output value of that point, from 0 to 1.
        pub knee_point_y: AVRational,
        /// The number of valid entries in `bezier_curve_anchors`. The maximum
        /// is 15.
        pub num_bezier_curve_anchors: u8,
        /// The control points of the Bézier curve between its two ends, from 0
        /// to 1.
        pub bezier_curve_anchors: [AVRational; 15],
        /// Reserved. It is 0 in the current version of the standard.
        pub color_saturation_mapping_flag: u8,
        /// The gain of the color saturation, from 0 to 63/8. The default is 1.
        pub color_saturation_weight: AVRational,
    }

    /// One point of a brightness distribution (`AVHDRPlusPercentile`).
    #[repr(C)]
    pub struct HdrPlusPercentile {
        /// The percentage of the pixels, from 0 to 100.
        pub percentage: u8,
        /// The brightness that this percentage of the pixels does not exceed,
        /// as a fraction of 10,000 nits.
        pub percentile: AVRational,
    }

    /// The value of [`RawColorParams::type_`] for ProRes RAW
    /// (`AV_RAW_COLOR_PARAMS_PRORES_RAW`).
    pub const RAW_COLOR_PARAMS_PRORES_RAW: c_uint = 1;

    /// The color properties of a frame in the RAW format of a camera
    /// (`AVRawColorParams`).
    ///
    /// In C, `codec` is a union with one member for each RAW format. This
    /// struct always reads it as the member for ProRes RAW, which is the
    /// largest one.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct RawColorParams {
        /// The RAW format, as a number of `AVRawColorParamsType`. `codec` is
        /// valid only if this is [`RAW_COLOR_PARAMS_PRORES_RAW`].
        pub type_: c_uint,
        /// The sample value of black, as a fraction of 65535.
        pub black_level: AVRational,
        /// The sample value of white, as a fraction of 65535.
        pub white_level: AVRational,
        /// The color temperature of the white balance in kelvins, or 0 if it
        /// is not known.
        pub wb_cct: u32,
        /// The properties that only ProRes RAW has.
        pub codec: ProResRawColorParams,
    }

    /// The color properties of a ProRes RAW frame (`AVProResRawColorParams`).
    ///
    /// Apply them in the order of the fields. The white balance comes before
    /// the debayering, which computes the missing colors of each pixel. The
    /// matrix and the gain come after it.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ProResRawColorParams {
        /// The white balance factor of the red samples. The factor of the
        /// green samples is 1.
        pub wb_red: AVRational,
        /// The white balance factor of the blue samples.
        pub wb_blue: AVRational,
        /// The matrix from the RGB of the camera to linear CIE 1931 XYZ
        /// relative to D65. Each row gives one output value.
        pub color_matrix: [[AVRational; 3]; 3],
        /// The factor from the result of the matrix to the light of the scene.
        /// It restores the headroom that the camera reserved for highlights.
        pub gain: AVRational,
    }
}

/// A struct that FFmpeg stores as the side data of a stream.
///
/// # Safety
///
/// Side data of the kind [`KIND`](Self::KIND) must start with a value of this
/// type. The type must contain only numbers, so that any bytes are a valid
/// value.
pub unsafe trait Coded: Copy {
    /// The kind of side data that contains the struct.
    const KIND: ffi::AVPacketSideDataType;
}

/// A struct that FFmpeg stores as the side data of a frame.
///
/// # Safety
///
/// Side data of the kind [`KIND`](Self::KIND) must start with a value of this
/// type. The type must contain only numbers, so that any bytes are a valid
/// value.
pub unsafe trait Framed {
    /// The kind of side data that contains the struct.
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
// SAFETY: as above, its enum read as a number.
unsafe impl Coded for sys::SphericalMapping {
    const KIND: ffi::AVPacketSideDataType = ffi::AVPacketSideDataType::AV_PKT_DATA_SPHERICAL;
}
// SAFETY: as above, its enum read as a number.
unsafe impl Coded for sys::Stereo3D {
    const KIND: ffi::AVPacketSideDataType = ffi::AVPacketSideDataType::AV_PKT_DATA_STEREO3D;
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

/// The metadata of one level in an extension block of a Dolby Vision RPU.
///
/// # Safety
///
/// An extension block of the level `LEVEL` must start its data with a value of
/// this type. The type must contain only numbers, so that any bytes are a
/// valid value.
pub unsafe trait Level {
    /// The number of the level.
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

/// Returns a copy of the side data of type `T` from the parameters of a
/// stream.
///
/// Returns `None` if the stream has no such side data, or if the data is
/// smaller than a `T`.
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

/// Returns `true` if a stream has side data of the kind of `T`, even if the
/// data is too short for [`coded`].
pub fn has_coded<T: Coded>(parameters: &codec::Parameters) -> bool {
    !coded_side(parameters, T::KIND).is_null()
}

/// Returns the side data of type `T` of a frame. The reference points into the
/// frame.
///
/// Returns `None` if the frame has no such side data. It also returns `None`
/// if the data is smaller than a `T` or is not aligned for it.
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

/// Returns the kind and the bytes of each side data of a packet. The bytes
/// point into the packet.
///
/// The kind is a number of `AVPacketSideDataType`. It is not an enum, because
/// the Rust bindings do not know every kind.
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

/// Adds a copy of `bytes` to a packet as side data of the kind `kind`, and
/// returns `true` if this succeeded.
///
/// `kind` is a number of `AVPacketSideDataType`. The new side data replaces
/// any of the same kind. Returns `false` if there is no memory, or if `kind`
/// is larger than `i32::MAX`.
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

/// Adds `value` to a frame as side data, and returns `true` if this succeeded.
///
/// The new side data replaces any of the same kind. Returns `false` if there
/// is no memory. The old side data is removed in that case too.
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

/// Removes all side data of the kind of `T` from a frame.
pub fn remove_frame<T: Framed>(frame: &mut frame::Video) {
    // SAFETY: the frame is valid while borrowed, and FFmpeg frees what it
    // takes away.
    unsafe { ffi::av_frame_remove_side_data(frame.as_mut_ptr(), T::KIND) }
}

/// Removes the Dolby Vision metadata from a frame. The samples do not change.
pub fn remove_dolby_vision(frame: &mut frame::Video) {
    for kind in [
        ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
        ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_RPU_BUFFER,
    ] {
        // SAFETY: the frame is valid while borrowed, and FFmpeg frees what it
        // takes away.
        unsafe { ffi::av_frame_remove_side_data(frame.as_mut_ptr(), kind) }
    }
}

/// Adds `value` to an encoder as side data for all its frames, and returns
/// `true` if this succeeded.
///
/// Call this before you open the encoder. Some encoders read this data when
/// they open, and use it for frames without side data of their own. The new
/// side data replaces any of the same kind. Returns `false` if there is no
/// memory.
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

/// Adds empty HDR10+ metadata to a frame, and returns it so that you can fill
/// it in.
///
/// All bytes are 0 at first. The reference points into the frame. If the frame
/// already has HDR10+ metadata, remove it first with [`remove_frame`], because
/// this function does not replace it. Returns `None` if there is no memory.
pub fn add_hdr_plus(frame: &mut frame::Video) -> Option<&mut sys::DynamicHdrPlus> {
    // SAFETY: the frame owns what FFmpeg makes, as long as the reference
    // borrows the frame; FFmpeg's struct starts as this one does, and
    // zeroed is one.
    unsafe { new_hdr_plus(frame.as_mut_ptr()).as_mut() }
}

/// Adds empty Dolby Vision metadata to a frame, and returns it so that you can
/// fill it in.
///
/// The first value is a copy of the [`DoviMetadata`](sys::DoviMetadata), which
/// says where each part belongs. The second value is all the bytes of the
/// metadata, and points into the frame. These bytes start with the same
/// `DoviMetadata`, and all bytes after it are 0.
///
/// If the frame already has Dolby Vision metadata, remove it first, because
/// this function does not replace it. Returns `None` if there is no memory.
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

/// The Dolby Vision metadata (RPU) of one frame, as FFmpeg parsed it. All
/// references point into the frame.
#[derive(Clone, Copy)]
pub struct Rpu<'a> {
    /// The header.
    pub header: &'a sys::RpuDataHeader,
    /// The mapping from the coded layers to the reconstructed picture.
    pub mapping: &'a sys::DataMapping,
    /// The color properties.
    pub color: &'a sys::ColorMetadata,
    /// The brightness of the shot, or `None` if the RPU has no extension block
    /// of level 1.
    pub level1: Option<&'a sys::DmLevel1>,
    /// Its side data, and where in it its extension blocks are.
    bytes: &'a [u8],
    metadata: &'a sys::DoviMetadata,
}

impl<'a> Rpu<'a> {
    /// Returns all extension blocks with the level of `T`, in their order in
    /// the RPU.
    ///
    /// Blocks that are not completely inside the side data are skipped. The
    /// function reads at most [`MAX_EXT_BLOCKS`](sys::MAX_EXT_BLOCKS) blocks.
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

    /// Returns the first extension block with the level of `T`, if there is
    /// one.
    pub fn block<T: Level + 'a>(&self) -> Option<&'a T> {
        self.blocks().next()
    }
}

/// Returns the Dolby Vision metadata of a frame.
///
/// Returns `None` if the frame has none, or if the header, the mapping or the
/// color properties are incomplete.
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

/// The display matrix of FFmpeg, which says how to rotate and mirror the
/// picture.
///
/// The matrix has three rows of three fixed-point numbers. The numbers in the
/// last column have 30 fraction bits, and all others have 16. The first two
/// rows start with (a, b) and (c, d). A pixel at (p, q) moves to (a p + c q, b
/// p + d q).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMatrix(pub [i32; 9]);

impl DisplayMatrix {
    /// Returns the nearest combination of quarter turns and mirroring.
    ///
    /// The first value is the number of clockwise quarter turns, from 0 to 3.
    /// The second value is whether to mirror the picture from left to right
    /// before the turns. Returns `None` if the matrix makes the picture flat.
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

/// How the picture of a stream covers a sphere around the viewer, as in 360°
/// video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spherical {
    /// How the picture is mapped on the sphere.
    pub projection: SphericalProjection,
    /// The degrees by which the sphere is turned after the picture is on it:
    /// yaw to the left, then pitch upwards, then roll counterclockwise, as the
    /// viewer sees it.
    pub turned: [f32; 3],
}

/// How a picture is mapped on a sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SphericalProjection {
    /// Longitude goes across and latitude goes down (equirectangular).
    Equirectangular {
        /// The part of the whole sphere that the picture covers, as `[left,
        /// top, width, height]` in fractions of it.
        covers: [f32; 4],
    },
    /// Six faces of a cube, three across and two down.
    CubeMap {
        /// The number of pixels to leave out at each edge of a face.
        padding: u32,
    },
    /// The picture of a fisheye lens.
    Fisheye,
}

impl Spherical {
    /// Reads the mapping from the parameters of a stream.
    ///
    /// Returns `None` if the stream has no mapping, if the mapping is flat or
    /// of an unknown kind, or if a tile covers nothing.
    pub fn of(parameters: &codec::Parameters) -> Option<Self> {
        use ffi::AVSphericalProjection as Kind;

        let mapping = coded::<sys::SphericalMapping>(parameters)?;
        let is = |kind: Kind| mapping.projection == kind as c_int;
        let projection = if is(Kind::AV_SPHERICAL_EQUIRECTANGULAR) {
            SphericalProjection::Equirectangular {
                covers: [0., 0., 1., 1.],
            }
        } else if is(Kind::AV_SPHERICAL_HALF_EQUIRECTANGULAR) {
            SphericalProjection::Equirectangular {
                covers: [0.25, 0., 0.5, 1.],
            }
        } else if is(Kind::AV_SPHERICAL_EQUIRECTANGULAR_TILE) {
            let covers = mapping.covers()?;
            SphericalProjection::Equirectangular { covers }
        } else if is(Kind::AV_SPHERICAL_CUBEMAP) {
            let padding = mapping.padding;
            SphericalProjection::CubeMap { padding }
        } else if is(Kind::AV_SPHERICAL_FISHEYE) {
            SphericalProjection::Fisheye
        } else {
            return None;
        };
        let degrees = |fixed: i32| (f64::from(fixed) / 65536.) as f32;
        Some(Self {
            projection,
            turned: [mapping.yaw, mapping.pitch, mapping.roll].map(degrees),
        })
    }
}

impl sys::SphericalMapping {
    /// The part of the sphere that a tile covers: `[left, top, width,
    /// height]`. `None` for a tile that covers nothing.
    fn covers(&self) -> Option<[f32; 4]> {
        let part = |fixed: u32| f64::from(fixed) / 2f64.powi(32);
        let (left, top) = (part(self.bound_left), part(self.bound_top));
        let width = 1. - left - part(self.bound_right);
        let height = 1. - top - part(self.bound_bottom);
        (width > 0. && height > 0.).then(|| [left, top, width, height].map(|part| part as f32))
    }
}

/// How the pictures for the two eyes of 3D video are packed in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stereo {
    /// The frame is one picture.
    Mono,
    /// The pictures are side by side.
    SideBySide {
        /// Whether the picture for the right eye is on the left.
        swapped: bool,
    },
    /// The pictures are one above the other.
    TopBottom {
        /// Whether the picture for the right eye is at the top.
        swapped: bool,
    },
}

impl Stereo {
    /// Reads the packing from the parameters of a stream.
    ///
    /// Returns `None` if the stream does not say it. A stream that packs the
    /// eyes in another way than side by side or one above the other counts as
    /// [`Mono`](Self::Mono).
    pub fn of(parameters: &codec::Parameters) -> Option<Self> {
        use ffi::AVStereo3DType as Kind;

        let stereo = coded::<sys::Stereo3D>(parameters)?;
        let swapped = stereo.flags & 1 != 0;
        let is = |kind: Kind| stereo.kind == kind as c_int;
        Some(if is(Kind::AV_STEREO3D_SIDEBYSIDE) {
            Self::SideBySide { swapped }
        } else if is(Kind::AV_STEREO3D_TOPBOTTOM) {
            Self::TopBottom { swapped }
        } else {
            Self::Mono
        })
    }
}

/// The Dolby Vision configuration of a stream.
///
/// Dolby Vision video can have two layers. The base layer is a normal picture.
/// The enhancement layer adds detail to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DolbyVision {
    /// The Dolby Vision profile.
    pub profile: u8,
    /// The Dolby Vision level.
    pub level: u8,
    /// The format of the base layer for players without Dolby Vision.
    ///
    /// The value is 1 for HDR10, 2 for SDR, 4 for HLG, and 6 for the HDR10 of
    /// a Blu-ray disc. It is 0 if only Dolby Vision can show the base layer.
    pub compatibility: u8,
    /// Whether the frames contain RPUs, which are the Dolby Vision metadata of
    /// a frame.
    pub rpu: bool,
    /// Whether the stream contains the enhancement layer of profile 7.
    pub enhancement: bool,
    /// Whether the stream contains the base layer.
    pub base: bool,
}

impl DolbyVision {
    /// Reads the Dolby Vision configuration from the parameters of a stream.
    ///
    /// Returns `None` if the stream has no configuration, or if it is cut
    /// short.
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

    /// Returns `true` if a stream has a Dolby Vision configuration, even if it
    /// is cut short.
    pub fn is_tagged(parameters: &codec::Parameters) -> bool {
        has_coded::<sys::DoviConfiguration>(parameters)
    }

    /// Returns `true` if the stream contains only an enhancement layer.
    ///
    /// Such a stream belongs to a second stream with the base layer, and
    /// cannot be shown alone.
    pub fn is_layer_only(self) -> bool {
        self.enhancement && !self.base
    }
}

#[cfg(test)]
#[path = "tests/side_data.rs"]
mod tests;
