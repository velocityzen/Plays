//! Casts that re-encode, which need a hardware encoder.

use ffmpeg::ffi;
use ffmpeg_next as ffmpeg;

use super::tests::*;
use super::*;
use crate::testing::encodes_here;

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
    let server = server();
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
        let cast = cast(&server, "clip-dv-ipt.mp4", profile);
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

#[test]
fn re_encodes_video_it_would_copy_to_draw_bitmap_subtitles_in() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let server = server();
    for profile in [Profile::default(), hls(Segments::Ts)] {
        let drawn = dvd_cast(&server, profile.clone(), true);
        assert_eq!(drawn.plan().delivery, Delivery::Hls(Segments::Ts));
        assert!(matches!(drawn.plan().video, Some(VideoPlan::Encode { .. })));
        assert_eq!(drawn.plan().subtitles, Some(SubtitleSource::Track(2)));
        assert_eq!(
            drawn.draws(Some(&SubtitleSource::Track(2))),
            Some(SubtitleSource::Track(2))
        );
        assert_eq!(drawn.draws(None), None);
        // Bitmap subtitles have no text to serve beside it.
        assert_eq!(drawn.webvtt_url(), None);
        assert_eq!(get(&sibling(&drawn.url(), "subs.vtt")).status, 404);

        // Without them it's copied, and served again with them.
        let plain = dvd_cast(&server, profile, false);
        assert!(matches!(plain.plan().video, Some(VideoPlan::Copy { .. })));
        assert_eq!(plain.plan().subtitles, None);
        assert_eq!(
            plain.draws(Some(&SubtitleSource::Track(2))),
            Some(SubtitleSource::Track(2))
        );
        assert_eq!(plain.draws(None), None);
    }
}
