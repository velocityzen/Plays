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
        effects: None,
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
        let resampler = encoder.resampler.as_ref().map(Resampler::as_ptr);
        assert_eq!(*made.get_or_insert(resampler), resampler, "made again");
    }
    let reached = encoder.reached();
    assert!((reached - 0.1).abs() < 0.005, "reached {reached} s");
}

/// The times, in samples, of the packets made of a tenth of a second of
/// silent stereo sound at `rate` sent from each of `from`, a hundredth at
/// a time, to the end.
pub(crate) fn encoded_from(from: &[f64], rate: u32) -> Vec<i64> {
    let mut encoder = aac();
    let mut encoded = Packet::empty();
    let mut times = Vec::new();
    // Where each hundredth starts, in samples, as near as there are.
    let start = |at: u32| (f64::from(at) * f64::from(rate) / 100.0).round() as usize;
    for &time in from {
        for at in 0..10 {
            let mut decoded = frame::Audio::new(
                Sample::F32(ffmpeg::format::sample::Type::Planar),
                start(at + 1) - start(at),
                ChannelLayout::STEREO,
            );
            decoded.set_rate(rate);
            for plane in 0..decoded.planes() {
                decoded.data_mut(plane).fill(0);
            }
            let after = start(at) as f64 / f64::from(rate);
            encoder.send(&mut decoded, time + after, 0.0).unwrap();
            while encoder.receive(&mut encoded) {
                times.push(encoded.pts().unwrap());
            }
        }
    }
    encoder.send_eof().unwrap();
    while encoder.receive(&mut encoded) {
        times.push(encoded.pts().unwrap());
    }
    times
}

/// Sound that goes on an hour after it stopped is encoded from where it
/// goes on, after what came before it is, to its end, not after an hour
/// of silence put in for the gap: the gap is left, as a job started in it
/// has it. A gap of a few seconds is still filled.
#[test]
fn sound_going_on_an_hour_after_it_stopped_goes_on_from_there() {
    let frame = 1024;
    let at = |seconds: i64| seconds * 48_000;

    let times = encoded_from(&[0.0, 3600.0], 48_000);
    assert!(times.is_sorted(), "{times:?}");
    assert!(times.len() < 20, "{} packets", times.len());
    let (before, after): (Vec<i64>, Vec<i64>) = times.iter().partition(|&&time| time < at(1));
    assert!(
        before
            .last()
            .is_some_and(|&last| last + frame >= at(1) / 10),
        "{before:?}"
    );
    assert!(
        after
            .first()
            .is_some_and(|&first| (first - at(3600)).abs() <= frame),
        "{after:?}"
    );

    let times = encoded_from(&[0.0, 5.0], 48_000);
    assert!(times.is_sorted(), "{times:?}");
    assert!(
        times.windows(2).all(|pair| pair[1] - pair[0] == frame),
        "{times:?}"
    );
    assert!(
        times
            .last()
            .is_some_and(|&last| last + frame >= at(5) + at(1) / 10),
        "{times:?}"
    );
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

/// A frame on its way to the encoder carries its source's HDR10 values,
/// each where known: an HDR10 frame its own, Dolby Vision's IPT reshaped
/// into HDR10 its RPU's. Put on a frame, they take the place of any it
/// had, and an unknown one takes its kind away.
#[test]
fn a_frames_hdr10_values_are_its_own_or_its_rpus() {
    use ::hdr::testing::{Block, attach_hdr10};
    use ffmpeg_safe::sys::{ContentLightLevel, DmLevel6};

    let blank = || frame::Video::new(Pixel::YUV420P10LE, 8, 8);
    let mut said = blank();
    attach_hdr10(&mut said, Some(1000), Some((4000, 1, true)));
    let own = Hdr10::of(&said, false);
    assert_eq!(
        own.light,
        Some(ContentLightLevel {
            max_cll: 1000,
            max_fall: 500
        })
    );
    let display = own.display.expect("its mastering display");
    assert_eq!(
        (display.max_luminance.num, display.has_luminance),
        (4000, 1)
    );
    // A mastering display only, and neither.
    let mut display_only = blank();
    attach_hdr10(&mut display_only, None, Some((1000, 1, true)));
    let shown = Hdr10::of(&display_only, false);
    assert!(shown.display.is_some() && shown.light.is_none());
    assert_eq!(Hdr10::of(&blank(), false), Hdr10::default());

    // Dolby Vision's IPT: its RPU's, not side data of its own.
    let level6 = Block::L6(DmLevel6 {
        max_luminance: 4000,
        min_luminance: 50,
        max_cll: 1500,
        max_fall: 400,
    });
    let mut dovi = crate::hdr::tests::rpu_frame_with([512; 3], &[level6]);
    attach_hdr10(&mut dovi, Some(100), None);
    let (display, light) = ::hdr::hdr10_values(&ffmpeg_safe::rpu(&dovi).unwrap());
    let reshaped = Hdr10::of(&dovi, true);
    assert_eq!(
        reshaped,
        Hdr10 {
            display: Some(display),
            light
        }
    );
    assert_eq!(light.map(|light| light.max_cll), Some(1500));
    assert_eq!(Hdr10::of(&said, true), Hdr10::default(), "no RPU");

    let mut made = frame::Video::new(Pixel::P010LE, 8, 8);
    assert!(reshaped.put(&mut made));
    assert!(own.put(&mut made));
    assert_eq!(Hdr10::of(&made, false), own);
    assert!(shown.put(&mut made));
    assert_eq!(Hdr10::of(&made, false), shown);
    assert!(Hdr10::default().put(&mut made));
    assert_eq!(Hdr10::of(&made, false), Hdr10::default());
}

/// The colors picked are those of the encoding, by the numbers that FFmpeg
/// has for them, where the source's label says nothing.
#[test]
fn an_encoding_has_the_colors_its_source_is_read_as() {
    use ::hdr::ColorFormat;
    use ffi::AVColorPrimaries::*;
    use ffi::AVColorSpace::*;
    use ffi::AVColorTransferCharacteristic::*;
    let unlabeled = ffmpeg_safe::Colors {
        range: ffmpeg::color::Range::MPEG,
        space: ffmpeg::color::Space::Unspecified,
        primaries: ffmpeg::color::Primaries::Unspecified,
        transfer: ffmpeg::color::TransferCharacteristic::Unspecified,
    };
    for (format, primaries, transfer, space) in [
        (
            ColorFormat::Sdr,
            AVCOL_PRI_BT709,
            AVCOL_TRC_BT709,
            AVCOL_SPC_BT709,
        ),
        (
            ColorFormat::Hdr10,
            AVCOL_PRI_BT2020,
            AVCOL_TRC_SMPTE2084,
            AVCOL_SPC_BT2020_NCL,
        ),
        (
            ColorFormat::HdrP3,
            AVCOL_PRI_SMPTE432,
            AVCOL_TRC_SMPTE2084,
            AVCOL_SPC_BT709,
        ),
        (
            ColorFormat::Hlg,
            AVCOL_PRI_BT2020,
            AVCOL_TRC_ARIB_STD_B67,
            AVCOL_SPC_BT2020_NCL,
        ),
    ] {
        let colors = Colors::read_as(format, unlabeled, 2160);
        assert_eq!(colors.primaries, Some(primaries), "{format:?}");
        assert_eq!(colors.transfer, Some(transfer), "{format:?}");
        assert_eq!(colors.space, Some(space), "{format:?}");
    }
}
