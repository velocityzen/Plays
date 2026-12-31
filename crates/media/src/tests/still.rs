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
    let still = shown(&Picture::Image(Arc::new(image)), Look::default(), true).unwrap();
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
        let still = of_frame(&frame, Look::default(), true).unwrap();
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

    let kept = of_frame(&frame, Look::default(), true).unwrap();
    assert_eq!(kept.hdr, Some(Transfer::Pq));
    let signal = middle(&kept).map(|c| c / 255.0);
    assert!(signal.iter().all(|s| (s - 0.75).abs() < 0.01), "{signal:?}");

    let mapped = of_frame(&frame, Look::default(), false).unwrap();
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
    let frame = crate::tests::grey_hdr10_444(610, true);
    for keep_hdr in [true, false] {
        let still = of_frame(&frame, Look::default(), keep_hdr).unwrap();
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
    let opaque = crate::tests::grey_hdr10_444(610, false);
    for keep_hdr in [true, false] {
        assert_eq!(
            of_frame(&opaque, Look::default(), keep_hdr).unwrap().alpha,
            None
        );
        assert_eq!(
            of_frame(&opaque_alpha, Look::default(), keep_hdr)
                .unwrap()
                .alpha,
            None
        );
    }
}

/// A screenshot of Dolby Vision profile 7 is composed, its enhancement
/// layer in a track of its own, in a time base of its own, or in the
/// video's; and, with none there, it's of the base layer as it is.
#[test]
fn a_screenshot_of_dolby_vision_profile_7_is_composed() {
    use crate::hdr::Transfer;
    use crate::tests::{green, plain_green};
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
        let grabbed = |filtering| {
            let source = Source::File(path.clone());
            grab(
                &Shot {
                    filtering,
                    ..Shot::new(source.clone(), stream, timestamp)
                },
                crate::picture::Look::default(),
                true,
            )
            .unwrap()
        };
        let still = grabbed(Filtering::default());
        assert_eq!((still.width, still.height), (320, 180), "{layout:?}");
        assert_eq!(still.hdr, Some(Transfer::Pq), "{layout:?}");
        let raised = green(&still) - plain;
        assert_eq!(raised > 0.1, composed, "{layout:?}: {raised:.3} greener");
        if composed {
            // Two layers aren't filtered, as they aren't as they play.
            let filtered = grabbed(strongly(true));
            assert!(filtered.pixels == still.pixels, "{layout:?}");
        }
    }
}

/// A screenshot is the shape its pixels are, as its pictures say or, over
/// that, its container: 4:3 pixels of 160×120 as H.264 has them, and the
/// 3:2 of a Matroska file saying it's twice as wide as it's high.
#[test]
fn a_screenshot_is_the_shape_of_its_pixels() {
    use crate::testing::made::media;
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
        let still = grab(
            &Shot::new(Source::File(path.clone()), 0, 0),
            crate::picture::Look::default(),
            false,
        )
        .unwrap();
        assert_eq!((still.width, still.height), size, "{}", path.display());
    }
}

/// Filtering that deblocks strongly, the first field where it deinterlaces.
fn strongly(deinterlace: bool) -> Filtering {
    Filtering {
        filters: Filters {
            deinterlace,
            deblock: filters::Deblock::Strong,
            ..Filters::default()
        },
        second_field: false,
    }
}

/// How far the pictures of `one` and `other` are apart at most, 0 to 255.
fn apart(one: &Still, other: &Still) -> f64 {
    assert_eq!((one.width, one.height), (other.width, other.height));
    (one.pixels
        .iter()
        .flatten()
        .zip(other.pixels.iter().flatten()))
    .map(|(one, other)| f64::from(one.abs_diff(*other)) / 257.0)
    .fold(0.0, f64::max)
}

/// The picture a paused player of `path` shows at `time`, filtered as
/// `filters` say, stepped on to from the start a frame at a time, 25 a
/// second, as the filter then has the frame before. And a screenshot of it.
fn shown_and_grabbed(path: &std::path::Path, filters: Filters, time: f64) -> (Still, Still) {
    use crate::filtering::SharedFilters;
    use crate::player::{Player, PlayerOptions};
    use crate::tests::stepped_options;
    use crate::time::Seconds;

    let shared = SharedFilters::default();
    shared.set(filters);
    let source = Source::File(path.to_path_buf());
    let options = PlayerOptions {
        hardware_decoding: false,
        filters: shared,
        ..stepped_options(false, false).0
    };
    let mut player = Player::open(source.clone(), None, options);
    let shows = |player: &mut Player, time: f64| {
        crate::testing::until(|| {
            player.tick();
            let there = |pts: f64| (pts - time).abs() < 0.001;
            !player.is_seeking() && player.frame_pts().is_some_and(there)
        });
    };
    shows(&mut player, 0.0);
    let frames = (time * 25.0 + 0.01).floor() as u32;
    for on_way in (1..=frames).map(|frame| f64::from(frame) / 25.0) {
        player.step_to(Seconds(on_way + 0.002));
        shows(&mut player, on_way);
    }
    if time - f64::from(frames) / 25.0 > 0.01 {
        player.step_to(Seconds(time + 0.002));
        shows(&mut player, time);
    }
    let filtering = Filtering {
        filters,
        second_field: player.shows_second_field(),
    };
    let stream = player.info().unwrap().video_track.unwrap();
    let timestamp = player.frame_timestamp().unwrap();
    let grabbed = grab(
        &Shot {
            filtering,
            ..Shot::new(source.clone(), stream, timestamp)
        },
        crate::picture::Look::default(),
        false,
    )
    .unwrap();
    (
        shown(&player.frame().unwrap(), Look::default(), false).unwrap(),
        grabbed,
    )
}

/// The most a grey picture shown and its screenshot are apart, both rounded.
/// Of a picture in color the chroma is scaled up otherwise.
const ROUNDED: f64 = 1.0;

/// A screenshot is deblocked as the player's picture is, and not where that
/// isn't.
#[test]
fn a_screenshot_is_deblocked_as_the_picture_shown_is() {
    use filters::Deblock;

    if !crate::testing::gpu_draws() {
        return;
    }
    let path = crate::testing::made::media(
        "still-blocky.avi",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=1,format=gray,format=yuv420p",
            "-c:v",
            "mpeg4",
            "-q:v",
            "25",
        ],
    );
    let [off, light, strong] = [Deblock::Off, Deblock::Light, Deblock::Strong].map(|deblock| {
        let filters = Filters {
            deblock,
            ..Filters::default()
        };
        let (shown, grabbed) = shown_and_grabbed(&path, filters, 0.48);
        let far = apart(&shown, &grabbed);
        assert!(far <= ROUNDED, "{deblock:?}: {far}");
        grabbed
    });
    for (one, other) in [(&off, &light), (&light, &strong), (&off, &strong)] {
        assert!(apart(one, other) > 5.0 * ROUNDED);
    }
}

/// A screenshot is debanded as the player's picture is, and not where that
/// isn't.
#[test]
fn a_screenshot_is_debanded_as_the_picture_shown_is() {
    use filters::Deband;

    if !crate::testing::gpu_draws() {
        return;
    }
    // Flat patches: 1 of 219 apart across, which both strengths smooth, and 3
    // down, which only the strong one does.
    let path = crate::testing::made::media(
        "still-patches.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=gray:size=320x240:rate=25:duration=1,format=yuv420p,\
             geq=lum=100+gte(X\\,160)+3*gte(Y\\,120):cb=128:cr=128",
            "-c:v",
            "ffv1",
        ],
    );
    let [off, light, strong] = [Deband::Off, Deband::Light, Deband::Strong].map(|deband| {
        let filters = Filters {
            deband,
            ..Filters::default()
        };
        let (shown, grabbed) = shown_and_grabbed(&path, filters, 0.48);
        let far = apart(&shown, &grabbed);
        assert!(far <= ROUNDED, "{deband:?}: {far}");
        grabbed
    });
    // Two screenshots are rounded alike.
    assert!(apart(&off, &light) > 0.0, "the step across");
    assert!(apart(&light, &strong) > ROUNDED, "the step down");
}

/// A screenshot of a deinterlaced picture is of the field shown, the first
/// or the second, made from the frames either side too: also at the start
/// and at the end, where there's one on one side alone.
#[test]
fn a_screenshot_is_of_the_field_shown() {
    if !crate::testing::gpu_draws() {
        return;
    }
    let path = crate::testing::made::media(
        "still-fields.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=50:duration=1,tinterlace=interleave_top,format=gray,format=yuv420p",
            "-c:v",
            "libx264",
            "-flags",
            "+ildct+ilme",
            "-x264opts",
            "tff=1",
        ],
    );
    for (what, frame) in [("first", 0.0), ("middle", 0.48), ("last", 0.96)] {
        let [whole, first, second] =
            [(false, 0.0), (true, 0.0), (true, 0.02)].map(|(on, field)| {
                let filters = Filters {
                    deinterlace: on,
                    ..Filters::default()
                };
                let (shown, grabbed) = shown_and_grabbed(&path, filters, frame + field);
                let far = apart(&shown, &grabbed);
                assert!(far <= ROUNDED, "{what}, {on}, {field} s in: {far}");
                grabbed
            });
        for (one, other) in [(&whole, &first), (&first, &second), (&whole, &second)] {
            assert!(apart(one, other) > 5.0 * ROUNDED, "{what}");
        }
    }
}

/// A still kept in HDR is in BT.2020, whatever primaries its frame has,
/// and one tone mapped shows the same color from each.
#[test]
fn a_still_has_its_frames_color_from_any_primaries() {
    use crate::tests::{RED, RED_PRIMARIES, red_hdr10};
    for primaries in RED_PRIMARIES {
        let frame = red_hdr10(primaries, Pixel::YUV420P10LE);
        let kept = of_frame(&frame, Look::default(), true).unwrap();
        assert_eq!(kept.hdr, Some(Transfer::Pq));
        let signal = middle(&kept).map(|c| c / 255.0);
        let near = (signal.iter())
            .zip([0.45316, 0.37305, 0.31445])
            .all(|(got, want)| (got - want).abs() < 0.004);
        assert!(near, "{primaries:?} kept: {signal:?}");

        let mapped = of_frame(&frame, Look::default(), false).unwrap();
        let shown = middle(&mapped);
        let near = (shown.iter().zip(RED)).all(|(got, want)| (got - f64::from(want)).abs() <= 2.0);
        assert!(near, "{primaries:?} mapped: {shown:?}");
    }
}

/// What a still of the frame half a second into the fixture `name` is, read
/// as `colors`, in HDR if it's that and `keep_hdr`.
fn read_as(name: &str, colors: Option<ColorFormat>, keep_hdr: bool) -> Still {
    let source = Source::File(crate::testing::fixture(name));
    let look = Look {
        colors,
        ..Look::default()
    };
    grab(&Shot::new(source, 0, 500), look, keep_hdr).unwrap()
}

/// The colors picked replace the label, whichever way it's wrong: HDR said to
/// be SDR, SDR said to be HDR. Those the file names itself change nothing.
#[test]
fn a_still_is_read_as_the_colors_picked() {
    let (sdr, hdr10) = ("clip.mp4", "clip-hdr10.mkv");
    for (name, label) in [(sdr, None), (hdr10, Some(Transfer::Pq))] {
        assert_eq!(read_as(name, None, true).hdr, label, "{name}");
        for format in ColorFormat::ALL {
            let still = read_as(name, Some(format), true);
            assert_eq!(still.hdr, format.transfer(), "{name}, {format:?}");
        }
    }
    let same = |name, format| {
        let [label, picked] = [None, Some(format)].map(|colors| read_as(name, colors, false));
        label.pixels == picked.pixels
    };
    assert!(same(hdr10, ColorFormat::Hdr10));
    assert!(same(sdr, ColorFormat::Sdr));
    // Its grey is the same in the primaries of P3.
    for format in [ColorFormat::Sdr, ColorFormat::Hlg] {
        assert!(!same(hdr10, format), "{format:?}");
    }
    for format in [ColorFormat::Hdr10, ColorFormat::HdrP3, ColorFormat::Hlg] {
        assert!(!same(sdr, format), "{format:?}");
    }
}

/// Dolby Vision's enhancement layer is for the colors that its label says:
/// read as others, the picture is its base layer as it is.
#[test]
fn a_still_of_dolby_vision_read_otherwise_is_not_composed() {
    use crate::tests::{green, plain_green};
    use enhancement::testing::{Layout, profile_7_media};

    let source = Source::File(profile_7_media(Layout::OneTrack));
    let greener = |colors| {
        let look = Look {
            colors,
            ..Look::default()
        };
        green(&grab(&Shot::new(source.clone(), 0, 500), look, true).unwrap()) - plain_green()
    };
    assert!(greener(None) > 0.1);
    assert!(greener(Some(ColorFormat::Hdr10)) < 0.1);
}
