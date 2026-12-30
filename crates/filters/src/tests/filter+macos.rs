use std::slice;

use ffmpeg_next::format::Pixel;

use super::*;
use crate::tests::reference::{
    Values, frame_deblocked, frame_fields, made, planes_debanded, read, set_fields,
};
use crate::{Filter, Filters};

/// A pixel buffer of `fourcc`, holding `frame`'s samples, NV12's or
/// P010's, as VideoToolbox would decode them.
fn buffer_of(fourcc: &[u8; 4], frame: &frame::Video) -> CVPixelBuffer {
    let key = (
        u32::from_be_bytes(*fourcc),
        frame.width() as usize,
        frame.height() as usize,
    );
    let buffer = pixel_buffer_pool(key)
        .unwrap()
        .create_pixel_buffer()
        .unwrap();
    let layout = Layout::of(frame).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    for (index, plane) in layout.planes.iter().enumerate() {
        let (data, stride) = ffmpeg_safe::plane(frame, index).unwrap();
        // SAFETY: the buffer is locked.
        let into = unsafe { buffer.get_base_address_of_plane(index) }.cast::<u8>();
        let into_stride = buffer.get_bytes_per_row_of_plane(index);
        for y in 0..plane.height as usize {
            let row = &data[y * stride..][..plane.row_bytes()];
            // SAFETY: locked, the plane has its height's rows, each its
            // bytes a row long, at least a row of the frame's.
            unsafe {
                let to = slice::from_raw_parts_mut(into.add(y * into_stride), row.len());
                to.copy_from_slice(row);
            }
        }
    }
    buffer.unlock_base_address(0);
    buffer
}

/// `buffer`'s planes' values, as the filters read them.
fn buffer_values(buffer: &CVPixelBuffer) -> Vec<Values> {
    let layout = buffer_layout(buffer).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    let planes = (layout.planes.iter().enumerate())
        .map(|(index, plane)| {
            let stride = buffer.get_bytes_per_row_of_plane(index);
            // SAFETY: the buffer is locked.
            let data = unsafe { buffer.get_base_address_of_plane(index) }.cast::<u8>();
            // SAFETY: locked, the plane has its height's rows, `stride`
            // bytes apart.
            let data = unsafe { slice::from_raw_parts(data, stride * plane.height as usize) };
            read(data, stride, plane)
        })
        .collect();
    buffer.unlock_base_address(0);
    planes
}

/// `frame`, in memory, as VideoToolbox would decode it into a pixel
/// buffer of `fourcc`.
fn decoded(fourcc: &[u8; 4], frame: &frame::Video) -> frame::Video {
    wrapped(frame, &buffer_of(fourcc, frame)).unwrap()
}

fn frames(format: Pixel, unit: i32) -> Vec<frame::Video> {
    (0..3)
        .map(|at| {
            made(format, (34, 20), Some(true), |plane, x, y, c| {
                let block = (x / 8 + y / 8 + plane + c) as i32 % 4;
                (70 + block * 4 + (x as i32 * 5 + y as i32 * (at + 1)) % 7) * unit
            })
        })
        .collect()
}

/// A frame like `like` that VideoToolbox decoded, and that FFmpeg can't copy
/// into memory: its pixel buffer isn't of the format its frames say.
fn unreadable(like: &frame::Video) -> frame::Video {
    let (width, height) = (like.width(), like.height());
    let key = (
        u32::from_be_bytes(*b"BGRA"),
        width as usize,
        height as usize,
    );
    let buffer = pixel_buffer_pool(key)
        .unwrap()
        .create_pixel_buffer()
        .unwrap();
    let mut frame = wrapped(like, &buffer).unwrap();
    // SAFETY: the frames' context is made here, its fields plain numbers, and
    // the frame holds the one reference to it. The device it's of is let go
    // of here, as the context has a reference of its own.
    unsafe {
        let mut device =
            ffi::av_hwdevice_ctx_alloc(ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX);
        assert!(!device.is_null());
        let frames = ffi::av_hwframe_ctx_alloc(device);
        ffi::av_buffer_unref(&raw mut device);
        assert!(!frames.is_null());
        let context = (*frames).data.cast::<ffi::AVHWFramesContext>();
        (*context).format = ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX;
        (*context).sw_format = ffi::AVPixelFormat::AV_PIX_FMT_NV12;
        (*context).width = width as i32;
        (*context).height = height as i32;
        (*frame.as_mut_ptr()).hw_frames_ctx = frames;
    }
    assert!(layout::on_hardware(&frame) && !takes(&frame));
    assert!(layout::in_memory(&frame).is_none());
    frame
}

/// A frame that can't be read shows as it is, in its turn, after the frame
/// held before it, and those after it are filtered as before.
#[test]
fn a_frame_that_cant_be_read_shows_as_it_is_in_its_turn() {
    let frames = frames(Pixel::NV12, 1);
    let unreadable = unreadable(&frames[1]);
    let shown = |deinterlace: bool| {
        let filters = Filters {
            deinterlace,
            deblock: Deblock::Light,
            deband: Deband::Light,
        };
        let mut filter = Filter::new(filters, 0.04);
        let mut out = filter.push(&frames[0], 0.0);
        out.extend(filter.push(&unreadable, 0.04));
        assert_eq!(out.last().map(|last| last.time), Some(0.04), "at once");
        out.extend(filter.push(&frames[2], 0.08));
        out.extend(filter.finish());
        for frame in out.iter().filter(|frame| frame.time == 0.04) {
            let buffer = pixel_buffer(&frame.frame).unwrap();
            assert_eq!(buffer, pixel_buffer(&unreadable).unwrap(), "as it came");
        }
        out.iter().map(|frame| frame.time).collect::<Vec<_>>()
    };
    assert_eq!(shown(false), [0.0, 0.04, 0.08]);
    assert_eq!(shown(true), [0.0, 0.02, 0.04, 0.08, 0.1]);
}

/// Frames VideoToolbox decoded are filtered where they are, on the GPU,
/// into pixel buffers of their own of the same format, as frames in memory
/// are; the frames they were made of are left as they were.
#[test]
fn filters_videotoolbox_frames_where_they_are() {
    for (fourcc, format, unit) in [(b"420v", Pixel::NV12, 1), (b"x420", Pixel::P010LE, 4)] {
        let frames = frames(format, unit);
        let wrapped: Vec<_> = frames.iter().map(|frame| decoded(fourcc, frame)).collect();
        let before: Vec<_> = (wrapped.iter())
            .map(|frame| buffer_values(&pixel_buffer(frame).unwrap()))
            .collect();
        let filters = Filters {
            deinterlace: true,
            deblock: Deblock::Light,
            deband: Deband::Strong,
        };
        let mut filter = Filter::new(filters, 0.04);
        let mut out = Vec::new();
        for (at, frame) in wrapped.iter().enumerate() {
            out.extend(filter.push(frame, at as f64 * 0.04));
        }
        out.extend(filter.finish());
        assert_eq!(out.len(), 6, "{format:?}");
        let deblocked: Vec<_> = (frames.iter())
            .map(|frame| frame_deblocked(frame, Deblock::Light))
            .collect();
        for (at, pair) in out.chunks(2).enumerate() {
            let now = &deblocked[at];
            let [first, second] = frame_fields(
                at.checked_sub(1).map_or(now, |before| &deblocked[before]),
                now,
                deblocked.get(at + 1).unwrap_or(now),
                true,
            );
            for (made, expected) in pair.iter().zip([first, second]) {
                let expected = planes_debanded(expected, &frames[at], Deband::Strong);
                assert!(takes(&made.frame), "{format:?}: a VideoToolbox frame");
                assert!(!layout::on_hardware(&made.frame), "of no hardware frames");
                let buffer = pixel_buffer(&made.frame).unwrap();
                let source = pixel_buffer(&wrapped[at]).unwrap();
                assert_ne!(
                    buffer.as_concrete_TypeRef(),
                    source.as_concrete_TypeRef(),
                    "a buffer of its own"
                );
                assert_eq!(buffer.get_pixel_format(), u32::from_be_bytes(*fourcc));
                assert_eq!(buffer_values(&buffer), expected, "{format:?} {at}");
                assert_eq!(layout::fields(&made.frame), None);
            }
        }
        let after: Vec<_> = (wrapped.iter())
            .map(|frame| buffer_values(&pixel_buffer(frame).unwrap()))
            .collect();
        assert_eq!(before, after, "{format:?}: left as they were");
    }
}

/// Frames in memory aren't taken where they are, nor those VideoToolbox
/// decoded into a pixel buffer of a format the shaders don't read; one
/// such with no hardware frames to copy it into memory by passes as it
/// is.
#[test]
fn takes_frames_in_pixel_buffers_of_two_planes_alone() {
    let frame = made(Pixel::NV12, (16, 8), Some(true), |_, x, _, _| x as i32);
    assert!(!takes(&frame));
    assert!(takes(&decoded(b"420v", &frame)));
    let bgra = pixel_buffer_pool((u32::from_be_bytes(*b"BGRA"), 16, 8))
        .unwrap()
        .create_pixel_buffer()
        .unwrap();
    let mut other = wrapped(&frame, &bgra).unwrap();
    set_fields(&mut other, Some(true));
    assert!(!takes(&other));
    assert!(buffer_layout(&bgra).is_none());
    let mut filter = Filter::new(
        Filters {
            deblock: Deblock::Strong,
            ..Filters::default()
        },
        0.04,
    );
    let out = filter.push(&other, 0.0);
    assert_eq!(out.len(), 1);
    let passed = pixel_buffer(&out[0].frame).unwrap();
    assert_eq!(passed.as_concrete_TypeRef(), bgra.as_concrete_TypeRef());
}

/// A VideoToolbox frame made of filtered planes takes the properties and
/// hardware frames of the frame it was made like.
#[test]
fn makes_frames_like_the_decoders() {
    let mut frame = made(Pixel::NV12, (16, 8), None, |_, x, _, _| x as i32);
    frame.set_pts(Some(90));
    let buffer = buffer_of(b"420v", &frame);
    let made = wrapped(&frame, &buffer).unwrap();
    assert_eq!(made.pts(), Some(90));
    assert_eq!((made.width(), made.height()), (16, 8));
    assert_eq!(
        pixel_buffer(&made).unwrap().as_concrete_TypeRef(),
        buffer.as_concrete_TypeRef()
    );
}
