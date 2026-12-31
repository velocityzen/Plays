use core_foundation::number::CFNumber;

use super::*;
use crate::dovi::tests::rpu_frame;
use crate::tests::look;
use crate::yuv::tests::stored_bottom_up;

/// A grey 10-bit frame that doesn't say its colors.
fn grey_frame() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::P010LE, 16, 16);
    for plane in 0..2 {
        ffmpeg_safe::plane_mut(&mut frame, plane)
            .unwrap()
            .0
            .fill(0x80);
    }
    frame
}

/// A grey 10-bit BT.2020 PQ frame.
fn pq_frame() -> frame::Video {
    let mut frame = grey_frame();
    tag_pq(&mut frame);
    frame
}

/// Tag `frame` as video range BT.2020 PQ.
fn tag_pq(frame: &mut frame::Video) {
    frame.set_color_range(color::Range::MPEG);
    frame.set_color_space(color::Space::BT2020NCL);
    frame.set_color_primaries(color::Primaries::BT2020);
    frame.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
}

#[test]
fn a_surface_carries_its_videos_peak_and_gives_it_back_read() {
    let mut converter = Converter::new().unwrap();
    let mut mastered = pq_frame();
    hdr::attach_peak(&mut mastered, 1000.0).unwrap();
    let surface = converter.upload(&mastered, 16, 16).unwrap();
    assert_eq!(look(&surface).peak_nits, Some(1000.0));
    assert_eq!(hdr::peak_nits(&surface.read().unwrap()), Some(1000.0));

    let unsaid = converter.upload(&pq_frame(), 16, 16).unwrap();
    assert_eq!(look(&unsaid).peak_nits, None);
    assert_eq!(hdr::peak_nits(&unsaid.read().unwrap()), None);

    // Dolby Vision's, from its RPU.
    let surface = converter
        .upload(&rpu_frame((16, 16), [512; 3], 3079), 16, 16)
        .unwrap();
    let peak = look(&surface).peak_nits.unwrap();
    assert!((peak - 1000.6).abs() < 0.1, "{peak}");
}

/// A Dolby Vision surface gives the part of its frame its shot's picture
/// fills, as level 5 says, scaled or not; one without bars, none.
#[test]
fn a_surface_gives_the_part_of_its_frame_its_shots_picture_fills() {
    use ::hdr::ActiveArea;
    use ::hdr::testing::{Block, attach_rpu_blocks, profile5};
    use ffmpeg_safe::sys;

    let barred = |[left, right, top, bottom]: [u16; 4]| {
        let mut frame = pq_frame();
        let (header, mapping, color) = profile5();
        let level1 = Block::L1(sys::DmLevel1 {
            min_pq: 12,
            max_pq: 3026,
            avg_pq: 1716,
        });
        let level5 = Block::L5(sys::DmLevel5 {
            left_offset: left,
            right_offset: right,
            top_offset: top,
            bottom_offset: bottom,
        });
        attach_rpu_blocks(&mut frame, &header, &mapping, &color, &[level1, level5]);
        frame
    };
    let mut converter = Converter::new().unwrap();
    let boxed = barred([2, 2, 3, 3]);
    let area = ActiveArea::new([2, 2, 3, 3], [16, 16]);
    assert!(area.is_some());
    for size in [16, 8] {
        let surface = converter.upload(&boxed, size, size).unwrap();
        assert_eq!(surface.active_area(), area, "at {size}");
        assert_eq!(crate::Picture::Frame(surface).active_area(), area);
    }
    let whole = converter.upload(&barred([0; 4]), 16, 16).unwrap();
    assert_eq!(whole.active_area(), None);
    assert_eq!(
        converter.upload(&pq_frame(), 16, 16).unwrap().active_area(),
        None
    );
}

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceGetID(surface: *const c_void) -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(object: *const c_void) -> *const c_void;
    fn CFRelease(object: *const c_void);
    fn CFGetRetainCount(object: *const c_void) -> isize;
}

/// The IOSurface behind `surface`.
pub fn surface_id(surface: &Surface) -> u32 {
    // SAFETY: the surface keeps its buffer, and the buffer its IOSurface.
    unsafe {
        IOSurfaceGetID(CVPixelBufferGetIOSurface(
            surface.buffer().as_concrete_TypeRef(),
        ))
    }
}

/// A surface's IOSurface held on to, to see whether anything else holds
/// it once the surface is let go of.
pub struct Watched(*const c_void);

impl Watched {
    pub fn of(surface: &Surface) -> Self {
        // SAFETY: the surface keeps its buffer, and the buffer its
        // IOSurface, which this holds from now on.
        Self(unsafe {
            CFRetain(CVPixelBufferGetIOSurface(
                surface.buffer().as_concrete_TypeRef(),
            ))
        })
    }

    /// Whether anything but this holds it: a pool, for one.
    pub fn held(&self) -> bool {
        // SAFETY: this holds it.
        unsafe { CFGetRetainCount(self.0) > 1 }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        // SAFETY: held since it was watched.
        unsafe { CFRelease(self.0) }
    }
}

/// Surfaces made by `make`, pooled unless it's told they may be kept:
/// one given back is held by the pool and made again; while they may be
/// kept, none is the pool's, and each is let go of once it's dropped; once
/// they're no longer, the pool's again.
#[track_caller]
fn kept_apart(mut make: impl FnMut(bool) -> Surface) {
    let first = make(false);
    let (given_back, watched) = (surface_id(&first), Watched::of(&first));
    drop(first);
    assert!(watched.held(), "held by the pool");
    assert_eq!(surface_id(&make(false)), given_back, "made again");
    for _ in 0..3 {
        let kept = make(true);
        assert_ne!(surface_id(&kept), given_back);
        let watched = Watched::of(&kept);
        drop(kept);
        assert!(!watched.held(), "let go of");
    }
    assert_eq!(surface_id(&make(false)), given_back, "the pool's");
}

#[test]
fn surfaces_that_may_be_kept_are_each_their_own_not_a_pools() {
    // Converted on the GPU; copied as they are, as drawn.
    for frame in [planar_8_bit(16, 16), pq_frame()] {
        let mut converter = Converter::new().unwrap();
        kept_apart(|kept| {
            converter.set_kept(kept);
            converter.upload(&frame, 16, 16).unwrap()
        });
    }
    let (_, raw) = crate::raw::tests::developing().swap_remove(0);
    let for_gpu = ForGpu::of(&raw).unwrap();
    let mut mosaics = Mosaics::default();
    kept_apart(|kept| {
        mosaics.set_kept(kept);
        mosaics.upload(&raw, &for_gpu).unwrap()
    });
}

#[test]
fn a_mosaic_of_no_rows_or_no_columns_is_refused_and_one_of_both_is_uploaded() {
    let (_, raw) = crate::raw::tests::developing().swap_remove(0);
    let for_gpu = ForGpu::of(&raw).unwrap();
    let mut mosaics = Mosaics::default();
    assert!(mosaics.upload(&raw, &for_gpu).is_ok());
    for (width, height) in [(raw.width(), 0), (0, raw.height()), (0, 0)] {
        let mut empty = raw.clone();
        // SAFETY: the frame is the test's own reference to the pictures;
        // its size, not theirs, is written.
        unsafe {
            (*empty.as_mut_ptr()).width = width as i32;
            (*empty.as_mut_ptr()).height = height as i32;
        }
        assert!(
            mosaics.upload(&empty, &for_gpu).is_err(),
            "{width} x {height}"
        );
    }
}

/// A 10-bit 4:2:0 frame of `width` x `height`, every sample different,
/// tagged as `pq_frame` is.
fn planar_frame(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, width, height);
    for plane in 0..3 {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (row, samples) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let value = (plane * 389 + row * 61 + x * 7) % 1024;
                *sample = (value as u16).to_le_bytes();
            }
        }
    }
    tag_pq(&mut frame);
    frame
}

/// The first `bytes` of each of a plane's `rows`.
fn rows((plane, stride): (&[u8], usize), rows: usize, bytes: usize) -> Vec<&[u8]> {
    plane
        .chunks(stride)
        .take(rows)
        .map(|row| &row[..bytes])
        .collect()
}

/// The P010 rows of a 10-bit 4:2:0 frame, as P010 has them: each sample
/// in the high 10 bits, the chroma planes interleaved.
fn p010_of(frame: &frame::Video) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let sample = |plane: usize, x: usize, y: usize| {
        let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
        let at = y * stride + 2 * x;
        (u16::from_le_bytes([data[at], data[at + 1]]) << 6).to_le_bytes()
    };
    let luma = (0..h)
        .map(|y| (0..w).flat_map(|x| sample(0, x, y)).collect())
        .collect();
    let chroma = (0..h.div_ceil(2))
        .map(|y| {
            (0..w.div_ceil(2))
                .flat_map(|x| [sample(1, x, y), sample(2, x, y)].concat())
                .collect()
        })
        .collect();
    (luma, chroma)
}

#[test]
fn a_10_bit_frame_goes_into_p010_sample_for_sample() {
    for (width, height) in [(16, 8), (7, 5), (1, 1)] {
        let frame = planar_frame(width, height);
        let (w, h) = (width as usize, height as usize);
        let (luma_stride, chroma_stride) = (2 * w + 6, 4 * w.div_ceil(2) + 10);
        let mut luma = vec![0xab; luma_stride * h];
        let mut chroma = vec![0xab; chroma_stride * h.div_ceil(2)];
        let copied = to_p010(
            &frame,
            (&mut luma, luma_stride),
            (&mut chroma, chroma_stride),
        );
        assert!(copied.is_some(), "{width} x {height}");
        let pairs = 4 * w.div_ceil(2);
        let (expected_luma, expected_chroma) = p010_of(&frame);
        assert_eq!(
            rows((&luma, luma_stride), h, 2 * w),
            expected_luma,
            "{width} x {height}"
        );
        assert_eq!(
            rows((&chroma, chroma_stride), h.div_ceil(2), pairs),
            expected_chroma,
            "{width} x {height}"
        );
        // Past each row, left as it was.
        assert!(
            luma.chunks(luma_stride)
                .all(|row| row[2 * w..].iter().all(|&b| b == 0xab))
        );
        assert!(
            chroma
                .chunks(chroma_stride)
                .all(|row| row[pairs..].iter().all(|&b| b == 0xab))
        );
    }
    // As swscale makes them, where its chroma is whole.
    let frame = planar_frame(16, 8);
    let mut swscaled = frame::Video::new(Pixel::P010LE, 16, 8);
    scaling::Context::get(
        Pixel::YUV420P10LE,
        16,
        8,
        Pixel::P010LE,
        16,
        8,
        scaling::Flags::BILINEAR,
    )
    .unwrap()
    .run(&frame, &mut swscaled)
    .unwrap();
    let (luma, chroma) = p010_of(&frame);
    assert_eq!(rows(ffmpeg_safe::plane(&swscaled, 0).unwrap(), 8, 32), luma);
    assert_eq!(
        rows(ffmpeg_safe::plane(&swscaled, 1).unwrap(), 4, 32),
        chroma
    );
}

/// An 8-bit 4:2:0 frame, its samples numbered.
fn planar_8_bit(width: u32, height: u32) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, width, height);
    for plane in 0..3 {
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for (row, samples) in data.chunks_mut(stride).enumerate() {
            for (x, sample) in samples.iter_mut().enumerate() {
                *sample = ((plane * 89 + row * 61 + x * 7) % 256) as u8;
            }
        }
    }
    frame
}

/// 8-bit samples are a quarter of 10-bit ones: in P010, in the high byte.
#[test]
fn an_8_bit_frame_goes_into_p010_widened_sample_for_sample() {
    for (width, height) in [(16, 8), (7, 5), (1, 1)] {
        let frame = planar_8_bit(width, height);
        let (w, h) = (width as usize, height as usize);
        let (luma_stride, chroma_stride) = (2 * w + 6, 4 * w.div_ceil(2) + 10);
        let mut luma = vec![0xab; luma_stride * h];
        let mut chroma = vec![0xab; chroma_stride * h.div_ceil(2)];
        let copied = to_p010(
            &frame,
            (&mut luma, luma_stride),
            (&mut chroma, chroma_stride),
        );
        assert!(copied.is_some(), "{width} x {height}");
        let sample = |plane: usize, x: usize, y: usize| {
            let (data, stride) = ffmpeg_safe::plane(&frame, plane).unwrap();
            [0, data[y * stride + x]]
        };
        let expected_luma: Vec<Vec<u8>> = (0..h)
            .map(|y| (0..w).flat_map(|x| sample(0, x, y)).collect())
            .collect();
        let pairs = 4 * w.div_ceil(2);
        let expected_chroma: Vec<Vec<u8>> = (0..h.div_ceil(2))
            .map(|y| {
                (0..w.div_ceil(2))
                    .flat_map(|x| [sample(1, x, y), sample(2, x, y)].concat())
                    .collect()
            })
            .collect();
        assert_eq!(rows((&luma, luma_stride), h, 2 * w), expected_luma);
        assert_eq!(
            rows((&chroma, chroma_stride), h.div_ceil(2), pairs),
            expected_chroma
        );
        // Past each row, left as it was.
        assert!(
            luma.chunks(luma_stride)
                .all(|row| row[2 * w..].iter().all(|&b| b == 0xab))
        );
    }
    // Deeper than 10 bits, it's left to swscale.
    let deep = frame::Video::new(Pixel::YUV420P12LE, 16, 8);
    let (mut y, mut uv) = (vec![0; 32 * 8], vec![0; 32 * 4]);
    assert!(to_p010(&deep, (&mut y, 32), (&mut uv, 32)).is_none());
}

/// An 8-bit SDR frame in memory is a surface of its own 8-bit samples, the
/// chroma interleaved, in its own range, and scaled if smaller. One of more
/// bits, or HDR, is of 10.
#[test]
fn an_uploaded_8_bit_frame_shows_its_own_samples() {
    let mut converter = Converter::new().unwrap();
    for (width, height) in [(16, 8), (6, 4)] {
        for (range, format) in [
            (
                color::Range::MPEG,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            ),
            (
                color::Range::JPEG,
                kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            ),
        ] {
            let what = format!("{width} x {height}, {range:?}");
            let mut frame = planar_8_bit(width, height);
            frame.set_color_range(range);
            let surface = converter.upload(&frame, width, height).unwrap();
            assert_eq!(surface.buffer().get_pixel_format(), format, "{what}");
            let read = surface.read().unwrap();
            let (w, h) = (width as usize, height as usize);
            let plane = |index| ffmpeg_safe::plane(&frame, index).unwrap();
            let luma = ffmpeg_safe::plane(&read, 0).unwrap();
            assert_eq!(rows(luma, h, w), rows(plane(0), h, w), "{what}");
            let chroma = ffmpeg_safe::plane(&read, 1).unwrap();
            let expected: Vec<Vec<u8>> = rows(plane(1), h / 2, w / 2)
                .into_iter()
                .zip(rows(plane(2), h / 2, w / 2))
                .map(|(u, v)| u.iter().zip(v).flat_map(|(&u, &v)| [u, v]).collect())
                .collect();
            assert_eq!(rows(chroma, h / 2, w), expected, "{what}");
        }
    }
    let surface = converter.upload(&planar_8_bit(16, 8), 8, 4).unwrap();
    assert_eq!(surface.size(), (8, 4));

    let ten_bit = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
    let mut hdr = planar_8_bit(16, 8);
    tag_pq(&mut hdr);
    let deep = frame::Video::new(Pixel::YUV420P12LE, 16, 8);
    for frame in [hdr, deep] {
        let surface = converter.upload(&frame, 16, 8).unwrap();
        assert_eq!(
            surface.buffer().get_pixel_format(),
            ten_bit,
            "{:?}",
            frame.format()
        );
    }
}

/// Only 8-bit samples go into NV12.
#[test]
fn a_10_bit_frame_doesnt_go_into_nv12() {
    let (mut y, mut uv) = (vec![0; 32 * 8], vec![0; 32 * 4]);
    let copied = to_nv12(&planar_frame(16, 8), (&mut y, 32), (&mut uv, 32));
    assert!(copied.is_none());
}

#[test]
fn an_uploaded_10_bit_frame_shows_its_own_samples() {
    let mut converter = Converter::new().unwrap();
    let frame = planar_frame(16, 8);
    let read = converter.upload(&frame, 16, 8).unwrap().read().unwrap();
    assert_eq!(read.format(), Pixel::P010LE);
    let (luma, chroma) = p010_of(&frame);
    assert_eq!(rows(ffmpeg_safe::plane(&read, 0).unwrap(), 8, 32), luma);
    assert_eq!(rows(ffmpeg_safe::plane(&read, 1).unwrap(), 4, 32), chroma);
    // Smaller, it's scaled.
    let surface = converter.upload(&frame, 8, 4).unwrap();
    assert_eq!(surface.size(), (8, 4));
}

#[test]
fn an_uploaded_frame_stored_bottom_up_shows_the_right_way_up() {
    let mut converter = Converter::new().unwrap();
    let (luma, chroma) = p010_of(&planar_frame(16, 8));
    // After one stored top down, as it is.
    converter.upload(&planar_frame(16, 8), 16, 8).unwrap();
    // Every plane, then luma alone, as rawvideo's BottomUp stores it.
    for planes in [3, 1] {
        let stored = stored_bottom_up(planar_frame(16, 8), planes);
        let (mut y, mut uv) = (vec![0; 32 * 8], vec![0; 32 * 4]);
        assert!(to_p010(&stored, (&mut y, 32), (&mut uv, 32)).is_none());
        let read = converter.upload(&stored, 16, 8).unwrap().read().unwrap();
        assert_eq!(read.format(), Pixel::P010LE);
        let (read_luma, read_chroma) = (
            rows(ffmpeg_safe::plane(&read, 0).unwrap(), 8, 32),
            rows(ffmpeg_safe::plane(&read, 1).unwrap(), 4, 32),
        );
        assert_eq!(read_luma, luma, "{planes} planes");
        assert_eq!(read_chroma, chroma, "{planes} planes");
    }
}

#[test]
fn an_hdr_buffer_as_drawn_is_its_own_surface() {
    let video_range = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
    let pooled = || {
        pixel_buffer_pool(16, 16, video_range)
            .unwrap()
            .create_pixel_buffer()
            .unwrap()
    };
    let frame = pq_frame();
    let source = pooled();
    tag_colors(source.as_concrete_TypeRef(), &frame);
    let bt2020 = Some(DrawnMatrix::Bt2020);
    assert_eq!(as_drawn(&source, video_range, 16, 16), bt2020);
    assert_eq!(as_drawn(&source, video_range, 16, 8), None, "another size");
    assert_eq!(as_drawn(&source, video_range, 8, 16), None, "another size");
    let full_range = kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
    assert_eq!(as_drawn(&source, full_range, 16, 16), None, "another");
    // No matrix.
    assert_eq!(as_drawn(&pooled(), video_range, 16, 16), None);
    // Not on an IOSurface, gpui can't draw it.
    let plain = CVPixelBuffer::new(video_range, 16, 16, None).unwrap();
    tag_colors(plain.as_concrete_TypeRef(), &frame);
    assert_eq!(as_drawn(&plain, video_range, 16, 16), None);

    let mut converter = Converter::new().unwrap();
    let raw = source.as_concrete_TypeRef();
    let surface = converter
        .convert_buffer(&frame, (raw, Holder::Decoder), 16, 16)
        .unwrap();
    assert_eq!(surface.buffer().as_concrete_TypeRef(), raw);
    // Drawn by the gamma handed over with it.
    let bent = Look {
        gamma: [1.25, 0.8],
        ..Look::default()
    };
    let (drawn, look) = surface.for_drawing(bent);
    assert_eq!(drawn.as_concrete_TypeRef(), raw);
    assert_eq!(look.gamma, bent.gamma_of(surface.hdr));
    let smaller = converter
        .convert_buffer(&frame, (raw, Holder::Decoder), 8, 8)
        .unwrap();
    assert_ne!(smaller.buffer().as_concrete_TypeRef(), raw);
    assert_eq!(smaller.size(), (8, 8));
    // A copy carries its source's colors.
    let transfer = CFString::from(CVImageBufferKeys::TransferFunction);
    let pq = CFString::from(CVImageBufferTransferFunction::SMPTE_ST_2084_PQ);
    let carried = smaller
        .buffer()
        .as_buffer()
        .get_attachment(&transfer, None)
        .and_then(|value| value.downcast::<CFString>());
    assert_eq!(carried, Some(pq));
    let plain = converter
        .convert_buffer(
            &frame,
            (plain.as_concrete_TypeRef(), Holder::Decoder),
            16,
            16,
        )
        .unwrap();
    assert_ne!(plain.buffer().as_concrete_TypeRef(), raw);
    // One in BT.709's matrix goes into BT.2020's.
    let mut bt709 = pq_frame();
    bt709.set_color_space(color::Space::BT709);
    let other = pooled();
    let raw = other.as_concrete_TypeRef();
    let converted = converter
        .convert_buffer(&bt709, (raw, Holder::Decoder), 16, 16)
        .unwrap();
    assert_ne!(converted.buffer().as_concrete_TypeRef(), raw);
    assert_eq!(DrawnMatrix::of(converted.buffer()), bt2020);
}

/// An SDR frame in `space` and `range`, `width` x 16, and a decoder's
/// buffer in the format `code` that holds it: its luma `luma(x)` in every
/// row and its chroma the middle.
fn sdr_buffer(
    code: u32,
    space: color::Space,
    range: color::Range,
    width: u32,
    luma: impl Fn(usize) -> u16,
) -> (frame::Video, CVPixelBuffer) {
    let wide = code == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        || code == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
    let format = if wide { Pixel::P010LE } else { Pixel::NV12 };
    // Its colors alone are read.
    let mut frame = frame::Video::new(format, width, 16);
    frame.set_color_space(space);
    frame.set_color_range(range);
    let buffer = pixel_buffer(width, 16, code).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    for plane in 0..2 {
        let stride = buffer.get_bytes_per_row_of_plane(plane);
        let length = stride * buffer.get_height_of_plane(plane);
        // SAFETY: locked, the plane is its rows times the bytes a row.
        let bytes = unsafe {
            let base = buffer.get_base_address_of_plane(plane).cast::<u8>();
            slice::from_raw_parts_mut(base, length)
        };
        for row in bytes.chunks_mut(stride) {
            for x in 0..width as usize {
                match (plane, wide) {
                    (0, false) => row[x] = luma(x) as u8,
                    (0, true) => row[2 * x..][..2].copy_from_slice(&(luma(x) << 6).to_le_bytes()),
                    (_, false) => row[x] = 128,
                    (_, true) => row[2 * x..][..2].copy_from_slice(&(512u16 << 6).to_le_bytes()),
                }
            }
        }
    }
    buffer.unlock_base_address(0);
    (frame, buffer)
}

/// The formats SDR's drawn in as it is, each with its range, the code of
/// black and the codes from there to white.
const SDR_FORMATS: [(u32, color::Range, u16, u16); 4] = [
    (
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        color::Range::MPEG,
        16,
        219,
    ),
    (
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        color::Range::JPEG,
        0,
        255,
    ),
    (
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
        color::Range::MPEG,
        64,
        876,
    ),
    (
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        color::Range::JPEG,
        0,
        1023,
    ),
];

/// The decoder's buffer is an SDR frame's surface, in 8 bits or 10, either
/// range and each matrix gpui draws by. If it may be kept, it's a copy,
/// sample for sample, as the decoder's pool would hold on to its own. Each
/// reads back as it is, with its own colors.
#[test]
fn an_sdr_buffer_as_drawn_is_its_own_surface() {
    let mut converter = Converter::new().unwrap();
    for (code, range, black, _) in SDR_FORMATS {
        for space in [
            color::Space::BT709,
            color::Space::SMPTE170M,
            color::Space::BT2020NCL,
        ] {
            let what = format!("{code:#x}, {space:?}");
            let luma = |x: usize| black + 5 + x as u16;
            let (frame, buffer) = sdr_buffer(code, space, range, 16, luma);
            let raw = buffer.as_concrete_TypeRef();
            for kept in [false, true] {
                converter.set_kept(kept);
                let surface = converter
                    .convert_buffer(&frame, (raw, Holder::Decoder), 16, 16)
                    .unwrap();
                let its_own = surface.buffer().as_concrete_TypeRef() == raw;
                assert_eq!(its_own, !kept, "{what}, kept: {kept}");
                assert_eq!(surface.buffer().get_pixel_format(), code, "{what}");
                let read = surface.read().unwrap();
                let colors = Colors::of_frame(&read);
                assert_eq!((colors.space, colors.range), (space, range), "{what}");
                let row = ffmpeg_safe::plane(&read, 0).unwrap().0;
                let samples: Vec<u16> = match read.format() {
                    Pixel::NV12 => row[..16].iter().map(|&code| code.into()).collect(),
                    _ => (row[..32].as_chunks::<2>().0.iter())
                        .map(|&code| u16::from_le_bytes(code) >> 6)
                        .collect(),
                };
                let expected: Vec<u16> = (0..16).map(luma).collect();
                assert_eq!(samples, expected, "{what}, kept: {kept}");
            }
        }
    }
}

/// The copy of a decoder's buffer that may be kept has every byte of its
/// picture, the bits below a sample's 10 too, which gpui draws by. The
/// decoder's rows are longer than the copy's, and its size is odd.
#[test]
fn an_sdr_buffer_that_may_be_kept_is_copied_byte_for_byte() {
    const SIZE: (u32, u32) = (17, 9);
    let bytes_of = |buffer: &CVPixelBuffer, wide: bool| -> Vec<Vec<u8>> {
        assert_eq!(buffer.lock_base_address(kCVPixelBufferLock_ReadOnly), 0);
        let samples = [17, 18].map(|samples| samples * (1 + usize::from(wide)));
        let rows = (0..2).flat_map(|plane| {
            let stride = buffer.get_bytes_per_row_of_plane(plane);
            // SAFETY: locked, the plane is its rows times the bytes a row.
            let bytes = unsafe {
                let base = buffer.get_base_address_of_plane(plane).cast::<u8>();
                slice::from_raw_parts(base, stride * buffer.get_height_of_plane(plane))
            };
            let rows = bytes.chunks(stride);
            rows.map(move |row| row[..samples[plane]].to_vec())
        });
        let rows = rows.collect();
        buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
        rows
    };
    let mut converter = Converter::new().unwrap();
    converter.set_kept(true);
    for (code, range, ..) in SDR_FORMATS {
        let wide = code == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
            || code == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
        let format = if wide { Pixel::P010LE } else { Pixel::NV12 };
        let mut frame = frame::Video::new(format, SIZE.0, SIZE.1);
        frame.set_color_space(color::Space::BT709);
        frame.set_color_range(range);

        let no_properties = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
        let attributes = CFDictionary::from_CFType_pairs(&[
            (
                CFString::from(CVPixelBufferKeys::IOSurfaceProperties),
                no_properties.as_CFType(),
            ),
            (
                CFString::from(CVPixelBufferKeys::BytesPerRowAlignment),
                CFNumber::from(1024).as_CFType(),
            ),
        ]);
        let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
        let source = CVPixelBuffer::new(code, width, height, Some(&attributes)).unwrap();
        assert_eq!(source.lock_base_address(0), 0);
        for plane in 0..2 {
            let length =
                source.get_bytes_per_row_of_plane(plane) * source.get_height_of_plane(plane);
            // SAFETY: locked, the plane is its rows times the bytes a row.
            let bytes = unsafe {
                let base = source.get_base_address_of_plane(plane).cast::<u8>();
                slice::from_raw_parts_mut(base, length)
            };
            // No row is a multiple of 251 bytes, so each differs.
            for (at, byte) in bytes.iter_mut().enumerate() {
                *byte = (at % 251) as u8;
            }
        }
        source.unlock_base_address(0);

        let raw = source.as_concrete_TypeRef();
        let surface = converter
            .convert_buffer(&frame, (raw, Holder::Decoder), SIZE.0, SIZE.1)
            .unwrap();
        let copy = surface.buffer();
        assert_ne!(copy.as_concrete_TypeRef(), raw, "{code:#x}");
        assert_eq!(copy.get_pixel_format(), code);
        assert_eq!(DrawnMatrix::of(copy), Some(DrawnMatrix::Bt709), "{code:#x}");
        let strides = [&source, copy].map(|buffer| buffer.get_bytes_per_row_of_plane(0));
        assert!(strides[0] > strides[1], "{code:#x}: {strides:?}");
        assert_eq!(bytes_of(copy, wide), bytes_of(&source, wide), "{code:#x}");
    }
}

/// An SDR frame scaled, or in a matrix that gpui doesn't draw, is converted
/// in its own depth and range, to its own matrix where gpui draws by it, else
/// to BT.709's.
#[test]
fn an_sdr_buffer_not_as_drawn_is_converted_in_its_own_depth_and_range() {
    let mut converter = Converter::new().unwrap();
    for (code, range, black, _) in SDR_FORMATS {
        for (space, size, matrix) in [
            (color::Space::BT709, 8, DrawnMatrix::Bt709),
            (color::Space::SMPTE170M, 8, DrawnMatrix::Bt601),
            (color::Space::BT2020NCL, 8, DrawnMatrix::Bt2020),
            (color::Space::SMPTE240M, 16, DrawnMatrix::Bt709),
        ] {
            let (frame, buffer) = sdr_buffer(code, space, range, 16, |_| black + 100);
            let raw = buffer.as_concrete_TypeRef();
            let source = (raw, Holder::Decoder);
            let surface = converter
                .convert_buffer(&frame, source, size, size)
                .unwrap();
            let what = format!("{code:#x}, {space:?}");
            assert_ne!(surface.buffer().as_concrete_TypeRef(), raw, "{what}");
            assert_eq!(surface.size(), (size, size), "{what}");
            assert_eq!(surface.buffer().get_pixel_format(), code, "{what}");
            assert_eq!(DrawnMatrix::of(surface.buffer()), Some(matrix), "{what}");
        }
    }
}

/// Other chroma is converted to 4:2:0 of the same depth and range, and any
/// format of another kind to 10 bits.
#[test]
fn a_format_gpui_doesnt_draw_is_converted_to_the_nearest_it_does() {
    let code = |name: &[u8; 4]| u32::from_be_bytes(*name);
    for (source, drawn) in [
        (b"420v", b"420v"),
        (b"422v", b"420v"),
        (b"444v", b"420v"),
        (b"422f", b"420f"),
        (b"444f", b"420f"),
        (b"x422", b"x420"),
        (b"x444", b"x420"),
        (b"xf22", b"xf20"),
        (b"xf44", b"xf20"),
        (b"sv22", b"x420"),
        (b"y416", b"x420"),
    ] {
        let nearest = Samples::nearest(code(source)).format();
        assert_eq!(nearest, code(drawn), "{}", source.escape_ascii());
    }
    // And is so on the GPU.
    let mut converter = Converter::new().unwrap();
    let mut frame = frame::Video::new(Pixel::P010LE, 16, 16);
    frame.set_color_space(color::Space::BT709);
    let buffer = pixel_buffer(16, 16, code(b"x422")).unwrap();
    let source = (buffer.as_concrete_TypeRef(), Holder::Decoder);
    let surface = converter.convert_buffer(&frame, source, 16, 16).unwrap();
    assert_eq!(surface.buffer().get_pixel_format(), code(b"x420"));
    assert_eq!(DrawnMatrix::of(surface.buffer()), Some(DrawnMatrix::Bt709));
}

/// Every code of an SDR grey is shown as the light it codes, so steps of
/// one code are all as large: 8-bit codes aren't fitted to other 8-bit
/// ones on the way, which would take some twice as far as others. Scaled,
/// or copied to be kept, it's shown so too.
#[test]
fn every_code_of_an_sdr_grey_is_shown_as_its_own() {
    if !crate::testing::gpu_draws() {
        return;
    }
    let mut converter = Converter::new().unwrap();
    for (code, range, black, codes) in SDR_FORMATS {
        for space in [color::Space::BT709, color::Space::SMPTE170M] {
            // Each code four pixels wide.
            let width = (u32::from(codes) + 1) * 4;
            let grey = |x: usize| black + (x / 4) as u16;
            let (frame, buffer) = sdr_buffer(code, space, range, width, grey);
            let raw = buffer.as_concrete_TypeRef();
            for (times, kept) in [(1, false), (1, true), (2, false)] {
                converter.set_kept(kept);
                let size = (width / times, 16 / times);
                let surface = converter
                    .convert_buffer(&frame, (raw, Holder::Decoder), size.0, size.1)
                    .unwrap();
                let shown = shown(&surface, size);
                let row = &shown[..size.0 as usize];
                for (at, rgb) in row.iter().enumerate() {
                    // Between two codes, scaling mixes them.
                    let x = at * times as usize;
                    if times > 1 && !(4..width as usize - 4).contains(&x) {
                        continue;
                    }
                    let expected = (x / 4) as f32 / f32::from(codes);
                    let near = 0.3 / f32::from(codes).min(255.);
                    assert!(
                        rgb.iter().all(|channel| (channel - expected).abs() < near),
                        "{code:#x}, {space:?}, 1/{times}, kept: {kept}, code {}: {rgb:?}, not {expected}",
                        x / 4
                    );
                }
            }
        }
    }
}

/// An SDR surface's colors outside black and white are shown as those: a
/// video's codes go past both.
#[test]
fn an_sdr_code_past_white_is_shown_as_white_and_one_under_black_as_black() {
    if !crate::testing::gpu_draws() {
        return;
    }
    let mut converter = Converter::new().unwrap();
    let eight_bit = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    let past = |x: usize| if x < 8 { 1 } else { 254 };
    let range = color::Range::MPEG;
    let (frame, buffer) = sdr_buffer(eight_bit, color::Space::BT709, range, 16, past);
    let raw = buffer.as_concrete_TypeRef();
    let surface = converter
        .convert_buffer(&frame, (raw, Holder::Decoder), 16, 16)
        .unwrap();
    let shown = shown(&surface, (16, 16));
    assert_eq!((shown[0], shown[15]), ([0.; 3], [1.; 3]));
}

/// A decoder's buffer handed on twice, as it is, with other values of its
/// frame's each time, keeps the values of each: nothing of the second is on
/// the buffer, which the first may be drawn from meanwhile. HDR10's peak,
/// and Dolby Vision's reshaping and its peak.
#[test]
fn a_buffer_handed_on_twice_keeps_the_values_of_each() {
    use ::hdr::testing::profile5;

    let mastered_at = |nits| {
        let mut frame = pq_frame();
        hdr::attach_peak(&mut frame, nits).unwrap();
        frame
    };
    // Its luma's brighter half, which the frame's grey is in, `slope` times
    // as steep as `profile5` has it.
    let reshaped_by = |slope, source_max_pq| {
        let (header, mut mapping, mut color) = profile5();
        mapping.curves[0].poly_coef[1][2] *= slope;
        color.source_max_pq = source_max_pq;
        let mut frame = grey_frame();
        ::hdr::testing::attach_rpu(&mut frame, &header, &mapping, &color, None);
        frame
    };
    let pairs = [
        [mastered_at(1000.0), mastered_at(4000.0)],
        [reshaped_by(1, 3079), reshaped_by(2, 2081)],
    ];
    for (frames, dolby_vision) in pairs.iter().zip([false, true]) {
        let mut converter = Converter::new().unwrap();
        let source = converter.copy(&frames[0]).unwrap();
        let raw = source.as_concrete_TypeRef();
        let mut hand_on = |frame| {
            let surface = converter
                .convert_buffer(frame, (raw, Holder::Decoder), 16, 16)
                .unwrap();
            assert_eq!(surface.buffer().as_concrete_TypeRef(), raw);
            surface
        };
        let first = hand_on(&frames[0]);
        let (as_handed, on_it) = (look(&first), attachments(first.buffer()));
        let second = hand_on(&frames[1]);
        assert_eq!(attachments(first.buffer()), on_it, "written to");
        assert_eq!(look(&first), as_handed);
        assert_eq!(as_handed.reshaping.is_some(), dolby_vision);
        assert_ne!(look(&second).peak_nits, as_handed.peak_nits);
        if dolby_vision {
            assert_ne!(look(&second).reshaping, as_handed.reshaping);
            let tone = hdr::ToneMapping::default();
            let mut drawing = drawing((16, 16));
            let mut drawn = |surface| drawn_as(&mut drawing, &[surface], (16, 16), toned(tone));
            assert_ne!(drawn(&first), drawn(&second), "drawn by the same");
        }
    }
}

/// How many times brighter than SDR white the screen `drawn` draws on can
/// show: more than any picture here gets, in sRGB's primaries too, so none
/// is tone mapped.
const HEADROOM: f32 = 64.0;

/// `surface` drawn alone at `width` x `height`, as a window draws it, on a
/// screen with room for its every highlight, by Reinhard's curve, which
/// leaves light under its knee as it is: its light by pixel, in BT.2020's
/// primaries, SDR white 1.
pub(super) fn drawn(surface: &Surface, size: (u32, u32)) -> Vec<[f32; 3]> {
    drawn_by(&mut drawing(size), &[surface], size)
}

/// `surface`, SDR, drawn alone at `width` x `height`: what a window shows of
/// it by pixel, red, green and blue as encoded, black 0 and white 1.
pub fn shown(surface: &Surface, (width, height): (u32, u32)) -> Vec<[f32; 3]> {
    use gpui::{Bounds, point, px, size};

    let bounds = Bounds::new(
        point(px(0.), px(0.)),
        size(px(width as f32), px(height as f32)),
    );
    let (buffer, look) = surface.for_drawing(Look::default());
    drawing((width, height))
        .draw(&[(bounds, buffer, look)])
        .into_iter()
        .map(|[r, g, b, _]| [r, g, b])
        .collect()
}

/// Drawing `width` x `height` pixels as `drawn` does, frame after frame.
fn drawing((width, height): (u32, u32)) -> gpui::OffscreenSurfaces {
    use gpui::{DevicePixels, size};

    let at = size(DevicePixels(width as i32), DevicePixels(height as i32));
    gpui::OffscreenSurfaces::new(at, HEADROOM)
}

/// `surfaces` drawn by `drawing` side by side, each at `width` x
/// `height`, as `drawn` draws one.
fn drawn_by(
    drawing: &mut gpui::OffscreenSurfaces,
    surfaces: &[&Surface],
    size: (u32, u32),
) -> Vec<[f32; 3]> {
    let reinhard = hdr::ToneMapping {
        own: false,
        curve: hdr::ToneCurve::Reinhard,
    };
    drawn_as(drawing, surfaces, size, toned(reinhard))
}

/// The look with `tone`, no gamma bent.
pub(super) fn toned(tone: hdr::ToneMapping) -> Look {
    Look {
        tone,
        ..Look::default()
    }
}

/// As `drawn_by`, as `look` says.
pub(super) fn drawn_as(
    drawing: &mut gpui::OffscreenSurfaces,
    surfaces: &[&Surface],
    (width, height): (u32, u32),
    look: Look,
) -> Vec<[f32; 3]> {
    use gpui::{Bounds, point, px, size};

    // BT.2087's BT.709 to BT.2020, as drawing takes BT.2020 to sRGB's.
    const BT709_TO_BT2020: [[f32; 3]; 3] = [
        [0.6274, 0.3293, 0.0433],
        [0.0691, 0.9195, 0.0114],
        [0.0164, 0.0880, 0.8956],
    ];
    let drawn: Vec<_> = (surfaces.iter().enumerate())
        .map(|(at, surface)| {
            let bounds = Bounds::new(
                point(px((at as u32 * width) as f32), px(0.)),
                size(px(width as f32), px(height as f32)),
            );
            let (buffer, look) = surface.for_drawing(look);
            (bounds, buffer, look)
        })
        .collect();
    let gamma = look.gamma_of(true);
    // Undoing the gamma it's drawn with, then extended sRGB's curve.
    let light = |drawn: f32| {
        let encoded = drawn.abs().powf(gamma);
        let linear = if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        };
        linear.copysign(drawn)
    };
    drawing
        .draw(&drawn)
        .into_iter()
        .map(|[r, g, b, _]| {
            let rgb = [r, g, b].map(light);
            BT709_TO_BT2020.map(|row| (0..3).map(|at| row[at] * rgb[at]).sum())
        })
        .collect()
}

/// ProRes RAW's `frame`, its mosaic handed to the GPU to develop.
pub(super) fn on_the_gpu(frame: &frame::Video) -> Surface {
    let raw = ForGpu::of(frame).expect("ProRes RAW");
    let mosaic = Mosaics::default().upload(frame, &raw).unwrap();
    assert!(mosaic.is_raw());
    assert_eq!(mosaic.size(), raw.size);
    mosaic
}

/// ProRes RAW's `frame` as the CPU develops it, before 4:2:0 shares each
/// pair of rows' colors, so each pixel's own, as the GPU's are: its light
/// by pixel, in BT.2020's primaries, SDR white 1.
pub(super) fn on_the_cpu(frame: &frame::Video) -> Vec<[f32; 3]> {
    use crate::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};
    use crate::raw::tests::developed_signals;

    developed_signals(frame)
        .into_iter()
        .map(|signal| signal.map(|signal| pq_to_nits(signal) / REFERENCE_WHITE_NITS))
        .collect()
}

/// Assert each of `gpu`'s pixels, `width` a row, is as light as `cpu`'s:
/// no color more than a hundredth of the brightest color of either apart,
/// nor of a tenth of SDR white.
pub(super) fn assert_alike(gpu: &[[f32; 3]], cpu: &[[f32; 3]], width: usize, what: &str) {
    assert_eq!(gpu.len(), cpu.len(), "{what}");
    for (at, (&on_gpu, &on_cpu)) in gpu.iter().zip(cpu).enumerate() {
        let brightest = on_gpu.into_iter().chain(on_cpu).fold(0.1, f32::max);
        let apart = (0..3)
            .map(|c| (on_gpu[c] - on_cpu[c]).abs())
            .fold(0.0, f32::max);
        assert!(
            apart < 0.01 * brightest,
            "{what}, at ({}, {}): {on_gpu:?} on the GPU, {on_cpu:?} on the CPU",
            at % width,
            at / width
        );
    }
}

#[test]
fn the_gpu_develops_prores_raw_as_the_cpu_does() {
    use crate::raw::tests::{DEVELOPED, developing};

    let (width, height) = (DEVELOPED.0 as usize, DEVELOPED.1 as usize);
    for (what, frame) in developing() {
        let mosaic = on_the_gpu(&frame);
        let cpu = on_the_cpu(&frame);
        assert_eq!(cpu.len(), width * height, "{what}");
        let gpu = drawn(&mosaic, DEVELOPED);
        assert_alike(&gpu, &cpu, width, what);

        // Twice its size, each pixel between those around, mixed as a
        // texture's linear filter mixes them, those past the edge the
        // edge's.
        let twice = drawn(&mosaic, (2 * DEVELOPED.0, 2 * DEVELOPED.1));
        let mixed = crate::raw::tests::at_twice_the_size(&cpu, width, height);
        assert_alike(
            &twice,
            &mixed,
            2 * width,
            &format!("{what}, at twice its size"),
        );
    }
}

#[test]
fn a_prores_raw_surface_reads_back_developed_on_the_cpu() {
    use crate::raw::tests::{DEVELOPED, developed, developing, samples};

    // For a screenshot, as the GPU develops it.
    let (_, frame) = developing().remove(0);
    let read = on_the_gpu(&frame).read().unwrap();
    let cpu = developed(&frame);
    assert_eq!(read.format(), cpu.format());
    assert_eq!((read.width(), read.height()), DEVELOPED);
    assert_eq!(samples(&read), samples(&cpu));
}

#[test]
fn a_prores_raw_frame_develops_once_however_often_its_drawn() {
    use crate::raw::tests::{DEVELOPED, developing};

    let width = DEVELOPED.0 as usize;
    let mut frames = developing().into_iter();
    let (_, first) = frames.next().unwrap();
    let (what, next) = frames.find(|(what, _)| *what == "red past white").unwrap();
    let mut screen = drawing(DEVELOPED);
    let mut mosaics = Mosaics::default();
    let mosaic = mosaics
        .upload(&first, &ForGpu::of(&first).unwrap())
        .unwrap();
    for _ in 0..3 {
        let gpu = drawn_by(&mut screen, &[&mosaic], DEVELOPED);
        assert_alike(&gpu, &on_the_cpu(&first), width, "the first frame");
    }
    assert_eq!(screen.developed(), 1);

    // The next frame, often in the buffer the first was in, developed in
    // turn.
    drop(mosaic);
    let mosaic = mosaics.upload(&next, &ForGpu::of(&next).unwrap()).unwrap();
    let gpu = drawn_by(&mut screen, &[&mosaic], DEVELOPED);
    assert_alike(&gpu, &on_the_cpu(&next), width, what);
    assert_eq!(screen.developed(), 2);

    // Two at once, side by side, each developed into a picture of its own.
    let (other, third) = frames.next().unwrap();
    let beside = mosaics
        .upload(&third, &ForGpu::of(&third).unwrap())
        .unwrap();
    let mut wide = drawing((2 * DEVELOPED.0, DEVELOPED.1));
    let both = drawn_by(&mut wide, &[&mosaic, &beside], DEVELOPED);
    let half = |at: usize| -> Vec<[f32; 3]> {
        (both.chunks(2 * width))
            .flat_map(|row| &row[at * width..][..width])
            .copied()
            .collect()
    };
    assert_alike(&half(0), &on_the_cpu(&next), width, what);
    assert_alike(&half(1), &on_the_cpu(&third), width, other);
    assert_eq!(wide.developed(), 2);
}

/// `surface` drawn alone at `size`, as a window draws it, scaled up as
/// `upscaling` says, on a screen with room for its every highlight, by
/// Reinhard's curve: its pixels as drawn, row by row.
fn upscaled(
    surface: &Surface,
    (width, height): (u32, u32),
    upscaling: gpui::Upscaling,
) -> Vec<[f32; 4]> {
    use gpui::{Bounds, point, px, size};

    let (buffer, look) = surface.for_drawing(toned(hdr::ToneMapping {
        own: false,
        curve: hdr::ToneCurve::Reinhard,
    }));
    let bounds = Bounds::new(
        point(px(0.), px(0.)),
        size(px(width as f32), px(height as f32)),
    );
    drawing((width, height)).draw_upscaled(&[(bounds, buffer, look)], upscaling)
}

/// How far, at most, a color of a pixel of `big` is from that of the pixel
/// of `own` (`width` a row) it's in a block of, `times` as wide and high.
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

/// How far, at most, a color of a pixel of `own` (`width` a row) is from
/// that of the one after it in its row.
fn furthest_between_neighbors(own: &[[f32; 4]], width: usize) -> f32 {
    own.chunks(width)
        .flat_map(|row| row.windows(2))
        .map(|pair| {
            (0..3)
                .map(|c| (pair[0][c] - pair[1][c]).abs())
                .fold(0., f32::max)
        })
        .fold(0., f32::max)
}

/// A 10-bit Dolby Vision profile 5 frame whose samples differ pixel by
/// pixel: luma numbered, its chroma as `rpu_frame` has it.
fn numbered_dolby_vision((width, height): (u32, u32)) -> frame::Video {
    let mut frame = rpu_frame((width, height), [512, 300, 700], 3079);
    let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, 0).unwrap();
    for (row, samples) in data.chunks_mut(stride).enumerate() {
        for (x, sample) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let code = (100 + row * 61 + x * 37) % 1024;
            *sample = ((code as u16) << 6).to_le_bytes();
        }
    }
    frame
}

/// Each kind of surface, three times as big, sharp and nearest as blocks
/// of its pixels as drawn at its size, each the same in each of its
/// pixels; smooth, its pixels mixed with those beside them between their
/// middles.
#[test]
fn a_surface_scaled_up_sharp_or_nearest_shows_its_pixels_as_blocks_where_smooth_mixes_them() {
    use crate::raw::tests::developing;
    use gpui::Upscaling::{Nearest, Sharp, Smooth};

    let uploaded = |frame: &frame::Video| {
        let (width, height) = (frame.width(), frame.height());
        Converter::new()
            .unwrap()
            .upload(frame, width, height)
            .unwrap()
    };
    let surfaces = [
        ("SDR", uploaded(&planar_8_bit(16, 8))),
        ("HDR", uploaded(&planar_frame(16, 8))),
        ("Dolby Vision", uploaded(&numbered_dolby_vision((16, 8)))),
        ("ProRes RAW", on_the_gpu(&developing().remove(0).1)),
    ];
    for (what, surface) in &surfaces {
        let (width, height) = surface.size();
        let own = upscaled(surface, (width, height), Smooth);
        let neighbors = furthest_between_neighbors(&own, width as usize);
        assert!(neighbors > 0.002, "{what}: its pixels differ ({neighbors})");
        let big = |upscaling| upscaled(surface, (3 * width, 3 * height), upscaling);
        for upscaling in [Sharp, Nearest] {
            let off = furthest_from_blocks(&own, &big(upscaling), width as usize, 3);
            assert!(
                off < neighbors / 20.,
                "{what}, {upscaling:?}: {off} from its pixels, which differ by {neighbors}"
            );
        }
        let off = furthest_from_blocks(&own, &big(Smooth), width as usize, 3);
        assert!(
            off > neighbors / 5.,
            "{what}: {off} from its pixels, smooth"
        );
    }
}

/// An 8 x 4 SDR frame of two dark columns, then six light ones: the edge
/// between them where its chroma's columns meet too.
fn dark_then_light() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P, 8, 4);
    for plane in 0..3 {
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

/// How far each pixel of the first row of `drawn`, `width` a row, is from
/// its first's red to its last's, a part of the way.
fn parts_along(drawn: &[[f32; 4]], width: usize) -> Vec<f32> {
    let (first, last) = (drawn[0][0], drawn[width - 1][0]);
    drawn[..width]
        .iter()
        .map(|pixel| (pixel[0] - first) / (last - first))
        .collect()
}

/// How many of `parts`, as `parts_along` says, are the dark's, then
/// between, then the light's, in that order, or none if they're not.
fn dark_between_light(parts: &[f32]) -> Option<(usize, usize, usize)> {
    let dark = parts.iter().take_while(|part| part.abs() < 0.02).count();
    let light = parts
        .iter()
        .rev()
        .take_while(|part| (*part - 1.).abs() < 0.02)
        .count();
    let between = parts.len().checked_sub(dark + light)?;
    let middle = &parts[dark..dark + between];
    middle
        .iter()
        .all(|part| (0.02..0.98).contains(part))
        .then_some((dark, between, light))
}

/// Eight columns 25 pixels wide, 3.125 each, the edge between the dark and
/// the light a quarter of the way into the seventh pixel: nearest, dark to
/// there, light from there, the dark block a pixel narrower than the
/// first light one; sharp, that pixel between, mixed, blocks as wide as
/// each other; smooth, the three pixels about the edge between.
#[test]
fn sharp_mixes_the_pixel_an_edge_falls_in_where_nearest_mixes_none_and_smooth_more() {
    use gpui::Upscaling::{Nearest, Sharp, Smooth};

    let surface = Converter::new()
        .unwrap()
        .upload(&dark_then_light(), 8, 4)
        .unwrap();
    let parts = |upscaling| parts_along(&upscaled(&surface, (25, 4), upscaling), 25);
    for (upscaling, expected) in [
        (Nearest, (6, 0, 19)),
        (Sharp, (6, 1, 18)),
        (Smooth, (5, 3, 17)),
    ] {
        let parts = parts(upscaling);
        assert_eq!(
            dark_between_light(&parts),
            Some(expected),
            "{upscaling:?}: {parts:?}"
        );
    }
}

/// Drawn smaller than it is, a picture is mixed smoothly whichever way
/// it'd be scaled up.
#[test]
fn a_surface_drawn_smaller_is_the_same_scaled_up_any_way() {
    use gpui::Upscaling::{Nearest, Sharp, Smooth};

    let surface = Converter::new()
        .unwrap()
        .upload(&planar_8_bit(16, 8), 16, 8)
        .unwrap();
    let smooth = upscaled(&surface, (6, 3), Smooth);
    for upscaling in [Sharp, Nearest] {
        assert_eq!(
            upscaled(&surface, (6, 3), upscaling),
            smooth,
            "{upscaling:?}"
        );
    }
}

/// Each of `buffer`'s attachments, by its key, as it describes itself: what
/// was written to it.
pub(crate) fn attachments(buffer: &CVPixelBuffer) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = [
        kCVAttachmentMode_ShouldPropagate,
        kCVAttachmentMode_ShouldNotPropagate,
    ]
    .into_iter()
    .filter_map(|mode| buffer.as_buffer().get_attachments(mode))
    .flat_map(|attached| {
        let (keys, values) = attached.get_keys_and_values();
        // Read while `attached` holds them.
        let read: Vec<_> = (keys.into_iter().zip(values))
            .map(|(key, value)| {
                // SAFETY: the dictionary's keys are strings, held while it
                // is.
                let key = unsafe { CFString::wrap_under_get_rule(key as CFStringRef) };
                // SAFETY: its values are CoreFoundation objects, held while
                // it is.
                let value = unsafe { CFType::wrap_under_get_rule(value) };
                (key.to_string(), format!("{value:?}"))
            })
            .collect();
        read
    })
    .collect();
    all.sort();
    all
}

/// A 10-bit BT.2020 PQ frame whose luma is numbered pixel by pixel, up to
/// PQ's peak, with Dolby Vision's curve for its shot as its RPU gives it.
fn numbered_shot((width, height): (u32, u32)) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::P010LE, width, height);
    ffmpeg_safe::plane_mut(&mut frame, 1).unwrap().0.fill(0x80);
    let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, 0).unwrap();
    for (row, samples) in data.chunks_mut(stride).enumerate() {
        for (x, sample) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let code = (100 + row * 61 + x * 37) % 1024;
            *sample = ((code as u16) << 6).to_le_bytes();
        }
    }
    tag_pq(&mut frame);
    let trim = ::hdr::Trim::new(2081, [2310, 2048, 2363, 993, 2089]);
    let shot = ::hdr::ShotCurve::new([12, 1716, 3026], [2048; 3], 3079, &[trim]);
    hdr::attach_shot_curve(&mut frame, &shot).unwrap();
    frame
}

/// Drawn following its video's own curves, then not, then by another of
/// Plays', a Dolby Vision surface is handed over with its shot's curve,
/// then without it, with its gamma and Plays' curve each time, and is drawn
/// by them. Its buffer, which gpui reads on another thread meanwhile, is
/// written to none of those times.
#[test]
fn a_surface_is_drawn_by_how_its_handed_over_its_buffer_written_to_never() {
    use gpui::{DevicePixels, size};

    let frame = numbered_shot((16, 8));
    let surface = Converter::new().unwrap().upload(&frame, 16, 8).unwrap();
    let before = attachments(surface.buffer());
    let tone = |own, curve| toned(hdr::ToneMapping { own, curve });
    let (buffer, own) = surface.for_drawing(tone(true, hdr::ToneCurve::Bt2390));
    assert_eq!(
        buffer.as_concrete_TypeRef(),
        surface.buffer().as_concrete_TypeRef()
    );
    assert!(own.shot_curve.is_some(), "its shot's curve");
    assert_eq!(own.gamma, 1.);
    let (_, plays) = surface.for_drawing(tone(false, hdr::ToneCurve::Bt2390));
    assert_eq!((plays.scene_curve, plays.shot_curve), (None, None));
    let bt2390 = hdr::ToneCurve::Bt2390;
    assert_eq!((plays.gamma, plays.tone_curve), (own.gamma, bt2390));
    let (_, reinhard) = surface.for_drawing(tone(false, hdr::ToneCurve::Reinhard));
    let curve = hdr::ToneCurve::Reinhard;
    assert_eq!(reinhard.tone_curve, curve);
    assert_ne!(curve, bt2390);
    assert_eq!(attachments(surface.buffer()), before, "written to");
    // Drawn by them, on an SDR screen: Plays' curve isn't the shot's.
    let at = (16, 8);
    let mut drawing = gpui::OffscreenSurfaces::new(size(DevicePixels(16), DevicePixels(8)), 1.);
    let mut drawn = |look| drawn_as(&mut drawing, &[&surface], at, look);
    let by_own = drawn(tone(true, hdr::ToneCurve::Reinhard));
    assert_ne!(by_own, drawn(tone(false, hdr::ToneCurve::Reinhard)));
    assert_eq!(
        by_own,
        drawn(tone(true, hdr::ToneCurve::Bt2390)),
        "the shot's"
    );
    // And by the gamma handed over with it.
    let plain = tone(false, hdr::ToneCurve::Reinhard);
    let bent = Look {
        gamma: [1., 2.],
        ..plain
    };
    let (_, look) = surface.for_drawing(bent);
    assert_eq!(look.gamma, 2.);
    assert_ne!(drawn(bent), drawn(plain), "its gamma");
    // An SDR surface's too.
    let sdr = Converter::new()
        .unwrap()
        .upload(&planar_8_bit(16, 8), 16, 8)
        .unwrap();
    let bent = Look {
        gamma: [2., 1.],
        ..plain
    };
    let mut drawn = |look| drawn_as(&mut drawing, &[&sdr], at, look);
    assert_ne!(drawn(bent), drawn(plain), "an SDR surface's gamma");
}

/// A surface read back says the primaries its frame has, and shows its
/// color: copied from the decoder, or converted from another matrix.
#[test]
fn a_surface_read_back_has_its_frames_primaries() {
    use crate::tests::{RED, RED_PRIMARIES, red_hdr10};
    let mut converter = Converter::new().unwrap();
    for primaries in RED_PRIMARIES {
        let frame = red_hdr10(primaries, Pixel::P010LE);
        let surface = converter.upload(&frame, 16, 16).unwrap();
        let read = surface.read().unwrap();
        let said = match primaries {
            color::Primaries::Unspecified => color::Primaries::BT2020,
            said => said,
        };
        assert_eq!(Colors::of_frame(&read).primaries, said);
        let (_, _, pixels) =
            crate::decoder::convert_pixels(&mut None, None, &read, Look::default()).unwrap();
        let [blue, green, red, _] = pixels.as_chunks::<4>().0[8 * 16 + 8];
        let near = ([red, green, blue].iter().zip(RED)).all(|(got, want)| got.abs_diff(want) <= 2);
        assert!(near, "{primaries:?}: {:?}", [red, green, blue]);
    }
    let sdr = converter.upload(&planar_8_bit(16, 8), 16, 8).unwrap();
    assert_eq!(
        Colors::of_frame(&sdr.read().unwrap()).primaries,
        color::Primaries::Unspecified
    );
}
