use super::*;

#[cfg(target_os = "macos")]
#[path = "encode+macos.rs"]
mod macos;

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

/// Where no hardware encoder opens, the software one is had for 8-bit
/// H.264, the hardware not tried again at that size for a while; it has
/// none for 10-bit or HEVC.
#[test]
fn falls_back_to_the_software_encoder_while_no_hardware_one_opens() {
    let mut probed = Probed::default();
    let start = Instant::now();
    let hd = (1920, 1080);
    let software_only = |name: &'static str| name == SOFTWARE;
    let never = |_: &'static str| -> bool { panic!("tried again") };

    assert_eq!(
        probed.encoder(VideoCodec::H264, hd, false, start, software_only),
        Some(SOFTWARE)
    );
    let soon = start + Duration::from_secs(30);
    assert_eq!(
        probed.encoder(VideoCodec::H264, hd, false, soon, never),
        Some(SOFTWARE)
    );
    assert_eq!(
        probed.encoder(VideoCodec::H264, hd, true, start, software_only),
        None
    );
    assert_eq!(
        probed.encoder(VideoCodec::Hevc, hd, false, start, software_only),
        None
    );

    // A minute on, the hardware's tried again, and had from then on.
    let first = os::video_encoders(VideoCodec::H264)[0];
    let minute = start + RETRY_AFTER;
    assert_eq!(
        probed.encoder(VideoCodec::H264, hd, false, minute, |_| true),
        Some(first)
    );
    assert_eq!(
        probed.encoder(VideoCodec::H264, (640, 360), false, minute, never),
        Some(first)
    );
}

/// The software encoder is given pictures no bigger than 720p, on their
/// side too, each side even; a hardware one, pictures as they are.
#[test]
fn the_software_encoder_is_given_pictures_no_bigger_than_720p() {
    for (size, encoded) in [
        ((1920, 1080), (1280, 720)),
        ((1080, 1920), (720, 1280)),
        ((3840, 1600), (1280, 534)),
        ((1280, 720), (1280, 720)),
        ((640, 360), (640, 360)),
    ] {
        assert_eq!(encoded_size(SOFTWARE, size.0, size.1), encoded, "{size:?}");
    }
    let hardware = os::video_encoders(VideoCodec::H264)[0];
    assert_eq!(encoded_size(hardware, 1920, 1080), (1920, 1080));
}

/// 8-bit H.264 is encoded on any computer, by OpenH264 where nothing
/// else opens, as script/build-ffmpeg builds FFmpeg with it.
#[test]
fn eight_bit_h264_is_encoded_anywhere() {
    crate::init();
    assert!(
        ffmpeg::encoder::find_by_name(SOFTWARE).is_some(),
        "FFmpeg built with OpenH264"
    );
    assert!(video_encoder(VideoCodec::H264, 1920, 1080, false).is_some());
}

/// The H.264 slices of a picture coded whole, an IDR's, in `packet`'s
/// NAL units.
fn idr_slices(packet: &Packet) -> usize {
    let data = packet.data().unwrap_or_default();
    data.windows(4)
        .filter(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 0x1F == 5)
        .count()
}

/// The software encoder, as a cast's loop drives it: H.264 with its
/// parameter sets in its header, a keyframe where one's asked for and
/// nowhere else, each picture in a slice a thread, every frame encoded and
/// nothing once it's ended, and subtitles blended into the frames they
/// show over.
#[test]
fn the_software_encoder_encodes_h264_with_keyframes_where_asked_and_subtitles() {
    use crate::layer::Drawn;
    use crate::overlay::{Coding, Image};
    crate::init();
    // Big enough for OpenH264 to slice.
    let (width, height) = (640, 360);
    let mut encoder = VideoEncoder::open(&VideoSettings {
        encoder: SOFTWARE,
        codec: VideoCodec::H264,
        width,
        height,
        ten_bit: false,
        bit_rate: 1_000_000,
        time_base: Rational::new(1, 25),
        frame_rate: Some(Rational::new(25, 1)),
        colors: None,
        reshapes: false,
        global_header: true,
    })
    .expect("OpenH264, as script/build-ffmpeg builds FFmpeg with it");
    // A white box over the middle, from the fourth frame on.
    let box_ = Image {
        x: 160,
        y: 90,
        width: 320,
        height: 180,
        indices: vec![1; 320 * 180],
        palette: vec![0, 0xFFFF_FFFF],
    };
    let mut packets = Vec::new();
    let mut packet = Packet::empty();
    for pts in 0..10 {
        if pts == 3 {
            encoder.layer().draw_images(
                Drawn::Set(1),
                std::slice::from_ref(&box_),
                ((width, height), [0.0, 1.0]),
                &Coding::of(None, height),
            );
        }
        let mut frame = frame::Video::new(Pixel::NV12, width, height);
        for (plane, value) in [(0, 60), (1, 128)] {
            ffmpeg_safe::plane_mut(&mut frame, plane)
                .unwrap()
                .0
                .fill(value);
        }
        encoder.encode(frame, pts, pts == 0 || pts == 6).unwrap();
        while encoder.receive(&mut packet) {
            packets.push(packet.clone());
        }
    }
    encoder.send_eof().unwrap();
    while encoder.receive(&mut packet) {
        packets.push(packet.clone());
    }
    let late = frame::Video::new(Pixel::NV12, width, height);
    assert!(encoder.encode(late, 10, false).is_err(), "ended");

    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(idr_slices(&packets[0]), threads.min(SOFTWARE_THREADS));
    let keys: Vec<i64> = packets
        .iter()
        .filter(|packet| packet.is_key())
        .filter_map(Packet::pts)
        .collect();
    assert_eq!(keys, [0, 6]);
    let parameters = encoder.parameters();
    assert_eq!(parameters.id(), codec::Id::H264);
    let mut decoder = codec::context::Context::from_parameters(parameters)
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let mut lumas = Vec::new();
    let mut decoded = frame::Video::empty();
    for packet in &packets {
        decoder.send_packet(packet).unwrap();
        while decoder.receive_frame(&mut decoded).is_ok() {
            assert_eq!((decoded.width(), decoded.height()), (width, height));
            let (luma, stride) = ffmpeg_safe::plane(&decoded, 0).unwrap();
            lumas.push((luma[180 * stride + 320], luma[8 * stride + 8]));
        }
    }
    decoder.send_eof().unwrap();
    while decoder.receive_frame(&mut decoded).is_ok() {
        let (luma, stride) = ffmpeg_safe::plane(&decoded, 0).unwrap();
        lumas.push((luma[180 * stride + 320], luma[8 * stride + 8]));
    }
    assert_eq!(lumas.len(), 10, "every frame");
    for (at, &(middle, corner)) in lumas.iter().enumerate() {
        assert!(corner.abs_diff(60) <= 4, "frame {at}: {corner}");
        if at < 3 {
            assert!(middle.abs_diff(60) <= 4, "frame {at}: {middle}");
        } else {
            assert!(middle > 200, "frame {at}: a box drawn, not {middle}");
        }
    }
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

/// Whether this computer has an encoder for `codec`, 10-bit if `ten_bit`,
/// as a plan for 720p would find it; said where it hasn't, for the tests
/// that re-encode to go unchecked on one with none, as for HEVC on Linux
/// without VA-API or NVENC.
pub(crate) fn encodes_here(codec: VideoCodec, ten_bit: bool) -> bool {
    crate::init();
    let here = super::video_encoder(codec, 1280, 720, ten_bit).is_some();
    if !here {
        let depth = if ten_bit { 10 } else { 8 };
        eprintln!("no {depth}-bit {codec:?} encoder here: not checked");
    }
    here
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
