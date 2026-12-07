use super::*;
use crate::media::decoder::MediaInfo;
use crate::media::decoder::shared::Shared;
use crate::media::tests::made::media;

#[cfg(target_os = "macos")]
#[path = "video+macos.rs"]
mod macos;

/// Ten frames of AV1, one keyframe, as SVT-AV1 encodes them.
fn av1_media() -> std::path::PathBuf {
    media(
        "ten-frames-av1.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1",
            "-c:v",
            "libsvtav1",
            "-preset",
            "12",
            "-g",
            "10",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// The video stream of `path` and its packets.
fn video(path: &std::path::Path) -> (StreamInfo, Vec<Packet>) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    let packets = input
        .packets()
        .filter(|(s, _)| s.index() == stream.index)
        .map(|(_, packet)| packet)
        .collect();
    (stream, packets)
}

fn session(shared: &Shared) -> Session<'_> {
    let serial = shared.serial();
    shared.reset_queues(serial);
    Session {
        shared,
        name: "test",
        serial,
        seek_target: None,
        settled: true,
        scrub: false,
        pressed: false,
        start_offset: None,
    }
}

/// The times of the frames `decoder` shows of `packets`, to the end, in
/// milliseconds, and the API the media info says decodes them.
fn shown(decoder: &mut VideoDecoder, packets: &[Packet]) -> (Vec<i64>, Option<&'static str>) {
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    for packet in packets {
        decoder.decode(packet, &session);
    }
    decoder.finish(&session);
    let frames = shared.frames().unwrap();
    let times = frames
        .iter()
        .map(|frame| (frame.pts * 1000.0).round() as i64)
        .collect();
    (times, shared.info().unwrap().hardware)
}

#[test]
fn what_the_decoder_holds_at_the_end_comes_as_theres_room_for_it() {
    // B-frames, which the decoder holds to put in order.
    let thirty = media(
        "thirty-frames-h264.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=30:duration=1",
            "-c:v",
            "libx264",
            "-bf",
            "3",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let (stream, packets) = video(&thirty);
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    let queued = shared.queued_frames();
    assert!(
        (decoder.max_queued_frames()..30).contains(&queued),
        "{queued}: past the most, as nothing played, and some held"
    );
    // None while the queue's full.
    decoder.finish(&session);
    assert_eq!(shared.queued_frames(), queued);
    assert!(!decoder.finished);
    shared.frames().unwrap().clear();
    decoder.finish(&session);
    assert!(decoder.finished);
    assert_eq!(queued + shared.queued_frames(), 30, "every frame");
}

/// Every tenth of a second, from 0, in milliseconds.
fn tenths(count: i64) -> Vec<i64> {
    (0..count).map(|i| i * 100).collect()
}

#[test]
fn a_picture_past_4k_takes_more_threads_to_decode() {
    assert_eq!(threads(16, 1920 * 1080), 6);
    assert_eq!(threads(16, 3840 * 2160), 6);
    assert_eq!(threads(16, 3840 * 2160 + 1), 7);
    assert_eq!(threads(16, 7680 * 4320), 16);
    assert_eq!(threads(64, 7680 * 4320), 24);
    // Never fewer than the few a small one takes.
    assert_eq!(threads(4, 7680 * 4320), 4);
    assert_eq!(threads(1, 7680 * 4320), 2);
    assert_eq!(threads(16, 0), 6);
}

#[test]
fn a_decoder_takes_threads_for_the_size_of_its_pictures() {
    let cores = thread::available_parallelism().map_or(4, NonZero::get);
    // ProRes too, whose frames stand alone, in software.
    for id in [codec::Id::HEVC, codec::Id::PRORES] {
        for (width, height) in [(1920, 1080), (7680, 4320)] {
            let mut parameters = codec::Parameters::new();
            // SAFETY: the parameters are freshly allocated.
            unsafe {
                let raw = parameters.as_mut_ptr();
                (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
                (*raw).codec_id = id.into();
                (*raw).width = width;
                (*raw).height = height;
            }
            let (decoder, _) = open_video(&parameters, false).unwrap();
            // SAFETY: reading the open decoder's thread count.
            let count = unsafe { (*decoder.as_ptr()).thread_count };
            let pixels = (width * height) as usize;
            assert_eq!(
                count as usize,
                threads(cores, pixels),
                "{id:?}, {width} x {height}"
            );
        }
    }
}

/// ProRes its container tags none for is tagged by its chroma, 4444's
/// for 4:4:4 and 422 HQ's for 4:2:2; ProRes tagged keeps its own, and
/// other codecs need none.
#[test]
fn untagged_prores_is_tagged_by_its_chroma() {
    use ffi::AVPixelFormat::*;
    let tag = |id: codec::Id, format: ffi::AVPixelFormat, tag: &[u8; 4]| {
        let mut parameters = codec::Parameters::new();
        // SAFETY: plain numbers of parameters of our own.
        unsafe {
            let raw = parameters.as_mut_ptr();
            (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
            (*raw).codec_id = id.into();
            (*raw).format = format as i32;
            (*raw).codec_tag = u32::from_le_bytes(*tag);
        }
        prores_tag(&parameters).map(u32::to_le_bytes)
    };
    let none = b"\0\0\0\0";
    for format in [AV_PIX_FMT_YUV444P12LE, AV_PIX_FMT_YUVA444P12LE] {
        assert_eq!(tag(codec::Id::PRORES, format, none), Some(*b"ap4h"));
    }
    assert_eq!(
        tag(codec::Id::PRORES, AV_PIX_FMT_YUV422P10LE, none),
        Some(*b"apch")
    );
    assert_eq!(tag(codec::Id::PRORES, AV_PIX_FMT_YUV411P, none), None);
    assert_eq!(tag(codec::Id::PRORES, AV_PIX_FMT_NONE, none), None);
    assert_eq!(
        tag(codec::Id::PRORES, AV_PIX_FMT_YUV422P10LE, b"apcn"),
        None,
        "tagged by its container"
    );
    assert_eq!(tag(codec::Id::H264, AV_PIX_FMT_YUV422P10LE, none), None);
}

/// The API FFmpeg's own AV1 decoder, which decodes only on the GPU,
/// decodes a frame of `packets` with here, if any: trying it, whatever the
/// system says of its hardware.
fn gpu_decodes_av1(stream: &StreamInfo, packets: &[Packet]) -> Option<&'static str> {
    let codec = ffmpeg::decoder::find_by_name("av1")?;
    let mut context = codec::context::Context::from_parameters(stream.parameters.clone()).ok()?;
    let api = hwaccel::attach(&mut context, &codec)?;
    let mut decoder = context.decoder().open_as(codec).ok()?.video().ok()?;
    let mut frame = frame::Video::empty();
    for packet in packets {
        decoder.send_packet(packet).ok()?;
        if decoder.receive_frame(&mut frame).is_ok() {
            return hwaccel::is_hardware_frame(&frame).then_some(api);
        }
    }
    decoder.send_eof().ok()?;
    decoder.receive_frame(&mut frame).ok()?;
    hwaccel::is_hardware_frame(&frame).then_some(api)
}

#[test]
fn av1_decodes_on_the_gpu_where_it_can() {
    let (stream, packets) = video(&av1_media());
    let default = ffmpeg::decoder::find(codec::Id::AV1).unwrap();
    // Where the system says the GPU decodes AV1, and where it does.
    let said = hwaccel::instead_of(&default).is_some();
    let api = gpu_decodes_av1(&stream, &packets);
    assert!(said || api.is_none(), "{api:?} decodes AV1, unasked");
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    assert_eq!(
        decoder.hardware.map(|hardware| hardware.only),
        said.then_some(true)
    );
    assert_eq!(
        decoder.decoder.codec().unwrap().name(),
        if said { "av1" } else { "libdav1d" }
    );
    // Said wrongly, it decodes in software from its first error, every
    // frame shown all the same.
    assert_eq!(shown(&mut decoder, &packets), (tenths(10), api));
    assert_eq!(
        decoder.reported,
        Some(api.is_some()),
        "where its frames were"
    );
    assert_eq!(decoder.hardware.is_some(), api.is_some());

    // Not asked to, it doesn't.
    let decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert_eq!(decoder.decoder.codec().unwrap().name(), "libdav1d");
    assert_eq!(decoder.hardware, None);
}

/// A decoder of `stream` that decodes only on a GPU it doesn't have:
/// FFmpeg's own AV1 decoder, given none.
fn without_its_gpu(stream: &StreamInfo, only: bool) -> VideoDecoder {
    let mut decoder = VideoDecoder::new(stream, None, false).unwrap();
    let context = codec::context::Context::from_parameters(stream.parameters.clone()).unwrap();
    let own = ffmpeg::decoder::find_by_name("av1").unwrap();
    decoder.decoder = context.decoder().open_as(own).unwrap().video().unwrap();
    decoder.hardware = Some(Hardware {
        api: "VideoToolbox",
        only,
    });
    decoder
}

#[test]
fn a_decoder_only_the_gpu_decodes_on_goes_to_software_at_its_first_error() {
    let (stream, packets) = video(&av1_media());
    let mut decoder = without_its_gpu(&stream, true);
    assert_eq!(
        shown(&mut decoder, &packets),
        (tenths(10), None),
        "the first frame too, from the CPU"
    );
    assert_eq!(decoder.hardware, None);
    assert_eq!(decoder.decoder.codec().unwrap().name(), "libdav1d");

    // One that decodes in software too gets a few tries, the frames up to
    // the next keyframe lost meanwhile.
    let mut decoder = without_its_gpu(&stream, false);
    assert_eq!(shown(&mut decoder, &packets), (Vec::new(), None));
    assert!(
        (1..HARDWARE_ERROR_LIMIT).contains(&decoder.errors),
        "{}",
        decoder.errors
    );
}

#[test]
fn frames_the_gpu_leaves_to_the_cpu_are_said_to_be_decoded_in_software() {
    let (stream, packets) = video(&av1_media());
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    decoder.hardware = Some(Hardware {
        api: "VideoToolbox",
        only: false,
    });
    assert_eq!(shown(&mut decoder, &packets), (tenths(10), None));
    assert_eq!(decoder.reported, Some(false));
}

#[test]
fn prores_raw_says_what_it_develops_into_once_a_frame_has() {
    use crate::media::details::VideoDetails;
    use subtitles::{Matrix, YCbCr};
    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let (stream, packets) = first_frame(&path);
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Shared::new(None, 1.0);
    shared.set_info(MediaInfo {
        video_details: Some(VideoDetails::of(&decoder.decoder)),
        ..MediaInfo::default()
    });
    let details = || shared.info().unwrap().video_details.clone().unwrap();
    assert_eq!(details().developed, None);
    assert!(!details().hdr(), "a mosaic, as it's stored");
    let session = session(&shared);
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    decoder.finish(&session);
    let shown = shared.frames().unwrap().len();
    assert_eq!(shown, 1);
    let developed = details().developed.expect("said once a frame develops");
    assert_eq!((developed.width, developed.height), (4096, 2160));
    assert_eq!((developed.transfer, developed.max_cll), ("smpte2084", 2384));
    assert!(details().hdr());
    let ycbcr = YCbCr {
        matrix: Matrix::Bt2020,
        full_range: false,
    };
    assert_eq!(details().ycbcr, Some(ycbcr));
}

/// `path`'s video stream, and the packet of its first frame.
fn first_frame(path: &std::path::Path) -> (StreamInfo, Vec<Packet>) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    let packets = input
        .packets()
        .filter(|(s, _)| s.index() == stream.index)
        .map(|(_, packet)| packet)
        .take(1)
        .collect();
    (stream, packets)
}

#[test]
fn prores_raw_develops_on_the_gpu_with_hardware_decoding_on() {
    use crate::media::details::VideoDetails;
    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let (stream, packets) = first_frame(&path);
    for hardware in [true, false] {
        let mut decoder = VideoDecoder::new(&stream, None, hardware).unwrap();
        let shared = Shared::new(None, 1.0);
        shared.set_info(MediaInfo {
            video_details: Some(VideoDetails::of(&decoder.decoder)),
            ..MediaInfo::default()
        });
        let session = session(&shared);
        for packet in &packets {
            decoder.decode(packet, &session);
        }
        decoder.finish(&session);
        let frames = shared.frames().unwrap();
        assert_eq!(frames.len(), 1);
        // Its mosaic handed over to develop as it's drawn, or developed.
        let Picture::Frame(frame) = &frames[0].picture else {
            panic!("a frame for the GPU");
        };
        #[cfg(target_os = "macos")]
        let mosaic = frame.is_raw();
        #[cfg(not(target_os = "macos"))]
        let mosaic = frame.raw.is_some();
        assert_eq!(mosaic, hardware, "hardware decoding {hardware}");
        assert_eq!(frame.size(), (4096, 2160));
        drop(frames);
        let info = shared.info().unwrap();
        assert_eq!(info.video_size, Some((4096, 2160)));
        let developed = info.video_details.clone().unwrap().developed.unwrap();
        assert_eq!((developed.width, developed.height), (4096, 2160));
    }
}
