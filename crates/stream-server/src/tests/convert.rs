use ::hdr::ToneCurve;
use ffmpeg::format::Pixel;
use ffmpeg::util::color::{Range, Space, TransferCharacteristic};
use filters::Plane;

use super::*;
use crate::adjust::{self, Adjustments};
use crate::hdr::tests::{grey, rpu_frame};

/// The pass's shader, and the player's, whose HDR functions it copies.
const OURS: &str = include_str!("../convert.metal");
const PLAYERS: &str = include_str!("../../../../vendor/gpui/src/platform/mac/shaders.metal");

/// An 8-bit NV12 source of `size`, its planes as big.
fn nv12(size: (u32, u32)) -> Source {
    Source {
        size,
        plane: size,
        chroma_plane: (size.0.div_ceil(2), size.1.div_ceil(2)),
        chroma: Chroma::Both,
        bits: 8,
        bytes: 1,
        shift: 0,
        full_range: false,
        siting: (0.0, 0.0),
    }
}

/// An NV12 frame of `size`, the picture all of it.
fn target(size: (u32, u32)) -> Target {
    Target {
        size,
        ten_bit: false,
        picture: [0, 0, size.0, size.1],
    }
}

/// `rows` times `v`.
fn by(rows: [[f32; 4]; 3], v: [f32; 3]) -> [f32; 3] {
    rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-5)
}

/// HDR's fitted to SDR, and Dolby Vision's IPT reshaped, by the player's
/// own functions, copied from gpui's shaders word for word.
#[test]
fn fits_hdr_by_the_players_functions_word_for_word() {
    let (start, end) = (
        "// From vendor/gpui's shaders.metal: start.\n",
        "// From vendor/gpui's shaders.metal: end.\n",
    );
    let copied = &OURS[OURS.find(start).unwrap() + start.len()..OURS.find(end).unwrap()];
    let split = copied.find("// A polynomial's coefficients").unwrap();
    for part in [&copied[..split], &copied[split..]] {
        assert!(
            PLAYERS.contains(part),
            "the player's shaders differ from: {}",
            part.lines().next().unwrap_or_default()
        );
    }
    for function in [
        "float3 pq_to_nits(",
        "float3 hlg_to_nits(",
        "float3 tone_map(",
        "float3 scene_tone_map(",
        "float3 shot_tone_map(",
        "float3 bt2390_tone_map(",
        "float dovi_reshape(",
    ] {
        assert!(copied.contains(function), "{function}");
    }
}

/// Whichever way a picture's turned and mirrored, each of its pixels is
/// sampled where the CPU turns it from.
#[test]
fn samples_each_pixel_where_the_cpu_turns_and_mirrors_it_from() {
    let (width, height) = (3usize, 2usize);
    let pixels: Vec<u8> = (0..6).collect();
    let plane = adjust::Plane {
        stride: width,
        size: (width, height),
        pixel: 1,
    };
    for turns in 0..4 {
        for mirrored in [false, true] {
            let (across, down) = if turns % 2 == 1 {
                (height, width)
            } else {
                (width, height)
            };
            let mut turned = vec![0; across * down];
            adjust::turn_plane(&pixels, &plane, turns, mirrored, &mut turned, across);
            let adjustments = Adjustments {
                turns,
                mirrored,
                ..Adjustments::default()
            };
            let convert = Convert::new(
                &nv12((width as u32, height as u32)),
                Mode::Scaled,
                &target((across as u32, down as u32)),
                Some(&adjustments),
                None,
            );
            for y in 0..down {
                for x in 0..across {
                    let (s, t) = convert.sampled_at(
                        (x as f32 + 0.5) / across as f32,
                        (y as f32 + 0.5) / down as f32,
                    );
                    let from = (t * height as f32) as usize * width + (s * width as f32) as usize;
                    assert_eq!(
                        turned[y * across + x],
                        pixels[from],
                        "{turns} turns, mirrored {mirrored}: ({x}, {y})"
                    );
                }
            }
        }
    }
}

/// A cropped picture is sampled only in what the CPU keeps of it, as
/// parts of its planes, which may be bigger than the picture: nothing
/// past it bleeds in, its texels at its edges taken for those past them.
#[test]
fn samples_only_what_the_cpu_keeps_of_a_cropped_picture() {
    let adjustments = Adjustments {
        crop: Some(1.0),
        ..Adjustments::default()
    };
    let [left, top, right, bottom] = adjustments.cropped(64, 32);
    assert_eq!([left, top, right, bottom], [16, 0, 16, 0]);
    let source = Source {
        plane: (80, 40),
        chroma_plane: (40, 20),
        ..nv12((64, 32))
    };
    let convert = Convert::new(
        &source,
        Mode::Scaled,
        &target((32, 32)),
        Some(&adjustments),
        None,
    );
    assert_eq!(convert.sampled_at(0.0, 0.0), (16.0 / 80.0, 0.0));
    assert_eq!(convert.sampled_at(1.0, 1.0), (48.0 / 80.0, 32.0 / 40.0));
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-6);
    let luma = [16.5 / 80.0, 0.5 / 40.0, 47.5 / 80.0, 31.5 / 40.0];
    assert!(near(convert.luma_bounds, luma), "{:?}", convert.luma_bounds);
    let chroma = [17.0 / 80.0, 1.0 / 40.0, 47.0 / 80.0, 31.0 / 40.0];
    assert!(
        near(convert.chroma_bounds, chroma),
        "{:?}",
        convert.chroma_bounds
    );
    // Without adjustments, the whole picture.
    let whole = Convert::new(&source, Mode::Scaled, &target((32, 32)), None, None);
    assert_eq!(whole.sampled_at(1.0, 1.0), (64.0 / 80.0, 32.0 / 40.0));
}

/// R'G'B' goes to YCbCr and back by the same matrix's weights, white to
/// full luma and no chroma.
#[test]
fn takes_rgb_to_ycbcr_and_back_by_one_matrix() {
    for space in [Space::BT709, Space::BT2020NCL, Space::BT470BG, Space::FCC] {
        let weights = weights(space);
        let (there, back) = (rgb_to_ycbcr(weights), ycbcr_to_rgb(weights));
        assert!(close(by(there, [1.0; 3]), [1.0, 0.0, 0.0]), "{space:?}");
        for rgb in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.3, 0.6, 0.9],
        ] {
            assert!(close(by(back, by(there, rgb)), rgb), "{space:?} {rgb:?}");
        }
    }
}

/// The pass converts a frame as the CPU does for its encoding: HDR fitted
/// to SDR only where it's tagged BT.709, by the frame's own matrix;
/// Dolby Vision's IPT reshaped where that's asked for, into HDR10 where
/// its colors are kept; anything else, and IPT not reshaped, only scaled.
#[test]
fn converts_a_frame_as_the_cpu_does_for_its_encoding() {
    let pq = grey(TransferCharacteristic::SMPTE2084, Space::BT2020NCL, 0.5);
    let (mode, reshaping, peak) = Mode::of(&pq, false, false);
    assert_eq!(
        mode,
        Mode::ToSdr {
            transfer: Transfer::Pq,
            matrix: (0.2627, 0.0593)
        }
    );
    assert!(reshaping.is_none());
    assert_eq!(peak, ::hdr::peak_nits(&pq));
    let bt709_pq = grey(TransferCharacteristic::SMPTE2084, Space::BT709, 0.5);
    assert!(matches!(
        Mode::of(&bt709_pq, false, false).0,
        Mode::ToSdr {
            matrix: (0.2126, 0.0722),
            ..
        }
    ));
    let hlg = grey(TransferCharacteristic::ARIB_STD_B67, Space::BT2020NCL, 0.5);
    assert!(matches!(
        Mode::of(&hlg, false, false).0,
        Mode::ToSdr {
            transfer: Transfer::Hlg,
            ..
        }
    ));
    assert_eq!(Mode::of(&pq, true, true).0, Mode::Scaled);

    let ipt = rpu_frame([512, 512, 512]);
    let (mode, reshaping, peak) = Mode::of(&ipt, false, true);
    assert_eq!(mode, Mode::ReshapedToSdr);
    let reshaping = reshaping.expect("its reshaping");
    assert_eq!(peak, reshaping.peak_nits());
    assert_eq!(Mode::of(&ipt, true, true).0, Mode::ReshapedToHdr10);
    assert_eq!(Mode::of(&ipt, false, false).0, Mode::Scaled);

    let sdr = frame::Video::new(Pixel::NV12, 64, 32);
    let (mode, reshaping, peak) = Mode::of(&sdr, false, true);
    assert_eq!(mode, Mode::Scaled);
    assert!(reshaping.is_none() && peak.is_none());
}

/// A frame's own curves fit it only where it's fitted to SDR and they're
/// asked for; the curve asked for, fitted under SDR white to the video's
/// peak, always.
#[test]
fn fits_a_scene_by_its_own_curve_only_where_its_fitted_and_asked() {
    let mut frame = grey(TransferCharacteristic::SMPTE2084, Space::BT2020NCL, 0.5);
    let made = SceneCurve::new(500.0, 4000.0, [0.0, 0.0], &[0.5]).unwrap();
    assert!(made.attach(&mut frame));
    let peak = Some(4000.0);
    let fitted = Mode::of(&frame, false, false).0;
    let own = ToneMapping {
        own: true,
        curve: ToneCurve::Bt2390,
    };
    let by_scene = Tone::of(&frame, fitted, own, peak);
    let curve = SceneCurve::of(&frame).expect("an HDR10+ curve");
    assert_eq!(by_scene.scene, curve.params(REFERENCE_WHITE_NITS));
    assert!(by_scene.scene[0] > 0.0);
    assert_eq!(by_scene.shot, [0.0; SHOT_PARAMS]);
    assert_eq!(by_scene.curve, ToneCurve::Bt2390.params(1.0, peak));
    let not_own = ToneMapping { own: false, ..own };
    assert_eq!(
        Tone::of(&frame, fitted, not_own, peak).scene,
        [0.0; SCENE_PARAMS]
    );
    assert_eq!(
        Tone::of(&frame, Mode::Scaled, own, peak).scene,
        [0.0; SCENE_PARAMS]
    );
}

/// The pass reads luma and chroma in one plane or two, any depth from 8
/// bits to 16, in video range or full; frames otherwise laid out aren't
/// its.
#[test]
fn reads_luma_then_chroma_in_one_plane_or_two() {
    let read = |format: Pixel, range: Range| {
        let mut frame = frame::Video::new(format, 64, 32);
        frame.set_color_range(range);
        Source::of(&frame, &Layout::of(&frame).unwrap())
    };
    let nv12 = read(Pixel::NV12, Range::MPEG).unwrap();
    assert_eq!(
        (nv12.chroma, nv12.bits, nv12.full_range),
        (Chroma::Both, 8, false)
    );
    assert_eq!(nv12.per_texel(), 255.0);
    let p010 = read(Pixel::P010LE, Range::JPEG).unwrap();
    assert_eq!((p010.chroma, p010.bits, p010.shift), (Chroma::Both, 10, 6));
    assert!(p010.full_range);
    // A code's the top ten bits of its sixteen.
    assert_eq!(p010.per_texel(), 65535.0 / 64.0);
    let yuv = read(Pixel::YUV420P10LE, Range::MPEG).unwrap();
    assert_eq!((yuv.chroma, yuv.bits, yuv.shift), (Chroma::Each, 10, 0));
    assert_eq!((yuv.size, yuv.plane), ((64, 32), (64, 32)));
    let grey = read(Pixel::GRAY8, Range::MPEG).unwrap();
    assert_eq!(grey.chroma, Chroma::None);

    let frame = frame::Video::new(Pixel::YUV420P, 64, 32);
    let luma = Plane {
        width: 64,
        height: 32,
        channels: 1,
        bytes: 1,
        bits: 8,
        shift: 0,
        chroma: false,
    };
    let chroma = Plane {
        width: 32,
        height: 16,
        chroma: true,
        ..luma
    };
    let deeper = Plane {
        bytes: 2,
        bits: 16,
        ..chroma
    };
    for planes in [
        vec![luma, chroma, deeper],
        vec![luma, chroma, chroma, chroma],
        vec![Plane {
            channels: 2,
            ..luma
        }],
        vec![luma, chroma],
    ] {
        assert_eq!(Source::of(&frame, &Layout { planes }), None);
    }
}

/// Codes are read and written in their own levels: full range's or video
/// range's, at the source's depth and at the encoder's; the black around
/// a fitted picture is the encoder's.
#[test]
fn reads_and_writes_codes_in_their_own_levels() {
    let full = Source {
        full_range: true,
        ..nv12((64, 32))
    };
    let ten_bit = Target {
        ten_bit: true,
        picture: [8, 0, 48, 32],
        ..target((64, 32))
    };
    let convert = Convert::new(&full, Mode::Scaled, &ten_bit, None, None);
    assert_eq!(convert.levels, [0.0, 255.0, 128.0, 255.0]);
    assert_eq!(convert.out_levels, [64.0, 876.0, 512.0, 896.0]);
    assert_eq!(convert.out_most[0], 1023.0);
    assert_eq!(convert.kind, [0, 0, 1, 6]);
    assert_eq!(convert.picture, [8, 0, 56, 32]);
    assert_eq!(convert.drawn, [0; 4], "nothing blended in");
    let mut blending = convert;
    blending.blending((8, 0), [10, 4, 20, 8]);
    assert_eq!(
        (blending.frame, blending.drawn),
        ([64, 32, 8, 0], [10, 4, 20, 8])
    );
}
