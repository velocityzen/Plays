use ::hdr::testing::{
    Block, NEUTRAL, attach_hdr10, attach_hdr10_plus, attach_rpu_blocks, level2, profile5,
};
use ::hdr::{PQ_C1, PQ_C2, PQ_C3, PQ_M1, PQ_M2};
use ::hdr::{Primaries, ShotCurve, Trim};

use super::*;

/// A flat grey 64 × 32 10-bit picture in limited range, its luma `signal`
/// (0 to 1), tagged BT.2020 with `transfer` and `space`.
pub(crate) fn grey(
    transfer: color::TransferCharacteristic,
    space: color::Space,
    signal: f64,
) -> frame::Video {
    flat(transfer, space, [signal, 0.0, 0.0])
}

/// A 64 × 32 10-bit picture in limited range of one color all over: its
/// luma (0 to 1), and blue and red differences (-0.5 to 0.5), tagged
/// BT.2020 with `transfer` and `space`.
fn flat(
    transfer: color::TransferCharacteristic,
    space: color::Space,
    [y, cb, cr]: [f64; 3],
) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 64, 32);
    frame.set_color_primaries(color::Primaries::BT2020);
    frame.set_color_transfer_characteristic(transfer);
    frame.set_color_space(space);
    frame.set_color_range(color::Range::MPEG);
    let code = |value: f64, offset: f64, range: f64| (offset + value * range).round() as u16;
    for (plane, value) in [
        (0, code(y, 64.0, 876.0)),
        (1, code(cb, 512.0, 896.0)),
        (2, code(cr, 512.0, 896.0)),
    ] {
        let (width, rows) = (
            frame.plane_width(plane) as usize,
            frame.plane_height(plane) as usize,
        );
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride).take(rows) {
            for sample in row[..width * 2].as_chunks_mut::<2>().0 {
                *sample = value.to_le_bytes();
            }
        }
    }
    frame
}

/// The luma in the middle of an NV12 or P010 frame, 0 to 1 over limited
/// range.
pub(crate) fn luma(frame: &frame::Video) -> f64 {
    let (data, stride) = ffmpeg_safe::plane(frame, 0).unwrap();
    let row = stride * (frame.height() as usize / 2);
    match frame.format() {
        Pixel::NV12 => (f64::from(data[row + frame.width() as usize / 2]) - 16.0) / 219.0,
        _ => {
            let at = row + frame.width() as usize;
            (f64::from(u16::from_le_bytes([data[at], data[at + 1]]) >> 6) - 64.0) / 876.0
        }
    }
}

/// The luma, and blue and red differences, in the middle of an NV12 or
/// P010 frame, as `flat` takes them.
fn ycbcr(frame: &frame::Video) -> [f64; 3] {
    let (x, y) = (frame.width() as usize / 2, frame.height() as usize / 2);
    let (data, stride) = ffmpeg_safe::plane(frame, 1).unwrap();
    let (luma, chroma) = (luma(frame), stride * (y / 2));
    let [cb, cr] = match frame.format() {
        Pixel::NV12 => [0, 1].map(|i| (f64::from(data[chroma + x + i]) - 128.0) / 224.0),
        _ => [0, 2].map(|i| {
            let at = chroma + 2 * x + i;
            (f64::from(u16::from_le_bytes([data[at], data[at + 1]]) >> 6) - 512.0) / 896.0
        }),
    };
    [luma, cb, cr]
}

/// BT.709's tags, in limited range.
pub(crate) fn sdr_tags() -> Tags {
    Tags {
        primaries: ffi::AVColorPrimaries::AVCOL_PRI_BT709 as u32,
        transfer: ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709 as u32,
        space: ffi::AVColorSpace::AVCOL_SPC_BT709 as u32,
        range: ffi::AVColorRange::AVCOL_RANGE_MPEG as u32,
    }
}

/// PQ's code for `nits`.
pub(crate) fn pq(nits: f64) -> f64 {
    let (m1, m2) = (f64::from(PQ_M1), f64::from(PQ_M2));
    let (c1, c2, c3) = (f64::from(PQ_C1), f64::from(PQ_C2), f64::from(PQ_C3));
    let y = (nits / 10000.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// `from` fitted to SDR in 32 × 16 `format`.
fn fitted(from: &frame::Video, format: Pixel) -> frame::Video {
    let transfer = transfer(from).expect("HDR");
    let mut to = frame::Video::new(format, 32, 16);
    Converter::default()
        .run(from, Conversion::ToSdr(transfer), [0; 4], &mut to)
        .unwrap();
    to
}

/// SDR's light, 0 to 1, of a luma a TV shows (BT.1886).
fn shown(luma: f64) -> f64 {
    luma.max(0.0).powf(f64::from(TV_GAMMA))
}

/// HDR's reference white is SDR's white, nearly: a little under it, as
/// BT.2390 rolls off light near the screen's peak. Its codes taken for
/// BT.709's, as they were, show a dim grey.
#[test]
fn shows_hdr_reference_white_nearly_as_sdr_white() {
    let pq_white = grey(
        color::TransferCharacteristic::SMPTE2084,
        color::Space::BT2020NCL,
        pq(203.0),
    );
    // 75% HLG is reference white too.
    let hlg_white = grey(
        color::TransferCharacteristic::ARIB_STD_B67,
        color::Space::BT2020NCL,
        0.75,
    );
    for format in [Pixel::NV12, Pixel::P010LE] {
        for white in [&pq_white, &hlg_white] {
            let fitted = fitted(white, format);
            let light = shown(luma(&fitted));
            assert!((0.75..0.95).contains(&light), "{format:?}: {light}");
            assert!(shown(luma(&fitted)) > 2.5 * shown(0.58), "{format:?}");
            // Grey stays grey.
            let (data, stride) = ffmpeg_safe::plane(&fitted, 1).unwrap();
            let chroma = data[stride * 4 + 8];
            if format == Pixel::NV12 {
                assert!(chroma.abs_diff(128) <= 1, "{chroma}");
            }
        }
    }
    assert_eq!(Tags::of_frame(&fitted(&pq_white, Pixel::NV12)), sdr_tags());
}

/// HDR10 grey at `nits`.
fn grey_at(nits: f64) -> frame::Video {
    grey(
        color::TransferCharacteristic::SMPTE2084,
        color::Space::BT2020NCL,
        pq(nits),
    )
}

/// Light under the knee is shown as bright as it was mastered: 100 nits is
/// half of SDR's white. A highlight at the video's peak is white, and one
/// that peaks higher is rolled off further.
#[test]
fn fits_highlights_by_the_videos_peak() {
    let half = shown(luma(&fitted(&grey_at(100.0), Pixel::P010LE)));
    assert!((half - 100.0 / 203.0).abs() < 0.02, "{half}");

    let mut peak = grey_at(1000.0);
    attach_hdr10(&mut peak, Some(1000), None);
    let white = shown(luma(&fitted(&peak, Pixel::P010LE)));
    assert!(white > 0.98, "{white}");
    let mut brighter = grey_at(600.0);
    attach_hdr10(&mut brighter, Some(1000), None);
    let mut brightest = grey_at(600.0);
    attach_hdr10(&mut brightest, Some(4000), None);
    let (rolled, more) = (
        shown(luma(&fitted(&brighter, Pixel::P010LE))),
        shown(luma(&fitted(&brightest, Pixel::P010LE))),
    );
    assert!(more < rolled && rolled < white, "{more} {rolled} {white}");
}

/// A scene HDR10+ says peaks under its video is fitted as a video of that
/// peak is: rolled off less.
#[test]
fn fits_a_scene_by_its_hdr10_plus_peak() {
    let shown_at = |max_cll, maxscl: Option<[i32; 3]>| {
        let mut frame = grey_at(600.0);
        attach_hdr10(&mut frame, Some(max_cll), None);
        if let Some(maxscl) = maxscl {
            attach_hdr10_plus(&mut frame, maxscl);
        }
        shown(luma(&fitted(&frame, Pixel::P010LE)))
    };
    let scene = shown_at(4000, Some([10_000, 8_000, 5_000]));
    assert_eq!(scene, shown_at(1000, None));
    let video = shown_at(4000, None);
    assert!(video < scene, "{video} {scene}");
}

/// HDR10 whose HDR10+ gives a curve for its scene follows it where the
/// cast asks, rather than Plays' curve to its peak: here a straight line
/// to the scene's peak, far under Plays'.
#[test]
fn fits_a_scene_by_its_hdr10_plus_curve_where_asked() {
    let mut frame = grey_at(600.0);
    let curve = ::hdr::SceneCurve::new(500.0, 4000.0, [0.0, 0.0], &[0.5]).unwrap();
    assert!(curve.attach(&mut frame));
    let run = |own| {
        let mut to = frame::Video::new(Pixel::P010LE, 32, 16);
        let mut converter = Converter::default();
        converter.set_tone(::hdr::ToneMapping {
            own,
            curve: ::hdr::ToneCurve::default(),
        });
        converter
            .run(&frame, Conversion::ToSdr(Transfer::Pq), [0; 4], &mut to)
            .unwrap();
        shown(luma(&to))
    };
    let light = run(true);
    assert!((light - 600.0 / 4000.0).abs() < 0.01, "{light}");
    let by_peak = run(false);
    assert!(by_peak > 0.8, "{by_peak}");
}

/// A shot of Dolby Vision mastered at 1000 nits, averaging 100, with its
/// colorist's trims for a 100-nit display darkening it: slope 0.8, power
/// 1.1.
fn darkened_shot() -> ([u16; 3], Trim) {
    let trim = Trim::new(2081, [1229, 2048, 2458, 2048, 2048]);
    ([0, 2081, 3079], trim)
}

/// Dolby Vision fitted to SDR follows its curve for the shot, trimmed as
/// its colorist trimmed it for a 100-nit display, where the cast asks:
/// HDR10's base layer and IPT reshaped alike. Not asked, it's fitted by
/// tone curve to its peak, as before.
#[test]
fn fits_dolby_vision_by_its_shots_curve_and_trims_where_asked() {
    let (level1, trim) = darkened_shot();
    let curve = ShotCurve::new(level1, [2048; 3], 3079, &[trim]);
    let run = |from: &frame::Video, conversion, asked| {
        let mut to = frame::Video::new(Pixel::P010LE, 32, 16);
        let mut converter = Converter::default();
        converter.set_tone(::hdr::ToneMapping {
            own: asked,
            curve: ::hdr::ToneCurve::default(),
        });
        converter.run(from, conversion, [0; 4], &mut to).unwrap();
        shown(luma(&to))
    };

    let mut hdr10 = grey_at(600.0);
    assert!(curve.attach(&mut hdr10));
    let want = f64::from(
        curve
            .fitted(100.0, Primaries::Bt709)
            .light((600.0 / 203.0) as f32),
    );
    let pq = Conversion::ToSdr(Transfer::Pq);
    let (followed, not) = (run(&hdr10, pq, true), run(&hdr10, pq, false));
    assert!((followed - want).abs() < 0.02, "{followed} {want}");
    assert!(not - followed > 0.2, "{not} {followed}");

    let neutral = (NEUTRAL * 1024.0).round() as u16;
    let [min_pq, avg_pq, max_pq] = level1;
    let ipt = rpu_frame_with(
        [833, neutral, neutral],
        &[
            Block::L1(ffmpeg_safe::sys::DmLevel1 {
                min_pq,
                max_pq,
                avg_pq,
            }),
            level2(trim.target, trim.codes),
        ],
    );
    let reshaping = Reshaping::of(&ipt).unwrap();
    let reshaped = Conversion::Reshaped {
        reshaping: &reshaping,
        hdr10: false,
    };
    let want = f64::from(curve.fitted(100.0, Primaries::Bt709).light(1.0));
    let (followed, not) = (run(&ipt, reshaped, true), run(&ipt, reshaped, false));
    assert!((followed - want).abs() < 0.02, "{followed} {want}");
    assert!(not - followed > 0.2, "{not} {followed}");
}

/// HLG's half signal is a twelfth of its peak's scene light, shown on a
/// 1000-nit display as about 51 nits, a quarter of SDR's white.
#[test]
fn shows_hlg_grey_as_its_display_would() {
    let grey = grey(
        color::TransferCharacteristic::ARIB_STD_B67,
        color::Space::BT2020NCL,
        0.5,
    );
    let light = shown(luma(&fitted(&grey, Pixel::P010LE)));
    assert!((light - 50.7 / 203.0).abs() < 0.02, "{light}");
}

#[test]
fn reads_hdr_by_its_transfer_in_any_matrix_but_ipt() {
    use color::{Space, TransferCharacteristic as Trc};
    let of = |trc, space| transfer(&grey(trc, space, 0.5));
    assert_eq!(of(Trc::SMPTE2084, Space::BT2020NCL), Some(Transfer::Pq));
    assert_eq!(of(Trc::ARIB_STD_B67, Space::BT2020NCL), Some(Transfer::Hlg));
    assert_eq!(of(Trc::SMPTE2084, Space::Unspecified), Some(Transfer::Pq));
    // Tagged with another matrix, as the player still takes it for HDR.
    assert_eq!(of(Trc::SMPTE2084, Space::BT709), Some(Transfer::Pq));
    assert_eq!(of(Trc::ARIB_STD_B67, Space::SMPTE170M), Some(Transfer::Hlg));
    assert_eq!(of(Trc::BT709, Space::BT2020NCL), None);
    assert_eq!(of(Trc::BT2020_10, Space::BT2020NCL), None);
    // IPT, as Dolby Vision's profile 20 is tagged, isn't YCbCr to fit.
    let mut ipt = grey(Trc::SMPTE2084, Space::BT2020NCL, 0.5);
    // SAFETY: the frame is ours, and IPT-C2 a value FFmpeg names.
    unsafe { (*ipt.as_mut_ptr()).colorspace = ffi::AVColorSpace::AVCOL_SPC_IPT_C2 };
    assert_eq!(transfer(&ipt), None);
}

/// A 64 × 32 profile 5 frame, 10-bit in full range as such a picture is,
/// of one color all over: its luma and chroma `codes`, with `profile5`'s
/// RPU as side data.
pub(crate) fn rpu_frame(codes: [u16; 3]) -> frame::Video {
    rpu_frame_with(codes, &[])
}

/// As `rpu_frame`, its RPU with these extension blocks.
pub(crate) fn rpu_frame_with(codes: [u16; 3], blocks: &[Block]) -> frame::Video {
    let (header, mapping, color) = profile5();
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 64, 32);
    frame.set_color_range(color::Range::JPEG);
    for (plane, code) in codes.into_iter().enumerate() {
        let (width, rows) = (
            frame.plane_width(plane) as usize,
            frame.plane_height(plane) as usize,
        );
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride).take(rows) {
            for sample in row[..width * 2].as_chunks_mut::<2>().0 {
                *sample = code.to_le_bytes();
            }
        }
    }
    attach_rpu_blocks(&mut frame, &header, &mapping, &color, blocks);
    frame
}

/// Dolby Vision's IPT at HDR's reference white: its chroma neutral, its
/// luma code the one this frame's curve reshapes to PQ's code for 203
/// nits.
fn ipt_white() -> frame::Video {
    let neutral = (NEUTRAL * 1024.0).round() as u16;
    rpu_frame([833, neutral, neutral])
}

/// Reshaped into HDR10, IPT keeps its light: reference white has PQ's code
/// for 203 nits, grey and in BT.2020. Fitted to SDR instead, it's as HDR10's
/// reference white is, nearly SDR's white, by the same peak: the 1000 nits
/// its RPU says it was mastered at.
#[test]
fn reshapes_ipt_into_hdr10_as_it_was_mastered_or_fits_it_to_sdr() {
    let white = ipt_white();
    let reshaping = Reshaping::of(&white).unwrap();
    let converted = |format, hdr10| {
        let mut to = frame::Video::new(format, 32, 16);
        Converter::default()
            .run(
                &white,
                Conversion::Reshaped {
                    reshaping: &reshaping,
                    hdr10,
                },
                [0; 4],
                &mut to,
            )
            .unwrap();
        to
    };

    let hdr10 = converted(Pixel::P010LE, true);
    assert!((luma(&hdr10) - pq(203.0)).abs() < 0.003, "{}", luma(&hdr10));
    let (data, stride) = ffmpeg_safe::plane(&hdr10, 1).unwrap();
    let chroma = &data[stride * 4 + 16..][..4];
    for sample in [[chroma[0], chroma[1]], [chroma[2], chroma[3]]] {
        let code = u16::from_le_bytes(sample) >> 6;
        assert!(code.abs_diff(512) <= 1, "{code}");
    }
    assert_eq!(
        Tags::of_frame(&hdr10),
        Tags {
            primaries: ffi::AVColorPrimaries::AVCOL_PRI_BT2020 as u32,
            transfer: ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084 as u32,
            space: ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL as u32,
            range: ffi::AVColorRange::AVCOL_RANGE_MPEG as u32,
        }
    );

    let mut hdr10_white = grey(
        color::TransferCharacteristic::SMPTE2084,
        color::Space::BT2020NCL,
        pq(203.0),
    );
    attach_hdr10(&mut hdr10_white, Some(1000), None);
    for format in [Pixel::NV12, Pixel::P010LE] {
        let sdr = converted(format, false);
        let as_hdr10 = fitted(&hdr10_white, format);
        assert!(
            (shown(luma(&sdr)) - shown(luma(&as_hdr10))).abs() < 0.02,
            "{format:?}: {} {}",
            luma(&sdr),
            luma(&as_hdr10)
        );
        assert_eq!(Tags::of_frame(&sdr), sdr_tags());
    }
}

/// Each of `frame`'s rows in `plane`, its first `bytes`.
fn rows_of(frame: &frame::Video, plane: usize, bytes: usize) -> Vec<Vec<u8>> {
    let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
    data.chunks(stride)
        .take(frame.height() as usize)
        .map(|row| row[..bytes].to_vec())
        .collect()
}

/// Each row of a frame is converted from its own rows, to its last pixel,
/// as the hdr crate's rows convert one alone: fitted to SDR, or Dolby
/// Vision's reshaped into SDR or HDR10. Its rows differ, and a row's
/// pixels are a block and a short one, its stride longer still.
#[test]
fn converts_each_row_from_its_own_to_its_last_pixel() {
    let (width, height) = (13, 5);
    let reshaping = ::hdr::testing::reshaping();
    let mut mapper = TvMapper::new();
    mapper.set_tone_curve(::hdr::ToneCurve::default());
    mapper.set_peak(Some(1000.0));
    for conversion in [
        Conversion::ToSdr(Transfer::Pq),
        Conversion::ToSdr(Transfer::Hlg),
        Conversion::Reshaped {
            reshaping: &reshaping,
            hdr10: false,
        },
        Conversion::Reshaped {
            reshaping: &reshaping,
            hdr10: true,
        },
    ] {
        let mut converter = Converter::with_ramps(width, height);
        let width = width as usize;
        let rgb = rows_of(&converter.rgb, 0, width * 6);
        let planes = [0, 1, 2].map(|plane| rows_of(&converter.planes, plane, width * 2));
        assert_ne!(rgb[0], rgb[1]);
        assert_ne!(planes[0][0], planes[0][1]);

        converter.convert(conversion, Some(1000.0));
        for (y, (got, mut want)) in rows_of(&converter.rgb, 0, width * 6)
            .into_iter()
            .zip(rgb)
            .enumerate()
        {
            match conversion {
                Conversion::ToSdr(transfer) => mapper.row(transfer, y, &mut want),
                Conversion::Reshaped { reshaping, hdr10 } => {
                    let rows = planes.each_ref().map(|plane| &plane[y][..]);
                    if hdr10 {
                        mapper.reshaped_hdr10_row(reshaping, rows, &mut want);
                    } else {
                        mapper.reshaped_row(reshaping, y, rows, &mut want);
                    }
                }
            }
            assert_eq!(got, want, "row {y}");
        }
    }
}

/// A shot's tone detail is worked out on the picture as it was scaled,
/// before its rows are converted, as the hdr crate's mapper works it out:
/// fitted to SDR, or Dolby Vision's reshaped into SDR. Into HDR10, which
/// isn't fitted, there is none. Without it, the rows would differ where
/// the picture's ramps start again.
#[test]
fn works_out_a_shots_tone_detail_on_the_picture_as_it_was_scaled() {
    let (width, height) = (24, 9);
    let reshaping = ::hdr::testing::reshaping();
    let trim = Trim {
        tone_detail: 4095,
        ..Trim::new(2081, [2048; 5])
    };
    let shot = ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim]);
    for (what, conversion, detailed) in [
        ("PQ", Conversion::ToSdr(Transfer::Pq), true),
        (
            "IPT into SDR",
            Conversion::Reshaped {
                reshaping: &reshaping,
                hdr10: false,
            },
            true,
        ),
        (
            "IPT into HDR10",
            Conversion::Reshaped {
                reshaping: &reshaping,
                hdr10: true,
            },
            false,
        ),
    ] {
        let mut converter = Converter::with_ramps(width, height);
        converter.mapper.set_shot_curve(Some(&shot));
        let (width, height) = (width as usize, height as usize);
        let rgb = rows_of(&converter.rgb, 0, width * 6);
        let planes = [0, 1, 2].map(|plane| rows_of(&converter.planes, plane, width * 2));
        converter.convert(conversion, Some(1000.0));
        let got = rows_of(&converter.rgb, 0, width * 6);

        let mut mapper = TvMapper::new();
        mapper.set_tone_curve(::hdr::ToneCurve::default());
        mapper.set_peak(Some(1000.0));
        mapper.set_shot_curve(Some(&shot));
        let lines = |y: usize| planes.each_ref().map(|plane| &plane[y][..]);
        let converted = |mapper: &TvMapper| -> Vec<Vec<u8>> {
            let mut rows = rgb.clone();
            for (y, row) in rows.iter_mut().enumerate() {
                match conversion {
                    Conversion::ToSdr(transfer) => mapper.row(transfer, y, row),
                    Conversion::Reshaped { reshaping, hdr10 } => {
                        if hdr10 {
                            mapper.reshaped_hdr10_row(reshaping, lines(y), row);
                        } else {
                            mapper.reshaped_row(reshaping, y, lines(y), row);
                        }
                    }
                }
            }
            rows
        };
        let without = converted(&mapper);
        match conversion {
            Conversion::ToSdr(transfer) => {
                mapper.ready_detail(transfer, width, height, |y| &rgb[y][..]);
            }
            Conversion::Reshaped { reshaping, .. } => {
                mapper.ready_reshaped_detail(reshaping, width, height, lines);
            }
        }
        let with = converted(&mapper);
        if detailed {
            assert_eq!(got, with, "{what}");
            assert_ne!(got, without, "{what}");
        } else {
            assert_eq!(got, without, "{what}");
        }
    }
}

/// HDR10's colors are read by BT.2020's matrix, not BT.601's that swscale
/// takes untagged YCbCr in, and coded by BT.709's: its code for BT.709's
/// (30, 60, 15) nits is SDR's for the same color, below where the curve
/// rolls off. Worked out apart from this code, through BT.2087, ST 2084
/// and BT.2020's matrix to 10-bit codes, then back and through BT.1886 and
/// BT.709's.
#[test]
fn fits_hdr10s_colors_by_their_matrices() {
    let color = flat(
        color::TransferCharacteristic::SMPTE2084,
        color::Space::BT2020NCL,
        [0.4384, -0.0446, -0.0145],
    );
    for (format, close) in [(Pixel::P010LE, 0.008), (Pixel::NV12, 0.01)] {
        let got = ycbcr(&fitted(&color, format));
        let want = [0.5511, -0.1141, -0.0658];
        assert!(
            want.iter().zip(got).all(|(a, b)| (a - b).abs() < close),
            "{format:?}: want {want:?}, got {got:?}"
        );
    }
}

/// HDR coded in another matrix than BT.2020's is decoded by its own, as
/// the player decodes it: a color coded in each comes out as it does coded
/// in BT.2020's.
#[test]
fn fits_hdr_by_the_matrix_its_coded_in() {
    // Nonlinear R'G'B' coded as luma and differences by (Kr, Kb).
    let coded = |(kr, kb): (f64, f64)| {
        let [r, g, b] = [0.55, 0.45, 0.3];
        let y = kr * r + (1.0 - kr - kb) * g + kb * b;
        [
            y,
            (b - y) / (2.0 * (1.0 - kb)),
            (r - y) / (2.0 * (1.0 - kr)),
        ]
    };
    let pq = color::TransferCharacteristic::SMPTE2084;
    let want = ycbcr(&fitted(
        &flat(pq, color::Space::BT2020NCL, coded((0.2627, 0.0593))),
        Pixel::P010LE,
    ));
    for (space, weights) in [
        (color::Space::BT709, (0.2126, 0.0722)),
        (color::Space::SMPTE170M, (0.299, 0.114)),
        (color::Space::BT470BG, (0.299, 0.114)),
        (color::Space::FCC, (0.30, 0.11)),
        (color::Space::SMPTE240M, (0.212, 0.087)),
        (color::Space::BT2020CL, (0.2627, 0.0593)),
    ] {
        let got = ycbcr(&fitted(&flat(pq, space, coded(weights)), Pixel::P010LE));
        assert!(
            want.iter().zip(got).all(|(a, b)| (a - b).abs() < 0.004),
            "{space:?}: want {want:?}, got {got:?}"
        );
    }
    // Said nothing of, it's BT.2020's.
    let unsaid = flat(pq, color::Space::Unspecified, coded((0.2627, 0.0593)));
    let got = ycbcr(&fitted(&unsaid, Pixel::P010LE));
    assert!(
        want.iter().zip(got).all(|(a, b)| (a - b).abs() < 0.004),
        "{got:?}"
    );
}

/// One red coded in each of the primaries HDR can say it has: 80, 20 and
/// 10 nits of BT.709's, in PQ with BT.2020's matrix, worked out apart from
/// this code.
pub(crate) const REDS: [(color::Primaries, [f64; 3]); 4] = [
    (color::Primaries::BT2020, [0.3906, -0.0405, 0.0424]),
    (color::Primaries::Unspecified, [0.3906, -0.0405, 0.0424]),
    (color::Primaries::SMPTE432, [0.3902, -0.0406, 0.0554]),
    (color::Primaries::BT709, [0.3875, -0.0466, 0.0667]),
];

/// The red of `REDS` coded as `coded` and tagged with `primaries`.
pub(crate) fn red(primaries: color::Primaries, coded: [f64; 3]) -> frame::Video {
    let pq = color::TransferCharacteristic::SMPTE2084;
    let mut frame = flat(pq, color::Space::BT2020NCL, coded);
    frame.set_color_primaries(primaries);
    frame
}

/// HDR is fitted to SDR from the primaries it says it has, BT.2020's where
/// it says none, by one converter: a red coded in each comes out the same.
#[test]
fn fits_hdr_from_the_primaries_it_says() {
    let mut converter = Converter::default();
    // Coded for BT.1886 in BT.709's matrix.
    let [r, g, b] = [80.0, 20.0, 10.0f64].map(|nits| (nits / 203.0).powf(1.0 / 2.4));
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let want = [y, (b - y) / 1.8556, (r - y) / 1.5748];
    for (primaries, coded) in REDS {
        let mut made = frame::Video::new(Pixel::P010LE, 64, 32);
        let conversion = Conversion::ToSdr(Transfer::Pq);
        converter
            .run(&red(primaries, coded), conversion, [0; 4], &mut made)
            .unwrap();
        let got = ycbcr(&made);
        assert!(
            want.iter().zip(got).all(|(a, b)| (a - b).abs() < 0.006),
            "{primaries:?}: want {want:?}, got {got:?}"
        );
    }
}
