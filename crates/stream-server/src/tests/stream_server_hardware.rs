//! Casts that re-encode, which need a hardware encoder.

use ffmpeg::ffi;
use ffmpeg_next as ffmpeg;

use super::tests::*;
use super::*;
use crate::testing::encodes_here;
use enhancement::testing::pq_media;

/// Dolby Vision in IPT, profile 20 here, shows green and purple without
/// its RPU, so a device it's repackaged for gets it reshaped: HDR10 for an
/// Apple TV 4K, which shows that, its master playlist saying PQ, SDR for
/// one that doesn't. The picture's left half is a skin tone, redder than
/// it is blue, and its right half green; their IPT taken for YCbCr would
/// be green and magenta.
#[test]
fn reshapes_dolby_visions_ipt_for_a_device() {
    use crate::Hdr;
    use ffmpeg_safe::Tags;
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let mut server = server();
    let apple_tv = Profile {
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
        ..hls(Segments::Fmp4)
    };
    for (profile, kind, hdr) in [
        (apple_tv, Segments::Fmp4, Some(Hdr::Hdr10)),
        (hls(Segments::Ts), Segments::Ts, None),
    ] {
        let cast = cast(&mut server, "clip-dv-ipt.mp4", profile);
        let plan = &cast.plan().video;
        assert!(
            matches!(plan, Some(VideoPlan::Encode { hdr: planned, .. }) if *planned == hdr),
            "{plan:?}"
        );
        let master = get(&cast.url()).text();
        assert_eq!(
            master.contains(",VIDEO-RANGE=PQ,"),
            hdr.is_some(),
            "{master}"
        );
        let frame = first_frame(&cast, kind);
        let tags = Tags::of_frame(&frame);
        if hdr.is_some() {
            assert_eq!(
                tags,
                Tags {
                    primaries: ffi::AVColorPrimaries::AVCOL_PRI_BT2020 as u32,
                    transfer: ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084 as u32,
                    space: ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL as u32,
                    range: ffi::AVColorRange::AVCOL_RANGE_MPEG as u32,
                }
            );
        } else {
            assert_eq!(tags, crate::hdr::tests::sdr_tags());
        }
        // Luma (0 to 1), and blue and red differences (-0.5 to 0.5),
        // mid-way down at `x`.
        let sample = |x: usize| {
            let y = frame.height() as usize / 2;
            [(0, x, y), (1, x / 2, y / 2), (2, x / 2, y / 2)].map(|(plane, x, y)| {
                let (data, stride) = ffmpeg_safe::plane(&frame, plane).unwrap();
                let at = stride * y;
                let (offset, range) = match plane {
                    0 => (64.0, 876.0),
                    _ => (512.0, 896.0),
                };
                if hdr.is_some() {
                    let data = &data[at + 2 * x..];
                    (f64::from(u16::from_le_bytes([data[0], data[1]])) - offset) / range
                } else {
                    (f64::from(data[at + x]) - offset / 4.0) / (range / 4.0)
                }
            })
        };
        // Worked out apart from this code, from the colors the halves were
        // made of, BT.709's (60, 40, 30) and (0, 50, 0) nits: through
        // BT.2087, ST 2084 and BT.2020's matrix for HDR10, through BT.1886
        // and BT.709's matrix for SDR, below where the curve rolls off.
        // SDR's 8 bits, at this size, take more of a step, more on some
        // machines: GitHub's virtual Mac's H.264 encoder is 7 codes off,
        // where BT.601's matrix would be 16, and IPT green and magenta.
        let (halves, close) = if hdr.is_some() {
            (
                [[0.4265, -0.0157, 0.012], [0.3967, -0.0839, -0.0382]],
                0.005,
            )
        } else {
            ([[0.524, -0.0394, 0.0494], [0.3989, -0.215, -0.2533]], 0.04)
        };
        let width = frame.width() as usize;
        for (x, want) in [width / 4, width * 3 / 4].into_iter().zip(halves) {
            let got = sample(x);
            assert!(
                want.iter().zip(got).all(|(a, b)| (a - b).abs() < close),
                "{hdr:?} at {x}: want {want:?}, got {got:?}"
            );
        }
    }
}

/// Dolby Vision profile 7 whose enhancement layer adds to its base layer
/// is cast composed, as the player shows it, where the base layer alone
/// would be copied: in HDR10, its luma a quarter higher, give or take the
/// enhancement layer's sixteenth, whether that's in a track of its own or
/// the video's; in SDR, fitted by BT.2390, a good deal brighter than the
/// base layer alone where that's near gray. (The picture's middle is a
/// blue past PQ's peak, which fitting darkens alike either way.)
#[test]
fn casts_dolby_vision_profile_7_composed() {
    use crate::Hdr;
    use enhancement::testing::{Layout, profile_7_media};

    if !(encodes_here(VideoCodec::Hevc, true) && encodes_here(VideoCodec::H264, false)) {
        return;
    }
    let mut server = server();
    let apple_tv = Profile {
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
        ..hls(Segments::Fmp4)
    };
    // The middle of a frame's luma, in 10-bit codes.
    let middle = |frame: &ffmpeg::frame::Video| {
        let (data, stride) = ffmpeg_safe::plane(frame, 0).unwrap();
        let at = stride * (frame.height() as usize / 2) + 2 * (frame.width() as usize / 2);
        i32::from(u16::from_le_bytes([data[at], data[at + 1]]))
    };
    // Where an SDR frame is near gray: its chroma within 20 codes of none.
    let grays = |frame: &ffmpeg::frame::Video| -> Vec<(usize, usize)> {
        let (blue, blue_stride) = ffmpeg_safe::plane(frame, 1).unwrap();
        let (red, red_stride) = ffmpeg_safe::plane(frame, 2).unwrap();
        let (width, height) = (frame.width() as usize, frame.height() as usize);
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let none = |code: u8| code.abs_diff(128) <= 20;
                none(blue[blue_stride * (y / 2) + x / 2]) && none(red[red_stride * (y / 2) + x / 2])
            })
            .collect()
    };
    // The mean of an SDR frame's luma at `at`, in 8-bit codes.
    let mean = |frame: &ffmpeg::frame::Video, at: &[(usize, usize)]| {
        let (data, stride) = ffmpeg_safe::plane(frame, 0).unwrap();
        let sum: usize = at
            .iter()
            .map(|&(x, y)| usize::from(data[stride * y + x]))
            .sum();
        i32::try_from(sum / at.len()).unwrap()
    };
    for (profile, kind) in [
        (apple_tv, Segments::Fmp4),
        (hls(Segments::Ts), Segments::Ts),
    ] {
        let cast = |path| CastRequest {
            tone: ::hdr::ToneMapping {
                own: false,
                ..::hdr::ToneMapping::default()
            },
            ..CastRequest::new(Source::File(path), profile.clone())
        };
        let alone = server.add(cast(pq_media()), LOCALHOST).unwrap();
        assert!(!alone.plan().composes());
        let alone = first_frame(&alone, kind);
        let gray = match kind {
            Segments::Fmp4 => Vec::new(),
            Segments::Ts => grays(&alone),
        };
        assert!(
            kind == Segments::Fmp4 || gray.len() > 1000,
            "{} gray",
            gray.len()
        );
        let luma = |frame: &ffmpeg::frame::Video| match kind {
            Segments::Fmp4 => middle(frame),
            Segments::Ts => mean(frame, &gray),
        };
        let base = luma(&alone);
        for layout in [Layout::TwoTracks, Layout::OneTrack] {
            let what = format!("{kind:?}, {layout:?}");
            let composed = server
                .add(cast(profile_7_media(layout)), LOCALHOST)
                .unwrap();
            assert!(composed.plan().composes(), "{what}: {:?}", composed.plan());
            let raised = luma(&first_frame(&composed, kind)) - base;
            let enough = match kind {
                Segments::Fmp4 => 256 - 40..=256 + 40,
                Segments::Ts => 48..=255,
            };
            assert!(
                enough.contains(&raised),
                "{what}: raised {raised} from {base}"
            );
        }
    }
}

/// To a TV without HDR, a picture goes as the colors picked say: tone mapped
/// where they're HDR, whatever its label, and as it is where they're SDR.
#[test]
fn a_tv_without_hdr_gets_the_picture_as_the_colors_picked() {
    use crate::Adjustments;
    use ::hdr::ColorFormat;
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let mut server = server();
    // The mean luma of the first picture sent, in 8-bit codes.
    let mut sent = |path: &std::path::Path, colors: Option<ColorFormat>| {
        let request = CastRequest {
            adjustments: Some(Adjustments {
                colors,
                ..Adjustments::default()
            }),
            ..CastRequest::new(Source::File(path.to_owned()), hls(Segments::Ts))
        };
        let cast = server.add(request, LOCALHOST).unwrap();
        let frame = first_frame(&cast, Segments::Ts);
        assert_eq!(
            ffmpeg_safe::Tags::of_frame(&frame),
            crate::hdr::tests::sdr_tags()
        );
        let (data, stride) = ffmpeg_safe::plane(&frame, 0).unwrap();
        let (width, height) = (frame.width() as usize, frame.height() as usize);
        let sum: usize = (0..height)
            .flat_map(|y| &data[stride * y..][..width])
            .map(|&code| usize::from(code))
            .sum();
        i32::try_from(sum / (width * height)).unwrap()
    };
    for (name, file, hdr) in [
        ("PQ", pq_media(), true),
        ("SDR", fixture("clip.mp4"), false),
    ] {
        let labeled = sent(&file, None);
        let [as_sdr, as_hdr10] =
            [ColorFormat::Sdr, ColorFormat::Hdr10].map(|colors| sent(&file, Some(colors)));
        let (same, other) = if hdr {
            (as_hdr10, as_sdr)
        } else {
            (as_sdr, as_hdr10)
        };
        assert!(
            same.abs_diff(labeled) <= 1,
            "{name}: {same}, not {labeled} as its label says"
        );
        assert!(
            other.abs_diff(labeled) > 10,
            "{name}: {other}, near {labeled} as its label says"
        );
    }
}

#[test]
fn re_encodes_video_it_would_copy_to_draw_bitmap_subtitles_in() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let mut server = server();
    for profile in [Profile::default(), hls(Segments::Ts)] {
        let drawn = dvd_cast(&mut server, profile.clone(), true);
        assert_eq!(drawn.plan().delivery, Delivery::Hls(Segments::Ts));
        assert!(matches!(drawn.plan().video, Some(VideoPlan::Encode { .. })));
        assert_eq!(drawn.plan().subtitles, Some(SubtitleSource::Track(2)));
        assert_eq!(
            drawn.drawn_subtitles(Some(&SubtitleSource::Track(2))),
            Some(SubtitleSource::Track(2))
        );
        assert_eq!(drawn.drawn_subtitles(None), None);
        // Bitmap subtitles have no text to serve beside it.
        assert_eq!(drawn.webvtt_url(), None);
        assert_eq!(get(&sibling(&drawn.url(), "subs.vtt")).status, 404);

        // Without them it's copied, and served again with them.
        let plain = dvd_cast(&mut server, profile, false);
        assert!(matches!(plain.plan().video, Some(VideoPlan::Copy { .. })));
        assert_eq!(plain.plan().subtitles, None);
        assert_eq!(
            plain.drawn_subtitles(Some(&SubtitleSource::Track(2))),
            Some(SubtitleSource::Track(2))
        );
        assert_eq!(plain.drawn_subtitles(None), None);
    }
}
