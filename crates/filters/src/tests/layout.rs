use ffmpeg_next::format::Pixel;

use super::*;
use crate::tests::reference::set_fields;

fn plane(width: u32, height: u32, channels: u32, bits: u32, shift: u32, chroma: bool) -> Plane {
    Plane {
        width,
        height,
        channels,
        bytes: if bits > 8 { 2 } else { 1 },
        bits,
        shift,
        chroma,
    }
}

fn of(format: Pixel, width: u32, height: u32) -> Option<Layout> {
    Layout::of(&frame::Video::new(format, width, height))
}

#[test]
fn lays_out_planar_and_interleaved_chroma_at_its_size() {
    assert_eq!(
        of(Pixel::YUV420P, 17, 11).unwrap().planes,
        [
            plane(17, 11, 1, 8, 0, false),
            plane(9, 6, 1, 8, 0, true),
            plane(9, 6, 1, 8, 0, true),
        ]
    );
    assert_eq!(
        of(Pixel::NV12, 16, 10).unwrap().planes,
        [plane(16, 10, 1, 8, 0, false), plane(8, 5, 2, 8, 0, true)]
    );
    assert_eq!(
        of(Pixel::YUV422P, 8, 4).unwrap().planes[1],
        plane(4, 4, 1, 8, 0, true)
    );
    assert_eq!(
        of(Pixel::YUV411P, 8, 4).unwrap().planes[1],
        plane(2, 4, 1, 8, 0, true)
    );
    assert_eq!(
        of(Pixel::GRAY8, 5, 3).unwrap().planes,
        [plane(5, 3, 1, 8, 0, false)]
    );
}

#[test]
fn lays_out_ten_bits_low_or_high_in_two_bytes() {
    assert_eq!(
        of(Pixel::YUV420P10LE, 4, 4).unwrap().planes[0],
        plane(4, 4, 1, 10, 0, false)
    );
    assert_eq!(
        of(Pixel::P010LE, 4, 4).unwrap().planes,
        [plane(4, 4, 1, 10, 6, false), plane(2, 2, 2, 10, 6, true)]
    );
    assert_eq!(of(Pixel::P010LE, 4, 4).unwrap().planes[0].row_bytes(), 8);
}

#[test]
fn takes_no_rgb_palette_alpha_packed_or_big_endian_frames() {
    for format in [
        Pixel::RGB24,
        Pixel::BGRA,
        Pixel::PAL8,
        Pixel::YUVA420P,
        Pixel::YUYV422,
        Pixel::YUV420P10BE,
        Pixel::MonoWhite,
    ] {
        assert_eq!(of(format, 8, 8), None, "{format:?}");
    }
}

#[test]
fn takes_no_frame_stored_bottom_up_or_of_no_size() {
    let mut frame = frame::Video::new(Pixel::YUV420P, 8, 8);
    // SAFETY: the frame is valid; its first plane's rows read from its
    // last up, as FFmpeg stores a picture bottom up.
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).data[0] = (*raw).data[0].offset((7 * (*raw).linesize[0]) as isize);
        (*raw).linesize[0] = -(*raw).linesize[0];
    }
    assert_eq!(Layout::of(&frame), None);
    // SAFETY: as above, put back as it was, for FFmpeg to free.
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).linesize[0] = -(*raw).linesize[0];
        (*raw).data[0] = (*raw).data[0].offset(-(7 * (*raw).linesize[0]) as isize);
    }
    assert_eq!(Layout::of(&frame::Video::empty()), None);
}

#[test]
fn tells_a_frames_fields_and_makes_it_progressive() {
    let mut frame = frame::Video::new(Pixel::YUV420P, 4, 4);
    assert_eq!(fields(&frame), None);
    set_fields(&mut frame, Some(true));
    assert_eq!(fields(&frame), Some(true));
    set_fields(&mut frame, Some(false));
    assert_eq!(fields(&frame), Some(false));
    progressive(&mut frame);
    assert_eq!(fields(&frame), None);
    assert!(!frame.is_top_first());
}

#[test]
fn copies_a_frames_properties_into_one_like_it() {
    let mut frame = frame::Video::new(Pixel::NV12, 6, 4);
    frame.set_pts(Some(42));
    set_fields(&mut frame, Some(true));
    let made = like(&frame).unwrap();
    assert_eq!(
        (made.format(), made.width(), made.height(), made.pts()),
        (Pixel::NV12, 6, 4, Some(42))
    );
    assert_eq!(fields(&made), Some(true));
    assert!(!on_hardware(&made));
    assert!(in_memory(&frame).is_none(), "not on a hardware surface");
}
