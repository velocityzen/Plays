//! Encoding, which needs a hardware encoder.

use super::*;

#[test]
fn keeps_the_frame_it_encoded_to_scale_the_next_into() {
    let (width, height) = (320, 240);
    let codec = VideoCodec::H264;
    if !crate::testing::encodes_here(codec, false) {
        return;
    }
    let mut encoder = VideoEncoder::open(&VideoSettings {
        encoder: Encoders::default()
            .video(codec, width, height, false)
            .unwrap(),
        codec,
        width,
        height,
        ten_bit: false,
        bit_rate: 1_000_000,
        time_base: Rational::new(1, 25),
        frame_rate: Some(Rational::new(25, 1)),
        colors: None,
        reshapes: false,
        global_header: false,
    })
    .unwrap();
    // SAFETY: reading a field of a valid frame.
    let pixels = |frame: &frame::Video| unsafe { (*frame.as_ptr()).data[0] };
    let frame = frame::Video::new(Pixel::NV12, width, height);
    let at = pixels(&frame);
    encoder.encode(Prepared::Frame(frame), 0, true).unwrap();
    assert_eq!(encoder.spare.as_ref().map(pixels), Some(at));
}

/// Re-encoded video says its pixels are square, H.264 too, which
/// VideoToolbox says nothing of the shape of, in its packets' headers and
/// in a global one: a receiver told no shape stretches it to its screen.
#[test]
fn says_its_pixels_are_square() {
    let (width, height) = (320, 240);
    for codec in [VideoCodec::H264, VideoCodec::Hevc] {
        if !crate::testing::encodes_here(codec, false) {
            continue;
        }
        for global_header in [false, true] {
            let mut encoder = VideoEncoder::open(&VideoSettings {
                encoder: Encoders::default()
                    .video(codec, width, height, false)
                    .unwrap(),
                codec,
                width,
                height,
                ten_bit: false,
                bit_rate: 1_000_000,
                time_base: Rational::new(1, 25),
                frame_rate: Some(Rational::new(25, 1)),
                colors: None,
                reshapes: false,
                global_header,
            })
            .unwrap();
            let mut decoder = codec::context::Context::from_parameters(encoder.parameters())
                .unwrap()
                .decoder()
                .video()
                .unwrap();
            let (mut packet, mut decoded) = (Packet::empty(), frame::Video::empty());
            let mut shapes = Vec::new();
            let mut decode = |encoder: &mut VideoEncoder| {
                while encoder.receive(&mut packet) {
                    decoder.send_packet(&packet).unwrap();
                    while decoder.receive_frame(&mut decoded).is_ok() {
                        shapes.push(decoded.aspect_ratio());
                    }
                }
            };
            for pts in 0..3 {
                let mut frame = frame::Video::new(Pixel::NV12, width, height);
                for (plane, value) in [(0, 60), (1, 128)] {
                    ffmpeg_safe::plane_mut(&mut frame, plane)
                        .unwrap()
                        .0
                        .fill(value);
                }
                encoder
                    .encode(Prepared::Frame(frame), pts, pts == 0)
                    .unwrap();
                decode(&mut encoder);
            }
            encoder.send_eof().unwrap();
            decode(&mut encoder);
            assert!(!shapes.is_empty(), "{codec:?}");
            assert!(
                shapes.iter().all(|shape| *shape == Rational::new(1, 1)),
                "{codec:?}, global header {global_header}: {shapes:?}"
            );
        }
    }
}
