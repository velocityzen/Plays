use super::*;

/// A `width` x `height` frame of 4:2:0 Y'CbCr, each sample telling
/// where it is.
fn pattern(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, width, height);
    for plane in 0..3 {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in row.iter_mut().enumerate() {
                *sample = (x * 3 + y * 5 + plane * 64) as u8;
            }
        }
    }
    frame
}

#[test]
fn sdr_is_scaled_straight_into_the_pictures_pixels() {
    ffmpeg::init().unwrap();
    // 162 is not a multiple of 4: rows that don't end on 16 bytes.
    for (width, height) in [(160, 90), (162, 91), (2, 2)] {
        let frame = pattern(width, height);
        let mut scaler = None;
        let (w, h, pixels) = convert_pixels(&mut scaler, None, &frame, Look::default()).unwrap();
        assert_eq!((w, h), (width, height & !1));

        // As swscale makes it in a frame of its own.
        let mut context = scaling::Context::get(
            Pixel::YUV420P,
            width,
            height,
            Pixel::BGRA,
            w,
            h,
            scaling::Flags::BILINEAR,
        )
        .unwrap();
        set_colorspace(&mut context, &frame);
        let mut own = frame::Video::empty();
        context.run(&frame, &mut own).unwrap();
        let row = w as usize * 4;
        let (data, stride) = ffmpeg_safe::plane(&own, 0).unwrap();
        let expected: Vec<u8> = data
            .chunks(stride)
            .take(h as usize)
            .flat_map(|line| &line[..row])
            .copied()
            .collect();
        assert!(pixels == expected, "{width}x{height}: other pixels");
        assert_eq!(
            scaler.unwrap().output.format(),
            Pixel::None,
            "{width}x{height}: a frame in between"
        );
    }
}

/// A frame grey all over, of `luma` as a 10-bit code, HDR10 without its
/// metadata.
fn grey_hdr10(luma: u16) -> frame::Video {
    ffmpeg::init().unwrap();
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 16, 16);
    frame.set_color_space(color::Space::BT2020NCL);
    frame.set_color_primaries(color::Primaries::BT2020);
    frame.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
    frame.set_color_range(color::Range::MPEG);
    for (plane, code) in [(0, luma), (1, 512), (2, 512)] {
        for pair in ffmpeg_safe::plane_mut(&mut frame, plane)
            .unwrap()
            .0
            .as_chunks_mut::<2>()
            .0
        {
            *pair = code.to_le_bytes();
        }
    }
    frame
}

/// Grey of `luma` as a tone mapper fitted to `peak` shows it.
fn grey_mapped(luma: u16, peak: Option<f32>) -> [u8; 4] {
    let mut mapper = hdr::ToneMapper::new(hdr::Transfer::Pq);
    mapper.set_gamma(1.0);
    mapper.set_tone_curve(Look::default().tone.curve);
    mapper.set_peak(peak);
    let light = mapper.pq_light(f32::from(luma - 64) / 876.0);
    mapper.output([light; 3])
}

/// How far apart two pixels' colors are, at most.
fn apart(a: [u8; 4], b: [u8; 4]) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap()
}

/// HDR10 comes out tone mapped to the peak its metadata says.
#[test]
fn hdr10_is_tone_mapped_to_its_peak() {
    // About 300 nits, in a video that peaks at 4,000, not the 1,000 taken
    // where nothing says.
    let luma = 610;
    let mut frame = grey_hdr10(luma);
    hdr::attach_peak(&mut frame, 4000.0).unwrap();
    let (_, _, pixels) = convert_pixels(&mut None, None, &frame, Look::default()).unwrap();
    let (fitted, unfitted) = (grey_mapped(luma, Some(4000.0)), grey_mapped(luma, None));
    assert!(apart(fitted, unfitted) > 3, "{fitted:?} and {unfitted:?}");
    for &pixel in pixels.as_chunks::<4>().0 {
        assert!(apart(pixel, fitted) <= 1, "{pixel:?}, not {fitted:?}");
    }
}

/// HDR with alpha comes out tone mapped as without, its alpha kept.
#[test]
fn hdr_with_alpha_is_tone_mapped_its_alpha_kept() {
    let luma = 610;
    let frame = crate::tests::grey_hdr10_444(luma, true);
    let (width, _, pixels) = convert_pixels(&mut None, None, &frame, Look::default()).unwrap();
    let mapped = grey_mapped(luma, None);
    for (at, &pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        assert!(apart(pixel, mapped) <= 1, "{pixel:?}, not {mapped:?}");
        let alpha = [0, 128].get(at % width as usize).copied().unwrap_or(255);
        assert!(
            pixel[3].abs_diff(alpha) <= 1,
            "{at}: {pixel:?}, not {alpha}"
        );
    }
}

/// HDR10+ comes out tone mapped as a video of its scene's peak would,
/// under the whole video's.
#[test]
fn hdr10_plus_is_tone_mapped_to_its_scenes_peak() {
    // About 180 nits, in a dark scene that peaks at 200, of a video that
    // peaks at 4,000: a dark scene is left alone, not rolled off as if the
    // video's highlights were in it.
    let luma = 560;
    let converted = |video: f32, scene: Option<[i32; 3]>| {
        let mut frame = grey_hdr10(luma);
        hdr::attach_peak(&mut frame, video).unwrap();
        if let Some(maxscl) = scene {
            ::hdr::testing::attach_hdr10_plus(&mut frame, maxscl);
        }
        convert_pixels(&mut None, None, &frame, Look::default())
            .unwrap()
            .2
    };
    let scene = converted(4000.0, Some([2_000, 1_500, 1_000]));
    assert_eq!(scene, converted(203.0, None));
    let video = converted(4000.0, None);
    let (scene, video) = (scene.as_chunks::<4>().0[0], video.as_chunks::<4>().0[0]);
    assert!(apart(scene, video) > 3, "{scene:?} and {video:?}");
}

/// Dolby Vision comes out as its reshaping and a tone mapper fitted to the
/// peak of the display it was mastered on make it.
#[test]
fn dolby_vision_is_tone_mapped_to_its_mastering_display() {
    use crate::dovi::tests::rpu_frame;

    // A bright IPT color all over, mastered at 4,000 nits: more than the
    // 1,000 nits taken for a peak nothing says.
    let codes = [922, 461, 461];
    let frame = rpu_frame((16, 16), codes, 3696);
    let reshaping = dovi::reshaping(&frame).unwrap();
    let (_, _, pixels) = convert_pixels(&mut None, None, &frame, Look::default()).unwrap();
    let mapped = |peak| {
        let mut mapper = hdr::ToneMapper::new(hdr::Transfer::Pq);
        mapper.set_gamma(1.0);
        mapper.set_tone_curve(Look::default().tone.curve);
        mapper.set_peak(peak);
        let samples = codes.map(|code| f32::from(code << 6) / 65536.0);
        let lms = reshaping.lms_signal(samples).map(|s| mapper.pq_light(s));
        mapper.output(reshaping.lms_to_rgb(lms))
    };
    let (fitted, unfitted) = (mapped(reshaping.peak_nits()), mapped(None));
    assert!(apart(fitted, unfitted) > 3, "{fitted:?} and {unfitted:?}");
    for &pixel in pixels.as_chunks::<4>().0 {
        assert!(apart(pixel, fitted) <= 1, "{pixel:?}, not {fitted:?}");
    }
}

#[test]
fn sizes_frames_for_display() {
    let square = Rational::new(1, 1);
    assert_eq!(output_size(1920, 1080, square, None), (1920, 1080));
    assert_eq!(output_size(3840, 2160, square, Some(1080)), (1920, 1080));
    // Portrait video is capped on its short side too.
    assert_eq!(output_size(1080, 1920, square, Some(720)), (720, 1280));
    // Anamorphic DVD: 720x480 with 32:27 pixels is 853x480 on screen (kept even).
    assert_eq!(
        output_size(720, 480, Rational::new(32, 27), None),
        (852, 480)
    );
    // Unknown aspect ratio is treated as square.
    assert_eq!(output_size(641, 361, Rational::new(0, 1), None), (640, 360));
}

#[test]
fn stretches_frames_by_their_pixels_shape_only_so_far() {
    // Pixels at most 16 times as wide, or as narrow, as square.
    let hd = |sar| output_size(1920, 1080, sar, None);
    assert_eq!(hd(Rational::new(100, 1)), (30720, 1080));
    assert_eq!(hd(Rational::new(16, 1)), (30720, 1080));
    assert_eq!(hd(Rational::new(1, 100)), (120, 1080));
    // No bigger than 8K, its shape kept.
    assert_eq!(
        output_size(7680, 4320, Rational::new(2, 1), None),
        (11216, 3154)
    );
    let square = Rational::new(1, 1);
    assert_eq!(output_size(8192, 4320, square, None), (8192, 4320));
    // Or than decoded, where that's bigger.
    assert_eq!(output_size(15360, 8640, square, None), (15360, 8640));
    assert_eq!(
        output_size(15360, 8640, Rational::new(4, 3), None),
        (17736, 7482)
    );
}

#[test]
fn a_frame_whose_pixels_change_shape_is_converted_to_its_own() {
    ffmpeg::init().unwrap();
    // PAL at 4:3, then at 16:9, with the one scaler.
    let mut scaler = None;
    let shaped = |sar| {
        let mut frame = pattern(720, 576);
        set_aspect(&mut frame, Some(sar));
        frame
    };
    let (narrow, wide) = (shaped(Rational::new(16, 15)), shaped(Rational::new(64, 45)));
    let first = convert_pixels(&mut scaler, None, &narrow, Look::default()).unwrap();
    let then = convert_pixels(&mut scaler, None, &wide, Look::default()).unwrap();
    assert_eq!((first.0, first.1), (768, 576));
    assert_eq!((then.0, then.1), (1024, 576));
    assert!(
        then == convert_pixels(&mut None, None, &wide, Look::default()).unwrap(),
        "converted as the frame before it was"
    );
}

#[test]
fn a_frame_whose_range_or_matrix_changes_is_converted_with_its_own() {
    ffmpeg::init().unwrap();
    let tagged = |space, range| {
        let mut frame = pattern(64, 36);
        frame.set_color_space(space);
        frame.set_color_range(range);
        frame
    };
    let frames = [
        tagged(color::Space::BT709, color::Range::MPEG),
        tagged(color::Space::BT709, color::Range::JPEG),
        tagged(color::Space::BT470BG, color::Range::JPEG),
        tagged(color::Space::BT709, color::Range::MPEG),
    ];
    let mut scaler = None;
    let mut last: Option<Vec<u8>> = None;
    for frame in &frames {
        let pixels = convert_pixels(&mut scaler, None, frame, Look::default())
            .unwrap()
            .2;
        let own = convert_pixels(&mut None, None, frame, Look::default())
            .unwrap()
            .2;
        assert!(pixels == own, "converted as the frame before it was");
        assert!(
            last.as_ref() != Some(&pixels),
            "the same as the frame before"
        );
        last = Some(pixels);
    }
}

/// A frame of 10-bit 4:2:2, BT.709 in video range, of `luma` and `chroma`
/// codes all over.
fn flat_422_10bit(luma: u16, (cb, cr): (u16, u16)) -> frame::Video {
    ffmpeg::init().unwrap();
    let mut frame = frame::Video::new(Pixel::YUV422P10LE, 16, 16);
    frame.set_color_space(color::Space::BT709);
    frame.set_color_range(color::Range::MPEG);
    for (plane, code) in [(0, luma), (1, cb), (2, cr)] {
        for pair in ffmpeg_safe::plane_mut(&mut frame, plane)
            .unwrap()
            .0
            .as_chunks_mut::<2>()
            .0
        {
            *pair = code.to_le_bytes();
        }
    }
    frame
}

/// SDR deeper than 8 bits is as bright as it says: greys of 10-bit codes
/// the greys they are, which swscale's quicker chroma makes darker.
#[test]
fn deeper_sdr_keeps_its_brightness() {
    for luma in [64u16, 284, 504, 724, 940] {
        let frame = flat_422_10bit(luma, (512, 512));
        let (_, _, pixels) = convert_pixels(&mut None, None, &frame, Look::default()).unwrap();
        let grey = (f64::from(luma - 64) * 255.0 / 876.0).round() as u8;
        let off = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&pixel| apart(pixel, [grey, grey, grey, 255]))
            .max()
            .unwrap();
        assert!(off <= 1, "grey of {luma}: {off} off {grey}");
    }
}

/// A frame's colors are its own where it tags them, its file's where it
/// leaves them unspecified, and a Y'CbCr frame's R'G'B' matrix (a ProRes
/// header's 0) its file's too; an R'G'B' frame's is kept.
#[test]
fn a_frames_colors_are_its_own_its_file_filling_the_gaps() {
    let hdr10 = Colors {
        range: color::Range::MPEG,
        space: color::Space::BT2020NCL,
        primaries: color::Primaries::BT2020,
        transfer: color::TransferCharacteristic::SMPTE2084,
    };
    let tagged = |format, space| {
        let mut frame = frame::Video::new(format, 16, 16);
        frame.set_color_space(space);
        frame.set_color_range(color::Range::Unspecified);
        frame.set_color_primaries(color::Primaries::Unspecified);
        frame.set_color_transfer_characteristic(color::TransferCharacteristic::Unspecified);
        frame
    };
    let mut frame = tagged(Pixel::YUV422P10LE, color::Space::SMPTE170M);
    set_colors(&mut frame, hdr10);
    assert_eq!(
        Colors::of_frame(&frame),
        Colors {
            space: color::Space::SMPTE170M,
            ..hdr10
        }
    );
    let mut frame = tagged(Pixel::YUV422P10LE, color::Space::RGB);
    set_colors(&mut frame, hdr10);
    assert_eq!(Colors::of_frame(&frame), hdr10);
    let mut frame = tagged(Pixel::GBRP10LE, color::Space::RGB);
    set_colors(&mut frame, hdr10);
    assert_eq!(Colors::of_frame(&frame).space, color::Space::RGB);
    assert_eq!(Colors::of_frame(&frame).transfer, hdr10.transfer);
}

/// HDR is converted from the primaries it says it has, one frame after
/// another: a red coded in any of them shows as the same red.
#[test]
fn hdr_is_tone_mapped_from_its_own_primaries() {
    use crate::tests::{RED, RED_PRIMARIES, red_hdr10};
    let mut scaler = None;
    let [red, green, blue] = RED;
    for primaries in RED_PRIMARIES {
        let frame = red_hdr10(primaries, Pixel::YUV420P10LE);
        let (_, _, pixels) = convert_pixels(&mut scaler, None, &frame, Look::default()).unwrap();
        for &pixel in pixels.as_chunks::<4>().0 {
            let far = apart(pixel, [blue, green, red, 255]);
            assert!(far <= 2, "{primaries:?}: {pixel:?}");
        }
    }
}

/// Film masters are often P3 and labeled otherwise, or not at all. Read as
/// that, their colors are right.
#[test]
fn p3_labeled_otherwise_shows_its_colors_once_read_as_it() {
    use crate::hdr::ColorFormat;
    use crate::tests::{RED, red_hdr10};
    use ffmpeg::color::{Primaries, TransferCharacteristic};
    let mut scaler = None;
    let mut shown = |frame: &frame::Video| {
        let (_, _, pixels) = convert_pixels(&mut scaler, None, frame, Look::default()).unwrap();
        pixels.as_chunks::<4>().0[0]
    };
    let [red, green, blue] = RED;
    let right = [blue, green, red, 255];
    for (primaries, transfer) in [
        (Primaries::BT2020, TransferCharacteristic::SMPTE2084),
        (Primaries::Unspecified, TransferCharacteristic::Unspecified),
        (Primaries::BT709, TransferCharacteristic::BT709),
    ] {
        let mut frame = red_hdr10(Primaries::SMPTE432, Pixel::YUV420P10LE);
        frame.set_color_primaries(primaries);
        frame.set_color_transfer_characteristic(transfer);
        let wrong = shown(&frame);
        assert!(apart(wrong, right) > 4, "{primaries:?}: {wrong:?}");
        ColorFormat::HdrP3.relabel(&mut frame);
        let read = shown(&frame);
        assert!(apart(read, right) <= 2, "{primaries:?}: {read:?}");
    }
}
