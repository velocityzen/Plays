use super::*;

#[cfg(target_os = "macos")]
#[path = "encode+macos.rs"]
mod macos;

#[test]
fn a_frame_encoded_is_scaled_into_again_once_nothing_else_holds_it() {
    // SAFETY: reading a field of a valid frame.
    let pixels = |frame: &frame::Video| unsafe { (*frame.as_ptr()).data[0] };
    let made = || frame::Video::new(Pixel::NV12, 64, 32);
    let spare = made();
    let at = pixels(&spare);
    assert_eq!(pixels(&reused(Some(spare), Pixel::NV12, 64, 32)), at);
    // Held elsewhere too, as by an encoder till it's done with it.
    let spare = made();
    // SAFETY: the frame is valid; the clone holds its pixels too.
    let held = unsafe { frame::Video::wrap(ffi::av_frame_clone(spare.as_ptr())) };
    assert_ne!(
        pixels(&reused(Some(spare), Pixel::NV12, 64, 32)),
        pixels(&held)
    );
    // Another size or format.
    let smaller = reused(Some(made()), Pixel::NV12, 32, 32);
    assert_eq!((smaller.width(), smaller.height()), (32, 32));
    assert_eq!(
        reused(Some(made()), Pixel::P010LE, 64, 32).format(),
        Pixel::P010LE
    );
    let new = reused(None, Pixel::NV12, 64, 32);
    assert_eq!(
        (new.format(), new.width(), new.height()),
        (Pixel::NV12, 64, 32)
    );
}

#[test]
fn keeps_the_frame_it_encoded_to_scale_the_next_into() {
    let (width, height) = (320, 240);
    let codec = VideoCodec::H264;
    if !crate::testing::encodes_here(codec, false) {
        return;
    }
    let mut encoder = VideoEncoder::open(&VideoSettings {
        encoder: video_encoder(codec, width, height, false).unwrap(),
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
    encoder.encode(frame, 0, true).unwrap();
    assert_eq!(encoder.spare.as_ref().map(pixels), Some(at));
}

/// An encoder failing to open (too big a picture, or the hardware's
/// sessions used up) is left alone a while at that size, not for good.
#[test]
fn tries_an_encoder_again_after_it_fails_to_open() {
    let mut probed = Probed::default();
    let start = Instant::now();
    let first = os::video_encoders(VideoCodec::H264)[0];
    let never = |_: &'static str| -> bool { panic!("tried again") };

    // Too big for it, so none here at that size, for a while.
    let big = (8192, 4320);
    assert_eq!(
        probed.encoder(VideoCodec::H264, big, false, start, |_| false),
        None
    );
    let later = start + Duration::from_secs(10);
    assert_eq!(
        probed.encoder(VideoCodec::H264, big, false, later, never),
        None
    );
    // A size it takes is tried, and finds it; from then on it's had.
    let hd = (1920, 1080);
    assert_eq!(
        probed.encoder(VideoCodec::H264, hd, false, later, |_| true),
        Some(first)
    );
    assert_eq!(
        probed.encoder(VideoCodec::H264, (640, 360), false, later, never),
        Some(first)
    );

    // Busy at first, and free a minute on.
    let first = os::video_encoders(VideoCodec::Hevc)[0];
    assert_eq!(
        probed.encoder(VideoCodec::Hevc, hd, true, start, |_| false),
        None
    );
    let soon = start + Duration::from_secs(30);
    assert_eq!(
        probed.encoder(VideoCodec::Hevc, hd, true, soon, never),
        None
    );
    let minute = start + RETRY_AFTER;
    assert_eq!(
        probed.encoder(VideoCodec::Hevc, hd, true, minute, |_| true),
        Some(first)
    );
}

/// A stereo AAC encoder at 48 kHz.
fn aac() -> AudioEncoder {
    crate::init();
    AudioEncoder::open(&AudioSettings {
        codec: AudioCodec::Aac,
        channels: 2,
        sample_rate: 48_000,
        bit_rate: 128_000,
        global_header: false,
    })
    .unwrap()
}

/// Sound whose channels are in an uncommon order, the right before the
/// left, goes through one resampler from first to last, all of it, each
/// frame's layout freed with it as a decoder's is.
#[test]
fn keeps_one_resampler_for_channels_in_an_uncommon_order() {
    let mut encoder = aac();
    let mut encoded = Packet::empty();
    let mut made = None;
    for at in 0..10 {
        let mut decoded = frame::Audio::new(
            Sample::I16(ffmpeg::format::sample::Type::Packed),
            480,
            ChannelLayout::STEREO,
        );
        decoded.set_rate(48_000);
        decoded.data_mut(0).fill(0);
        // SAFETY: the frame is valid, and its layout its own to replace.
        unsafe {
            let layout = &mut (*decoded.as_mut_ptr()).ch_layout;
            ffi::av_channel_layout_uninit(layout);
            let name = c"FR+FL";
            assert_eq!(ffi::av_channel_layout_from_string(layout, name.as_ptr()), 0);
        }
        encoder
            .send(&mut decoded, f64::from(at) * 0.01, 0.0)
            .unwrap();
        while encoder.receive(&mut encoded) {}
        // SAFETY: only the address is compared.
        let resampler = encoder
            .resampler
            .as_ref()
            .map(|(r, _)| unsafe { r.as_ptr() });
        assert_eq!(*made.get_or_insert(resampler), resampler, "made again");
    }
    let reached = encoder.reached();
    assert!((reached - 0.1).abs() < 0.005, "reached {reached} s");
}

/// A decoded frame holding many of the encoder's, as a FLAC block or PCM
/// does, is encoded whole, in order: the fixture's 1024 samples at 8 kHz
/// are six frames of AAC at 48 kHz.
#[test]
fn encodes_frames_holding_many_of_its_own() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/uncommon-order.mov");
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input
        .streams()
        .best(ffmpeg::media::Type::Audio)
        .expect("sound");
    let (index, time_base) = (stream.index(), f64::from(stream.time_base()));
    let mut decoder = codec::context::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .audio()
        .unwrap();
    let mut encoder = aac();
    let (mut decoded, mut encoded) = (frame::Audio::empty(), Packet::empty());
    let mut times = Vec::new();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        decoder.send_packet(&packet).unwrap();
        while decoder.receive_frame(&mut decoded).is_ok() {
            let time = decoded.timestamp().unwrap() as f64 * time_base;
            encoder.send(&mut decoded, time, 0.0).unwrap();
            while encoder.receive(&mut encoded) {
                times.push(encoded.pts().unwrap());
            }
        }
    }
    encoder.send_eof().unwrap();
    while encoder.receive(&mut encoded) {
        times.push(encoded.pts().unwrap());
    }
    assert!(times.is_sorted(), "{times:?}");
    let seconds = times.len() as f64 * 1024.0 / 48_000.0;
    assert!((seconds - 0.5).abs() < 0.05, "{seconds} s encoded");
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
                encoder: video_encoder(codec, width, height, false).unwrap(),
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
                encoder.encode(frame, pts, pts == 0).unwrap();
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

/// A 10-bit encoding keeps the source's colors unless they're HDR the
/// device isn't given; an 8-bit one never does.
#[test]
fn keeps_the_sources_colors_only_as_the_device_shows_them() {
    use ffi::AVColorTransferCharacteristic::*;
    let colors = |transfer| Colors {
        primaries: Some(ffi::AVColorPrimaries::AVCOL_PRI_BT2020),
        transfer: Some(transfer),
        space: Some(ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL),
    };
    let (pq, hlg, sdr) = (
        colors(AVCOL_TRC_SMPTE2084),
        colors(AVCOL_TRC_ARIB_STD_B67),
        colors(AVCOL_TRC_BT2020_10),
    );
    let kept = |colors, ten_bit, hdr| kept_colors(colors, ten_bit, hdr, false).is_some();
    assert!(kept(pq, true, Some(Hdr::Hdr10)));
    assert!(kept(hlg, true, Some(Hdr::Hlg)));
    assert!(!kept(pq, true, None));
    assert!(!kept(hlg, true, None));
    assert!(kept(sdr, true, None));
    assert!(kept(Colors::default(), true, None));
    assert!(!kept(pq, false, Some(Hdr::Hdr10)));
    assert!(!kept(sdr, false, None));
    // Dolby Vision's IPT, whatever it's tagged, is reshaped into HDR10.
    for colors in [pq, Colors::default()] {
        let reshaped = |ten_bit, hdr| kept_colors(colors, ten_bit, hdr, true);
        assert!(matches!(
            reshaped(true, Some(Hdr::Hdr10)),
            Some(Colors {
                space: Some(ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL),
                ..
            })
        ));
        assert!(reshaped(true, None).is_none());
        assert!(reshaped(false, Some(Hdr::Hdr10)).is_none());
    }
}
