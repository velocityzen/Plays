use ffmpeg_next::util::format::Pixel;

use super::*;
use crate::REFERENCE_WHITE_NITS;
use crate::testing::{Block, NEUTRAL, attach_rpu, attach_rpu_blocks, profile5, reshaping};

/// A frame with `profile5`'s RPU, mastered on a display whose peak is
/// `source_max_pq`.
fn rpu_frame(source_max_pq: u16) -> frame::Video {
    let (header, mapping, mut color) = profile5();
    color.source_max_pq = source_max_pq;
    let mut frame = frame::Video::new(Pixel::P010LE, 4, 2);
    attach_rpu(&mut frame, &header, &mapping, &color, None);
    frame
}

#[test]
fn reads_no_rpu_past_the_end_of_its_side_data() {
    let (header, mapping, color) = profile5();
    // The mapping last, where no part after it vouches for its end.
    let after = |offset: usize, len: usize| (offset + len).next_multiple_of(8);
    let header_offset = after(0, size_of::<sys::DoviMetadata>());
    let color_offset = after(header_offset, size_of::<sys::RpuDataHeader>());
    let mapping_offset = after(color_offset, size_of::<sys::ColorMetadata>());
    let whole = mapping_offset + size_of::<sys::DataMapping>();
    for len in [whole, whole - 1, mapping_offset + 8] {
        let mut frame = frame::Video::new(Pixel::P010LE, 2, 2);
        // SAFETY: FFmpeg makes side data `len` bytes long, aligned for any
        // struct; each part goes within it at a multiple of 8, the mapping
        // only as much of it as fits.
        unsafe {
            let side = ffi::av_frame_new_side_data(
                frame.as_mut_ptr(),
                ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
                len,
            );
            assert!(!side.is_null());
            let data = (*side).data;
            data.cast::<sys::DoviMetadata>().write(sys::DoviMetadata {
                header_offset,
                mapping_offset,
                color_offset,
                ext_block_offset: 0,
                ext_block_size: 0,
                num_ext_blocks: 0,
            });
            std::ptr::copy_nonoverlapping(&header, data.add(header_offset).cast(), 1);
            std::ptr::copy_nonoverlapping(&color, data.add(color_offset).cast(), 1);
            std::ptr::copy_nonoverlapping(
                (&raw const *mapping).cast::<u8>(),
                data.add(mapping_offset),
                len - mapping_offset,
            );
        }
        assert_eq!(
            Reshaping::of(&frame).is_some(),
            len == whole,
            "{len} of {whole} bytes"
        );
    }
    assert!(Reshaping::of(&frame::Video::new(Pixel::P010LE, 2, 2)).is_none());
}

#[test]
fn reshapes_only_what_it_can_read() {
    let (mut header, mapping, color) = profile5();
    for depth in [7, 17] {
        header.bl_bit_depth = depth;
        assert!(
            Reshaping::new(&header, &mapping, &color).is_none(),
            "{depth}-bit"
        );
    }
    for depth in [8, 16] {
        header.bl_bit_depth = depth;
        assert!(
            Reshaping::new(&header, &mapping, &color).is_some(),
            "{depth}-bit"
        );
    }
    let (mut header, mut mapping, color) = profile5();
    header.coef_log2_denom = 33;
    assert!(Reshaping::new(&header, &mapping, &color).is_none());
    header.coef_log2_denom = 32;
    assert!(Reshaping::new(&header, &mapping, &color).is_some());
    for pivots in [1, MAX_PIECES as u8 + 2] {
        mapping.curves[2].num_pivots = pivots;
        assert!(
            Reshaping::new(&header, &mapping, &color).is_none(),
            "{pivots} pivots"
        );
    }
    mapping.curves[2].num_pivots = MAX_PIECES as u8 + 1;
    assert!(Reshaping::new(&header, &mapping, &color).is_some());
}

#[test]
fn the_mastering_displays_peak_is_the_videos() {
    let peak = reshaping().peak_nits().unwrap();
    assert!((peak - 1000.6).abs() < 0.1, "{peak}");
    let (_, _, mut color) = profile5();
    color.source_max_pq = 0;
    assert_eq!(mastered_peak(&color), None);
    // About 80 nits, under reference white.
    color.source_max_pq = 2000;
    assert_eq!(mastered_peak(&color), None);
    // As a frame's RPU says.
    let peak = Reshaping::of(&rpu_frame(3696))
        .unwrap()
        .peak_nits()
        .unwrap();
    assert!((peak - 4000.0).abs() < 5.0, "{peak}");
    assert_eq!(Reshaping::of(&rpu_frame(0)).unwrap().peak_nits(), None);
}

#[test]
fn a_shots_level_1_lowers_the_peak_to_its_own() {
    // The peak of a frame mastered at `source_max_pq` in a shot whose
    // brightest is `max_pq`.
    let peak = |source_max_pq: u16, max_pq: u16| {
        let (header, mapping, mut color) = profile5();
        color.source_max_pq = source_max_pq;
        let mut frame = frame::Video::new(Pixel::P010LE, 4, 2);
        let level1 = sys::DmLevel1 {
            min_pq: 0,
            max_pq,
            avg_pq: max_pq / 2,
        };
        attach_rpu(&mut frame, &header, &mapping, &color, Some(level1));
        Reshaping::of(&frame).unwrap().peak_nits()
    };
    // As a master of the shot's brightest would be.
    let mastered = |source_max_pq: u16| {
        let (_, _, mut color) = profile5();
        color.source_max_pq = source_max_pq;
        mastered_peak(&color)
    };
    // About 1,000 nits in a video mastered at 4,000, or the other way.
    assert_eq!(peak(3696, 3079), mastered(3079));
    assert_eq!(peak(3079, 3696), mastered(3079));
    // A dark shot's is SDR white's.
    assert_eq!(peak(3696, 1000), Some(REFERENCE_WHITE_NITS));
    // A shot of no light says nothing, nor its master unsaid.
    assert_eq!(peak(3696, 0), mastered(3696));
    assert_eq!(peak(0, 3079), mastered(3079));
}

/// A frame with `profile5`'s RPU, of these extension blocks.
fn blocks_frame(blocks: &[Block]) -> frame::Video {
    let (header, mapping, color) = profile5();
    let mut frame = frame::Video::new(Pixel::P010LE, 4, 2);
    attach_rpu_blocks(&mut frame, &header, &mapping, &color, blocks);
    frame
}

/// Level 6's HDR10 values: the mastering display's peak in nits and black
/// in 0.0001 nits, MaxCLL and MaxFALL.
fn level6(max_luminance: u16, min_luminance: u16, max_cll: u16, max_fall: u16) -> Block {
    Block::L6(sys::DmLevel6 {
        max_luminance,
        min_luminance,
        max_cll,
        max_fall,
    })
}

/// Level 9's primaries numbered `index`.
fn level9(index: u8) -> Block {
    Block::L9(sys::DmLevel9 {
        source_primary_index: index,
        source_display_primaries: [[0; 2]; 8],
    })
}

#[test]
fn without_a_level_1_level_6s_maxcll_lowers_the_peak() {
    let peak = |blocks: &[Block]| Reshaping::of(&blocks_frame(blocks)).unwrap().peak_nits();
    // Mastered at about 1,000 nits.
    let (_, _, color) = profile5();
    let mastered = mastered_peak(&color);
    assert_eq!(peak(&[level6(1000, 50, 600, 200)]), Some(600.0));
    assert_eq!(peak(&[level6(1000, 50, 4000, 400)]), mastered);
    // Unknown, or under SDR white.
    assert_eq!(peak(&[level6(1000, 50, 0, 0)]), mastered);
    assert_eq!(peak(&[level6(1000, 50, 50, 0)]), mastered);
    assert_eq!(peak(&[]), mastered);
    // A shot's level 1 says its own.
    let shot = Block::L1(sys::DmLevel1 {
        min_pq: 0,
        max_pq: 2800,
        avg_pq: 1400,
    });
    assert_eq!(peak(&[shot, level6(1000, 50, 300, 0)]), peak(&[shot]));
    assert!(peak(&[shot]).unwrap() > 300.0);
}

/// HDR10's chromaticity of `value`, in 50000ths.
fn chromaticity(value: i32) -> ffi::AVRational {
    ffi::AVRational {
        num: value,
        den: 50000,
    }
}

#[test]
fn sent_as_hdr10_a_frame_has_level_6s_values_and_level_9s_primaries() {
    let frame = blocks_frame(&[level6(4000, 50, 1500, 400), level9(2)]);
    let (display, light) = hdr10_values(&ffmpeg_safe::rpu(&frame).unwrap());
    let bt2020 = [[35400, 14600], [8500, 39850], [6550, 2300]];
    assert_eq!(
        display.display_primaries,
        bt2020.map(|xy| xy.map(chromaticity))
    );
    assert_eq!(display.white_point, [15635, 16450].map(chromaticity));
    assert_eq!(
        [display.max_luminance, display.min_luminance],
        [
            ffi::AVRational { num: 4000, den: 1 },
            ffi::AVRational {
                num: 50,
                den: 10000
            }
        ]
    );
    assert_eq!((display.has_primaries, display.has_luminance), (1, 1));
    let light = light.expect("level 6's");
    assert_eq!((light.max_cll, light.max_fall), (1500, 400));
    // DCI-P3's white is DCI's.
    let frame = blocks_frame(&[level9(5)]);
    let (display, _) = hdr10_values(&ffmpeg_safe::rpu(&frame).unwrap());
    assert_eq!(display.white_point, [15700, 17550].map(chromaticity));
}

#[test]
fn without_levels_6_and_9_hdr10s_values_are_p3s_and_the_rpus_own() {
    let p3 = [[34000, 16000], [13250, 34500], [7500, 3000]].map(|xy| xy.map(chromaticity));
    // The RPU's mastering display: 0.005 and about 1,000 nits.
    let (_, _, color) = profile5();
    let nits = |pq: u16| ffi::AVRational {
        num: (crate::pq_to_nits(f32::from(pq) / 4095.0) * 10000.0).round() as i32,
        den: 10000,
    };
    let own = [nits(color.source_max_pq), nits(color.source_min_pq)];
    // None, level 9 of no number Dolby's tools give, and level 6 of
    // unknown luminance, whose MaxCLL and MaxFALL are unknown as it says.
    for (block, said) in [
        (None, None),
        (Some(level9(9)), None),
        (Some(level6(0, 0, 0, 0)), Some((0, 0))),
    ] {
        let frame = blocks_frame(block.as_slice());
        let (display, light) = hdr10_values(&ffmpeg_safe::rpu(&frame).unwrap());
        assert_eq!(display.display_primaries, p3, "{block:?}");
        assert_eq!(display.white_point, [15635, 16450].map(chromaticity));
        assert_eq!([display.max_luminance, display.min_luminance], own);
        let light = light.map(|light| (light.max_cll, light.max_fall));
        assert_eq!(light, said, "{block:?}");
    }
}

#[test]
fn picks_pieces_between_pivots() {
    let luma = &reshaping().curves[0];
    let at = |code: f32| luma.apply(code / 1024.0, [code / 1024.0; 3]);
    // The straight first piece, then x² / 2 + 1/4 from code 512 on.
    assert!((at(256.0) - 0.25).abs() < 1e-6);
    assert!((at(511.0) - 511.0 / 1024.0).abs() < 1e-6);
    assert!((at(512.0) - (0.5f32 * 0.5 / 2.0 + 0.25)).abs() < 1e-6);
    assert!((at(768.0) - (0.75f32 * 0.75 / 2.0 + 0.25)).abs() < 1e-6);
}

#[test]
fn evaluates_mmr() {
    let curve = Curve::new(
        &[0.0, 1.0],
        &[Piece::Mmr {
            order: 2,
            constant: 0.1,
            coefficients: [
                [0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0],
                [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0],
                [9.0; 7],
            ],
        }],
    );
    let [a, b, c] = [0.5f32, 0.4, 0.2];
    // 0.1 + 0.5·b + a·b·c + 2·(a·b)²; the third power is beyond the order.
    let expected = 0.1 + 0.5 * b + a * b * c + 2.0 * (a * b).powi(2);
    assert!((curve.apply(b, [a, b, c]) - expected).abs() < 1e-6);
}

#[test]
fn neutral_ipt_is_grey() {
    let reshaping = reshaping();
    let lms = reshaping.lms_signal([0.4, NEUTRAL, NEUTRAL]);
    assert!(lms.iter().all(|&s| (s - 0.4).abs() < 1e-5), "{lms:?}");
    let rgb = reshaping.lms_to_rgb(lms.map(pq_to_nits));
    let nits = pq_to_nits(0.4);
    assert!(
        rgb.iter().all(|&c| (c / nits - 1.0).abs() < 1e-3),
        "{rgb:?}"
    );
}

#[test]
fn shader_params_compute_the_same_light() {
    let reshaping = reshaping();
    let params = reshaping.shader_params();
    for samples in [
        [0.1, 0.45, 0.47],
        [0.6, 0.3, 0.7],
        [0.95, 0.5, 0.2],
        [0.0, 1.0, 0.0],
    ] {
        let cpu = reshaping.lms_to_rgb(reshaping.lms_signal(samples).map(pq_to_nits));
        let gpu = params.light(samples);
        for (a, b) in cpu.iter().zip(gpu) {
            assert!(
                (a - b).abs() <= 1e-3 * a.max(1.0),
                "{samples:?}: {cpu:?} {gpu:?}"
            );
        }
    }
    let bytes = params.as_bytes();
    let back = ShaderParams::from_bytes(bytes).unwrap();
    assert_eq!(back.as_bytes(), bytes);
    assert!(ShaderParams::from_bytes(&bytes[1..]).is_none());
}

/// Luma reshaped by as many pieces as an RPU has, ending well under the
/// top, and chroma by MMR, as most profile 5 streams' is, of the third
/// order: each pivot and each power's weights where the shader reads them,
/// and samples past the ends clamped as the CPU clamps them.
#[test]
fn shader_params_compute_the_same_light_by_every_piece_and_mmr() {
    let (header, mut mapping, color) = profile5();
    let one = 1i64 << header.coef_log2_denom;
    let fixed = |value: f64| (value * one as f64) as i64;
    let luma = &mut mapping.curves[0];
    luma.num_pivots = MAX_PIECES as u8 + 1;
    for (i, pivot) in luma.pivots.iter_mut().enumerate() {
        *pivot = 64 + 96 * i as u16;
    }
    // Each piece its own: a step up, and bending either way.
    for i in 0..MAX_PIECES {
        luma.mapping_idc[i] = 0;
        luma.poly_order[i] = 2;
        let bend = if i % 2 == 0 { 0.1 } else { -0.1 };
        luma.poly_coef[i] = [fixed(0.02 * i as f64), fixed(0.8), fixed(bend)];
    }
    for (c, chroma) in mapping.curves[1..].iter_mut().enumerate() {
        chroma.mapping_idc[0] = sys::MAPPING_MMR;
        chroma.mmr_order[0] = 3;
        chroma.mmr_constant[0] = one / 2;
        // Every weight its own, either way.
        for (k, power) in chroma.mmr_coef[0].iter_mut().enumerate() {
            for (i, weight) in power.iter_mut().enumerate() {
                let at = (c * 21 + k * 7 + i) as i64;
                *weight = if at % 2 == 0 { 1 } else { -1 } * one / (8 + at);
            }
        }
    }
    let reshaping = Reshaping::new(&header, &mapping, &color).unwrap();
    let params = reshaping.shader_params();
    let lumas = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.75, 0.95];
    for (at, luma) in lumas.into_iter().enumerate() {
        let samples = [luma, 0.3 + 0.04 * at as f32, 0.7 - 0.05 * at as f32];
        let cpu = reshaping.lms_to_rgb(reshaping.lms_signal(samples).map(pq_to_nits));
        let gpu = params.light(samples);
        for (a, b) in cpu.iter().zip(gpu) {
            assert!(
                (a - b).abs() <= 1e-3 * a.max(1.0),
                "{samples:?}: {cpu:?} {gpu:?}"
            );
        }
    }
    // An order said as none is the first.
    mapping.curves[1].mmr_order[0] = 0;
    let first = Reshaping::new(&header, &mapping, &color).unwrap();
    let Piece::Mmr { order, .. } = first.curves[1].pieces[0] else {
        panic!("MMR");
    };
    assert_eq!(order, 1);
}

/// `DoviParams` in the shaders' Metal prelude takes the params as they're
/// packed: as many `float4`s, in the same order.
#[test]
fn shader_params_are_laid_out_as_the_shader_reads_them() {
    let metal = crate::shaders::METAL;
    let declared = |name: &str| {
        let start = metal
            .find(&format!("struct {name} {{"))
            .unwrap_or_else(|| panic!("no {name}"));
        let body = &metal[start..];
        let fields: Vec<String> = body[body.find('{').unwrap() + 1..body.find("};").unwrap()]
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .map(str::to_owned)
            .collect();
        fields
    };
    assert_eq!(declared("DoviPiece"), ["float4 poly;", "float4 mmr[6];"]);
    assert_eq!(
        declared("DoviCurve"),
        [
            "float4 bounds;".to_owned(),
            "float4 pivots[2];".to_owned(),
            format!("DoviPiece pieces[{MAX_PIECES}];"),
        ]
    );
    assert_eq!(
        declared("DoviParams"),
        [
            "float4 ipt_to_lms[3];",
            "float4 lms_to_rgb[3];",
            "DoviCurve curves[3];"
        ]
    );
    let float4 = size_of::<[f32; 4]>();
    assert_eq!(size_of::<ShaderPiece>(), 7 * float4);
    assert_eq!(size_of::<ShaderCurve>(), (3 + MAX_PIECES * 7) * float4);
    assert_eq!(
        size_of::<ShaderParams>(),
        6 * float4 + 3 * size_of::<ShaderCurve>()
    );
}
