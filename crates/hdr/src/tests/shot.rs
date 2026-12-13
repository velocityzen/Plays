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

fn trim(target: u16, codes: [u16; 5]) -> Trim {
    Trim { target, codes }
}

/// Level 8's trims for the display numbered `index`.
fn level8(index: u8, [slope, offset, power, chroma, saturation]: [u16; 5]) -> Block {
    Block::L8(sys::DmLevel8 {
        target_display_index: index,
        trim_slope: slope,
        trim_offset: offset,
        trim_power: power,
        trim_chroma_weight: chroma,
        trim_saturation_gain: saturation,
        ms_weight: 2048,
        target_mid_contrast: 2664,
        clip_trim: 0,
        saturation_vector_field: [0; 6],
        hue_vector_field: [0; 6],
    })
}

/// The first frame's of `ignore/DVprofile10.mkv`, whose levels 2 are for
/// 100, 600 and 1,000 nits, its level 8 for 100 nits again.
fn sample() -> ShotCurve {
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

const NONE: [u16; 5] = [2048; 5];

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
            // Its display's peak a level 10 of its number gives.
            level8(255, [2100, 2048, 2048, 2048, 2048]),
            Block::L10(sys::DmLevel10 {
                target_display_index: 255,
                target_max_pq: 2547,
                target_min_pq: 0,
                target_primary_index: 0,
            }),
            // A display none says the peak of.
            level8(200, [3000, 2048, 2048, 2048, 2048]),
            // A preset's: 1,000 nits.
            level8(48, [2300, 2048, 2048, 2048, 2048]),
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
            trim(2547, [2100, 2048, 2048, 2048, 2048]),
            trim(2851, [2256, 2048, 2256, 2048, 2048]),
            trim(3079, [2300, 2048, 2048, 2048, 2048]),
        ]
    );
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
    let curve = sample();
    let mut frame = frame_of(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut frame));
    assert_eq!(ShotCurve::of(&frame), Some(curve));
}

#[test]
fn a_curve_keeps_the_first_trims_for_each_display_the_dimmest_first_as_many_as_it_can() {
    let curve = sample();
    assert_eq!(
        curve.trims().iter().map(|t| t.target).collect::<Vec<_>>(),
        [2081, 2851, 3079]
    );
    assert_eq!(curve.trims()[0].codes, [2602, 2079, 2580, 2048, 2048]);
    let many: Vec<Trim> = (1..=MOST_TRIMS as u16 + 2)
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
    assert_eq!(none, [2081.0 / 4095.0, 1.0, 0.0, 1.0, 0.0, 0.0]);
    let [_, slope, offset, power, chroma, saturation] =
        trim(2081, [2602, 2079, 2580, 993, 2089]).values();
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
fn a_shot_that_fits_under_the_screen_and_its_middle_is_left_as_it_is() {
    // Its anchors on a screen of PQ's peak: as they are, so the curve is a
    // straight line from its darkest to its brightest.
    let shot = [0.1, 0.3, 0.6];
    let fitted = fit(shot, 1.0, &[], 10_000.0);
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
    let fitted = fit(shot, 1.0, &[], 100.0);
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
    for fitted in [
        fit([0.4; 3], 1.0, &[], 100.0),
        fit([0.0; 3], 1.0, &[], 100.0),
        fit([1.0; 3], 1.0, &[], 10_000.0),
    ] {
        let [low, high] = fitted.source;
        assert!(high > low, "{fitted:?}");
        assert!(fitted.coefficients.iter().all(|c| c.is_finite()));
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
    let at = |nits: f32, mastered: f32| fit(shot, mastered, &trims, nits).trims;
    let first: [f32; 5] = trims[0][1..].try_into().unwrap();
    let second: [f32; 5] = trims[1][1..].try_into().unwrap();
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
    assert_eq!(fit(shot, mastered, &[], 100.0).trims, none);
}

#[test]
fn trims_slope_offset_and_power_work_between_the_screens_black_and_peak() {
    let shot = [0.0, 0.3, 0.7];
    let plain = fit(shot, 1.0, &[], 100.0);
    let [black, peak] = plain.target;
    let range = peak - black;
    let trimmed = |codes| fit(shot, 1.0, &[trim(2081, codes).values()], 100.0);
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
fn a_curves_table_follows_it_for_an_sdr_screen() {
    let curve = ShotCurve::new(
        [12, 1716, 3026],
        [2048; 3],
        3079,
        &[trim(2081, [2310, 2048, 2363, 993, 2089])],
    );
    let fitted = curve.fitted(GRADED_WHITE_NITS);
    let table = ShotTable::new(&curve);
    for nits in [0.001, 0.05, 1.0, 20.0, 100.0, 203.0, 600.0, 1000.0, 4000.0] {
        let light = nits / REFERENCE_WHITE_NITS;
        let [tabled, ..] = table.tone([light; 3]);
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
    let fitted = sample().fitted(400.0);
    let params = fitted.params();
    assert_eq!(params[0], 1.0);
    assert_eq!(params[1..3], fitted.source);
    assert_eq!(params[3..6], fitted.coefficients);
    assert_eq!(params[6..8], fitted.target);
    assert_eq!(params[8..13], fitted.trims);
    assert!(close(params[13], 4.0, 1e-3), "{}", params[13]);
    assert_eq!(params[14..], [GRADED_WHITE_NITS, 0.0]);
}

/// The first picture of `name`, a sample put in `ignore/`, decoded in
/// software, its RPU as FFmpeg reads it; none, said so, where it hasn't
/// been put.
fn first_picture(name: &str) -> Option<frame::Video> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore")
        .join(name);
    if !path.is_file() {
        skipped::skip(skipped::Need::Assets, &format!("{name} isn't in ignore"));
        return None;
    }
    let mut input = ffmpeg_safe::input_file(&path).expect("the sample opens");
    let stream = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .expect("video");
    let index = stream.index();
    let context =
        ffmpeg_next::codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let mut decoder = context.decoder().video().unwrap();
    let mut picture = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() == index
            && decoder.send_packet(&packet).is_ok()
            && decoder.receive_frame(&mut picture).is_ok()
        {
            return Some(picture);
        }
    }
    panic!("{name} has no picture");
}

/// Dolby Vision's samples give their first shot's curve as their RPUs
/// have it: profile 10's levels 2 for 100, 600 and 1,000 nits, its level 8
/// for 100 again left out; profile 5's level 2 with chroma and saturation
/// trims; profile 20's level 8 for the display its level 10 numbers;
/// profile 7's mastered at 4,000 nits. Profile 8.1's in `DV8_TEST.mp4`
/// gives trims but no shot's level 1, so none; the credits on black in
/// `titles-on-black-dv-p7.mkv`, profile 7's, a level 1 whose brightest is
/// under 100 nits, so none.
#[test]
fn dolby_vision_samples_give_their_first_shots_curve() {
    let neutral = [NEUTRAL; 3];
    for (name, curve) in [
        ("DVprofile10.mkv", Some(sample())),
        (
            "Mystery Box Dolby Vision Profile 5.mp4",
            Some(ShotCurve::new(
                [12, 1716, 3026],
                neutral,
                3079,
                &[trim(2081, [2310, 2048, 2363, 993, 2089])],
            )),
        ),
        (
            "DVprofile20.mp4",
            Some(ShotCurve::new(
                [12, 1911, 2945],
                [2255, 2048, 2048],
                3079,
                &[trim(2547, NONE)],
            )),
        ),
        (
            "DV FEL All Layers Test (Woman at 80s).mkv",
            Some(ShotCurve::new(
                [2, 1170, 3061],
                neutral,
                3696,
                &[trim(2081, [2097, 2048, 2072, 1835, 2370])],
            )),
        ),
        ("DV8_TEST.mp4", None),
        ("titles-on-black-dv-p7.mkv", None),
    ] {
        let Some(picture) = first_picture(name) else {
            continue;
        };
        assert_eq!(ShotCurve::of(&picture), curve, "{name}");
    }
}
