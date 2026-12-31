use ffmpeg_next::util::color::TransferCharacteristic;
use ffmpeg_next::util::format::Pixel;
use ffmpeg_next::{ffi, frame};

use super::*;
use crate::testing::{Block, attach_rpu_blocks, level2, profile5, side_data_size};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

fn frame_of(transfer: TransferCharacteristic) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(transfer);
    frame
}

/// A frame with an RPU of profile 5's parts and these blocks.
fn rpu_frame(transfer: TransferCharacteristic, blocks: &[Block]) -> frame::Video {
    let mut frame = frame_of(transfer);
    let (header, mapping, color) = profile5();
    attach_rpu_blocks(&mut frame, &header, &mapping, &color, blocks);
    frame
}

pub(super) fn trim(target: u16, codes: [u16; 5]) -> Trim {
    Trim::new(target, codes)
}

/// Trims of these codes and this mid-contrast.
pub(super) fn contrasted(target: u16, codes: [u16; 5], mid_contrast: u16) -> Trim {
    Trim {
        mid_contrast,
        ..trim(target, codes)
    }
}

/// The mid-contrast of `level8`'s trims, `ignore/DVprofile10.mkv`'s.
const MID_CONTRAST: u16 = 2664;

/// The tone detail of `level8`'s trims, `ignore/DVprofile10.mkv`'s.
const TONE_DETAIL: u16 = 2048;

/// Trims of these codes as `level8` gives them.
fn of_level8(target: u16, codes: [u16; 5]) -> Trim {
    Trim {
        tone_detail: TONE_DETAIL,
        ..contrasted(target, codes, MID_CONTRAST)
    }
}

/// Level 8's trims for the display numbered `index`, its mid-contrast
/// `MID_CONTRAST` and tone detail `TONE_DETAIL`.
fn level8(index: u8, [slope, offset, power, chroma, saturation]: [u16; 5]) -> Block {
    Block::L8(sys::DmLevel8 {
        target_display_index: index,
        trim_slope: slope,
        trim_offset: offset,
        trim_power: power,
        trim_chroma_weight: chroma,
        trim_saturation_gain: saturation,
        ms_weight: TONE_DETAIL,
        target_mid_contrast: MID_CONTRAST,
        clip_trim: 0,
        saturation_vector_field: [0; 6],
        hue_vector_field: [0; 6],
    })
}

/// The level 254 of CM v4.0's metadata.
const CM_V4: Block = Block::L254(sys::DmLevel254 {
    dm_mode: 0,
    dm_version_index: 2,
});

/// A curve of the first frame of `ignore/DVprofile10.mkv`'s levels, read
/// as CM v2.9's: its levels 2 for 100, 600 and 1,000 nits, then its level
/// 8 for 100 nits again.
pub(super) fn sample() -> ShotCurve {
    ShotCurve::new(
        [0, 1229, 2774],
        [2048, 1434, 2048],
        3079,
        &[
            trim(2081, [2602, 2079, 2580, 2048, 2048]),
            trim(2851, [2256, 2048, 2256, 2048, 2048]),
            trim(3079, [2049, 2048, 2046, 2048, 2048]),
            trim(2081, [2216, 2048, 2828, 2048, 2048]),
        ],
    )
}

pub(super) const NONE: [u16; 5] = [2048; 5];

#[test]
fn a_frames_rpu_gives_its_shot_its_offsets_and_its_trims_level_2s_first() {
    let shot = sys::DmLevel1 {
        min_pq: 12,
        max_pq: 3026,
        avg_pq: 1716,
    };
    let frame = rpu_frame(
        TransferCharacteristic::SMPTE2084,
        &[
            Block::L1(shot),
            level8(1, [2216, 2048, 2828, 2048, 2048]),
            level2(2851, [2256, 2048, 2256, 2048, 2048]),
            Block::L3(sys::DmLevel3 {
                min_pq_offset: 2000,
                max_pq_offset: 2100,
                avg_pq_offset: 1434,
            }),
            level2(2081, [2602, 2079, 2580, 993, 2089]),
            // Its display's peak, black and primaries a level 10 of its
            // number gives.
            level8(255, [2100, 2048, 2048, 2048, 2048]),
            Block::L10(sys::DmLevel10 {
                target_display_index: 255,
                target_max_pq: 2547,
                target_min_pq: 20,
                target_primary_index: 1,
                target_display_primaries: [[0; 2]; 8],
            }),
            // A display none says the peak of.
            level8(200, [3000, 2048, 2048, 2048, 2048]),
            // A display level 2 has trims for, though its primaries are
            // known.
            level8(254, [3000, 2048, 2048, 2048, 2048]),
            Block::L10(sys::DmLevel10 {
                target_display_index: 254,
                target_max_pq: 2851,
                target_min_pq: 0,
                target_primary_index: 0,
                target_display_primaries: [[0; 2]; 8],
            }),
            // A preset's: 1,000 nits, its black and primaries unsaid, a
            // level 10 of its number though there is one.
            level8(48, [2300, 2048, 2048, 2048, 2048]),
            Block::L10(sys::DmLevel10 {
                target_display_index: 48,
                target_max_pq: 2000,
                target_min_pq: 40,
                target_primary_index: 2,
                target_display_primaries: [[0; 2]; 8],
            }),
        ],
    );
    let curve = ShotCurve::of(&frame).expect("a shot's curve");
    assert_eq!(curve.level1, [12, 1716, 3026]);
    assert_eq!(curve.level3, [2000, 1434, 2100]);
    assert_eq!(curve.mastered, 3079, "profile 5's 1,000 nits");
    assert_eq!(
        curve.trims(),
        [
            trim(2081, [2602, 2079, 2580, 993, 2089]),
            Trim {
                black: 20,
                primaries: Some(Primaries::Bt709),
                ..of_level8(2547, [2100, 2048, 2048, 2048, 2048])
            },
            trim(2851, [2256, 2048, 2256, 2048, 2048]),
            of_level8(3079, [2300, 2048, 2048, 2048, 2048]),
        ]
    );
    assert_eq!(curve.version, CmVersion::V2_9);
}

#[test]
fn a_frame_whose_rpu_has_a_level_254_gives_cm_v4s_curve_and_only_level_8s_trims() {
    let frame = rpu_frame(
        TransferCharacteristic::SMPTE2084,
        &[
            CM_V4,
            Block::L1(sys::DmLevel1 {
                min_pq: 0,
                max_pq: 2774,
                avg_pq: 1229,
            }),
            level2(2081, [2602, 2079, 2580, 2048, 2048]),
            level2(2851, [2256, 2048, 2256, 2048, 2048]),
            level8(1, [2216, 2048, 2828, 2048, 2048]),
            level8(48, [2300, 2048, 2048, 2048, 2048]),
        ],
    );
    let curve = ShotCurve::of(&frame).expect("a shot's curve");
    assert_eq!(curve.version, CmVersion::V4_0);
    assert_eq!(
        curve.trims(),
        [
            of_level8(2081, [2216, 2048, 2828, 2048, 2048]),
            of_level8(3079, [2300, 2048, 2048, 2048, 2048]),
        ]
    );
}

#[test]
fn cm_v4s_rpu_without_level_8_gives_level_2s_trims() {
    let frame = rpu_frame(
        TransferCharacteristic::SMPTE2084,
        &[
            CM_V4,
            Block::L1(sys::DmLevel1 {
                min_pq: 0,
                max_pq: 2774,
                avg_pq: 1229,
            }),
            level2(2081, [2602, 2079, 2580, 2048, 2048]),
        ],
    );
    let curve = ShotCurve::of(&frame).expect("a shot's curve");
    assert_eq!(curve.version, CmVersion::V4_0);
    assert_eq!(curve.trims(), [trim(2081, [2602, 2079, 2580, 2048, 2048])]);
}

/// FFmpeg leaves the fields a level 8 too short to have them at 0: a
/// mid-contrast of 0 with nothing after it is none, as CM v4.0's samples
/// have it; one with a clip trim after it is the least.
#[test]
fn a_level_8s_six_vector_trims_are_read_and_a_block_too_short_for_them_has_none() {
    let vectored = |saturations: [u8; 6], hues: [u8; 6]| {
        let frame = rpu_frame(
            TransferCharacteristic::SMPTE2084,
            &[
                CM_V4,
                Block::L1(sys::DmLevel1 {
                    min_pq: 0,
                    max_pq: 2774,
                    avg_pq: 1229,
                }),
                Block::L8(sys::DmLevel8 {
                    target_display_index: 1,
                    trim_slope: 2048,
                    trim_offset: 2048,
                    trim_power: 2048,
                    trim_chroma_weight: 2048,
                    trim_saturation_gain: 2048,
                    ms_weight: 2048,
                    target_mid_contrast: 2048,
                    clip_trim: 2048,
                    saturation_vector_field: saturations,
                    hue_vector_field: hues,
                }),
            ],
        );
        ShotCurve::of(&frame).expect("a shot's curve").trims()[0].vectors
    };
    let saturations = [140, 128, 90, 128, 128, 200];
    let hues = [128, 100, 128, 128, 170, 128];
    assert_eq!(vectored(saturations, hues), [saturations, hues]);
    // A 19-byte block has the saturations, not the hues.
    assert_eq!(vectored(saturations, [0; 6]), [saturations, [128; 6]]);
    assert_eq!(vectored([0; 6], [0; 6]), [[128; 6]; 2]);
    // One 0 among them is the least.
    assert_eq!(vectored([0, 128, 128, 128, 128, 128], [0; 6])[0][0], 0);
}

#[test]
fn a_level_8_too_short_for_a_mid_contrast_has_none() {
    let short = |mid: u16, clip: u16| {
        let frame = rpu_frame(
            TransferCharacteristic::SMPTE2084,
            &[
                CM_V4,
                Block::L1(sys::DmLevel1 {
                    min_pq: 0,
                    max_pq: 2774,
                    avg_pq: 1229,
                }),
                Block::L8(sys::DmLevel8 {
                    target_display_index: 1,
                    trim_slope: 2048,
                    trim_offset: 2048,
                    trim_power: 2048,
                    trim_chroma_weight: 2048,
                    trim_saturation_gain: 2048,
                    ms_weight: 0,
                    target_mid_contrast: mid,
                    clip_trim: clip,
                    saturation_vector_field: [0; 6],
                    hue_vector_field: [0; 6],
                }),
            ],
        );
        ShotCurve::of(&frame).expect("a shot's curve").trims()[0].mid_contrast
    };
    assert_eq!(short(0, 0), 2048);
    assert_eq!(short(0, 2048), 0);
    assert_eq!(short(MID_CONTRAST, 0), MID_CONTRAST);
}

#[test]
fn a_frame_without_a_shots_level_1_or_in_hlg_gives_none() {
    assert_eq!(
        ShotCurve::of(&frame_of(TransferCharacteristic::SMPTE2084)),
        None
    );
    let trims = [level2(2081, [2602, 2079, 2580, 2048, 2048])];
    assert_eq!(
        ShotCurve::of(&rpu_frame(TransferCharacteristic::SMPTE2084, &trims)),
        None
    );
    let shot = [Block::L1(sys::DmLevel1 {
        min_pq: 0,
        max_pq: 2774,
        avg_pq: 1229,
    })];
    assert!(ShotCurve::of(&rpu_frame(TransferCharacteristic::Unspecified, &shot)).is_some());
    assert_eq!(
        ShotCurve::of(&rpu_frame(TransferCharacteristic::ARIB_STD_B67, &shot)),
        None
    );
}

/// A frame with an RPU of profile 5's parts and a shot's darkest, average
/// and brightest as these 12-bit codes.
fn shot_frame([min_pq, avg_pq, max_pq]: [u16; 3]) -> frame::Video {
    let shot = Block::L1(sys::DmLevel1 {
        min_pq,
        max_pq,
        avg_pq,
    });
    rpu_frame(TransferCharacteristic::SMPTE2084, &[shot])
}

/// A shot's level 1 in order whose brightest is 100 nits or more gives its
/// curve: those of the profile 7 sample's later shots whose darkest is
/// above 12 or whose average is far down among them, which dovi_tool would
/// clamp.
#[test]
fn a_shots_level_1_in_order_bright_enough_gives_its_curve() {
    for level1 in [
        [0, 1229, 2774],
        [0, 0, 2081],
        [2081, 2081, 2081],
        [0, 4095, 4095],
        [2, 5, 2709],
        [52, 1802, 2867],
        [69, 1580, 2965],
    ] {
        let curve = ShotCurve::of(&shot_frame(level1));
        assert_eq!(curve.map(|c| c.level1), Some(level1), "{level1:?}");
    }
}

/// A shot's level 1 out of order, or whose brightest is under the 100 nits
/// Dolby Vision's tools give it at least, gives no curve, so the frame is
/// fitted as one without: the credits on black of a profile 7 sample,
/// which it says are no brighter than 0.008 nits, among them.
#[test]
fn a_shots_level_1_out_of_order_or_too_dim_gives_no_curve() {
    for level1 in [
        [0, 1229, 2080],
        [0, 2775, 2774],
        [1230, 1229, 2774],
        [0, 0, 0],
        [0, 29, 70],
    ] {
        assert_eq!(ShotCurve::of(&shot_frame(level1)), None, "{level1:?}");
    }
}

#[test]
fn a_curve_put_on_a_frame_is_as_big_as_ffmpegs_rpu() {
    let mut frame = frame_of(TransferCharacteristic::SMPTE2084);
    assert!(sample().attach(&mut frame));
    let mut made = frame_of(TransferCharacteristic::SMPTE2084);
    assert!(ffmpeg_safe::add_dovi_metadata(&mut made).is_some());
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA;
    assert_eq!(side_data_size(&frame, kind), side_data_size(&made, kind));
}

#[test]
fn a_frame_gives_back_the_curve_put_on_it() {
    let contrasted = ShotCurve::new(
        [0, 1229, 2774],
        [2048, 1434, 2048],
        3079,
        &[
            Trim {
                vectors: [[0, 1, 128, 200, 255, 128], [128, 128, 60, 128, 128, 7]],
                tone_detail: 512,
                black: 0,
                primaries: Some(Primaries::DisplayP3),
                ..contrasted(2081, [2216, 2048, 2828, 2048, 2048], MID_CONTRAST)
            },
            // Another for a display of that peak, of other primaries.
            Trim {
                black: 4095,
                primaries: Some(Primaries::Bt709),
                ..trim(2081, NONE)
            },
            contrasted(2851, NONE, 0),
        ],
    );
    let p3 = Gamut::of_level9(0, [[0; 2]; 3]);
    // P3's own primaries, as codes.
    let own = Gamut::of_level9(255, [[22282, 10485], [8683, 22609], [4915, 1966]]);
    assert!(own.is_some());
    for curve in [
        sample(),
        sample().for_version(CmVersion::V4_0),
        contrasted.for_version(CmVersion::V4_0).mastered_in(p3),
        sample().for_version(CmVersion::V4_0).mastered_in(own),
    ] {
        let mut frame = frame_of(TransferCharacteristic::SMPTE2084);
        assert!(curve.attach(&mut frame));
        assert_eq!(ShotCurve::of(&frame), Some(curve));
    }
}

#[test]
fn a_curve_keeps_the_first_trims_for_each_display_the_dimmest_first_as_many_as_it_can() {
    let curve = sample();
    assert_eq!(
        curve.trims().iter().map(|t| t.target).collect::<Vec<_>>(),
        [2081, 2851, 3079]
    );
    assert_eq!(curve.trims()[0].codes, [2602, 2079, 2580, 2048, 2048]);
    let many: Vec<Trim> = (1..=MAX_TRIMS as u16 + 2)
        .rev()
        .map(|target| trim(target * 300, NONE))
        .chain([trim(0, NONE)])
        .collect();
    let curve = ShotCurve::new([0, 1000, 3000], [2048; 3], 3079, &many);
    let targets: Vec<u16> = curve.trims().iter().map(|t| t.target).collect();
    assert_eq!(targets, [900, 1200, 1500, 1800, 2100, 2400, 2700, 3000]);
}

#[test]
fn trims_and_offsets_are_read_as_their_codes_say() {
    let none = trim(2081, NONE).values();
    assert_eq!(none[..7], [2081.0 / 4095.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(none[7..], [0.0; 14]);
    // A display's black, less the code taken as a screen's.
    let black = |code| {
        Trim {
            black: code,
            ..trim(2081, NONE)
        }
        .values()[20]
    };
    assert_eq!(black(DEFAULT_BLACK), 0.0);
    assert_eq!(black(0), -62.0 / 4095.0);
    assert_eq!(black(1000), 938.0 / 4095.0);
    let values = contrasted(2081, [2602, 2079, 2580, 993, 2089], MID_CONTRAST).values();
    let [_, slope, offset, power, chroma, saturation, contrast] = values[..7].try_into().unwrap();
    assert!(close(contrast, 0.150_39, 1e-5));
    // Six-vector trims: a saturation of -1 up to under 1, a hue's sine of
    // -0.5 up to under 0.5.
    let vectored = Trim {
        vectors: [[0, 64, 128, 192, 255, 129], [0, 64, 128, 192, 255, 129]],
        ..trim(2081, NONE)
    }
    .values();
    assert_eq!(
        vectored[7..13],
        [-1.0, -0.5, 0.0, 0.5, 127.0 / 128.0, 1.0 / 128.0]
    );
    assert_eq!(
        vectored[13..19],
        [-0.5, -0.25, 0.0, 0.25, 127.0 / 256.0, 1.0 / 256.0]
    );
    // Tone detail: a code over 4096, no more than 1.
    let detail = |tone_detail| {
        Trim {
            tone_detail,
            ..trim(2081, NONE)
        }
        .values()[19]
    };
    assert_eq!(
        [0, 512, 2048, 4095].map(detail),
        [0.0, 0.125, 0.5, 4095.0 / 4096.0]
    );
    assert_eq!(detail(8191), 1.0);
    assert!(close(slope, 1.135_25, 1e-5));
    assert!(close(offset, 0.007_57, 1e-5));
    assert!(close(power, 1.129_88, 1e-5));
    assert!(close(chroma, -0.257_57, 1e-5));
    assert!(close(saturation, 0.010_01, 1e-5));
    // Level 3 moves level 1 by its offset over 2048, less 1: down 0.3.
    let [low, mid, high] = sample().signals();
    assert_eq!(low, 0.0);
    assert!(close(mid, 1229.0 / 4095.0 + 1434.0 / 2048.0 - 1.0, 1e-6));
    assert!(close(high, 2774.0 / 4095.0, 1e-6));
    // Never past either end.
    let moved = ShotCurve::new([10, 2000, 4000], [0, 2048, 4095], 3079, &[]);
    assert_eq!(moved.signals()[0], 0.0);
    assert_eq!(moved.signals()[2], 1.0);
}

#[test]
fn primaries_are_known_by_the_numbers_dolbys_tools_give_them() {
    for primaries in [Primaries::DisplayP3, Primaries::Bt709, Primaries::Bt2020] {
        assert_eq!(Primaries::of_index(primaries.index()), Some(primaries));
    }
    assert_eq!(
        [0, 1, 2].map(|index| Primaries::of_index(index).map(Primaries::index)),
        [Some(0), Some(1), Some(2)]
    );
    // DCI-P3 (5), whose white isn't D65, those of cameras, those of its
    // own (255) and numbers of none.
    for index in 3..=255 {
        assert_eq!(Primaries::of_index(index), None, "{index}");
    }
    // The black a display has where nothing says: the code nearest a
    // screen's.
    assert_eq!(
        (crate::nits_to_pq(0.005) * 4095.0).round() as u16,
        DEFAULT_BLACK
    );
}

#[test]
fn a_level_10s_primaries_of_no_known_number_are_unsaid_and_its_black_read() {
    let display = |index, primaries| {
        Block::L10(sys::DmLevel10 {
            target_display_index: index,
            target_max_pq: 2547,
            target_min_pq: 30,
            target_primary_index: primaries,
            target_display_primaries: [[0; 2]; 8],
        })
    };
    let frame = rpu_frame(
        TransferCharacteristic::SMPTE2084,
        &[
            Block::L1(sys::DmLevel1 {
                min_pq: 12,
                max_pq: 3026,
                avg_pq: 1716,
            }),
            level8(255, NONE),
            display(255, 255),
            level8(254, [2100, 2048, 2048, 2048, 2048]),
            display(254, 5),
        ],
    );
    let curve = ShotCurve::of(&frame).expect("a shot's curve");
    let read: Vec<_> = (curve.trims().iter())
        .map(|trim| (trim.target, trim.black, trim.primaries))
        .collect();
    // Two for one peak, kept apart by nothing: the first.
    assert_eq!(read, [(2547, 30, None)]);
    assert_eq!(curve.trims()[0].codes, NONE);
}

/// A frame of a shot's level 1 and this level 9.
fn level9_frame(source_primary_index: u8, primaries: [[i32; 2]; 8]) -> frame::Video {
    rpu_frame(
        TransferCharacteristic::SMPTE2084,
        &[
            Block::L1(sys::DmLevel1 {
                min_pq: 12,
                max_pq: 3026,
                avg_pq: 1716,
            }),
            Block::L9(sys::DmLevel9 {
                source_primary_index,
                source_display_primaries: primaries,
            }),
        ],
    )
}

#[test]
fn a_level_9_gives_the_gamut_of_the_display_it_was_mastered_on() {
    let mastering = |frame: &frame::Video| ShotCurve::of(frame).expect("a curve").mastering;
    // BT.2020's, as Dolby's tools number them.
    let bt2020 = mastering(&level9_frame(2, [[0; 2]; 8]));
    assert_eq!(bt2020, Gamut::of_level9(2, [[0; 2]; 3]));
    // Its own: P3's, after D65's white, in any denominator.
    let rational = |x: f64| [(x * 50000.0).round() as i32, 50000];
    let own = [D65, [0.68, 0.32], [0.265, 0.69], [0.15, 0.06]]
        .into_iter()
        .flatten()
        .map(rational);
    let mut primaries = [[0; 2]; 8];
    for (rational, read) in primaries.iter_mut().zip(own) {
        *rational = read;
    }
    let p3 = mastering(&level9_frame(255, primaries)).expect("P3's own");
    assert_eq!(
        p3.own(),
        Some([[22282, 10485], [8683, 22609], [4915, 1966]])
    );
    assert!(GamutSqueeze::new(p3, Primaries::Bt709).is_some());
    assert!(GamutSqueeze::new(p3, Primaries::DisplayP3).is_none());
}

/// A frame of a shot's level 1 and, for each of `displays`, a level 8
/// trim of no change but its slope and a level 10 of the display it
/// was made for: 1,000 nits, of these primaries, number and rationals
/// (white's, then red's, green's and blue's x and y).
fn level10_frame(displays: &[(u8, [[i32; 2]; 8])]) -> frame::Video {
    let mut blocks = vec![Block::L1(sys::DmLevel1 {
        min_pq: 12,
        max_pq: 3026,
        avg_pq: 1716,
    })];
    for (at, &(target_primary_index, target_display_primaries)) in displays.iter().enumerate() {
        let index = 255 - at as u8;
        let slope = 2100 + 100 * at as u16;
        blocks.push(level8(index, [slope, 2048, 2048, 2048, 2048]));
        blocks.push(Block::L10(sys::DmLevel10 {
            target_display_index: index,
            target_max_pq: 2081,
            target_min_pq: 62,
            target_primary_index,
            target_display_primaries,
        }));
    }
    rpu_frame(TransferCharacteristic::SMPTE2084, &blocks)
}

/// `white` and `primaries`, red's, green's and blue's x and y, as level
/// 10's rationals over `denominator`.
fn rationals(white: [f64; 2], primaries: [[f64; 2]; 3], denominator: i32) -> [[i32; 2]; 8] {
    let mut read = [[0; 2]; 8];
    let values = std::iter::once(white).chain(primaries).flatten();
    for (rational, value) in read.iter_mut().zip(values) {
        *rational = [(value * f64::from(denominator)).round() as i32, denominator];
    }
    read
}

const P3: [[f64; 2]; 3] = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]];
const BT2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];

#[test]
fn a_level_10s_own_primaries_of_a_screens_gamut_pick_its_trim() {
    // BT.2020's, over FFmpeg's 32767, then P3's, over 50000.
    let frame = level10_frame(&[
        (255, rationals(D65, BT2020, 32767)),
        (255, rationals(D65, P3, 50000)),
    ]);
    let curve = ShotCurve::of(&frame).expect("a shot's curve");
    let read: Vec<_> = curve.trims().iter().map(|trim| trim.primaries).collect();
    assert_eq!(read, [Some(Primaries::Bt2020), Some(Primaries::DisplayP3)]);
    let slope = |screen| curve.trims_for(screen)[0].codes[0];
    assert_eq!(slope(Primaries::DisplayP3), 2200);
    assert_eq!(slope(Primaries::Bt2020), 2100);
    // None for BT.709's: the first.
    assert_eq!(slope(Primaries::Bt709), 2100);
    // Put on a frame, numbered.
    let mut put = frame_of(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut put));
    assert_eq!(ShotCurve::of(&put).expect("a curve").trims(), curve.trims());
}

#[test]
fn a_level_10s_own_primaries_of_no_screen_or_white_are_unsaid() {
    // DCI's white: DCI-P3's primaries, a projector's.
    let dci = rationals([0.314, 0.351], P3, 32767);
    // Off P3's by more than rounding.
    let near_p3 = rationals(D65, [[0.68, 0.32], [0.265, 0.69], [0.15, 0.062]], 32767);
    // None: a block too short to have them.
    let none = [[0; 2]; 8];
    // A denominator of 0.
    let nothing = [[1, 0]; 8];
    // Numbered, coordinates of their own aside.
    let numbered = rationals(D65, BT2020, 32767);
    let read = [
        (255, dci),
        (255, near_p3),
        (255, none),
        (255, nothing),
        (0, numbered),
        (5, numbered),
    ]
    .map(|display| {
        let curve = ShotCurve::of(&level10_frame(&[display])).expect("a shot's curve");
        curve.trims()[0].primaries
    });
    assert_eq!(
        read,
        [None, None, None, None, Some(Primaries::DisplayP3), None]
    );
}

#[test]
fn a_level_9_of_no_known_number_or_no_gamut_is_unsaid() {
    let mastering = |frame: &frame::Video| ShotCurve::of(frame).expect("a curve").mastering;
    assert_eq!(mastering(&level9_frame(9, [[0; 2]; 8])), None);
    // Of its own, too short to have them, FFmpeg's left 0.
    assert_eq!(mastering(&level9_frame(255, [[0; 2]; 8])), None);
    // Of its own, a denominator of 0.
    assert_eq!(mastering(&level9_frame(255, [[1, 0]; 8])), None);
    // None at all.
    assert_eq!(mastering(&shot_frame([12, 1716, 3026])), None);
}

#[test]
fn a_curve_of_no_mastering_gamut_or_one_inside_the_screens_squeezes_nothing() {
    let squeezes = &mut Squeezes::default();
    let p3 = Gamut::of_level9(0, [[0; 2]; 3]);
    assert!(sample().squeeze(Primaries::Bt709, squeezes).is_none());
    assert!(
        sample()
            .mastered_in(p3)
            .squeeze(Primaries::DisplayP3, squeezes)
            .is_none()
    );
    let squeeze = sample().mastered_in(p3).squeeze(Primaries::Bt709, squeezes);
    let anew = GamutSqueeze::new(p3.unwrap(), Primaries::Bt709);
    assert_eq!(squeeze.as_deref(), anew.as_ref());
    assert!(squeeze.is_some());
}

#[test]
fn of_trims_for_displays_of_one_peak_the_screens_primaries_pick_one() {
    let made_for = |primaries, slope| Trim {
        primaries,
        ..trim(2081, [slope, 2048, 2048, 2048, 2048])
    };
    let curve = ShotCurve::new(
        [0, 1229, 2774],
        [2048; 3],
        3079,
        &[
            made_for(None, 2100),
            made_for(Some(Primaries::DisplayP3), 2200),
            made_for(Some(Primaries::Bt709), 2300),
            // Another for BT.709's: the first is kept.
            made_for(Some(Primaries::Bt709), 2400),
            Trim {
                primaries: Some(Primaries::DisplayP3),
                ..trim(2851, NONE)
            },
        ],
    );
    assert_eq!(curve.trims().len(), 4);
    let slopes = |screen| {
        (curve.trims_for(screen).iter())
            .map(|trim| (trim.target, trim.codes[0]))
            .collect::<Vec<_>>()
    };
    assert_eq!(slopes(Primaries::Bt709), [(2081, 2300), (2851, 2048)]);
    assert_eq!(slopes(Primaries::DisplayP3), [(2081, 2200), (2851, 2048)]);
    // None made for the screen's: the first for each peak.
    assert_eq!(slopes(Primaries::Bt2020), [(2081, 2100), (2851, 2048)]);
    // The fit follows the screen's.
    for (screen, slope) in [(Primaries::Bt709, 2300), (Primaries::DisplayP3, 2200)] {
        let fitted = curve.fitted(48.0, screen);
        assert_eq!(fitted.trims[0], made_for(None, slope).values()[1]);
    }
}

#[test]
fn the_screens_black_is_that_of_the_displays_its_trims_were_made_for_mixed_as_they_are() {
    let screens = crate::nits_to_pq(0.005);
    let black = |code: u16| (screens + (f32::from(code) - 62.0) / 4095.0).max(0.0);
    let trims = [
        Trim {
            black: 0,
            ..trim(2081, NONE)
        }
        .values(),
        Trim {
            black: 400,
            ..trim(2851, NONE)
        }
        .values(),
    ];
    let shot = [0.0, 0.3, 0.7];
    let mastered = 3079.0 / 4095.0;
    let at = |nits: f32| fit(CmVersion::V2_9, shot, mastered, &trims, nits);
    // A dimmer display's, and the first's own: the shot's darkest taken to
    // its black of 0, the shadows darker than a screen's own black leaves
    // them.
    let own = fit(
        CmVersion::V2_9,
        shot,
        mastered,
        &[trim(2081, NONE).values()],
        48.0,
    );
    for nits in [48.0, crate::pq_to_nits(2081.0 / 4095.0)] {
        let fitted = at(nits);
        assert_eq!(fitted.target[0], 0.0, "{nits}");
        assert!(close(fitted.signal(0.0), 0.0, 1e-6));
    }
    assert!(at(48.0).signal(0.05) < own.signal(0.05));
    // The brighter display's own, and halfway between their peaks halfway
    // between their blacks.
    let second = at(crate::pq_to_nits(2851.0 / 4095.0)).target[0];
    assert!(close(second, black(400), 1e-4), "{second}");
    let halfway = at(crate::pq_to_nits((2081.0 + 2851.0) / 2.0 / 4095.0)).target[0];
    assert!(
        close(halfway, (black(0) + black(400)) / 2.0, 1e-3),
        "{halfway}"
    );
    // Eased to a screen's own black at the mastering peak.
    for nits in [crate::pq_to_nits(mastered), 4000.0] {
        assert!(close(at(nits).target[0], screens, 1e-5), "{nits}");
    }
    // Trims that don't say, and none, leave a screen's own black exactly.
    let unsaid = fit(
        CmVersion::V4_0,
        shot,
        mastered,
        &[trim(2081, NONE).values()],
        100.0,
    );
    let none = fit(CmVersion::V4_0, shot, mastered, &[], 100.0);
    assert_eq!(unsaid.target[0], none.target[0]);
    assert!(close(none.target[0], screens, 1e-6));
}

#[test]
fn a_black_past_the_screens_peak_is_kept_under_it_and_leaves_the_peak_be() {
    for version in [CmVersion::V2_9, CmVersion::V4_0] {
        let trims = [Trim {
            black: 4095,
            ..trim(2081, NONE)
        }
        .values()];
        let fitted = fit(version, [0.0, 0.3, 0.7], 0.75, &trims, 100.0);
        let [black, peak] = fitted.target;
        assert!(close(peak, crate::nits_to_pq(100.0), 1e-6), "{peak}");
        assert!(close(black, peak - 4.0 / 4095.0, 1e-6), "{black}");
        for x in [0.0, 0.2, 0.5, 0.9, 1.0] {
            let y = fitted.signal(x);
            assert!(y.is_finite() && (black..=peak).contains(&y), "{x}: {y}");
        }
    }
}

#[test]
fn a_shot_that_fits_under_the_screen_and_its_middle_is_left_as_it_is() {
    // Its anchors on a screen of PQ's peak: as they are, so the curve is a
    // straight line from its darkest to its brightest.
    let shot = [0.1, 0.3, 0.6];
    let fitted = fit(CmVersion::V2_9, shot, 1.0, &[], 10_000.0);
    assert_eq!(fitted.trims, [1.0, 0.0, 1.0, 0.0, 0.0]);
    for x in [0.1, 0.2, 0.3, 0.45, 0.6] {
        assert!(
            close(fitted.signal(x), x, 1e-6),
            "{x}: {}",
            fitted.signal(x)
        );
    }
    // Light past either end is taken as the end.
    assert!(close(fitted.signal(0.0), 0.1, 1e-6));
    assert!(close(fitted.signal(0.9), 0.6, 1e-6));
}

#[test]
fn a_shot_brighter_than_the_screens_middle_is_darkened_halfway_to_it() {
    let shot = [0.0, 0.6, 0.9];
    let fitted = fit(CmVersion::V2_9, shot, 1.0, &[], 100.0);
    let [black, peak] = fitted.target;
    assert!(close(black, crate::nits_to_pq(0.005), 1e-5));
    assert!(close(peak, crate::nits_to_pq(100.0), 1e-5));
    let shift = (0.6 - (black + peak) / 2.0) / 2.0;
    assert!(close(fitted.signal(0.6), 0.6 - shift, 1e-5));
    assert!(close(fitted.signal(0.9), peak, 1e-6));
    assert!(close(fitted.signal(0.0), black, 1e-6));
    // A curve, not a line: the shadows lifted, the highlights rolled off.
    let line = |x: f32| black + (peak - black) * x / 0.9;
    assert!(fitted.signal(0.3) > line(0.3));
}

#[test]
fn anchors_on_top_of_one_another_are_kept_a_step_apart() {
    // A shot of one light: its darkest, average and brightest the same.
    let versions = [CmVersion::V2_9, CmVersion::V4_0];
    for fitted in versions.into_iter().flat_map(|version| {
        [
            fit(version, [0.4; 3], 1.0, &[], 100.0),
            fit(version, [0.0; 3], 1.0, &[], 100.0),
            fit(version, [1.0; 3], 1.0, &[], 10_000.0),
        ]
    }) {
        let [low, high] = fitted.shape.ends();
        assert!(high > low, "{fitted:?}");
        assert!(fitted.params().iter().all(|p| p.is_finite()), "{fitted:?}");
        let mut last = fitted.signal(0.0);
        for step in 1..=64 {
            let y = fitted.signal(step as f32 / 64.0);
            assert!(y >= last - 1e-6 && y.is_finite(), "{fitted:?}");
            last = y;
        }
    }
}

#[test]
fn trims_are_those_for_the_screen_mixed_between_displays_by_their_signals() {
    let trims = [
        trim(2081, [2602, 2079, 2580, 993, 2089]).values(),
        trim(2851, [2256, 2048, 2256, 2048, 2048]).values(),
    ];
    let shot = [0.0, 0.3, 0.7];
    let at = |nits: f32, mastered: f32| fit(CmVersion::V2_9, shot, mastered, &trims, nits).trims;
    let first: [f32; 5] = trims[0][1..6].try_into().unwrap();
    let second: [f32; 5] = trims[1][1..6].try_into().unwrap();
    // Its own display's, and a dimmer one's.
    let own = at(crate::pq_to_nits(2081.0 / 4095.0), 0.75);
    for (a, b) in own.iter().zip(&first) {
        assert!(close(*a, *b, 1e-4), "{own:?}");
    }
    assert_eq!(at(48.0, 0.75), first);
    // Halfway between the two displays' signals: halfway between theirs.
    let halfway = crate::pq_to_nits((2081.0 + 2851.0) / 2.0 / 4095.0);
    let mixed = at(halfway, 0.75);
    for ((m, a), b) in mixed.iter().zip(&first).zip(&second) {
        assert!(close(*m, (a + b) / 2.0, 1e-3), "{mixed:?}");
    }
    // Past the brightest display, eased to none at the mastering peak.
    let none = [1.0, 0.0, 1.0, 0.0, 0.0];
    let mastered = 3079.0 / 4095.0;
    assert_eq!(at(1100.0, mastered), none);
    assert_eq!(at(4000.0, mastered), none);
    let between = at(
        crate::pq_to_nits((2851.0 + 3079.0) / 2.0 / 4095.0),
        mastered,
    );
    assert!(
        close(between[0], (second[0] + 1.0) / 2.0, 1e-3),
        "{between:?}"
    );
    // Unless it was mastered no brighter: then the brightest display's.
    assert_eq!(at(4000.0, 2851.0 / 4095.0), second);
    // And none without trims.
    assert_eq!(fit(CmVersion::V2_9, shot, mastered, &[], 100.0).trims, none);
}

#[test]
fn trims_slope_offset_and_power_work_between_the_screens_black_and_peak() {
    let shot = [0.0, 0.3, 0.7];
    let plain = fit(CmVersion::V2_9, shot, 1.0, &[], 100.0);
    let [black, peak] = plain.target;
    let range = peak - black;
    let trimmed = |codes| {
        let trims = [trim(2081, codes).values()];
        fit(CmVersion::V2_9, shot, 1.0, &trims, 100.0)
    };
    // An offset of 0.1 lifts black a tenth of the way to the peak.
    let lifted = trimmed([2048, 2048 + 410, 2048, 2048, 2048]);
    assert!(close(lifted.signal(0.0), black + 0.1 * range, 1e-3));
    // A slope over 1 brightens and clips before the peak.
    let steeper = trimmed([2048 + 1024, 2048, 2048, 2048, 2048]);
    assert!(steeper.signal(0.3) > plain.signal(0.3));
    assert!(close(steeper.signal(0.6), peak, 1e-6));
    // A power over 1 darkens all but the ends.
    let darker = trimmed([2048, 2048, 2048 + 1024, 2048, 2048]);
    assert!(darker.signal(0.3) < plain.signal(0.3));
    assert!(close(darker.signal(0.7), plain.signal(0.7), 1e-6));
    assert!(close(darker.signal(0.0), plain.signal(0.0), 1e-6));
}

#[test]
fn saturation_scales_each_channel_by_its_share_of_the_luminance() {
    let gray = [0.4; 3];
    for (s, g) in saturated(gray, 0.0, 0.5, 1.0).iter().zip(gray) {
        assert!(close(*s, g, 1e-6));
    }
    let red = [0.6, 0.2, 0.1];
    assert_eq!(saturated(red, -0.3, 0.0, 1.0), red, "no gain, no change");
    let more = saturated(red, 0.0, 0.2, 1.0);
    let luminance = 0.2126 * 0.6 + 0.7152 * 0.2 + 0.0722 * 0.1;
    for (m, c) in more.iter().zip(red) {
        assert!(close(*m, c * (c / luminance).powf(0.2), 1e-6));
    }
    assert!(more[0] > red[0] && more[2] < red[2]);
    // The chroma weight scales them all.
    let weighted = saturated(red, -0.25, 0.2, 1.0);
    for (w, m) in weighted.iter().zip(more) {
        assert!(close(*w, m * 0.75f32.powf(0.2), 1e-6));
    }
    // Never past the peak; a channel of no light, and black, as they are.
    assert_eq!(saturated([0.9, 0.0, 0.0], 0.0, 1.0, 1.0)[0], 1.0);
    assert_eq!(saturated([0.5, -0.1, 0.2], 0.0, 0.5, 1.0)[1], -0.1);
    assert_eq!(saturated([0.0; 3], 0.0, 0.5, 1.0), [0.0; 3]);
}

#[test]
fn a_curves_table_squeezes_colors_of_its_mastering_gamut_into_bt709s() {
    let p3 = Gamut::of_level9(0, [[0; 2]; 3]).unwrap();
    let curve = ShotCurve::new([12, 1716, 3026], [2048; 3], 3079, &[]);
    let plain = ShotTable::new(&curve, &mut Squeezes::default());
    let mastered = ShotTable::new(&curve.mastered_in(Some(p3)), &mut Squeezes::default());
    let squeeze = GamutSqueeze::new(p3, Primaries::Bt709).unwrap();
    // P3's green, out of BT.709's gamut, and a gray and a skin tone in it.
    let green = crate::bt2020_to_bt709([0.1, 0.5, 0.1]);
    for rgb in [green, [0.4; 3], [0.5, 0.35, 0.25]] {
        let toned = plain.tone(rgb, [0.0; 2]);
        let squeezed = mastered.tone(rgb, [0.0; 2]);
        let exact = squeeze.squeezed(toned, GRADED_WHITE_NITS);
        for (squeezed, exact) in squeezed.iter().zip(exact) {
            assert!(close(*squeezed, exact, 2e-3), "{rgb:?}: {squeezed} {exact}");
        }
    }
    let [_, g, _] = mastered.tone(green, [0.0; 2]);
    let [_, plain_g, _] = plain.tone(green, [0.0; 2]);
    assert!(g < plain_g, "{g} {plain_g}");
    let gray = plain.tone([0.4; 3], [0.0; 2]);
    assert_eq!(mastered.tone([0.4; 3], [0.0; 2]), gray);
}

#[test]
fn a_curves_table_follows_it_for_an_sdr_screen() {
    let curve = ShotCurve::new(
        [12, 1716, 3026],
        [2048; 3],
        3079,
        &[trim(2081, [2310, 2048, 2363, 993, 2089])],
    );
    let fitted = curve.fitted(GRADED_WHITE_NITS, Primaries::Bt709);
    let table = ShotTable::new(&curve, &mut Squeezes::default());
    for nits in [0.001, 0.05, 1.0, 20.0, 100.0, 203.0, 600.0, 1000.0, 4000.0] {
        let light = nits / REFERENCE_WHITE_NITS;
        let [tabled, ..] = table.tone([light; 3], [0.0; 2]);
        let [.., chroma, saturation] = fitted.trims;
        let exact = fitted.light(light);
        let [exact, ..] = saturated([exact; 3], chroma, saturation, fitted.peak_light);
        assert!(
            close(tabled, exact, 2e-3 * exact.max(0.01)),
            "{nits}: {tabled} {exact}"
        );
    }
    assert!(close(fitted.peak_light, 1.0, 1e-3));
}

#[test]
fn a_fitted_curves_params_are_its_parts_in_order() {
    let fitted = sample().fitted(400.0, Primaries::Bt709);
    let params = fitted.params();
    let ShotShape::Rational {
        source,
        coefficients,
    } = fitted.shape
    else {
        panic!("{fitted:?} isn't ST 2094-10's");
    };
    assert_eq!(params[0], 1.0);
    assert_eq!(params[1..3], source);
    assert_eq!(params[3..6], coefficients);
    assert_eq!(params[6..8], fitted.target);
    assert_eq!(params[8..13], fitted.trims);
    assert!(close(params[13], 4.0, 1e-3), "{}", params[13]);
    assert_eq!(params[14], GRADED_WHITE_NITS);
    assert!(params[15..].iter().all(|&p| p == 0.0), "{params:?}");
    let fitted = sample()
        .for_version(CmVersion::V4_0)
        .fitted(400.0, Primaries::Bt709);
    let params = fitted.params();
    let ShotShape::Spline {
        source: [x1, x2, x3],
        target,
        slopes,
    } = fitted.shape
    else {
        panic!("{fitted:?} isn't CM v4's");
    };
    assert_eq!(params[0], 2.0);
    assert_eq!(params[1..3], [x1, x3]);
    assert_eq!(params[3..6], target);
    assert_eq!(params[6..8], fitted.target);
    assert_eq!(params[8..13], fitted.trims);
    assert_eq!(params[14..16], [GRADED_WHITE_NITS, x2]);
    assert_eq!(params[16..19], slopes);
    assert!(params[19..].iter().all(|&p| p == 0.0), "{params:?}");
}

/// CM v4's curve fitted to a screen of `display` nits, its trims none but
/// a mid-contrast of `contrast`, and its anchors and slopes.
fn spline(shot: [f32; 3], display: f32, contrast: u16) -> (ShotFit, [[f32; 3]; 3]) {
    // Trims for PQ's peak, so for every screen.
    let trims = [contrasted(4095, NONE, contrast).values()];
    let fitted = fit(CmVersion::V4_0, shot, 1.0, &trims, display);
    let ShotShape::Spline {
        source,
        target,
        slopes,
    } = fitted.shape
    else {
        panic!("{fitted:?} isn't CM v4's");
    };
    (fitted, [source, target, slopes])
}

#[test]
fn cm_v4s_curve_leaves_a_shot_that_fits_under_the_screen_as_it_is() {
    let (fitted, [source, target, slopes]) = spline([0.1, 0.3, 0.6], 10_000.0, 2048);
    assert_eq!(source, [0.1, 0.3, 0.6]);
    for (y, x) in target.iter().zip(source) {
        assert!(close(*y, x, 1e-6), "{target:?}");
    }
    for s in slopes {
        assert!(close(s, 1.0, 1e-5), "{slopes:?}");
    }
    for x in [0.1, 0.2, 0.3, 0.45, 0.6, 0.8] {
        assert!(
            close(fitted.signal(x), x, 1e-5),
            "{x}: {}",
            fitted.signal(x)
        );
    }
}

#[test]
fn cm_v4s_curve_keeps_half_a_bright_shots_highlights_above_its_average() {
    let (fitted, [_, [y1, y2, y3], _]) = spline([0.0, 0.6, 0.9], 100.0, 2048);
    let [black, peak] = fitted.target;
    assert!(close(y2, peak - (0.9 - 0.6) / 2.0, 1e-6), "{y2}");
    assert_eq!([y1, y3], [black, peak]);
    // Never past the middle of the screen's range, however bright.
    let (fitted, [_, [_, y2, _], _]) = spline([0.0, 0.6, 1.0], 1.0, 2048);
    let [black, peak] = fitted.target;
    assert!(close(y2, (black + peak) / 2.0, 1e-6), "{y2}");
}

#[test]
fn cm_v4s_curve_lifts_a_dark_shots_average_to_keep_half_its_shadows() {
    let (fitted, [_, [y1, y2, y3], _]) = spline([0.0, 0.02, 0.3], 10_000.0, 2048);
    let [black, _] = fitted.target;
    assert!(close(y2, black + 0.02 / 2.0, 1e-6), "{y2}");
    assert_eq!(y1, black);
    assert!(close(y3, y2 + 0.3 - 0.02, 1e-6), "{y3}");
}

#[test]
fn cm_v4s_curve_passes_through_its_anchors_at_their_slopes() {
    let (fitted, [[x1, x2, x3], target, slopes]) = spline([0.05, 0.45, 0.8], 600.0, 2048);
    for ((x, y), s) in [x1, x2, x3].into_iter().zip(target).zip(slopes) {
        assert!(close(fitted.shape.at(x), y, 1e-6), "{x}");
        let h = 1e-3;
        let slope = (fitted.shape.at(x + h) - fitted.shape.at(x - h)) / (2.0 * h);
        assert!(close(slope, s, 1e-2), "{x}: {slope} {s}");
    }
}

#[test]
fn mid_contrast_steepens_cm_v4s_curve_at_the_shots_average_only() {
    let shot = [0.1, 0.3, 0.6];
    let slope = |code| spline(shot, 10_000.0, code).1[2];
    assert!(close(slope(2048 + 410)[1], 1.1, 1e-3));
    assert!(close(slope(2048 - 410)[1], 0.9, 1e-3));
    assert!(close(slope(4095)[1], 1.5, 1e-3));
    for code in [0, 2048 + 410, 4095] {
        let [s1, _, s3] = slope(code);
        assert_eq!([s1, s3], [slope(2048)[0], slope(2048)[2]]);
    }
    // No steeper than three times the rise over the run above it, which
    // a bright shot's highlights rolled off under a dim screen are, nor
    // flatter than flat.
    let (_, [[_, x2, x3], [_, y2, y3], [_, steepest, _]]) = spline([0.0, 0.3, 0.9], 100.0, 4095);
    assert!(
        close(steepest, 3.0 * (y3 - y2) / (x3 - x2), 1e-4),
        "{steepest}"
    );
    let (_, [_, _, [_, flattest, _]]) = spline([0.0, 0.9, 1.0], 1.0, 0);
    assert_eq!(flattest, 0.0);
    // ST 2094-10's curve has none.
    let trims = [contrasted(2081, NONE, 4095).values()];
    assert_eq!(
        fit(CmVersion::V2_9, shot, 1.0, &trims, 100.0),
        fit(
            CmVersion::V2_9,
            shot,
            1.0,
            &[trim(2081, NONE).values()],
            100.0
        )
    );
}

/// `rgb`, BT.709 light relative to `white` nits, in ICtCp: its intensity,
/// then its chroma's length and hue in radians.
fn ictcp(rgb: [f32; 3], white: f32) -> [f32; 3] {
    let by_rows = |rows: [[f32; 3]; 3], v: [f32; 3]| {
        rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    };
    let lms = by_rows(crate::BT709_TO_LMS, rgb.map(|c| c * white)).map(crate::nits_to_pq);
    let [i, ct, cp] = by_rows(crate::LMS_TO_ICTCP, lms);
    [i, ct.hypot(cp), cp.atan2(ct)]
}

/// The six-vector trims of `saturations` and `hues`, BT.709's red,
/// yellow, green, cyan, blue and magenta's, as `ShotFit` has them.
fn vectors(saturations: [f32; 6], hues: [f32; 6]) -> [[f32; 6]; 2] {
    [saturations, hues]
}

#[test]
fn the_six_vectors_are_at_the_hues_of_bt709s_primaries_and_secondaries() {
    let colors = [
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
    ];
    for (color, hue) in colors.into_iter().zip(crate::SIX_VECTOR_HUES) {
        let [.., at] = ictcp(color, GRADED_WHITE_NITS);
        assert!(close(at, hue, 1e-4), "{color:?}: {at} {hue}");
    }
    // The matrices back are the inverses of those there.
    let there_and_back = |there: [[f32; 3]; 3], back: [[f32; 3]; 3]| {
        for (i, row) in back.iter().enumerate() {
            for j in 0..3 {
                let product: f32 = row.iter().zip(&there).map(|(b, t)| b * t[j]).sum();
                let identity = if i == j { 1.0 } else { 0.0 };
                assert!(close(product, identity, 1e-5), "{i}, {j}: {product}");
            }
        }
    };
    there_and_back(crate::BT709_TO_LMS, crate::LMS_TO_BT709);
    there_and_back(crate::LMS_TO_ICTCP, crate::ICTCP_TO_LMS);
}

#[test]
fn a_hue_between_two_vectors_takes_theirs_mixed_by_how_far_round_it_is() {
    let hues = crate::SIX_VECTOR_HUES;
    let trims = vectors(
        [0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
        [-0.1, -0.2, -0.3, -0.4, -0.5, -0.6],
    );
    let [saturations, turns] = trims;
    for k in 0..6 {
        let at = vector_at(hues[k], trims);
        assert!(close(at[0], saturations[k], 1e-5) && close(at[1], turns[k], 1e-5));
    }
    // Halfway between red and yellow.
    let [saturation, turn] = vector_at((hues[0] + hues[1]) / 2.0, trims);
    assert!(close(saturation, 0.15, 1e-5) && close(turn, -0.15, 1e-5));
    // A quarter of the way from yellow to green, past π.
    let span = hues[2] + std::f32::consts::TAU - hues[1];
    let quarter = hues[1] + span / 4.0 - std::f32::consts::TAU;
    let [saturation, _] = vector_at(quarter, trims);
    assert!(close(saturation, 0.225, 1e-5), "{saturation}");
    // From magenta round to red, past 0 from blue.
    let [saturation, _] = vector_at((hues[5] + hues[0]) / 2.0, trims);
    assert!(close(saturation, 0.35, 1e-5), "{saturation}");
    let [saturation, _] = vector_at(0.0, trims);
    let t = -hues[4] / (hues[5] - hues[4]);
    assert!(close(saturation, 0.5 + 0.1 * t, 1e-5), "{saturation}");
}

#[test]
fn six_vector_trims_scale_and_turn_a_colors_chroma_by_its_hue() {
    let white = GRADED_WHITE_NITS;
    let red = [0.8, 0.1, 0.05];
    let [i, chroma, hue] = ictcp(red, white);
    // Red's saturation of 0.5 makes its chroma half as long again.
    let mut saturations = [0.0; 6];
    saturations[0] = 0.5;
    let at = vector_at(hue, vectors(saturations, [0.0; 6]))[0];
    let [i2, chroma2, hue2] = ictcp(
        six_vectored(red, vectors(saturations, [0.0; 6]), white, 16.0),
        white,
    );
    assert!(close(i2, i, 1e-4), "{i2} {i}");
    assert!(
        close(chroma2, chroma * (1.0 + at), 1e-4),
        "{chroma2} {chroma} {at}"
    );
    assert!(close(hue2, hue, 1e-3), "{hue2} {hue}");
    // Its hue's turned by an angle whose sine is about it.
    let mut turns = [0.0; 6];
    turns[0] = 0.25;
    let sine = vector_at(hue, vectors([0.0; 6], turns))[1];
    let [_, _, turned] = ictcp(
        six_vectored(red, vectors([0.0; 6], turns), white, 16.0),
        white,
    );
    let angle = sine.atan2(1.0 - sine * sine / 2.0);
    assert!(close(turned - hue, angle, 1e-3), "{turned} {hue} {angle}");
    // Cyan, opposite, is left as it is: its neighbors' trims are none.
    let cyan = [0.0, 1.0, 1.0];
    for (c, was) in six_vectored(cyan, vectors(saturations, turns), white, 16.0)
        .into_iter()
        .zip(cyan)
    {
        assert!(close(c, was, 1e-4), "{c} {was}");
    }
    // Each of the six at Dolby's white takes its own trims alone, none
    // here: the others', however strong, leave it be, a rounding either
    // side of its hue.
    let colors = [
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
    ];
    for (k, color) in colors.into_iter().enumerate() {
        let mut saturations = [0.9; 6];
        let mut turns = [0.4; 6];
        (saturations[k], turns[k]) = (0.0, 0.0);
        let kept = six_vectored(color, vectors(saturations, turns), white, 16.0);
        for (c, was) in kept.into_iter().zip(color) {
            assert!(close(c, was, 1e-3), "{color:?}: {kept:?}");
        }
    }
    // A saturation of -1 everywhere leaves gray; gray is left gray.
    let gray = six_vectored(red, vectors([-1.0; 6], [0.0; 6]), white, 16.0);
    assert!(
        close(gray[0], gray[1], 1e-4) && close(gray[1], gray[2], 1e-4),
        "{gray:?}"
    );
    let still = six_vectored([0.3; 3], vectors([0.9; 6], [0.4; 6]), white, 16.0);
    for c in still {
        assert!(close(c, 0.3, 1e-4), "{still:?}");
    }
    // Never past the peak; none leave it be.
    let bright = six_vectored([4.0, 0.0, 0.0], vectors([0.9; 6], [0.0; 6]), white, 4.0);
    assert!(bright[0] <= 4.0, "{bright:?}");
    assert_eq!(six_vectored(red, [[0.0; 6]; 2], white, 16.0), red);
}

#[test]
fn a_fitted_curves_six_vector_trims_are_the_screens_and_in_its_params() {
    let saturations = [140, 128, 90, 128, 128, 200];
    let hues = [128, 100, 128, 128, 170, 128];
    let vectored = Trim {
        vectors: [saturations, hues],
        ..trim(4095, NONE)
    };
    let curve =
        ShotCurve::new([0, 1229, 2774], [2048; 3], 3079, &[vectored]).for_version(CmVersion::V4_0);
    let fitted = curve.fitted(100.0, Primaries::Bt709);
    let values = vectored.values();
    assert_eq!(fitted.vectors[0], values[7..13]);
    assert_eq!(fitted.vectors[1], values[13..19]);
    let params = fitted.params();
    assert_eq!(params[20..26], values[7..13]);
    assert_eq!(params[26..32], values[13..19]);
    // Eased to none past the brightest display, by the mastering peak.
    let curve = ShotCurve::new(
        [0, 1229, 2774],
        [2048; 3],
        3079,
        &[Trim {
            target: 2081,
            ..vectored
        }],
    );
    assert_eq!(
        curve.fitted(4000.0, Primaries::Bt709).vectors,
        [[0.0; 6]; 2]
    );
}

#[test]
fn a_fitted_curves_tone_detail_is_the_screens_and_in_its_params() {
    let detailed = |target, tone_detail| Trim {
        tone_detail,
        ..trim(target, NONE)
    };
    let curve = ShotCurve::new(
        [0, 1229, 2774],
        [2048; 3],
        3079,
        &[detailed(2081, 2048), detailed(2851, 512)],
    );
    let sdr = curve.fitted(100.0, Primaries::Bt709);
    assert_eq!(sdr.detail, 0.5);
    assert_eq!(sdr.params()[19], 0.5);
    // Mixed between displays by their signals, eased to none past the
    // brightest by the mastering peak.
    let between = curve.fitted(300.0, Primaries::Bt709).detail;
    assert!(0.125 < between && between < 0.5, "{between}");
    let past = [600.0, 800.0, 1000.0].map(|nits| curve.fitted(nits, Primaries::Bt709).detail);
    assert!(
        past[0] <= 0.125 && past[0] > past[1] && past[1] > past[2],
        "{past:?}"
    );
    assert_eq!(curve.fitted(4000.0, Primaries::Bt709).detail, 0.0);
    // None without trims.
    let bare = ShotCurve::new([0, 1229, 2774], [2048; 3], 3079, &[]);
    assert_eq!(bare.fitted(100.0, Primaries::Bt709).params()[19], 0.0);
}

#[test]
fn levels_2_and_8_give_their_tone_detail_and_level_2s_minus_1_is_none() {
    let read = |blocks: &[Block]| {
        let mut all = vec![Block::L1(sys::DmLevel1 {
            min_pq: 0,
            max_pq: 2774,
            avg_pq: 1229,
        })];
        all.extend_from_slice(blocks);
        let frame = rpu_frame(TransferCharacteristic::SMPTE2084, &all);
        let curve = ShotCurve::of(&frame).expect("a shot's curve");
        curve
            .trims()
            .iter()
            .map(|t| t.tone_detail)
            .collect::<Vec<_>>()
    };
    let weighted = |ms_weight| {
        let Block::L2(trim) = level2(2081, NONE) else {
            unreachable!("level2 gives a level 2")
        };
        Block::L2(sys::DmLevel2 { ms_weight, ..trim })
    };
    assert_eq!(read(&[weighted(-1)]), [0]);
    assert_eq!(read(&[weighted(512)]), [512]);
    assert_eq!(read(&[weighted(-300)]), [0], "below none is none");
    assert_eq!(read(&[level8(48, NONE)]), [TONE_DETAIL]);
}

/// A 1080p frame whose RPU has a shot's level 1 and these bars as level
/// 5's offsets: left, right, top and bottom.
fn level5_frame([left, right, top, bottom]: [u16; 4]) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 1920, 1080);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    let (header, mapping, color) = profile5();
    let blocks = [
        Block::L1(sys::DmLevel1 {
            min_pq: 12,
            max_pq: 3026,
            avg_pq: 1716,
        }),
        Block::L5(sys::DmLevel5 {
            left_offset: left,
            right_offset: right,
            top_offset: top,
            bottom_offset: bottom,
        }),
    ];
    attach_rpu_blocks(&mut frame, &header, &mapping, &color, &blocks);
    frame
}

#[test]
fn a_level_5_gives_the_part_of_its_frames_the_picture_fills() {
    // A 2.39:1 film's bars in a 16:9 frame.
    let curve = ShotCurve::of(&level5_frame([0, 0, 138, 138])).expect("a shot");
    let active = curve.active.expect("bars");
    assert_eq!(active.bars(), [0, 0, 138, 138]);
    let edges = [0.0, 138.0 / 1080.0, 1.0, 1.0 - 138.0 / 1080.0];
    assert_eq!(active.edges(), edges);
    let fit = curve.fitted(100.0, Primaries::Bt709);
    assert_eq!(fit.picture, edges, "tone detail is held within it");
    // Put on a frame of its size, it comes back as it was.
    let mut same = frame::Video::new(Pixel::YUV420P10LE, 1920, 1080);
    same.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut same));
    assert_eq!(ShotCurve::of(&same), Some(curve));
    // Put on a frame half its size, its bars are half theirs.
    let mut half = frame::Video::new(Pixel::YUV420P10LE, 960, 540);
    half.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut half));
    let halved = ShotCurve::of(&half).and_then(|curve| curve.active);
    assert_eq!(halved.map(|active| active.bars()), Some([0, 0, 69, 69]));
    assert_eq!(halved.map(|active| active.edges()), Some(edges));
}

#[test]
fn a_level_5_of_no_bars_or_bars_that_leave_no_picture_is_unsaid() {
    for bars in [[0; 4], [960, 960, 0, 0], [0, 0, 540, 540], [0, 0, 1080, 0]] {
        let curve = ShotCurve::of(&level5_frame(bars)).expect("a shot");
        assert_eq!(curve.active, None, "{bars:?}");
        let fit = curve.fitted(100.0, Primaries::Bt709);
        assert_eq!(fit.picture, crate::WHOLE_PICTURE, "{bars:?}");
    }
    // A frame without one has none either.
    assert_eq!(sample().active, None);
    assert_eq!(
        sample().fitted(100.0, Primaries::Bt709).picture,
        crate::WHOLE_PICTURE
    );
}

#[test]
fn an_active_area_is_its_bars_in_frames_of_its_size() {
    let active = ActiveArea::new([10, 30, 5, 15], [200, 100]).expect("a picture");
    assert_eq!(active.edges(), [0.05, 0.05, 0.85, 0.85]);
    assert_eq!(active.bars_in([200, 100]), [10, 30, 5, 15]);
    assert_eq!(active.bars_in([100, 50]), [5, 15, 3, 8], "nearest");
    // One pixel of picture left is a picture.
    assert!(ActiveArea::new([199, 0, 0, 99], [200, 100]).is_some());
    assert_eq!(ActiveArea::new([200, 0, 0, 0], [200, 100]), None);
    assert_eq!(ActiveArea::new([0, 0, 0, 100], [200, 100]), None);
    assert_eq!(ActiveArea::new([1, 0, 0, 0], [0, 0]), None, "no frame");
}

/// A picture has the primaries it's tagged with where they're ones it's
/// converted from, and BT.2020's where it says none or others.
#[test]
fn a_picture_has_the_primaries_it_says_or_bt2020s() {
    use color::Primaries as Tag;
    let of = |tag| {
        let mut frame = frame_of(TransferCharacteristic::SMPTE2084);
        frame.set_color_primaries(tag);
        Primaries::of(&frame)
    };
    assert_eq!(of(Tag::SMPTE432), Primaries::DisplayP3);
    assert_eq!(of(Tag::BT709), Primaries::Bt709);
    for tag in [Tag::BT2020, Tag::Unspecified, Tag::Reserved, Tag::BT470BG] {
        assert_eq!(of(tag), Primaries::Bt2020, "{tag:?}");
    }
}

/// White is white in any primaries, and a color goes into BT.709's alike
/// at once and through BT.2020's.
#[test]
fn primaries_matrices_keep_white_and_agree() {
    use crate::{bt2020_to_bt709, by_rows};
    for primaries in [Primaries::DisplayP3, Primaries::Bt709, Primaries::Bt2020] {
        for matrix in [primaries.to_bt2020(), primaries.to_bt709()] {
            let white = by_rows(matrix, [1.0; 3]);
            assert!(white.iter().all(|&c| close(c, 1.0, 1e-5)), "{white:?}");
        }
        for color in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.7, 0.2, 0.4],
        ] {
            let at_once = by_rows(primaries.to_bt709(), color);
            let through = bt2020_to_bt709(by_rows(primaries.to_bt2020(), color));
            let near = at_once.iter().zip(through).all(|(&a, b)| close(a, b, 1e-5));
            assert!(near, "{primaries:?} {color:?}: {at_once:?}, {through:?}");
        }
    }
}
