use std::ffi::c_int;
use std::mem::offset_of;
use std::ptr;

use ffmpeg_next::format::Pixel;
use ffmpeg_next::{Packet, codec, ffi};

// `frame` is both the function and, as the module imports it, ffmpeg-next's
// module.
use super::{
    DisplayMatrix, DolbyVision, Spherical, SphericalProjection, Stereo, add_dovi_metadata,
    add_hdr_plus, add_packet_side_data, coded, frame, has_coded, packet_side_data, put_encoder,
    put_frame, remove_frame, rpu, sys,
};

#[test]
fn mirrors_ffmpegs_layout() {
    // From offsetof() against libavutil/mastering_display_metadata.h and
    // libavutil/dovi_meta.h.
    assert_eq!(offset_of!(sys::MasteringDisplay, white_point), 48);
    assert_eq!(offset_of!(sys::MasteringDisplay, max_luminance), 72);
    assert_eq!(offset_of!(sys::MasteringDisplay, has_luminance), 84);
    assert_eq!(size_of::<sys::MasteringDisplay>(), 88);
    assert_eq!(offset_of!(sys::ContentLightLevel, max_fall), 4);
    assert_eq!(size_of::<sys::ContentLightLevel>(), 8);
    assert_eq!(offset_of!(sys::DoviConfiguration, dv_profile), 2);
    assert_eq!(offset_of!(sys::DoviConfiguration, rpu_present_flag), 4);
    assert_eq!(offset_of!(sys::DoviConfiguration, el_present_flag), 5);
    assert_eq!(offset_of!(sys::DoviConfiguration, bl_present_flag), 6);
    assert_eq!(
        offset_of!(sys::DoviConfiguration, dv_bl_signal_compatibility_id),
        7
    );
    assert_eq!(size_of::<sys::DoviConfiguration>(), 9);
    assert_eq!(offset_of!(sys::RpuDataHeader, vdr_rpu_profile), 4);
    assert_eq!(offset_of!(sys::RpuDataHeader, coef_log2_denom), 8);
    assert_eq!(offset_of!(sys::RpuDataHeader, bl_bit_depth), 11);
    assert_eq!(offset_of!(sys::RpuDataHeader, disable_residual_flag), 16);
    assert_eq!(size_of::<sys::ReshapingCurve>(), 1672);
    assert_eq!(offset_of!(sys::ReshapingCurve, mapping_idc), 20);
    assert_eq!(offset_of!(sys::ReshapingCurve, poly_coef), 64);
    assert_eq!(offset_of!(sys::ReshapingCurve, mmr_constant), 264);
    assert_eq!(offset_of!(sys::ReshapingCurve, mmr_coef), 328);
    assert_eq!(offset_of!(sys::DataMapping, curves), 8);
    assert_eq!(offset_of!(sys::DataMapping, nlq_method_idc), 5024);
    assert_eq!(offset_of!(sys::DataMapping, num_x_partitions), 5028);
    assert_eq!(offset_of!(sys::DataMapping, num_y_partitions), 5032);
    assert_eq!(offset_of!(sys::DataMapping, nlq), 5040);
    assert_eq!(offset_of!(sys::DataMapping, nlq_pivots), 5136);
    assert_eq!(size_of::<sys::DataMapping>(), 5144);
    assert_eq!(size_of::<sys::NlqParams>(), 32);
    assert_eq!(offset_of!(sys::NlqParams, vdr_in_max), 8);
    assert_eq!(offset_of!(sys::NlqParams, linear_deadzone_threshold), 24);
    assert_eq!(offset_of!(sys::DoviMetadata, mapping_offset), 8);
    assert_eq!(offset_of!(sys::DoviMetadata, color_offset), 16);
    assert_eq!(offset_of!(sys::ColorMetadata, ycc_to_rgb_matrix), 4);
    assert_eq!(offset_of!(sys::ColorMetadata, ycc_to_rgb_offset), 76);
    assert_eq!(offset_of!(sys::ColorMetadata, rgb_to_lms_matrix), 100);
    assert_eq!(offset_of!(sys::ColorMetadata, signal_eotf), 172);
    assert_eq!(offset_of!(sys::ColorMetadata, source_max_pq), 190);
    assert_eq!(offset_of!(sys::ColorMetadata, source_diagonal), 192);
    assert_eq!(size_of::<sys::ColorMetadata>(), 196);
    // And libavutil/hdr_dynamic_metadata.h.
    assert_eq!(offset_of!(sys::HdrPlusPercentile, percentile), 4);
    assert_eq!(size_of::<sys::HdrPlusPercentile>(), 12);
    assert_eq!(offset_of!(sys::HdrPlusParams, center_of_ellipse_x), 32);
    assert_eq!(offset_of!(sys::HdrPlusParams, rotation_angle), 36);
    assert_eq!(
        offset_of!(sys::HdrPlusParams, semimajor_axis_internal_ellipse),
        38
    );
    assert_eq!(offset_of!(sys::HdrPlusParams, overlap_process_option), 44);
    assert_eq!(offset_of!(sys::HdrPlusParams, maxscl), 48);
    assert_eq!(offset_of!(sys::HdrPlusParams, average_maxrgb), 72);
    assert_eq!(
        offset_of!(sys::HdrPlusParams, num_distribution_maxrgb_percentiles),
        80
    );
    assert_eq!(offset_of!(sys::HdrPlusParams, distribution_maxrgb), 84);
    assert_eq!(offset_of!(sys::HdrPlusParams, fraction_bright_pixels), 264);
    assert_eq!(offset_of!(sys::HdrPlusParams, tone_mapping_flag), 272);
    assert_eq!(offset_of!(sys::HdrPlusParams, knee_point_x), 276);
    assert_eq!(
        offset_of!(sys::HdrPlusParams, num_bezier_curve_anchors),
        292
    );
    assert_eq!(offset_of!(sys::HdrPlusParams, bezier_curve_anchors), 296);
    assert_eq!(
        offset_of!(sys::HdrPlusParams, color_saturation_mapping_flag),
        416
    );
    assert_eq!(offset_of!(sys::HdrPlusParams, color_saturation_weight), 420);
    assert_eq!(size_of::<sys::HdrPlusParams>(), 428);
    assert_eq!(offset_of!(sys::DynamicHdrPlus, num_windows), 2);
    assert_eq!(offset_of!(sys::DynamicHdrPlus, params), 4);
    assert_eq!(
        offset_of!(
            sys::DynamicHdrPlus,
            targeted_system_display_maximum_luminance
        ),
        1288
    );
    assert_eq!(size_of::<sys::DynamicHdrPlus>(), 1296);
    // And libavutil/spherical.h and stereo3d.h.
    assert_eq!(offset_of!(sys::SphericalMapping, yaw), 4);
    assert_eq!(offset_of!(sys::SphericalMapping, bound_left), 16);
    assert_eq!(offset_of!(sys::SphericalMapping, padding), 32);
    assert_eq!(size_of::<sys::SphericalMapping>(), 36);
    assert_eq!(offset_of!(sys::Stereo3D, flags), 4);
}

/// An RPU's extension blocks, as libavutil/dovi_meta.h lays them out.
#[test]
fn mirrors_ffmpegs_dolby_vision_extension_blocks() {
    assert_eq!(offset_of!(sys::DoviMetadata, ext_block_offset), 24);
    assert_eq!(offset_of!(sys::DoviMetadata, ext_block_size), 32);
    assert_eq!(offset_of!(sys::DoviMetadata, num_ext_blocks), 40);
    assert_eq!(size_of::<sys::DoviMetadata>(), 48);
    assert_eq!(offset_of!(sys::DmData<sys::DmLevel1>, value), 4);
    assert_eq!(offset_of!(sys::DmData<sys::DmLevel8>, value), 4);
    assert_eq!(offset_of!(sys::DmLevel1, max_pq), 2);
    assert_eq!(offset_of!(sys::DmLevel1, avg_pq), 4);
    assert_eq!(offset_of!(sys::DmLevel2, ms_weight), 12);
    assert_eq!(size_of::<sys::DmLevel2>(), 14);
    assert_eq!(offset_of!(sys::DmLevel3, avg_pq_offset), 4);
    assert_eq!(offset_of!(sys::DmLevel5, bottom_offset), 6);
    assert_eq!(size_of::<sys::DmLevel5>(), 8);
    assert_eq!(offset_of!(sys::DmLevel6, max_fall), 6);
    assert_eq!(size_of::<sys::DmLevel6>(), 8);
    assert_eq!(offset_of!(sys::DmLevel8, trim_slope), 2);
    assert_eq!(offset_of!(sys::DmLevel8, clip_trim), 16);
    assert_eq!(offset_of!(sys::DmLevel8, saturation_vector_field), 18);
    assert_eq!(offset_of!(sys::DmLevel8, hue_vector_field), 24);
    assert_eq!(size_of::<sys::DmLevel8>(), 30);
    assert_eq!(offset_of!(sys::DmData<sys::DmLevel9>, value), 4);
    assert_eq!(offset_of!(sys::DmLevel9, source_display_primaries), 4);
    assert_eq!(size_of::<sys::DmLevel9>(), 68);
    assert_eq!(offset_of!(sys::DmLevel10, target_max_pq), 2);
    assert_eq!(offset_of!(sys::DmLevel10, target_min_pq), 4);
    assert_eq!(offset_of!(sys::DmLevel10, target_primary_index), 6);
    assert_eq!(offset_of!(sys::DmLevel10, target_display_primaries), 8);
    assert_eq!(size_of::<sys::DmLevel10>(), 72);
    assert_eq!(offset_of!(sys::DmData<sys::DmLevel254>, value), 4);
    assert_eq!(offset_of!(sys::DmLevel254, dm_version_index), 1);
}

// FFmpeg's own, which the bindings don't cover.
unsafe extern "C" {
    fn av_dynamic_hdr_plus_create_side_data(frame: *mut ffi::AVFrame) -> *mut sys::DynamicHdrPlus;
    fn av_dynamic_hdr_plus_from_t35(
        hdr_plus: *mut sys::DynamicHdrPlus,
        data: *const u8,
        size: usize,
    ) -> c_int;
    fn av_dovi_metadata_alloc(size: *mut usize) -> *mut sys::DoviMetadata;
    fn av_dynamic_hdr_plus_alloc(size: *mut usize) -> *mut sys::DynamicHdrPlus;
    fn av_dovi_find_level(metadata: *const sys::DoviMetadata, level: u8) -> *mut u8;
}

/// `fields`, each a value of so many bits, packed from the top bit of the
/// first byte down.
fn bits(fields: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut at = 0;
    for &(value, width) in fields {
        for bit in (0..width).rev() {
            if at % 8 == 0 {
                bytes.push(0);
            }
            let set = u8::from(value >> bit & 1 == 1);
            *bytes.last_mut().unwrap() |= set << (7 - at % 8);
            at += 1;
        }
    }
    bytes
}

#[test]
fn hdr10_plus_is_read_as_ffmpeg_parses_it() {
    let mut video = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    assert!(frame::<sys::DynamicHdrPlus>(&video).is_none());
    // HDR10+ of version 1, the whole picture its one window, made for a
    // display of 400 nits (no peaks across it); its brightest red, green
    // and blue 40%, 60% and 20% of 10,000 nits, 10% on average, no
    // percentiles, no bright pixels; no mastering display's peaks across
    // it, no curve, no saturation mapping.
    let payload = bits(&[
        (1, 8),
        (1, 2),
        (400, 27),
        (0, 1),
        (40_000, 17),
        (60_000, 17),
        (20_000, 17),
        (10_000, 17),
        (0, 4),
        (0, 10),
        (0, 1),
        (0, 1),
        (0, 1),
    ]);
    // SAFETY: FFmpeg makes the side data as big as its own struct, owned
    // by the frame, and parses within the payload's size.
    unsafe {
        let hdr_plus = av_dynamic_hdr_plus_create_side_data(video.as_mut_ptr());
        assert!(!hdr_plus.is_null());
        let parsed = av_dynamic_hdr_plus_from_t35(hdr_plus, payload.as_ptr(), payload.len());
        assert!(parsed >= 0, "{parsed}");
    }
    let read = frame::<sys::DynamicHdrPlus>(&video).expect("HDR10+");
    assert_eq!((read.application_version, read.num_windows), (1, 1));
    let target = read.targeted_system_display_maximum_luminance;
    assert_eq!((target.num, target.den), (400, 1));
    let window = &read.params[0];
    assert_eq!(
        window.maxscl.map(|scl| (scl.num, scl.den)),
        [(40_000, 100_000), (60_000, 100_000), (20_000, 100_000)]
    );
    assert_eq!(window.average_maxrgb.num, 10_000);
}

/// How big FFmpeg's `AVDynamicHDRPlus` is.
pub(crate) fn whole_hdr_plus() -> usize {
    let mut size = 0;
    // SAFETY: FFmpeg allocates its struct, `size` bytes, freed with
    // `av_free`.
    unsafe {
        let made = av_dynamic_hdr_plus_alloc(&raw mut size);
        assert!(!made.is_null());
        ffi::av_free(made.cast());
    }
    size
}

/// FFmpeg's `AVDOVIMetadata` as it makes one: where it places its parts,
/// and how big it is.
pub(crate) fn whole_dovi_metadata() -> (sys::DoviMetadata, usize) {
    let mut size = 0;
    // SAFETY: as above, read before it's freed.
    unsafe {
        let made = av_dovi_metadata_alloc(&raw mut size);
        assert!(!made.is_null());
        let placed = made.read();
        ffi::av_free(made.cast());
        (placed, size)
    }
}

/// The size of `frame`'s side data of `kind`.
fn side_data_size(video: &frame::Video, kind: ffi::AVFrameSideDataType) -> usize {
    // SAFETY: the side data, if any, is the frame's.
    unsafe {
        let side = ffi::av_frame_get_side_data(video.as_ptr(), kind);
        assert!(!side.is_null());
        (*side).size
    }
}

#[test]
fn hdr10_plus_added_is_as_big_as_ffmpegs() {
    let mut video = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    let hdr_plus = add_hdr_plus(&mut video).expect("the memory");
    hdr_plus.num_windows = 1;
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_DYNAMIC_HDR_PLUS;
    assert_eq!(side_data_size(&video, kind), whole_hdr_plus());
    assert!(
        whole_hdr_plus() > size_of::<sys::DynamicHdrPlus>(),
        "ours its start"
    );
    let read = frame::<sys::DynamicHdrPlus>(&video).unwrap();
    assert_eq!((read.num_windows, read.application_version), (1, 0));
}

#[test]
fn dovi_metadata_added_is_as_big_as_ffmpegs_and_placed_as_it_places() {
    let mut video = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    let (placed, bytes) = add_dovi_metadata(&mut video).expect("the memory");
    let size = bytes.len();
    let (theirs, whole) = whole_dovi_metadata();
    assert_eq!(size, whole);
    let at = |metadata: sys::DoviMetadata| {
        (
            metadata.header_offset,
            metadata.mapping_offset,
            metadata.color_offset,
            metadata.ext_block_offset,
            metadata.ext_block_size,
            metadata.num_ext_blocks,
        )
    };
    assert_eq!(at(placed), at(theirs));
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA;
    assert_eq!(side_data_size(&video, kind), whole);
    let rpu = rpu(&video).expect("an RPU");
    assert_eq!(at(*rpu.metadata), at(theirs));
    assert!(rpu.level1.is_none());
}

/// FFmpeg's RPU side data, its header, mapping and colors zero, with
/// these extension blocks, each a level and its level 1 if it's 1.
fn rpu_with_blocks(blocks: &[(u8, sys::DmLevel1)]) -> (Vec<u8>, usize) {
    let mut size = 0;
    // SAFETY: FFmpeg allocates its struct `size` bytes long, room for
    // `MAX_EXT_BLOCKS` blocks `ext_block_size` apart from
    // `ext_block_offset`, and frees it with `av_free`; it's copied out
    // first.
    unsafe {
        let metadata = av_dovi_metadata_alloc(&raw mut size);
        assert!(!metadata.is_null());
        assert!(blocks.len() <= sys::MAX_EXT_BLOCKS);
        (*metadata).num_ext_blocks = blocks.len() as c_int;
        for (index, &(level, l1)) in blocks.iter().enumerate() {
            let offset = (*metadata).ext_block_offset + (*metadata).ext_block_size * index;
            let block = metadata.cast::<u8>().add(offset).cast::<sys::DmData<_>>();
            block.write(sys::DmData::new(l1));
            (*block).level = level;
        }
        let found = av_dovi_find_level(metadata, 1);
        let found = if found.is_null() {
            0
        } else {
            found as usize - metadata as usize
        };
        let bytes = std::slice::from_raw_parts(metadata.cast::<u8>(), size).to_vec();
        ffi::av_free(metadata.cast());
        (bytes, found)
    }
}

/// Where an RPU's extension blocks start and how far apart they are, as
/// `bytes` say.
fn blocks_placed(bytes: &[u8]) -> (usize, usize) {
    // SAFETY: as big as the struct, read unaligned.
    let metadata = unsafe { ptr::read_unaligned(bytes.as_ptr().cast::<sys::DoviMetadata>()) };
    (metadata.ext_block_offset, metadata.ext_block_size)
}

#[test]
fn an_rpus_level_1_is_its_first_block_of_level_1_where_ffmpeg_finds_it() {
    let shot = sys::DmLevel1 {
        min_pq: 10,
        max_pq: 2081,
        avg_pq: 900,
    };
    let later = sys::DmLevel1 {
        max_pq: 4000,
        ..shot
    };
    let (bytes, found) = rpu_with_blocks(&[(2, later), (1, shot), (1, later)]);
    let frame = rpu_frame(&bytes);
    let read = rpu(&frame).expect("an RPU");
    assert_eq!(read.level1, Some(&shot));
    let at = ptr::from_ref(read.level1.unwrap()) as usize - rpu_start(&frame);
    assert_eq!(at, found + offset_of!(sys::DmData<sys::DmLevel1>, value));

    let (none, found) = rpu_with_blocks(&[(2, shot)]);
    assert_eq!(found, 0, "FFmpeg finds none");
    assert_eq!(rpu(&rpu_frame(&none)).expect("an RPU").level1, None);
}

/// A level 9 of primaries of its own: D65's white, then P3's red, green
/// and blue, as FFmpeg reads them, over 32767.
fn p3_mastering() -> sys::DmLevel9 {
    sys::DmLevel9 {
        source_primary_index: 255,
        source_display_primaries: [
            [10246, 32767],
            [10780, 32767],
            [22282, 32767],
            [10485, 32767],
            [8683, 32767],
            [22609, 32767],
            [4915, 32767],
            [1966, 32767],
        ],
    }
}

#[test]
fn an_rpus_blocks_of_each_level_are_read_in_order_where_ffmpeg_finds_them() {
    let trims = |target_max_pq, trim_slope| sys::DmLevel2 {
        target_max_pq,
        trim_slope,
        trim_offset: 2049,
        trim_power: 2050,
        trim_chroma_weight: 2051,
        trim_saturation_gain: 2052,
        ms_weight: -1,
    };
    let offsets = sys::DmLevel3 {
        min_pq_offset: 2000,
        max_pq_offset: 2100,
        avg_pq_offset: 1434,
    };
    let display = sys::DmLevel8 {
        target_display_index: 1,
        trim_slope: 2216,
        trim_offset: 2048,
        trim_power: 2828,
        trim_chroma_weight: 2048,
        trim_saturation_gain: 2048,
        ms_weight: 2048,
        target_mid_contrast: 2664,
        clip_trim: 2048,
        saturation_vector_field: [1, 2, 3, 4, 5, 6],
        hue_vector_field: [7, 8, 9, 10, 11, 12],
    };
    // Primaries of its own, as level 9's.
    let target = sys::DmLevel10 {
        target_display_index: 255,
        target_max_pq: 2547,
        target_min_pq: 62,
        target_primary_index: 255,
        target_display_primaries: p3_mastering().source_display_primaries,
    };
    let version = sys::DmLevel254 {
        dm_mode: 0,
        dm_version_index: 2,
    };
    let mastering = p3_mastering();
    let mut size = 0;
    // SAFETY: as in `rpu_with_blocks`; each block is written within its
    // place, which FFmpeg makes as big as its union.
    let (bytes, found) = unsafe {
        let metadata = av_dovi_metadata_alloc(&raw mut size);
        assert!(!metadata.is_null());
        let block = |index: usize| {
            let offset = (*metadata).ext_block_offset + (*metadata).ext_block_size * index;
            metadata.cast::<u8>().add(offset)
        };
        block(0)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(trims(2081, 2602)));
        block(1)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(display));
        block(2)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(offsets));
        block(3)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(trims(2851, 2256)));
        block(4)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(target));
        block(5)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(version));
        block(6)
            .cast::<sys::DmData<_>>()
            .write(sys::DmData::new(mastering));
        (*metadata).num_ext_blocks = 7;
        let at = |level| av_dovi_find_level(metadata, level) as usize - metadata as usize;
        let found = [at(2), at(3), at(8), at(9), at(10), at(254)];
        let bytes = std::slice::from_raw_parts(metadata.cast::<u8>(), size).to_vec();
        ffi::av_free(metadata.cast());
        (bytes, found)
    };
    let frame = rpu_frame(&bytes);
    let read = rpu(&frame).expect("an RPU");
    assert_eq!(read.level1, None);
    let levels2: Vec<_> = read.blocks::<sys::DmLevel2>().copied().collect();
    assert_eq!(levels2, [trims(2081, 2602), trims(2851, 2256)]);
    assert_eq!(read.block::<sys::DmLevel3>(), Some(&offsets));
    assert_eq!(read.block::<sys::DmLevel8>(), Some(&display));
    assert_eq!(read.block::<sys::DmLevel9>(), Some(&mastering));
    assert_eq!(read.block::<sys::DmLevel10>(), Some(&target));
    assert_eq!(read.block::<sys::DmLevel254>(), Some(&version));
    // Each read where FFmpeg finds the first block of its level, after the
    // block's level.
    let block = |value: *const u8| value as usize - rpu_start(&frame) - 4;
    let first = [
        block(ptr::from_ref(read.block::<sys::DmLevel2>().unwrap()).cast()),
        block(ptr::from_ref(read.block::<sys::DmLevel3>().unwrap()).cast()),
        block(ptr::from_ref(read.block::<sys::DmLevel8>().unwrap()).cast()),
        block(ptr::from_ref(read.block::<sys::DmLevel9>().unwrap()).cast()),
        block(ptr::from_ref(read.block::<sys::DmLevel10>().unwrap()).cast()),
        block(ptr::from_ref(read.block::<sys::DmLevel254>().unwrap()).cast()),
    ];
    assert_eq!(first, found);
}

#[test]
fn an_rpus_blocks_are_read_as_far_as_its_side_data_and_their_count_go() {
    let shot = sys::DmLevel1 {
        min_pq: 10,
        max_pq: 2081,
        avg_pq: 900,
    };
    let (bytes, _) = rpu_with_blocks(&[(2, shot), (1, shot)]);
    let (offset, size) = blocks_placed(&bytes);
    let level1 = |bytes: &[u8]| rpu(&rpu_frame(bytes)).map(|rpu| rpu.level1.copied());
    // Cut short within its second block, and just after.
    let second = offset + size + size_of::<sys::DmData<sys::DmLevel1>>();
    assert_eq!(level1(&bytes[..second - 1]), Some(None));
    assert_eq!(level1(&bytes[..second]), Some(Some(shot)));
    let counted = |count: c_int| {
        let mut bytes = bytes.clone();
        let at = offset_of!(sys::DoviMetadata, num_ext_blocks);
        bytes[at..at + 4].copy_from_slice(&count.to_ne_bytes());
        level1(&bytes)
    };
    assert_eq!(counted(1), Some(None), "only its first counted");
    assert_eq!(counted(-1), Some(None), "none counted");
    // Blocks past the most an RPU has aren't read, nor any so far apart
    // they're past the most a size can say.
    let mut past = rpu_with_blocks(&[(2, shot)]).0;
    let block = offset + size * sys::MAX_EXT_BLOCKS;
    past.resize(block + size, 0);
    past[block] = 1;
    past[block + 4..block + 6].copy_from_slice(&2081u16.to_ne_bytes());
    let at = offset_of!(sys::DoviMetadata, num_ext_blocks);
    past[at..at + 4].copy_from_slice(&(sys::MAX_EXT_BLOCKS as c_int + 1).to_ne_bytes());
    assert_eq!(level1(&past), Some(None), "past the most");
    let mut apart = bytes.clone();
    let at = offset_of!(sys::DoviMetadata, ext_block_size);
    apart[at..at + 8].copy_from_slice(&usize::MAX.to_ne_bytes());
    let at = offset_of!(sys::DoviMetadata, num_ext_blocks);
    apart[at..at + 4].copy_from_slice(&3i32.to_ne_bytes());
    assert_eq!(level1(&apart), Some(None), "too far apart");
}

/// Codec parameters with `bytes` as their side data of `kind`.
fn parameters(kind: ffi::AVPacketSideDataType, bytes: &[u8]) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: FFmpeg allocates the side data as big as asked, owned by the
    // parameters.
    unsafe {
        let raw = parameters.as_mut_ptr();
        let side = ffi::av_packet_side_data_new(
            &raw mut (*raw).coded_side_data,
            &raw mut (*raw).nb_coded_side_data,
            kind,
            bytes.len(),
            0,
        );
        assert!(!side.is_null());
        ptr::copy_nonoverlapping(bytes.as_ptr(), (*side).data, bytes.len());
    }
    parameters
}

/// A light level's bytes, as FFmpeg keeps them.
fn light_bytes(max_cll: u32, max_fall: u32) -> Vec<u8> {
    [max_cll.to_ne_bytes(), max_fall.to_ne_bytes()].concat()
}

/// A mastering display's bytes, as FFmpeg keeps them: its peak `nits`,
/// and nothing else.
fn display_bytes(nits: i32) -> Vec<u8> {
    // SAFETY: all zeros is a display that says nothing.
    let mut display: sys::MasteringDisplay = unsafe { std::mem::zeroed() };
    display.max_luminance = ffi::AVRational { num: nits, den: 1 };
    display.has_luminance = 1;
    bytes_of(&display).to_vec()
}

#[test]
fn a_streams_side_data_is_read_as_big_as_its_struct() {
    let kind = ffi::AVPacketSideDataType::AV_PKT_DATA_CONTENT_LIGHT_LEVEL;
    let whole = parameters(kind, &light_bytes(1000, 400));
    let light = coded::<sys::ContentLightLevel>(&whole).expect("whole");
    assert_eq!((light.max_cll, light.max_fall), (1000, 400));
    assert!(has_coded::<sys::ContentLightLevel>(&whole));

    let display = parameters(
        ffi::AVPacketSideDataType::AV_PKT_DATA_MASTERING_DISPLAY_METADATA,
        &display_bytes(4000),
    );
    let read = coded::<sys::MasteringDisplay>(&display).expect("a display");
    assert_eq!((read.max_luminance.num, read.has_luminance), (4000, 1));
    assert!(coded::<sys::ContentLightLevel>(&display).is_none());

    let short = parameters(kind, &light_bytes(1000, 400)[..7]);
    assert!(
        coded::<sys::ContentLightLevel>(&short).is_none(),
        "cut short"
    );
    assert!(has_coded::<sys::ContentLightLevel>(&short));

    let other = parameters(
        ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
        &light_bytes(1000, 400),
    );
    assert!(
        coded::<sys::ContentLightLevel>(&other).is_none(),
        "another kind"
    );
    assert!(!has_coded::<sys::ContentLightLevel>(&other));
    let none = codec::Parameters::new();
    assert!(coded::<sys::ContentLightLevel>(&none).is_none());
    assert!(!has_coded::<sys::ContentLightLevel>(&none));
}

/// A frame with `bytes` as its side data of `kind`.
fn with_side_data(frame: &mut frame::Video, kind: ffi::AVFrameSideDataType, bytes: &[u8]) {
    // SAFETY: FFmpeg allocates the side data as big as asked, owned by the
    // frame.
    unsafe {
        let side = ffi::av_frame_new_side_data(frame.as_mut_ptr(), kind, bytes.len());
        assert!(!side.is_null());
        ptr::copy_nonoverlapping(bytes.as_ptr(), (*side).data, bytes.len());
    }
}

#[test]
fn a_frames_side_data_is_read_as_big_as_its_struct() {
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL;
    let mut whole = frame::Video::new(Pixel::YUV420P, 2, 2);
    assert!(frame::<sys::ContentLightLevel>(&whole).is_none());
    with_side_data(&mut whole, kind, &light_bytes(1000, 400));
    let light = frame::<sys::ContentLightLevel>(&whole).expect("whole");
    assert_eq!((light.max_cll, light.max_fall), (1000, 400));
    assert!(
        frame::<sys::MasteringDisplay>(&whole).is_none(),
        "another kind"
    );
    let display_kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA;
    with_side_data(&mut whole, display_kind, &display_bytes(4000));
    let display = frame::<sys::MasteringDisplay>(&whole).expect("a display");
    assert_eq!(
        (display.max_luminance.num, display.has_luminance),
        (4000, 1)
    );
    assert_eq!(
        frame::<sys::ContentLightLevel>(&whole).unwrap().max_cll,
        1000
    );

    let mut short = frame::Video::new(Pixel::YUV420P, 2, 2);
    with_side_data(&mut short, kind, &light_bytes(1000, 400)[..7]);
    assert!(
        frame::<sys::ContentLightLevel>(&short).is_none(),
        "cut short"
    );
}

/// A mastering display of BT.2020's primaries, D65's white, and these
/// peak and black, in nits.
fn mastering_display(peak: i32, black: (i32, i32)) -> sys::MasteringDisplay {
    let r = |num| ffi::AVRational { num, den: 50000 };
    sys::MasteringDisplay {
        display_primaries: [
            [r(35400), r(14600)],
            [r(8500), r(39850)],
            [r(6550), r(2300)],
        ],
        white_point: [r(15635), r(16450)],
        min_luminance: ffi::AVRational {
            num: black.0,
            den: black.1,
        },
        max_luminance: ffi::AVRational { num: peak, den: 1 },
        has_primaries: 1,
        has_luminance: 1,
    }
}

#[test]
fn side_data_put_on_a_frame_is_the_only_of_its_kind() {
    let light = |max_cll, max_fall| sys::ContentLightLevel { max_cll, max_fall };
    let mut video = frame::Video::new(Pixel::YUV420P, 2, 2);
    assert!(put_frame(&mut video, light(1000, 400)));
    assert!(put_frame(&mut video, light(600, 0)));
    assert_eq!(
        frame::<sys::ContentLightLevel>(&video),
        Some(&light(600, 0))
    );
    let display = mastering_display(4000, (50, 10000));
    assert!(put_frame(&mut video, display));
    assert_eq!(frame::<sys::MasteringDisplay>(&video), Some(&display));
    // SAFETY: the frame is valid while borrowed.
    let count = unsafe { (*video.as_ptr()).nb_side_data };
    assert_eq!(count, 2);
}

#[test]
fn side_data_removed_from_a_frame_is_that_of_its_kind_only() {
    let light = sys::ContentLightLevel {
        max_cll: 1000,
        max_fall: 400,
    };
    let display = mastering_display(4000, (50, 10000));
    let mut video = frame::Video::new(Pixel::YUV420P, 2, 2);
    assert!(put_frame(&mut video, light));
    assert!(put_frame(&mut video, display));
    remove_frame::<sys::ContentLightLevel>(&mut video);
    assert_eq!(frame::<sys::ContentLightLevel>(&video), None);
    assert_eq!(frame::<sys::MasteringDisplay>(&video), Some(&display));
    // A kind it doesn't have is no matter.
    remove_frame::<sys::ContentLightLevel>(&mut video);
    assert_eq!(frame::<sys::MasteringDisplay>(&video), Some(&display));
}

#[test]
fn side_data_put_on_an_encoder_is_the_only_of_its_kind() {
    let mut encoder = codec::context::Context::new()
        .encoder()
        .video()
        .expect("a video encoder's context");
    let light = sys::ContentLightLevel {
        max_cll: 600,
        max_fall: 0,
    };
    let display = mastering_display(1000, (1, 10000));
    assert!(put_encoder(
        &mut encoder,
        mastering_display(4000, (50, 10000))
    ));
    assert!(put_encoder(&mut encoder, light));
    assert!(put_encoder(&mut encoder, display));
    // SAFETY: the context and its side data are valid while borrowed, each
    // entry FFmpeg's, as big as its struct.
    let kept: Vec<_> = unsafe {
        let context = encoder.as_ptr();
        let count = usize::try_from((*context).nb_decoded_side_data).unwrap();
        (0..count)
            .map(|index| {
                let side = *(*context).decoded_side_data.add(index);
                ((*side).type_, (*side).size, (*side).data)
            })
            .collect()
    };
    let kinds: Vec<_> = kept.iter().map(|&(kind, size, _)| (kind, size)).collect();
    assert_eq!(
        kinds,
        [
            (
                ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
                size_of::<sys::MasteringDisplay>()
            ),
            (
                ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
                size_of::<sys::ContentLightLevel>()
            ),
        ]
    );
    // SAFETY: as above.
    unsafe {
        assert_eq!(*kept[0].2.cast::<sys::MasteringDisplay>(), display);
        assert_eq!(*kept[1].2.cast::<sys::ContentLightLevel>(), light);
    }
}

#[test]
fn mirrors_ffmpegs_raw_color_params() {
    type Params = ffi::AVRawColorParams;
    type ProRes = ffi::AVProResRawColorParams;
    assert_eq!(size_of::<sys::RawColorParams>(), size_of::<Params>());
    assert_eq!(align_of::<sys::RawColorParams>(), align_of::<Params>());
    assert_eq!(
        offset_of!(sys::RawColorParams, black_level),
        offset_of!(Params, black_level)
    );
    assert_eq!(
        offset_of!(sys::RawColorParams, white_level),
        offset_of!(Params, white_level)
    );
    assert_eq!(
        offset_of!(sys::RawColorParams, wb_cct),
        offset_of!(Params, wb_cct)
    );
    assert_eq!(
        offset_of!(sys::RawColorParams, codec),
        offset_of!(Params, codec)
    );
    // ProRes RAW's is the union's biggest member.
    assert_eq!(
        size_of::<sys::ProResRawColorParams>(),
        size_of::<ffi::AVRawColorParams__bindgen_ty_1>()
    );
    assert_eq!(size_of::<sys::ProResRawColorParams>(), size_of::<ProRes>());
    assert_eq!(
        offset_of!(sys::ProResRawColorParams, wb_blue),
        offset_of!(ProRes, wb_blue)
    );
    assert_eq!(
        offset_of!(sys::ProResRawColorParams, color_matrix),
        offset_of!(ProRes, color_matrix)
    );
    assert_eq!(
        offset_of!(sys::ProResRawColorParams, gain),
        offset_of!(ProRes, gain)
    );
    assert_eq!(
        sys::RAW_COLOR_PARAMS_PRORES_RAW,
        ffi::AVRawColorParamsType::AV_RAW_COLOR_PARAMS_PRORES_RAW as u32
    );
}

#[test]
fn a_frames_raw_color_params_are_read_as_ffmpeg_makes_them() {
    let mut raw = frame::Video::new(Pixel::BAYER_RGGB16LE, 8, 8);
    assert!(frame::<sys::RawColorParams>(&raw).is_none());
    let q = |num, den| ffi::AVRational { num, den };
    // SAFETY: FFmpeg makes the side data as big as its struct, zeroed,
    // owned by the frame; the union is written as ProRes RAW's, as said.
    unsafe {
        let params = ffi::av_raw_color_params_create_side_data(raw.as_mut_ptr());
        assert!(!params.is_null());
        (*params).type_ = ffi::AVRawColorParamsType::AV_RAW_COLOR_PARAMS_PRORES_RAW;
        (*params).black_level = q(256, 65535);
        (*params).white_level = q(61568, 65535);
        (*params).wb_cct = 5600;
        let prores = &mut (*params).codec.prores_raw;
        prores.wb_red = q(182, 100);
        prores.wb_blue = q(208, 100);
        prores.color_matrix[2][1] = q(-34, 100);
        prores.gain = q(1174, 100);
    }
    let params = frame::<sys::RawColorParams>(&raw).expect("ProRes RAW's");
    assert_eq!(params.type_, sys::RAW_COLOR_PARAMS_PRORES_RAW);
    let pair = |rational: ffi::AVRational| (rational.num, rational.den);
    assert_eq!(pair(params.black_level), (256, 65535));
    assert_eq!(pair(params.white_level), (61568, 65535));
    assert_eq!(params.wb_cct, 5600);
    let prores = &params.codec;
    assert_eq!(pair(prores.wb_red), (182, 100));
    assert_eq!(pair(prores.wb_blue), (208, 100));
    assert_eq!(pair(prores.color_matrix[2][1]), (-34, 100));
    assert_eq!(pair(prores.color_matrix[1][2]), (0, 0), "unset");
    assert_eq!(pair(prores.gain), (1174, 100));
}

/// The bytes of `value`, as it is in memory.
fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: a value's own bytes, all of them, while it's borrowed.
    unsafe { std::slice::from_raw_parts(ptr::from_ref(value).cast(), size_of::<T>()) }
}

/// An RPU's side data with its parts at these offsets, its header saying
/// `profile`, and `len` bytes long.
fn rpu_bytes(offsets: [usize; 3], profile: u8, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    let metadata = sys::DoviMetadata {
        header_offset: offsets[0],
        mapping_offset: offsets[1],
        color_offset: offsets[2],
        ext_block_offset: 0,
        ext_block_size: 0,
        num_ext_blocks: 0,
    };
    bytes[..size_of::<sys::DoviMetadata>()].copy_from_slice(bytes_of(&metadata));
    let at = offsets[0].wrapping_add(offset_of!(sys::RpuDataHeader, vdr_rpu_profile));
    if let Some(byte) = bytes.get_mut(at) {
        *byte = profile;
    }
    bytes
}

/// Offsets for an RPU's parts, each at a multiple of 8 after the last, as
/// FFmpeg places them, and how long they come to.
fn placed() -> ([usize; 3], usize) {
    let after = |offset: usize, len: usize| (offset + len).next_multiple_of(8);
    let header = after(0, size_of::<sys::DoviMetadata>());
    let mapping = after(header, size_of::<sys::RpuDataHeader>());
    let color = after(mapping, size_of::<sys::DataMapping>());
    (
        [header, mapping, color],
        color + size_of::<sys::ColorMetadata>(),
    )
}

/// A frame with an RPU of `bytes`.
fn rpu_frame(bytes: &[u8]) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA;
    with_side_data(&mut frame, kind, bytes);
    frame
}

/// Where `frame`'s RPU starts, to say where its parts are read from.
fn rpu_start(frame: &frame::Video) -> usize {
    // SAFETY: the frame is valid while borrowed; its side data is looked
    // up, not read.
    unsafe {
        let side = ffi::av_frame_get_side_data(
            frame.as_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
        );
        (*side).data as usize
    }
}

#[test]
fn an_rpu_is_read_where_its_side_data_says() {
    assert!(rpu(&frame::Video::new(Pixel::YUV420P10LE, 2, 2)).is_none());
    let (offsets, len) = placed();
    let frame = rpu_frame(&rpu_bytes(offsets, 7, len));
    let read = rpu(&frame).expect("an RPU");
    assert_eq!(read.header.vdr_rpu_profile, 7);
    let at = |part: *const u8| part as usize - rpu_start(&frame);
    assert_eq!(at(ptr::from_ref(read.header).cast()), offsets[0]);
    assert_eq!(at(ptr::from_ref(read.mapping).cast()), offsets[1]);
    assert_eq!(at(ptr::from_ref(read.color).cast()), offsets[2]);
}

#[test]
fn an_rpu_with_a_part_beyond_its_side_data_is_none() {
    let (offsets, len) = placed();
    let frame = rpu_frame(&rpu_bytes(offsets, 7, len - 1));
    assert!(rpu(&frame).is_none(), "its colors cut short");
    for part in 0..3 {
        let mut beyond = offsets;
        // Placed as any part may be, so only its size can rule it out.
        beyond[part] = usize::MAX - 7;
        let frame = rpu_frame(&rpu_bytes(beyond, 7, len));
        assert!(rpu(&frame).is_none(), "part {part} beyond it");
    }
    let frame = rpu_frame(&[0; 23]);
    assert!(rpu(&frame).is_none(), "where its parts are, cut short");
}

#[test]
fn an_rpu_with_a_part_out_of_place_is_none() {
    let (offsets, len) = placed();
    for part in 0..3 {
        let mut moved = offsets;
        moved[part] += 1;
        let frame = rpu_frame(&rpu_bytes(moved, 7, len + 8));
        assert!(rpu(&frame).is_none(), "part {part} out of place");
    }
}

/// FFmpeg's own matrices, as its demuxers make them, come back as the
/// turns and mirroring they ask for.
#[test]
fn reads_display_matrices_as_turns_and_mirroring() {
    let read = |rotation: f64, flipped: bool| {
        let mut matrix = [0i32; 9];
        // SAFETY: both write nine i32s.
        unsafe {
            ffi::av_display_rotation_set(matrix.as_mut_ptr(), rotation);
            ffi::av_display_matrix_flip(matrix.as_mut_ptr(), flipped.into(), 0);
        }
        DisplayMatrix(matrix).turns()
    };
    // `av_display_rotation_set` takes degrees clockwise, while
    // `av_display_rotation_get` (and ffprobe) give them counterclockwise:
    // a phone held upright records -90, and players turn it a quarter
    // clockwise.
    assert_eq!(read(0.0, false), Some((0, false)));
    assert_eq!(read(90.0, false), Some((1, false)));
    assert_eq!(read(-90.0, false), Some((3, false)));
    assert_eq!(read(180.0, false), Some((2, false)));
    assert_eq!(read(88.0, false), Some((1, false)));
    let mut phone = [0i32; 9];
    // SAFETY: both take nine i32s.
    let rotation = unsafe {
        ffi::av_display_rotation_set(phone.as_mut_ptr(), 90.0);
        ffi::av_display_rotation_get(phone.as_ptr())
    };
    assert_eq!(rotation.round(), -90.0);
    // The flip comes after the turn: mirrored first, it turns the other
    // way.
    assert_eq!(read(0.0, true), Some((0, true)));
    assert_eq!(read(90.0, true), Some((3, true)));
    assert_eq!(read(180.0, true), Some((2, true)));
    assert_eq!(read(-90.0, true), Some((1, true)));
    assert_eq!(DisplayMatrix([0; 9]).turns(), None);
}

#[test]
fn a_streams_display_matrix_is_read_from_its_side_data() {
    let mut matrix = [0i32; 9];
    // SAFETY: it writes nine i32s.
    unsafe { ffi::av_display_rotation_set(matrix.as_mut_ptr(), 90.0) };
    let bytes: Vec<u8> = matrix.iter().flat_map(|n| n.to_ne_bytes()).collect();
    let kind = ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX;
    assert_eq!(
        coded::<DisplayMatrix>(&parameters(kind, &bytes)),
        Some(DisplayMatrix(matrix))
    );
    assert_eq!(
        coded::<DisplayMatrix>(&parameters(kind, &bytes[..35])),
        None
    );
}

#[test]
fn a_streams_dolby_vision_configuration_says_which_layers_it_has() {
    let kind = ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF;
    // Version 1.0, profile 7, level 6, an RPU or not, then the enhancement
    // layer and the base layer.
    let record = |rpu, el, bl| parameters(kind, &[1, 0, 7, 6, rpu, el, bl, 6, 0]);
    assert_eq!(
        DolbyVision::of(&record(1, 1, 1)),
        Some(DolbyVision {
            profile: 7,
            level: 6,
            compatibility: 6,
            rpu: true,
            enhancement: true,
            base: true,
        })
    );
    let read = |rpu, el, bl| DolbyVision::of(&record(rpu, el, bl)).unwrap();
    assert_eq!(
        (
            read(0, 1, 1).rpu,
            read(1, 0, 1).enhancement,
            read(1, 1, 0).base
        ),
        (false, false, false)
    );
    assert!(!read(1, 1, 1).is_layer_only());
    assert!(read(1, 1, 0).is_layer_only());
    assert!(!read(1, 0, 1).is_layer_only());
    assert!(DolbyVision::is_tagged(&record(1, 1, 1)));

    let short = parameters(kind, &[1, 0, 7, 6, 1, 1, 0, 6]);
    assert_eq!(DolbyVision::of(&short), None, "cut short");
    assert!(DolbyVision::is_tagged(&short));
    let none = codec::Parameters::new();
    assert_eq!(DolbyVision::of(&none), None);
    assert!(!DolbyVision::is_tagged(&none));
}

#[test]
fn a_packets_side_data_is_read_back_as_given_of_any_kind() {
    let mut packet = Packet::copy(b"picture");
    assert_eq!(packet_side_data(&packet).count(), 0);
    let extradata = ffi::AVPacketSideDataType::AV_PKT_DATA_NEW_EXTRADATA as u32;
    let skip = ffi::AVPacketSideDataType::AV_PKT_DATA_SKIP_SAMPLES as u32;
    assert!(add_packet_side_data(
        &mut packet,
        extradata,
        b"new extradata"
    ));
    assert!(add_packet_side_data(
        &mut packet,
        skip,
        &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    ));
    // One the bindings don't name, as a newer FFmpeg's, and none at all.
    assert!(add_packet_side_data(&mut packet, 1000, b"newer"));
    assert!(add_packet_side_data(&mut packet, 1001, b""));
    let read: Vec<(u32, &[u8])> = packet_side_data(&packet).collect();
    assert_eq!(
        read,
        [
            (extradata, &b"new extradata"[..]),
            (skip, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]),
            (1000, &b"newer"[..]),
            (1001, &b""[..]),
        ]
    );
    // Of a kind it has, in its place.
    assert!(add_packet_side_data(&mut packet, extradata, b"newer still"));
    assert_eq!(
        packet_side_data(&packet).next(),
        Some((extradata, &b"newer still"[..]))
    );
    assert_eq!(packet_side_data(&packet).count(), 4);
    assert!(!add_packet_side_data(&mut packet, u32::MAX, b"past an int"));
    assert_eq!(packet_side_data(&packet).count(), 4);
}

/// A mapping's bytes as FFmpeg keeps them: its projection, turned `turned`
/// degrees, its bounds in fractions of the sphere, and its padding.
fn mapping_bytes(projection: c_int, turned: [i32; 3], bounds: [f64; 4], padding: u32) -> Vec<u8> {
    let turned = turned.map(|degrees| (degrees * 65536).to_ne_bytes());
    let bounds = bounds.map(|part| ((part * 2f64.powi(32)) as u32).to_ne_bytes());
    [
        projection.to_ne_bytes().as_slice(),
        turned.as_flattened(),
        bounds.as_flattened(),
        &padding.to_ne_bytes(),
    ]
    .concat()
}

#[test]
fn a_streams_spherical_mapping_is_read() {
    use ffi::AVSphericalProjection as Kind;

    let read = |projection: Kind, turned, bounds, padding| {
        let bytes = mapping_bytes(projection as c_int, turned, bounds, padding);
        let kind = ffi::AVPacketSideDataType::AV_PKT_DATA_SPHERICAL;
        Spherical::of(&parameters(kind, &bytes)).expect("a mapping")
    };
    let whole = read(Kind::AV_SPHERICAL_EQUIRECTANGULAR, [90, -30, 5], [0.; 4], 0);
    let covers = [0., 0., 1., 1.];
    assert_eq!(
        whole.projection,
        SphericalProjection::Equirectangular { covers }
    );
    assert_eq!(whole.turned, [90., -30., 5.]);
    let half = read(Kind::AV_SPHERICAL_HALF_EQUIRECTANGULAR, [0; 3], [0.; 4], 0);
    let covers = [0.25, 0., 0.5, 1.];
    assert_eq!(
        half.projection,
        SphericalProjection::Equirectangular { covers }
    );
    // A tile says how far it is from the left, the top, the right and the
    // bottom.
    let bounds = [0.25, 0.125, 0.5, 0.375];
    let tile = read(Kind::AV_SPHERICAL_EQUIRECTANGULAR_TILE, [0; 3], bounds, 0);
    let covers = [0.25, 0.125, 0.25, 0.5];
    assert_eq!(
        tile.projection,
        SphericalProjection::Equirectangular { covers }
    );
    let cube = read(Kind::AV_SPHERICAL_CUBEMAP, [0; 3], [0.; 4], 8);
    let padding = 8;
    assert_eq!(cube.projection, SphericalProjection::CubeMap { padding });
    let lens = read(Kind::AV_SPHERICAL_FISHEYE, [0; 3], [0.; 4], 0);
    assert_eq!(lens.projection, SphericalProjection::Fisheye);
}

#[test]
fn a_mapping_that_covers_no_sphere_is_none() {
    use ffi::AVSphericalProjection as Kind;

    let kind = ffi::AVPacketSideDataType::AV_PKT_DATA_SPHERICAL;
    let read = |projection: c_int, bounds| {
        let bytes = mapping_bytes(projection, [0; 3], bounds, 0);
        Spherical::of(&parameters(kind, &bytes))
    };
    assert_eq!(read(Kind::AV_SPHERICAL_RECTILINEAR as c_int, [0.; 4]), None);
    assert_eq!(read(1000, [0.; 4]), None, "one FFmpeg adds later");
    assert_eq!(read(-1, [0.; 4]), None);
    // A tile that covers nothing across, then nothing down.
    let tile = Kind::AV_SPHERICAL_EQUIRECTANGULAR_TILE as c_int;
    assert_eq!(read(tile, [0.75, 0., 0.5, 0.]), None);
    assert_eq!(read(tile, [0., 0.5, 0., 0.5]), None);
    let whole = mapping_bytes(0, [0; 3], [0.; 4], 0);
    let short = parameters(kind, &whole[..whole.len() - 1]);
    assert_eq!(Spherical::of(&short), None, "cut short");
    assert_eq!(Spherical::of(&codec::Parameters::new()), None);
}

#[test]
fn a_streams_packing_of_two_eyes_is_read() {
    use ffi::AVStereo3DType as Kind;

    let side_data = ffi::AVPacketSideDataType::AV_PKT_DATA_STEREO3D;
    let read = |packing: Kind, flags: c_int| {
        let mut bytes = [(packing as c_int).to_ne_bytes(), flags.to_ne_bytes()].concat();
        // Later fields that say nothing.
        bytes.resize(64, 0);
        Stereo::of(&parameters(side_data, &bytes))
    };
    for swapped in [false, true] {
        let flags = c_int::from(swapped);
        assert_eq!(
            read(Kind::AV_STEREO3D_SIDEBYSIDE, flags),
            Some(Stereo::SideBySide { swapped })
        );
        assert_eq!(
            read(Kind::AV_STEREO3D_TOPBOTTOM, flags),
            Some(Stereo::TopBottom { swapped })
        );
    }
    assert_eq!(read(Kind::AV_STEREO3D_2D, 0), Some(Stereo::Mono));
    // Another way counts as one picture.
    let frames = read(Kind::AV_STEREO3D_FRAMESEQUENCE, 0);
    assert_eq!(frames, Some(Stereo::Mono));
    assert_eq!(Stereo::of(&parameters(side_data, &[1, 0, 0])), None);
    assert_eq!(Stereo::of(&codec::Parameters::new()), None);
}
