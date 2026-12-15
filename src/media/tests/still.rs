use std::sync::Arc;

use ffmpeg::util::color;

use super::*;

#[cfg(target_os = "macos")]
#[path = "still+macos.rs"]
mod macos;

/// R'G'B' (0 to 255) of 8-bit Y'CbCr samples by the matrix with the luma
/// weights `(kr, kb)`, in full range or not.
fn rgb((y, cb, cr): (f64, f64, f64), (kr, kb): (f64, f64), full_range: bool) -> [f64; 3] {
    let (y, chroma) = if full_range {
        (y, 1.0)
    } else {
        ((y - 16.0) * 255.0 / 219.0, 255.0 / 224.0)
    };
    let (cb, cr) = ((cb - 128.0) * chroma, (cr - 128.0) * chroma);
    let kg = 1.0 - kr - kb;
    [
        y + 2.0 * (1.0 - kr) * cr,
        y - 2.0 * kb * (1.0 - kb) / kg * cb - 2.0 * kr * (1.0 - kr) / kg * cr,
        y + 2.0 * (1.0 - kb) * cb,
    ]
}

/// The pixel in the middle of `still`, 0 to 255.
fn middle(still: &Still) -> [f64; 3] {
    let at = (still.height / 2 * still.width + still.width / 2) as usize;
    still.pixels[at].map(|c| f64::from(c) / 257.0)
}

#[test]
fn a_picture_in_memory_is_kept_as_it_shows() {
    let bgra = [
        [10, 20, 30, 255],
        [40, 50, 60, 255],
        [70, 80, 90, 255],
        [1, 2, 3, 255],
    ];
    let buffer = image::RgbaImage::from_raw(2, 2, bgra.concat()).unwrap();
    let image = RenderImage::new(vec![image::Frame::new(buffer)]);
    let still = shown(&Picture::Image(Arc::new(image)), true).unwrap();
    assert_eq!((still.width, still.height, still.hdr), (2, 2, None));
    let expected: Vec<[u16; 3]> = bgra
        .iter()
        .map(|&[b, g, r, _]| [r, g, b].map(|c| u16::from(c) * 257))
        .collect();
    assert_eq!(still.pixels, expected);
}

#[test]
fn planes_are_seen_in_the_colors_they_are_tagged_with() {
    let samples = (100u8, 150u8, 90u8);
    let (y, cb, cr) = samples;
    let size = (16, 16);
    let (luma, half) = (vec![y; 16 * 16], 8 * 8);
    let interleaved = [cb, cr].repeat(half);
    let (cbs, crs) = (vec![cb; half], vec![cr; half]);
    let cases = [
        (
            Pixel::NV12,
            vec![(&luma[..], 16), (&interleaved[..], 16)],
            color::Range::JPEG,
            color::Space::SMPTE170M,
            (0.299, 0.114),
        ),
        (
            Pixel::YUV420P,
            vec![(&luma[..], 16), (&cbs[..], 8), (&crs[..], 8)],
            color::Range::MPEG,
            color::Space::BT709,
            (0.2126, 0.0722),
        ),
    ];
    for (format, planes, range, space, weights) in cases {
        let colors = Colors {
            range,
            space,
            primaries: color::Primaries::Unspecified,
            transfer: color::TransferCharacteristic::Unspecified,
        };
        let frame = frame_of(format, size, &planes, colors).unwrap();
        assert_eq!(Colors::of_frame(&frame), colors, "{format:?} tagged");
        let still = of_frame(&frame, true).unwrap();
        assert_eq!((still.width, still.height, still.hdr), (16, 16, None));
        let samples = (f64::from(y), f64::from(cb), f64::from(cr));
        let expected = rgb(samples, weights, range == color::Range::JPEG);
        let seen = middle(&still);
        let off = (0..3)
            .map(|c| (seen[c] - expected[c]).abs())
            .fold(0.0, f64::max);
        assert!(off < 2.0, "{format:?}: {seen:?}, not {expected:?}");
    }
    let untagged = Colors {
        range: color::Range::Unspecified,
        space: color::Space::Unspecified,
        primaries: color::Primaries::Unspecified,
        transfer: color::TransferCharacteristic::Unspecified,
    };
    let short = [(&luma[..16], 16), (&interleaved[..], 16)];
    assert!(
        frame_of(Pixel::NV12, size, &short, untagged).is_err(),
        "a plane too short for its rows"
    );
    let missing = [(&luma[..], 16)];
    assert!(frame_of(Pixel::NV12, size, &missing, untagged).is_err());
    let narrow = [(&luma[..], 8), (&interleaved[..], 16)];
    assert!(
        frame_of(Pixel::NV12, size, &narrow, untagged).is_err(),
        "rows narrower than the picture"
    );
    // Rows further apart, the last only as long as the picture.
    let spaced: Vec<u8> = luma
        .chunks(16)
        .flat_map(|row| [row, &[0; 4]].concat())
        .collect();
    let spaced = [(&spaced[..spaced.len() - 4], 20), (&interleaved[..], 16)];
    let frame = frame_of(Pixel::NV12, size, &spaced, untagged).unwrap();
    assert_eq!(ffmpeg_safe::plane(&frame, 0).unwrap().0[..16], luma[..16]);
}

#[test]
fn hdr_planes_are_kept_or_tone_mapped() {
    // Grey three quarters of the way to white, 10-bit video range, as
    // P010 keeps it: in the top bits.
    let (luma, chroma) = ((64 + 876 * 3 / 4) << 6, 512 << 6);
    let luma: Vec<u8> = [luma as u16; 16 * 16]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let chroma: Vec<u8> = [chroma as u16; 16 * 8]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let colors = Colors {
        range: color::Range::MPEG,
        space: color::Space::BT2020NCL,
        primaries: color::Primaries::BT2020,
        transfer: color::TransferCharacteristic::SMPTE2084,
    };
    let planes = [(&luma[..], 32), (&chroma[..], 32)];
    let frame = frame_of(Pixel::P010LE, (16, 16), &planes, colors).unwrap();

    let kept = of_frame(&frame, true).unwrap();
    assert_eq!(kept.hdr, Some(Transfer::Pq));
    let signal = middle(&kept).map(|c| c / 255.0);
    assert!(signal.iter().all(|s| (s - 0.75).abs() < 0.01), "{signal:?}");

    let mapped = of_frame(&frame, false).unwrap();
    assert_eq!(mapped.hdr, None, "tone mapped for an SDR screen");
}

/// Alpha moved up into 16 bits is stretched to all of them, whatever its
/// depth.
#[test]
fn alpha_is_stretched_to_sixteen_bits() {
    for depth in [4u8, 8, 10, 12, 16] {
        let most = (u16::MAX >> (16 - depth)) << (16 - depth);
        assert_eq!(stretched(most, depth), u16::MAX, "{depth} bits");
        assert_eq!(stretched(0, depth), 0, "{depth} bits");
    }
    assert_eq!(stretched(2048 << 4, 12), 32776);
}

/// A still of HDR with alpha keeps it, HDR kept or tone mapped; one
/// without has none, nor one whose alpha is opaque all over.
#[test]
fn hdr_with_alpha_keeps_it_kept_or_tone_mapped() {
    let frame = crate::media::tests::grey_hdr10_444(610, true);
    for keep_hdr in [true, false] {
        let still = of_frame(&frame, keep_hdr).unwrap();
        assert_eq!(still.hdr, keep_hdr.then_some(Transfer::Pq));
        let alpha = still.alpha.expect("alpha kept");
        assert_eq!(alpha.len(), 16 * 16);
        for row in alpha.chunks(16) {
            assert_eq!([row[0], row[2], row[15]], [0, 65535, 65535], "{keep_hdr}");
            let half = row[1];
            assert!(half.abs_diff(32768) < 300, "{half}, keep_hdr: {keep_hdr}");
        }
    }

    let mut opaque_alpha = frame;
    let (alpha, _) = ffmpeg_safe::plane_mut(&mut opaque_alpha, 3).unwrap();
    for pair in alpha.as_chunks_mut::<2>().0 {
        *pair = 4095u16.to_le_bytes();
    }
    let opaque = crate::media::tests::grey_hdr10_444(610, false);
    for keep_hdr in [true, false] {
        assert_eq!(of_frame(&opaque, keep_hdr).unwrap().alpha, None);
        assert_eq!(of_frame(&opaque_alpha, keep_hdr).unwrap().alpha, None);
    }
}

/// A screenshot of Dolby Vision profile 7 is composed, its enhancement
/// layer in a track of its own, in a time base of its own, or in the
/// video's; and, with none there, it's of the base layer as it is.
#[test]
fn a_screenshot_of_dolby_vision_profile_7_is_composed() {
    use crate::media::hdr::Transfer;
    use crate::media::tests::{green, plain_green};
    use enhancement::testing::{Layout, profile_7_media};

    let plain = plain_green();
    for (layout, stream, composed) in [
        (Layout::TwoTracks, 1, true),
        (Layout::OneTrack, 0, true),
        (Layout::Missing, 0, false),
    ] {
        let path = profile_7_media(layout);
        let input = ffmpeg_safe::input_file(&path).unwrap();
        let time_base = input.stream(stream).unwrap().time_base();
        drop(input);
        // Half a second in, the sixth frame.
        let timestamp = (0.5 / f64::from(time_base)).round() as i64;
        let still = grab(&Source::File(path), None, stream, timestamp, true).unwrap();
        assert_eq!((still.width, still.height), (320, 180), "{layout:?}");
        assert_eq!(still.hdr, Some(Transfer::Pq), "{layout:?}");
        let raised = green(&still) - plain;
        assert_eq!(raised > 0.1, composed, "{layout:?}: {raised:.3} greener");
    }
}

/// A screenshot is the shape its pixels are, as its pictures say or, over
/// that, its container: 4:3 pixels of 160×120 as H.264 has them, and the
/// 3:2 of a Matroska file saying it's twice as wide as it's high.
#[test]
fn a_screenshot_is_the_shape_of_its_pixels() {
    use crate::media::tests::made::media;
    let wide = media(
        "still-sar.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=1",
            "-vf",
            "setsar=4/3",
            "-c:v",
            "libx264",
        ],
    );
    let told = media(
        "still-aspect.mkv",
        &["-i", wide.to_str().unwrap(), "-c", "copy", "-aspect", "2:1"],
    );
    for (path, size) in [(wide, (212, 120)), (told, (240, 120))] {
        let still = grab(&Source::File(path.clone()), None, 0, 0, false).unwrap();
        assert_eq!((still.width, still.height), size, "{}", path.display());
    }
}
