use super::*;
use crate::media::clock::Time;
use crate::media::decoder::MediaInfo;
use crate::media::decoder::shared::Shared;
use crate::media::decoder::tests::{giving_apart, stepped_shared, stepping};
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
pub(super) fn video(path: &std::path::Path) -> (StreamInfo, Vec<Packet>) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    let packets = input
        .packets()
        .filter(|(s, _)| s.index() == stream.index)
        .map(|(_, packet)| packet)
        .collect();
    (stream, packets)
}

fn session(shared: &Arc<Shared>) -> Session<'_> {
    let serial = shared.serial();
    shared.reset_queues(serial);
    Session {
        shared,
        name: "test",
        serial,
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    }
}

#[test]
fn one_decoding_in_the_background_does_so_on_one_thread_opened_again_or_not() {
    let (stream, _) = video(&crate::testing::fixture("clip.mp4"));
    let playing = VideoDecoder::new(&stream, None, false).unwrap();
    assert!(playing.threads() > 1, "playback's on more");
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    for hardware in [false, true] {
        let mut decoder =
            VideoDecoder::on(&stream, None, hardware, Threading::One, &Time::System).unwrap();
        assert_eq!(decoder.threads(), 1);
        // Opened again on the GPU, as at an open GOP's keyframe.
        decoder.reopen();
        assert_eq!(decoder.threads(), 1);
        // In software, where the GPU keeps failing.
        if decoder.hardware.is_some() {
            decoder.errors = HARDWARE_ERROR_LIMIT - 1;
            assert!(decoder.failed(&session));
            assert_eq!(decoder.threads(), 1);
        }
    }
}

#[test]
fn its_pictures_fit_within_a_long_side() {
    let (stream, _) = video(&crate::testing::fixture("clip.mp4"));
    let shown = |long| {
        let decoder =
            VideoDecoder::on(&stream, None, false, Threading::One, &Time::System).unwrap();
        decoder.within(long).display_size()
    };
    assert_eq!(shown(400), (160, 120));
    assert_eq!(shown(160), (160, 120));
    assert_eq!(shown(80), (80, 60));
    assert_eq!(shown(1), (2, 2));
    // Within its resolution limit, too.
    let limited =
        VideoDecoder::on(&stream, Some(60), false, Threading::One, &Time::System).unwrap();
    assert_eq!(limited.within(120).display_size(), (80, 60));
}

#[test]
fn of_the_frames_its_cache_refuses_the_nearest_its_playhead_is_noted() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let made = Made {
        pick: 0,
        look: Look::now(),
    };
    // With room for all, and for none; prefetching, for its playhead at
    // 0.29, and a player's own, where its clock is, there.
    for (room, prefetching, refused) in [
        (usize::MAX, true, None),
        (0, true, Some(0.01)),
        (0, false, Some(0.01)),
    ] {
        let shared = Arc::new(Shared::new(None, 1.0));
        shared.set_info(MediaInfo::default());
        // Prefetching's clock is the file's start, as it plays nothing.
        if !prefetching {
            shared.clock().set(0.29);
        }
        let session = session(&shared);
        let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
        let cache = Arc::new(FrameCache::new(room));
        cache.open(made);
        let mut keeping = Keeping::decoder(cache);
        keeping.keeper = prefetching.then_some(Keeper {
            seek: session.serial,
            around: 0.29,
        });
        decoder.keeping = Some(keeping);
        for packet in &packets[..20] {
            decoder.decode(packet, &session);
        }
        // Frames every 0.04 s, from before the playhead to past it: the
        // player's late ones before it passed over.
        let shown: Vec<f64> = shared.frames().unwrap().iter().map(|f| f.pts).collect();
        assert!(shown[0] < 0.1 && shown[shown.len() - 1] > 0.4, "{shown:?}");
        let noted = decoder.keeping.as_ref().unwrap().refused;
        // 0.28's, not the last's.
        assert_eq!(
            noted.map(|far| (far * 1e6).round() / 1e6),
            refused,
            "room for {room}, prefetching: {prefetching}"
        );
    }
}

/// The times of the frames `decoder` shows of `packets`, to the end, in
/// milliseconds, and the API the media info says decodes them.
fn shown(decoder: &mut VideoDecoder, packets: &[Packet]) -> (Vec<i64>, Option<&'static str>) {
    let shared = Arc::new(Shared::new(None, 1.0));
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
fn what_showing_a_frame_again_takes_grows_from_its_keyframe_and_starts_again_at_the_next() {
    // Keyframes at 0 and 1 s, 25 frames a second.
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert_eq!(decoder.wake_cost(0.0), None, "none decoded");
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    for packet in &packets {
        decoder.decode(packet, &session);
        shared.frames().unwrap().clear();
    }
    let cost = |time| decoder.wake_cost(time).unwrap();
    assert!(cost(0.0) >= decoder.opened_in, "opening it counts");
    // The keyframe's, and more.
    assert!(cost(0.0) < cost(0.96));
    assert!(cost(1.0) < cost(1.96));
    // Between frames, the nearest one's; none past them.
    assert_eq!(cost(0.49), cost(0.48));
    assert_eq!(decoder.wake_cost(2.5), None, "none decoded near it");
}

#[test]
fn showing_a_frame_again_takes_its_keyframe_the_frames_it_refers_to_and_its_own() {
    let ms = Duration::from_millis;
    let mut spent = Spent::default();
    // In decode order: a keyframe, a frame referred to, one between them
    // referred to by none, the next, then the next keyframe.
    spent.note(Some(0.0), true, true, ms(10));
    spent.note(Some(0.08), false, true, ms(4));
    spent.note(Some(0.04), false, false, ms(3));
    spent.note(Some(0.12), false, true, ms(5));
    spent.note(None, false, true, ms(1));
    spent.note(Some(1.0), true, true, ms(9));
    spent.note(Some(1.04), false, true, ms(2));
    let to = |time| spent.to(time, 0.02);
    assert_eq!(to(0.0), Some(ms(10)));
    assert_eq!(to(0.08), Some(ms(14)));
    assert_eq!(to(0.04), Some(ms(17)));
    assert_eq!(to(0.12), Some(ms(19)), "not the one referred to by none");
    assert_eq!(to(1.0), Some(ms(9)), "from the next keyframe");
    assert_eq!(to(1.04), Some(ms(11)));
    assert_eq!(to(0.13), Some(ms(19)), "the nearest");
    assert_eq!(to(0.5), None);

    // Decoded again, as after a seek, the latest; the earliest let go of.
    spent.note(Some(0.0), true, true, ms(20));
    assert_eq!(spent.to(0.0, 0.02), Some(ms(20)));
    for frame in 0..SPENT_KEPT {
        spent.note(Some(2.0 + frame as f64), false, true, ms(1));
    }
    assert_eq!(spent.to(1.04, 0.02), None);
}

#[test]
fn woken_on_it_queues_none_of_the_frames_queued_before_it_rested() {
    // 25 frames a second for 2 s.
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let (all, _) = shown(&mut decoder, &packets);
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    decoder.skip_to = Some(0.48);
    let (times, _) = shown(&mut decoder, &packets);
    assert_eq!(times.first(), Some(&520), "the next frame first");
    let after: Vec<i64> = all.into_iter().filter(|&time| time > 480).collect();
    assert_eq!(times, after);
    assert_eq!(decoder.skip_to, None, "past them");

    // A seek forgets them.
    decoder.skip_to = Some(1.0);
    decoder.reset();
    assert_eq!(decoder.skip_to, None);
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
    let shared = Arc::new(Shared::new(None, 1.0));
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
    let shared = Arc::new(Shared::new(None, 1.0));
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
        let shared = Arc::new(Shared::new(None, 1.0));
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

/// H.264 of open GOPs, as x264 encodes it with `--open-gop`: a keyframe
/// a second, each but the first an I-frame that isn't an IDR, some with
/// B-frames after it that go before it, referring to the GOP before.
fn open_gops_media() -> std::path::PathBuf {
    media(
        "open-gops-h264.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=4",
            "-c:v",
            "libx264",
            "-x264-params",
            "open-gop=1:keyint=24:min-keyint=24:scenecut=0",
            "-bf",
            "3",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

/// The luma of `picture`, averaged over blocks of 8 by 8.
fn luma_blocks(picture: &Picture) -> Vec<f64> {
    let still = crate::media::still::shown(picture, false).unwrap();
    let (width, height) = (still.width as usize, still.height as usize);
    let across = width.div_ceil(8);
    let mut blocks = vec![(0.0, 0.0); across * height.div_ceil(8)];
    for (at, [r, g, b]) in still.pixels.iter().enumerate() {
        let (x, y) = (at % width, at / width);
        let block = &mut blocks[y / 8 * across + x / 8];
        block.0 +=
            (0.2126 * f64::from(*r) + 0.7152 * f64::from(*g) + 0.0722 * f64::from(*b)) / 257.0;
        block.1 += 1.0;
    }
    blocks.iter().map(|(sum, count)| sum / count).collect()
}

/// The frames `decoder` shows of `packets` to their end, after a seek
/// to `target` if any: their times in milliseconds, and their luma by
/// blocks.
fn shown_after(
    decoder: &mut VideoDecoder,
    packets: &[Packet],
    target: Option<f64>,
) -> Vec<(i64, Vec<f64>)> {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = Session {
        seek_target: target,
        ..session(&shared)
    };
    for packet in packets {
        decoder.decode(packet, &session);
    }
    let mut shown = Vec::new();
    loop {
        let frames = std::mem::take(&mut *shared.frames().unwrap());
        shown.extend(frames.iter().map(|frame| {
            let time = (frame.pts * 1000.0).round() as i64;
            (time, luma_blocks(&frame.picture))
        }));
        if decoder.finished {
            return shown;
        }
        decoder.finish(&session);
    }
}

fn times(frames: &[(i64, Vec<f64>)]) -> Vec<i64> {
    frames.iter().map(|(time, _)| *time).collect()
}

/// The open GOPs' packets, and the first keyframe some of whose B-frames
/// after it go before it.
fn open_gop_keyframe() -> (StreamInfo, Vec<Packet>, usize) {
    let (stream, packets) = video(&open_gops_media());
    let time = |packet: &Packet| packet_time(packet, f64::from(stream.time_base)).unwrap();
    let key = (1..packets.len() - 1)
        .find(|&at| packets[at].is_key() && time(&packets[at + 1]) < time(&packets[at]))
        .expect("a keyframe with B-frames after it that go before it");
    (stream, packets, key)
}

/// A seek onto an open GOP's keyframe decodes from it alone, whatever was
/// decoded before, or nothing: each frame after it as a decoder opened at
/// it shows it in software, none lost, on the GPU still where it decodes
/// there; landed on as a skip lands, or decoded on from as a seek past it
/// is; and from packets before it too, as a seek that failed reads on.
#[test]
fn a_seek_onto_an_open_gops_keyframe_decodes_from_it_alone() {
    let (stream, packets, key) = open_gop_keyframe();
    let keyframe = packet_time(&packets[key], f64::from(stream.time_base)).unwrap();
    for target in [keyframe, keyframe + 0.5] {
        let mut software = VideoDecoder::new(&stream, None, false).unwrap();
        let made = shown_after(&mut software, &packets[key..], Some(target));
        assert!(made.len() >= 12, "{} frames", made.len());
        software.reset();
        assert_eq!(software.hardware, None, "not to the GPU unasked");
        for (before, from) in (0..=30).flat_map(|before| [(before, key), (before, key - 3)]) {
            let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
            let gpu = decoder.hardware;
            if before > 0 {
                let shared = Arc::new(Shared::new(None, 1.0));
                shared.set_info(MediaInfo::default());
                for packet in &packets[..before] {
                    decoder.decode(packet, &session(&shared));
                }
                decoder.reset();
            }
            let shown = shown_after(&mut decoder, &packets[from..], Some(target));
            let at = format!("to {target:.2}s from {from} after {before} packets");
            assert_eq!(times(&shown), times(&made), "{at}");
            for ((time, shown), (_, made)) in shown.iter().zip(&made) {
                let apart = shown
                    .iter()
                    .zip(made)
                    .map(|(shown, made)| (shown - made).abs())
                    .fold(0.0, f64::max);
                assert!(apart < 16.0, "{at}: {time}ms {apart:.1} levels apart");
            }
            assert_eq!(decoder.hardware, gpu, "{at}: where it decodes");
        }
    }
}

/// Past a keyframe's leading pictures, packets whose times go back, as a
/// stream's do where it's cut and joined, are decoded all the same.
#[test]
fn times_going_back_past_a_keyframes_leading_pictures_are_decoded() {
    let (stream, packets, key) = open_gop_keyframe();
    // On from the keyframe, then the first second again.
    let first = packets.iter().skip(1).position(Packet::is_key).unwrap() + 1;
    let joined: Vec<Packet> = packets[key..]
        .iter()
        .chain(&packets[..first])
        .cloned()
        .collect();
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shown = times(&shown_after(&mut decoder, &joined, None));
    let again: Vec<_> = shown.iter().filter(|&&time| time < 1000).collect();
    assert_eq!(again.len(), first, "{shown:?}");
}

/// A walk through `count` keyframes taking every step from one to
/// another, to itself too, once: a de Bruijn sequence of order 2, closed.
pub(super) fn every_step(count: usize) -> Vec<usize> {
    let mut walk = Vec::new();
    for from in 0..count {
        walk.push(from);
        for to in from + 1..count {
            walk.extend([from, to]);
        }
    }
    walk.push(0);
    walk
}

#[test]
fn every_step_takes_each_step_once() {
    let walk = every_step(4);
    let mut steps: Vec<_> = walk.windows(2).map(|step| (step[0], step[1])).collect();
    assert_eq!(steps.len(), 16);
    steps.sort_unstable();
    steps.dedup();
    assert_eq!(steps.len(), 16, "{walk:?}");
}

/// Seeks to `keys` of `packets` in `walk`'s order on one decoder on the
/// GPU, each landed on as a skip and as an exact seek by turns, and
/// decoded on for `span` packets: each shows its frames as software decodes
/// them from that keyframe alone, nothing from before the seek, and the
/// decoder stays on the GPU. Says, for each seek, whether the decoder was
/// kept.
pub(super) fn seeks_show_their_own_frames(
    stream: &StreamInfo,
    packets: &[Packet],
    keys: &[usize],
    walk: &[usize],
    span: usize,
) -> Vec<bool> {
    let key_time =
        |at: usize| packet_time(&packets[keys[at]], f64::from(stream.time_base)).unwrap();
    let packets_of = |at: usize| &packets[keys[at]..(keys[at] + span).min(packets.len())];
    // An exact seek lands a third of the way through the packets.
    let into = (span / 3) as f64 / stream.frame_rate.unwrap();
    let target =
        |at: usize, step: usize| key_time(at) + if step.is_multiple_of(2) { 0.0 } else { into };
    let mut made = std::collections::HashMap::new();
    let mut decoder = VideoDecoder::new(stream, None, true).unwrap();
    let gpu = decoder.hardware;
    let mut kept = Vec::new();
    for (step, &at) in walk.iter().enumerate() {
        let made = made.entry((at, step % 2)).or_insert_with(|| {
            let mut software = VideoDecoder::new(stream, None, false).unwrap();
            shown_after(&mut software, packets_of(at), Some(target(at, step)))
        });
        // SAFETY: only read, while the decoder's held.
        let before = unsafe { decoder.decoder.as_ptr() };
        if step > 0 {
            decoder.reset();
        }
        let shown = shown_after(&mut decoder, packets_of(at), Some(target(at, step)));
        // SAFETY: as above.
        kept.push(unsafe { decoder.decoder.as_ptr() } == before);
        let to = format!("seek {step} to {:.3}s", target(at, step));
        assert!(!made.is_empty(), "{to}: nothing to show");
        assert_eq!(times(&shown), times(made), "{to}");
        for ((time, shown), (_, made)) in shown.iter().zip(made.iter()) {
            let apart = shown
                .iter()
                .zip(made)
                .map(|(shown, made)| (shown - made).abs())
                .fold(0.0, f64::max);
            assert!(apart < 16.0, "{to}: {time}ms {apart:.1} levels apart");
        }
        assert_eq!(decoder.hardware, gpu, "{to}: where it decodes");
    }
    kept
}

/// Seeks back and forth across an IDR and open GOPs' keyframes, from each
/// to each, show only frames of where they land, as software decodes them
/// from there.
#[test]
fn seeks_back_and_forth_across_an_idr_and_open_gops_show_nothing_from_before() {
    let (stream, packets) = video(&open_gops_media());
    let keys: Vec<usize> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .collect();
    assert_eq!(keys.len(), 4, "a keyframe a second");
    seeks_show_their_own_frames(&stream, &packets, &keys, &every_step(keys.len()), 20);
}

/// The frames a scrub to `target` queues, decoding `packets` from the
/// start, the file ending after them if they're all of it, each by number
/// and whether it's shown first, a lead; a player's if `leads`.
fn scrubbed(packets: &[Packet], target: f64, leads: bool) -> Vec<(i64, bool)> {
    let (stream, all) = video(&crate::testing::fixture("clip-one-key.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = Session {
        seek_target: Some(target),
        scrub: true,
        leads,
        ..session(&shared)
    };
    for packet in packets {
        decoder.decode(packet, &session);
    }
    if packets.len() == all.len() {
        decoder.finish(&session);
    }
    let frames = std::mem::take(&mut *shared.frames().unwrap());
    (frames.iter())
        .map(|frame| ((frame.pts * 25.0).round() as i64, frame.lead))
        .collect()
}

#[test]
fn a_scrub_far_past_its_keyframe_queues_that_first_then_its_own_frame() {
    // Its one keyframe at 0, 25 frames a second.
    let (_, packets) = video(&crate::testing::fixture("clip-one-key.mp4"));
    assert_eq!(
        scrubbed(&packets, 2.02, true),
        [(0, true), (50, false)],
        "far past it"
    );
    assert_eq!(scrubbed(&packets, 0.3, true), [(7, false)], "near it");
    assert_eq!(
        scrubbed(&packets, 2.02, false),
        [(50, false)],
        "a preview's"
    );
    assert_eq!(
        scrubbed(&packets[..10], 2.02, true),
        [(0, true)],
        "not there yet"
    );
}

/// The frames a decoder of `clip.mp4` queues seeking to `target`, decoding
/// its packets from the start, by number, with the decoder: the file
/// ending after them, or sought again before it does if `again`.
fn sought(target: f64, again: bool) -> (Vec<i64>, VideoDecoder) {
    sought_through(target, again, |_| true)
}

/// As `sought`, of the packets `kept` alone.
fn sought_through(
    target: f64,
    again: bool,
    kept: impl Fn(&Packet) -> bool,
) -> (Vec<i64>, VideoDecoder) {
    let (stream, mut packets) = video(&crate::testing::fixture("clip.mp4"));
    packets.retain(kept);
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = Session {
        seek_target: Some(target),
        ..session(&shared)
    };
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    if again {
        decoder.reset();
    }
    decoder.finish(&session);
    let frames = std::mem::take(&mut *shared.frames().unwrap());
    let numbers = (frames.iter()).map(|frame| (frame.pts * 25.0).round() as i64);
    (numbers.collect(), decoder)
}

#[test]
fn past_where_the_last_frame_starts_a_seek_queues_that_frame_once_the_packets_end() {
    // 50 frames, the last from 1.96 s to its end at 2 s.
    for target in [2.0, 1.99, 2.5] {
        let (queued, decoder) = sought(target, false);
        assert_eq!(queued.last(), Some(&49), "to {target}: {queued:?}");
        assert!(decoder.short.is_none());
    }
    assert_eq!(sought(1.5, false).0.first(), Some(&37));
}

#[test]
fn well_past_its_end_a_seek_queues_the_last_frame_decoded_those_after_left_out() {
    // Cut off after its last two B-frames, from 1.88 and 1.92 s: the
    // second, which none refer to, is left out on the way.
    let cut = |packet: &Packet| packet.pts() != Some(25_088);
    assert_eq!(sought_through(2.5, false, cut).0, [47]);
}

#[test]
fn a_seek_or_a_frame_queued_lets_go_of_the_frame_kept_short_of_the_one_before() {
    // Sought again before the file ended, nothing's queued at its end.
    assert!(sought(2.0, true).0.is_empty());
    // A frame on from where it went queued, none's kept.
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = Session {
        seek_target: Some(1.5),
        ..session(&shared)
    };
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    assert!(!shared.frames().unwrap().is_empty());
    assert!(decoder.short.is_none());
}

/// The frames of `clip.mp4` a decoder queues, by number, its clock
/// running at `speed` from `at` s: each taken off the queue once its
/// packet's decoded, as a player keeping up takes them.
fn queued_running(speed: f64, at: f64) -> Vec<i64> {
    queued_running_on(speed, at, None)
}

/// The frames `queued_running` queues, its frames drawn for a screen
/// refreshing every `refresh` s, where that's known.
fn queued_running_on(speed: f64, at: f64, refresh: Option<f64>) -> Vec<i64> {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let decoder = VideoDecoder::new(&stream, None, false).unwrap();
    queued_by(decoder, &packets, speed, at, refresh)
}

/// The frames `decoder` queues of `packets`, by number, as
/// `queued_running_on` has them.
fn queued_by(
    mut decoder: VideoDecoder,
    packets: &[Packet],
    speed: f64,
    at: f64,
    refresh: Option<f64>,
) -> Vec<i64> {
    let fps = 1.0 / decoder.frame_duration;
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    if let Some(refresh) = refresh {
        let start = Instant::now();
        shared.note_refresh(start);
        shared.note_refresh(start + Duration::from_secs_f64(refresh));
    }
    shared.clock().set(at);
    shared.clock().set_rate(speed);
    shared.clock().start();
    let session = session(&shared);
    let mut queued = Vec::new();
    let mut take = || {
        let frames = shared.frames().unwrap().drain(..).collect::<Vec<_>>();
        queued.extend(frames.iter().map(|frame| (frame.pts * fps).round() as i64));
    };
    for packet in packets {
        decoder.decode(packet, &session);
        take();
    }
    while !decoder.finished {
        decoder.finish(&session);
        take();
    }
    queued
}

#[test]
fn played_faster_than_real_time_the_frames_none_refer_to_due_already_are_not_decoded() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let keyframes = Keyframes::of(&stream.parameters).unwrap();
    let number = |packet: &Packet| {
        (packet.pts().unwrap() as f64 * f64::from(stream.time_base) * 25.0).round() as i64
    };
    let unreferred: Vec<i64> = (packets.iter())
        .filter(|packet| !keyframes.referred_to(packet.data().unwrap()))
        .map(number)
        .collect();
    assert_eq!(unreferred.len(), 10);
    // Each frame due already, the clock 10 s on: at 1× those none refer
    // to are decoded as the others are, late frames shown while none's
    // queued; at 4× they're left out.
    let at_1 = queued_running(1.0, 10.0);
    assert!(unreferred.iter().filter(|&n| at_1.contains(n)).count() >= 9);
    let at_4 = queued_running(4.0, 10.0);
    let expected: Vec<i64> = (at_1.iter())
        .filter(|n| !unreferred.contains(n))
        .copied()
        .collect();
    assert_eq!(at_4, expected);
    // At 4× with none due yet, every frame.
    assert_eq!(queued_running(4.0, -10.0), (0..50).collect::<Vec<_>>());
}

/// Which of `count` frames of `fps` aren't passed over by every refresh,
/// by number, played at `speed` on a screen refreshing at `hz`.
fn kept(fps: f64, speed: f64, hz: f64, count: usize) -> Vec<usize> {
    let clock = Clock::new();
    clock.set(-10.0);
    clock.set_rate(speed);
    clock.start();
    (0..count)
        .filter(|&n| !superseded(n as f64 / fps, 1.0 / fps, &clock, 1.0 / hz))
        .collect()
}

#[test]
fn played_faster_than_the_screen_refreshes_only_the_last_frame_due_in_a_refresh_shows() {
    // 60 fps at 4× on 120 Hz, every other frame; on 60 Hz, every fourth.
    assert_eq!(kept(60.0, 4.0, 120.0, 12), [1, 3, 5, 7, 9, 11]);
    assert_eq!(kept(60.0, 4.0, 60.0, 12), [3, 7, 11]);
    // At 3×, two of every three.
    assert_eq!(kept(60.0, 3.0, 120.0, 12), [1, 2, 4, 5, 7, 8, 10, 11]);
    // 50 fps at 4×, 120 a second, never two passed over running, so each
    // refresh shows one of its own.
    let fifty = kept(50.0, 4.0, 120.0, 500);
    assert_eq!(fifty.len(), 300);
    assert!(fifty.windows(2).all(|pair| pair[1] - pair[0] <= 2));
}

#[test]
fn as_fast_as_the_screen_refreshes_or_slower_or_paused_every_frame_shows() {
    let all: Vec<usize> = (0..12).collect();
    assert_eq!(kept(60.0, 2.0, 120.0, 12), all, "a refresh each");
    assert_eq!(kept(60.0, 1.0, 120.0, 12), all);
    assert_eq!(kept(25.0, 4.0, 120.0, 12), all);
    // At real time, every frame, however slow the screen.
    assert_eq!(kept(60.0, 1.0, 30.0, 12), all);
    let paused = Clock::new();
    paused.set(-10.0);
    paused.set_rate(4.0);
    assert!((0..12).all(|n| !superseded(n as f64 / 60.0, 1.0 / 60.0, &paused, 1.0 / 120.0)));
}

#[test]
fn decoded_behind_the_clock_every_frame_due_already_shows() {
    let clock = Clock::new();
    clock.set(0.1);
    clock.set_rate(4.0);
    clock.start();
    let due = |n: usize| superseded(n as f64 / 60.0, 1.0 / 60.0, &clock, 1.0 / 120.0);
    assert!((0..6).all(|n| !due(n)), "those before 0.1 s");
    assert!((7..60).filter(|&n| n % 2 == 0).all(due), "those after");
}

#[test]
fn played_faster_than_its_screen_refreshes_the_frames_no_refresh_shows_arent_queued() {
    // 25 fps at 4× on 30 Hz: 3⅓ frames a refresh, the last of each, till
    // the packets end; from then on each the decoder holds, so the last
    // frame shows.
    let kept = [2, 6, 9, 12, 16, 19, 22, 26, 29, 32, 36, 39, 42, 46, 49];
    let queued = queued_running_on(4.0, -10.0, Some(1.0 / 30.0));
    let held = (queued.iter())
        .position(|n| !kept.contains(n))
        .unwrap_or(queued.len());
    assert!(held >= 8, "{queued:?}");
    assert!(held < queued.len(), "some held at the end: {queued:?}");
    assert_eq!(queued[..held], kept[..held]);
    let rest: Vec<i64> = queued.get(held).map_or(Vec::new(), |&n| (n..50).collect());
    assert_eq!(queued[held..], rest, "{queued:?}");
    assert_eq!(queued.last(), Some(&49));
    // At 1×, or with how long its refreshes last not known, each.
    let all: Vec<i64> = (0..50).collect();
    assert_eq!(queued_running_on(1.0, -10.0, Some(1.0 / 30.0)), all);
    assert_eq!(queued_running_on(4.0, -10.0, None), all);
    // Decoded behind the clock, those that aren't left out, late, as
    // with the refresh not known.
    assert_eq!(
        queued_running_on(4.0, 10.0, Some(1.0 / 30.0)),
        queued_running_on(4.0, 10.0, None)
    );
}

#[test]
fn played_faster_than_its_screen_refreshes_frames_filtered_are_each_queued() {
    // A filter goes from each frame to the next.
    let filters = crate::media::filtering::SharedFilters::default();
    filters.set(filters::Filters {
        deinterlace: false,
        deblock: filters::Deblock::Light,
    });
    filters.follow();
    let queued = queued_running_on(4.0, -10.0, Some(1.0 / 30.0));
    crate::media::filtering::SharedFilters::default().follow();
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}

#[test]
fn played_faster_than_its_screen_refreshes_frames_composed_of_two_layers_are_each_queued() {
    // Dolby Vision profile 7, its enhancement layer in the video's track.
    let path = crate::media::tests::profile_7_media(crate::media::tests::Layout::OneTrack);
    let (stream, packets) = video(&path);
    let decoder = (VideoDecoder::new(&stream, None, false).unwrap())
        .with_layers(&stream, std::slice::from_ref(&stream));
    assert!(decoder.has_layers());
    let queued = queued_by(decoder, &packets, 4.0, -10.0, Some(1.0 / 30.0));
    assert_eq!(queued.len(), packets.len(), "{queued:?}");
}

#[test]
fn playing_on_hardware_that_decodes_a_frame_at_a_time_it_takes_one_thread_and_in_software_more() {
    let (stream, _) = video(&crate::testing::fixture("clip.mp4"));
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.hardware.is_none() {
        return;
    }
    // VideoToolbox decodes a frame at a time.
    let on_hardware = |decoder: &VideoDecoder| {
        if cfg!(target_os = "macos") {
            assert_eq!(decoder.threads(), 1);
        } else {
            assert!(decoder.threads() > 1);
        }
    };
    on_hardware(&decoder);
    // Opened again on the GPU, as at an open GOP's keyframe.
    decoder.reopen();
    on_hardware(&decoder);
    // In software, where the GPU keeps failing: more.
    decoder.errors = HARDWARE_ERROR_LIMIT - 1;
    assert!(decoder.failed(&session));
    assert!(decoder.threads() > 1);
}

#[test]
fn it_goes_on_to_a_keyframe_only_behind_the_clock_and_not_again_till_a_frame_of_that_one_is_out() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    // Nothing out yet: it may.
    assert!(decoder.may_pass(0.0));
    decoder.pass_to_keyframe();
    assert!(!decoder.may_pass(10.0));
    // From its keyframe at 1 s, frame 25, till that frame's out.
    let key = (packets.iter())
        .position(|packet| packet.is_key() && packet.pts() > Some(0))
        .unwrap();
    let mut out = None;
    for packet in &packets[key..] {
        assert!(!decoder.may_pass(10.0));
        decoder.decode(packet, &session);
        out = shared.frames().unwrap().front().map(|frame| frame.pts);
        if out.is_some() {
            break;
        }
    }
    assert_eq!(out.map(|pts| (pts * 25.0).round() as i64), Some(25));
    // Its frame due already, at the clock or before it, it may again; its
    // frame ahead of the clock, not.
    assert!(decoder.may_pass(10.0));
    assert!(decoder.may_pass(1.0));
    assert!(!decoder.may_pass(0.99));
    // Sought before a frame's out, it may go on again.
    decoder.pass_to_keyframe();
    decoder.reset();
    assert!(decoder.may_pass(0.0));
}

#[test]
fn its_latency_is_what_the_last_frame_out_took_after_its_packet_went_in() {
    let (stream, _) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert_eq!(decoder.latency(), Duration::ZERO);
    let now = Instant::now();
    let at_now = Time::stepped(now);
    let ago = |ms| now - Duration::from_millis(ms);
    decoder
        .in_flight
        .extend([(1.0, ago(300)), (1.04, ago(200))]);
    decoder.came_out(1.0, &at_now);
    assert_eq!(decoder.latency(), Duration::from_millis(300));
    assert_eq!(decoder.in_flight.len(), 1);
    // Out past those left out, which never come out: they're forgotten.
    decoder.in_flight.extend([(1.08, ago(100)), (1.2, ago(50))]);
    decoder.came_out(1.2, &at_now);
    assert_eq!(decoder.latency(), Duration::from_millis(50));
    assert!(decoder.in_flight.is_empty());
    // A frame whose packet wasn't noted leaves it as it was.
    decoder.came_out(5.0, &at_now);
    assert_eq!(decoder.latency(), Duration::from_millis(50));
    // Decoded, each packet's frame comes out and goes from those noted.
    let (stream, packets) = video(&crate::testing::fixture("clip-ip.mkv"));
    let mut decoder =
        VideoDecoder::on(&stream, None, false, Threading::One, &Time::System).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    let session = session(&shared);
    for packet in &packets[..10] {
        decoder.decode(packet, &session);
        shared.frames().unwrap().clear();
    }
    assert!(decoder.in_flight.is_empty(), "{:?}", decoder.in_flight);
    assert!(decoder.latency() > Duration::ZERO);
}

#[test]
fn on_its_players_time_a_decode_costs_what_a_test_slowed_it_by_however_far_that_time_is_stepped() {
    // clip-ip.mkv: a keyframe, then a frame a packet, each referring to
    // the one before, at 25 a second.
    let (stream, packets) = video(&crate::testing::fixture("clip-ip.mkv"));
    let (shared, time) = stepped_shared();
    shared.set_info(MediaInfo::default());
    let mut decoder = VideoDecoder::on(&stream, None, false, Threading::One, &time).unwrap();
    let session = session(&shared);
    let decode = |decoder: &mut VideoDecoder, packets: &[Packet]| {
        for packet in packets {
            decoder.decode(packet, &session);
            shared.frames().unwrap().clear();
        }
    };
    // Not slowed, opening it and decoding cost none of the time, however
    // long they really take.
    decode(&mut decoder, &packets[..5]);
    assert_eq!(decoder.wake_cost(0.16), Some(Duration::ZERO));
    assert_eq!(decoder.latency(), Duration::ZERO);
    // Slowed, each costs what the test steps.
    let each = Duration::from_millis(40);
    shared.slow_decoding(each);
    let ((), steps) = stepping(
        &shared,
        &time,
        each,
        || 1,
        || {
            decode(&mut decoder, &packets[5..10]);
        },
    );
    assert_eq!(steps, 5);
    assert_eq!(decoder.wake_cost(0.36), Some(each * 5));
    assert_eq!(decoder.latency(), each);
    // Stepped further than it's slowed by, it costs what it's slowed by,
    // and its frame comes out as late as the step.
    shared.slow_decoding(each);
    let step = Duration::from_millis(100);
    let ((), steps) = stepping(
        &shared,
        &time,
        step,
        || 1,
        || {
            decode(&mut decoder, &packets[10..11]);
        },
    );
    assert_eq!(steps, 1);
    assert_eq!(decoder.wake_cost(0.40), Some(each * 6));
    assert_eq!(decoder.latency(), step);
}

/// How long making each picture apart takes, of the time the tests of
/// it step.
const MAKING: Duration = Duration::from_millis(100);

/// A decoder of clip.mp4 in software, with a session making its pictures
/// apart, each taking `MAKING` of the time `shared` reads, which the test
/// steps.
fn making_apart(shared: &Arc<Shared>) -> (VideoDecoder, Session<'_>) {
    let (stream, _) = video(&crate::testing::fixture("clip.mp4"));
    let decoder = VideoDecoder::new(&stream, None, false).unwrap();
    shared.set_info(MediaInfo::default());
    shared.slow_converting(MAKING);
    let session = Session {
        converts_apart: true,
        ..session(shared)
    };
    (decoder, session)
}

/// Run `work`, which gives `decoder`'s frames to be made apart, stepping
/// `time` on as each is made (`stepping`): with how many steps it took.
fn made_apart<T>(
    decoder: &VideoDecoder,
    shared: &Shared,
    time: &Time,
    work: impl FnOnce() -> T,
) -> (T, usize) {
    let watch = decoder.converting_watch().unwrap();
    stepping(shared, time, MAKING, giving_apart(|| watch.making()), work)
}

fn queued_times(shared: &Shared) -> Vec<f64> {
    shared
        .frames()
        .unwrap()
        .iter()
        .map(|frame| frame.pts)
        .collect()
}

#[test]
fn a_frame_made_here_is_queued_after_the_one_made_apart() {
    use crate::media::decoder::decoders::tests::frame_at;

    let (shared, time) = stepped_shared();
    let (mut decoder, session) = making_apart(&shared);
    decoder.make_apart(0.0, &session);
    let here = VideoFrame {
        serial: session.serial,
        ..frame_at(0.04)
    };
    let watch = decoder.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || {
        decoder.queue(here, &session);
    });
    assert_eq!(steps, 1, "waited for it");
    assert_eq!(queued_times(&shared), [0.0, 0.04]);
}

#[test]
fn finished_its_frames_are_all_queued_the_one_made_apart_too() {
    let (shared, time) = stepped_shared();
    let (mut decoder, session) = making_apart(&shared);
    decoder.make_apart(0.0, &session);
    let watch = decoder.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || {
        decoder.finish(&session);
    });
    assert_eq!(steps, 1, "waited for it");
    assert!(decoder.finished);
    assert!(shared.video_ended());
    assert_eq!(queued_times(&shared), [0.0]);
}

#[test]
fn the_frame_made_apart_counts_as_queued_for_room_and_lateness() {
    let (shared, time) = stepped_shared();
    let (mut decoder, session) = making_apart(&shared);
    // Due 10 s ago.
    shared.clock().set(10.0);
    shared.clock().start();
    assert_eq!(decoder.queued(&shared), 0);
    assert_eq!(decoder.passes_over(0.0, &session), Pass::Shown, "none else");
    decoder.make_apart(0.0, &session);
    assert_eq!(decoder.queued(&shared), 1);
    assert_eq!(
        decoder.passes_over(0.04, &session),
        Pass::Over,
        "one coming"
    );
    let (_, steps) = made_apart(&decoder, &shared, &time, || decoder.converted());
    assert_eq!(steps, 1);
    assert_eq!(
        (decoder.queued(&shared), shared.queued_frames()),
        (1, 1),
        "queued"
    );
}

#[test]
fn ending_with_the_queue_full_but_the_frame_made_apart_none_more_comes_out() {
    use crate::media::decoder::decoders::tests::frame_at;

    let (shared, time) = stepped_shared();
    let (mut decoder, session) = making_apart(&shared);
    let (_, packets) = video(&crate::testing::fixture("clip.mp4"));
    // Its frames made apart as they come.
    shared.slow_converting(Duration::ZERO);
    for packet in &packets[..4] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    shared.slow_converting(MAKING);
    shared.frames().unwrap().clear();
    let most = decoder.max_queued_frames();
    shared.queue((1..most).map(|frame| VideoFrame {
        serial: session.serial,
        ..frame_at(frame as f64)
    }));
    decoder.make_apart(0.0, &session);
    decoder.finish(&session);
    assert!(!decoder.finished, "no room");
    let (_, steps) = made_apart(&decoder, &shared, &time, || decoder.converted());
    assert_eq!(steps, 1);
    assert_eq!(shared.queued_frames(), most, "that one alone");
}
