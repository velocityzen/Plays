use super::*;

/// What the GPU does to a pixel's samples, read as it reads them.
fn rgb(matrix: &[[f32; 4]; 4], samples: [f32; 3]) -> [f32; 3] {
    let input = [samples[0], samples[1], samples[2], 1.];
    [0, 1, 2].map(|row| (0..4).map(|col| matrix[col][row] * input[col]).sum())
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn converts_limited_and_full_range_at_any_depth() {
    let bt709 = (0.2126, 0.0722);
    // 8-bit limited: black, white, and BT.709's red.
    let m = ycbcr_to_rgb(bt709, false, 8, 255.);
    assert!(close(
        rgb(&m, [16. / 255., 0.5019608, 0.5019608]),
        [0., 0., 0.]
    ));
    assert!(close(
        rgb(&m, [235. / 255., 0.5019608, 0.5019608]),
        [1., 1., 1.]
    ));
    let red = [62.5594, 102.335_85, 240.].map(|code| code / 255.);
    assert!(close(rgb(&m, red), [1., 0., 0.]));
    // 8-bit full range.
    let m = ycbcr_to_rgb(bt709, true, 8, 255.);
    assert!(close(rgb(&m, [1., 128. / 255., 128. / 255.]), [1., 1., 1.]));
    // 10-bit limited, in the low bits (yuv420p10) and the high (p010).
    let low = ycbcr_to_rgb(bt709, false, 10, 65535.);
    let high = ycbcr_to_rgb(bt709, false, 10, 65535. / 64.);
    let white = [940., 512., 512.];
    assert!(close(rgb(&low, white.map(|c| c / 65535.)), [1., 1., 1.]));
    assert!(close(
        rgb(&high, white.map(|c| c * 64. / 65535.)),
        [1., 1., 1.]
    ));
}

#[test]
fn hands_over_the_formats_the_gpu_converts() {
    let mut converter = YuvConverter::default();
    let mut nv12 = frame::Video::new(Pixel::NV12, 6, 4);
    nv12.set_color_range(color::Range::MPEG);
    let picture = converter.convert(&nv12, None).unwrap().unwrap();
    assert_eq!(picture.size(), (6, 4));
    assert_eq!(picture.frame.planes().len(), 2);
    assert_eq!(picture.frame.planes()[1].len(), 3 * 2 * 2);
    assert!(!picture.hdr);
    assert_eq!(picture.frame.color().chroma_siting, [0.5, 1.]);

    // Over the limit: scaled down, into planes of their own.
    let big = frame::Video::new(Pixel::P010LE, 64, 32);
    let picture = converter.convert(&big, Some(16)).unwrap().unwrap();
    assert_eq!(picture.size(), (32, 16));
    assert_eq!(picture.frame.layout(), YuvLayout::Planar);
    assert!(picture.frame.is_wide());
    assert_eq!(picture.frame.color().chroma_siting, [1., 1.]);

    let rgb = frame::Video::new(Pixel::RGB24, 4, 4);
    assert!(converter.convert(&rgb, None).is_none());
}

/// A 4:2:0 frame whose samples each say where they are: plane, row and
/// column.
fn numbered(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, width, height);
    for plane in 0..frame.planes() {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in row.iter_mut().enumerate() {
                *sample = (plane * 100 + y * 10 + x) as u8;
            }
        }
    }
    frame
}

/// `frame`'s first `planes` planes stored bottom up, the picture the same:
/// their rows in reverse, the first last in memory, and their linesizes
/// negative.
pub fn stored_bottom_up(mut frame: frame::Video, planes: usize) -> frame::Video {
    for plane in 0..planes {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        let rows = data.len().div_ceil(stride);
        let width = data.len() - stride * (rows - 1);
        let reversed: Vec<u8> = data
            .chunks(stride)
            .rev()
            .flat_map(|row| &row[..width])
            .copied()
            .collect();
        for (row, picture) in data.chunks_mut(stride).zip(reversed.chunks(width)) {
            row[..width].copy_from_slice(picture);
        }
        // SAFETY: the plane holds `rows` rows of `stride` bytes; from the
        // last one's start, a negative linesize steps back through them.
        unsafe {
            let raw = frame.as_mut_ptr();
            (*raw).data[plane] = (*raw).data[plane].add(stride * (rows - 1));
            (*raw).linesize[plane] = -(*raw).linesize[plane];
        }
    }
    frame
}

#[test]
fn hands_over_a_frame_stored_bottom_up_the_right_way_up() {
    let mut converter = YuvConverter::default();
    let upright = converter.convert(&numbered(8, 6), None).unwrap().unwrap();
    let siting = |picture: &YuvPicture| picture.frame.color().chroma_siting;

    // Every plane, as Dxtory's flipped frames are.
    let stored = stored_bottom_up(numbered(8, 6), 3);
    assert!(ffmpeg_safe::plane(&stored, 2).is_none(), "stored bottom up");
    let picture = converter.convert(&stored, None).unwrap().unwrap();
    assert_eq!(picture.size(), (8, 6));
    assert_eq!(picture.frame.planes(), upright.frame.planes());
    assert_eq!(siting(&picture), siting(&upright), "chroma moved");

    // Luma only, as rawvideo's BottomUp is.
    let stored = stored_bottom_up(numbered(8, 6), 1);
    let picture = converter.convert(&stored, None).unwrap().unwrap();
    assert_eq!(picture.frame.planes(), upright.frame.planes());
}

#[test]
fn a_pictures_planes_read_back_are_its_frame_tagged_as_it_was() {
    let mut converter = YuvConverter::default();
    let mut tagged = numbered(8, 6);
    tagged.set_color_space(color::Space::BT709);
    tagged.set_color_primaries(color::Primaries::BT709);
    let read = converter
        .convert(&tagged, None)
        .unwrap()
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(read.format(), Pixel::YUV420P);
    assert_eq!((read.width(), read.height()), (8, 6));
    for plane in 0..3 {
        let (width, rows) = (
            read.plane_width(plane) as usize,
            read.plane_height(plane) as usize,
        );
        let row = |frame: &frame::Video, y: usize| {
            let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
            data[y * stride..][..width].to_vec()
        };
        for y in 0..rows {
            assert_eq!(row(&read, y), row(&tagged, y), "plane {plane}, row {y}");
        }
    }
    let colors = Colors::of_frame(&read);
    assert_eq!(
        colors,
        Colors {
            range: color::Range::MPEG,
            ..Colors::of_frame(&tagged)
        }
    );

    // Untagged, the matrix and range it was taken to have, whatever size
    // it's at now.
    let mut read = |frame: &frame::Video, max_short_side| {
        let picture = converter.convert(frame, max_short_side).unwrap().unwrap();
        Colors::of_frame(&picture.read().unwrap())
    };
    let hd = read(&numbered(1280, 720), Some(360));
    assert_eq!(
        (hd.space, hd.range),
        (color::Space::BT709, color::Range::MPEG)
    );
    let mut jpeg = numbered(8, 6);
    // SAFETY: a field of a valid frame, set to a format of the same planes.
    unsafe { (*jpeg.as_mut_ptr()).format = ffmpeg::ffi::AVPixelFormat::AV_PIX_FMT_YUVJ420P as i32 };
    let sd = read(&jpeg, None);
    assert_eq!(
        (sd.space, sd.range),
        (color::Space::SMPTE170M, color::Range::JPEG)
    );
}

#[test]
fn an_hdr_pictures_peak_goes_with_it_and_comes_back_read() {
    let mut converter = YuvConverter::default();
    let mut frame = frame::Video::new(Pixel::P010LE, 8, 4);
    frame.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
    hdr::attach_peak(&mut frame, 1000.0).unwrap();
    // As it is, and scaled down.
    for max_short_side in [None, Some(2)] {
        let picture = converter.convert(&frame, max_short_side).unwrap().unwrap();
        assert_eq!(picture.frame.color().peak_nits, Some(1000.0));
        let read = picture.read().unwrap();
        assert_eq!(hdr::peak_nits(&read), Some(1000.0), "{max_short_side:?}");
    }
    let sdr = frame::Video::new(Pixel::P010LE, 8, 4);
    let picture = converter.convert(&sdr, None).unwrap().unwrap();
    assert_eq!(picture.frame.color().peak_nits, None);
}

#[test]
fn prores_raw_is_handed_over_as_its_mosaic_and_read_back_developed() {
    use crate::raw::tests::{DEVELOPED, DEVELOPING, developed, developing};

    let (_, frame) = developing().remove(0);
    let raw = ForGpu::of(&frame).unwrap();
    let picture = mosaic(&frame, &raw).unwrap();
    // Its samples as they are, its size as it develops.
    assert_eq!(picture.frame.layout(), YuvLayout::Mosaic);
    assert_eq!(picture.frame.size(), DEVELOPING);
    assert_eq!(picture.size(), DEVELOPED);
    let (data, stride) = ffmpeg_safe::plane(&frame, 0).unwrap();
    let row = 2 * DEVELOPING.0 as usize;
    assert!(stride > row, "padded rows, the padding not handed over");
    let rows: Vec<u8> = data
        .chunks(stride)
        .take(DEVELOPING.1 as usize)
        .flat_map(|samples| &samples[..row])
        .copied()
        .collect();
    assert_eq!(picture.frame.planes(), [rows]);
    // Developed as it says, into light as PQ's, up to the camera's peak.
    assert_eq!(picture.frame.raw(), Some(&raw.params));
    let color = picture.frame.color();
    assert_eq!(color.transfer, YuvTransfer::Pq);
    assert_eq!(
        color.to_srgb_primaries,
        to_srgb_primaries(hdr::Primaries::Bt2020)
    );
    assert_eq!(color.peak_nits, Some(raw.peak_nits));
    assert!(picture.hdr);
    // Read back for a screenshot, developed on the CPU.
    let read = picture.read().unwrap();
    let cpu = developed(&frame);
    assert_eq!(read.format(), cpu.format());
    assert_eq!((read.width(), read.height()), DEVELOPED);
    // 10-bit 4:2:0, each row's samples compared, not what pads it.
    let (width, height) = (DEVELOPED.0 as usize, DEVELOPED.1 as usize);
    for (plane, (row, rows)) in [
        (width, height),
        (width / 2, height / 2),
        (width / 2, height / 2),
    ]
    .into_iter()
    .enumerate()
    {
        let rows_of = |frame| {
            let (bytes, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
            (0..rows)
                .map(|at| bytes[at * stride..][..row * 2].to_vec())
                .collect::<Vec<_>>()
        };
        assert_eq!(rows_of(&read), rows_of(&cpu), "plane {plane}");
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn the_gpu_develops_prores_raw_as_the_cpu_does() {
    use gpui::{Bounds, DevicePixels, point, px, size};

    use crate::hdr::{REFERENCE_WHITE_NITS, ToneCurve, ToneMapper, Transfer, pq_to_nits};
    use crate::raw::tests::{DEVELOPED, at_twice_the_size, developed_signals, developing};

    let gamma = 1.0;
    // Reinhard's curve, the same on the GPU and the CPU.
    let curve = ToneCurve::Reinhard;
    let (width, height) = (DEVELOPED.0 as usize, DEVELOPED.1 as usize);
    for (what, frame) in developing() {
        let raw = ForGpu::of(&frame).unwrap();
        let picture = mosaic(&frame, &raw).unwrap();
        let mut mapper = ToneMapper::new(Transfer::Pq);
        mapper.set_peak(Some(raw.peak_nits));
        mapper.set_tone_curve(curve);
        mapper.set_gamma(gamma);
        let light: Vec<[f32; 3]> = developed_signals(&frame)
            .into_iter()
            .map(|signal| signal.map(|signal| pq_to_nits(signal) / REFERENCE_WHITE_NITS))
            .collect();
        let twice = at_twice_the_size(&light, width, height);
        for (scale, light) in [(1, light), (2, twice)] {
            let (across, down) = (scale * DEVELOPED.0, scale * DEVELOPED.1);
            let bounds = Bounds::new(
                point(px(0.), px(0.)),
                size(px(across as f32), px(down as f32)),
            );
            let at = size(DevicePixels(across as i32), DevicePixels(down as i32));
            let frames = [(bounds, picture.frame.clone())];
            let drawn = match gpui::render_offscreen_frames(at, &frames, gamma, curve) {
                Ok(drawn) => drawn,
                Err(err) => {
                    test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
                    return;
                }
            };
            for (at, (drawn, light)) in drawn.iter().zip(&light).enumerate() {
                let [blue, green, red, _] = mapper.output(*light).map(f32::from);
                let on_gpu = [drawn[0], drawn[1], drawn[2]].map(|c| c * 255.0);
                let apart = [red, green, blue]
                    .iter()
                    .zip(on_gpu)
                    .map(|(cpu, gpu)| (cpu - gpu).abs())
                    .fold(0.0, f32::max);
                assert!(
                    apart <= 3.0,
                    "{what} at {scale}×, at ({}, {}): {on_gpu:?} on the GPU, {:?} on the CPU",
                    at % across as usize,
                    at / across as usize,
                    [red, green, blue]
                );
            }
        }
    }
}

/// `picture` drawn alone at `size`, as Blade draws it off screen, scaled
/// up as `upscaling` says, by Reinhard's curve: its pixels row by row, or
/// none, skipping, with no GPU here.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn upscaled(
    picture: &YuvPicture,
    (width, height): (u32, u32),
    upscaling: gpui::Upscaling,
) -> Option<Vec<[f32; 4]>> {
    use gpui::{Bounds, DevicePixels, point, px, size};

    use crate::hdr::ToneCurve;

    let bounds = Bounds::new(
        point(px(0.), px(0.)),
        size(px(width as f32), px(height as f32)),
    );
    let at = size(DevicePixels(width as i32), DevicePixels(height as i32));
    let frames = [(bounds, picture.frame.clone())];
    let curve = ToneCurve::Reinhard;
    let gamma = 1.0;
    match gpui::render_offscreen_frames_upscaled(at, &frames, gamma, curve, upscaling) {
        Ok(drawn) => Some(drawn),
        Err(err) => {
            test_skipped::skip(test_skipped::Need::Gpu, &format!("no GPU here ({err:#})"));
            None
        }
    }
}

/// A 4:2:0 frame whose samples differ pixel by pixel, more than drawing
/// rounds off.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn varied(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, width, height);
    for plane in 0..frame.planes() {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in row.iter_mut().enumerate() {
                *sample = (40 + (plane * 53 + y * 61 + x * 37) % 180) as u8;
            }
        }
    }
    frame
}

/// How far, at most, a color of a pixel of `big` is from that of the pixel
/// of `own` (`width` a row) it's in a block of, `times` as wide and high.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn furthest_from_blocks(own: &[[f32; 4]], big: &[[f32; 4]], width: usize, times: usize) -> f32 {
    big.iter()
        .enumerate()
        .map(|(at, pixel)| {
            let (x, y) = (at % (width * times), at / (width * times));
            let block = own[y / times * width + x / times];
            (0..3)
                .map(|c| (pixel[c] - block[c]).abs())
                .fold(0., f32::max)
        })
        .fold(0., f32::max)
}

/// An SDR picture and a ProRes RAW one, three times as big, sharp and
/// nearest as blocks of their pixels as drawn at their size; smooth, their
/// pixels mixed with those beside them.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn a_picture_scaled_up_sharp_or_nearest_shows_its_pixels_as_blocks_where_smooth_mixes_them() {
    use gpui::Upscaling::{Nearest, Sharp, Smooth};

    use crate::raw::tests::developing;

    let sdr = YuvConverter::default()
        .convert(&varied(16, 8), None)
        .unwrap()
        .unwrap();
    let raw = developing().remove(0).1;
    let raw = mosaic(&raw, &ForGpu::of(&raw).unwrap()).unwrap();
    for (what, picture) in [("SDR", sdr), ("ProRes RAW", raw)] {
        let (width, height) = picture.size();
        let Some(own) = upscaled(&picture, (width, height), Smooth) else {
            return;
        };
        let big = |upscaling| upscaled(&picture, (3 * width, 3 * height), upscaling).unwrap();
        for upscaling in [Sharp, Nearest] {
            let off = furthest_from_blocks(&own, &big(upscaling), width as usize, 3);
            assert!(off < 0.01, "{what}, {upscaling:?}: {off} from its pixels");
        }
        let off = furthest_from_blocks(&own, &big(Smooth), width as usize, 3);
        assert!(off > 0.05, "{what}: {off} from its pixels, smooth");
    }
}

/// An 8 x 4 SDR frame of two dark columns, then six light ones.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn dark_then_light() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, 8, 4);
    for plane in 0..frame.planes() {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride) {
            for (x, sample) in row.iter_mut().enumerate() {
                *sample = match (plane, x) {
                    (0, 0..2) => 40,
                    (0, _) => 200,
                    _ => 128,
                };
            }
        }
    }
    frame
}

/// Eight columns 25 pixels wide, the edge between the dark and the light
/// a quarter of the way into the seventh pixel: nearest mixes no pixel,
/// sharp that one, smooth the three about it. Drawn smaller, each the
/// same.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn sharp_mixes_the_pixel_an_edge_falls_in_where_nearest_mixes_none_and_smooth_more() {
    use gpui::Upscaling::{Nearest, Sharp, Smooth};

    let picture = YuvConverter::default()
        .convert(&dark_then_light(), None)
        .unwrap()
        .unwrap();
    // How many of the first row's pixels are the dark's, then between,
    // then the light's.
    let counted = |drawn: Vec<[f32; 4]>| {
        let parts: Vec<f32> = drawn[..25]
            .iter()
            .map(|pixel| (pixel[0] - drawn[0][0]) / (drawn[24][0] - drawn[0][0]))
            .collect();
        let dark = parts.iter().take_while(|part| part.abs() < 0.02).count();
        let light = parts
            .iter()
            .rev()
            .take_while(|part| (*part - 1.).abs() < 0.02)
            .count();
        (dark, 25 - dark - light, light)
    };
    let Some(drawn) = upscaled(&picture, (25, 4), Nearest) else {
        return;
    };
    assert_eq!(counted(drawn), (6, 0, 19), "nearest");
    let drawn = upscaled(&picture, (25, 4), Sharp).unwrap();
    assert_eq!(counted(drawn), (6, 1, 18), "sharp");
    let drawn = upscaled(&picture, (25, 4), Smooth).unwrap();
    assert_eq!(counted(drawn), (5, 3, 17), "smooth");

    let smaller = upscaled(&picture, (5, 2), Smooth).unwrap();
    for upscaling in [Sharp, Nearest] {
        assert_eq!(
            upscaled(&picture, (5, 2), upscaling).unwrap(),
            smaller,
            "{upscaling:?}"
        );
    }
}

/// The GPU is handed the matrix of the primaries an HDR frame says it has,
/// BT.2020's where it says none, and the frame read back says the same.
#[test]
fn an_hdr_pictures_primaries_go_with_it_and_come_back_read() {
    use crate::tests::{RED_PRIMARIES, red_hdr10};
    // 80, 20 and 10 nits of sRGB's, as light in each of the primaries.
    let light = |primaries| match primaries {
        color::Primaries::SMPTE432 => [69.348, 21.992, 11.920],
        color::Primaries::BT709 => [80.0, 20.0, 10.0],
        _ => [57.211, 24.032, 12.028],
    };
    for primaries in RED_PRIMARIES {
        let frame = red_hdr10(primaries, Pixel::YUV420P10LE);
        let picture = YuvConverter::default()
            .convert(&frame, None)
            .unwrap()
            .unwrap();
        let nits = rgb(&picture.frame.color().to_srgb_primaries, light(primaries));
        let near =
            (nits.iter().zip([80.0, 20.0, 10.0])).all(|(a, b): (&f32, f32)| (a - b).abs() < 0.05);
        assert!(near, "{primaries:?}: {nits:?}");
        assert_eq!(picture.colors.primaries, primaries);
    }
}
