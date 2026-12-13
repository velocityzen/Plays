use super::*;

#[test]
fn hevc_of_two_layers_decodes_its_base_layer_on_the_gpu() {
    use crate::media::decoder::base_layer::tests::macos::two_layer_media;
    use crate::media::still;
    use crate::media::tests::{block_differences, first_frame};

    let path = two_layer_media();
    let (stream, packets) = video(&path);
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    let gpu = decoder.hardware.is_some();
    assert_eq!(
        decoder.base.is_some(),
        gpu,
        "packets go as they are to the CPU"
    );
    assert_eq!(
        shown(&mut decoder, &packets),
        (tenths(10), gpu.then_some("VideoToolbox"))
    );
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert!(decoder.base.is_none());
    assert_eq!(shown(&mut decoder, &packets), (tenths(10), None));

    // The same picture either way, as `surfaces_match_software_colors`
    // compares them.
    let [gpu, cpu] =
        [true, false].map(|hardware| still::shown(&first_frame(&path, hardware), false).unwrap());
    assert_eq!((gpu.width, gpu.height), (cpu.width, cpu.height));
    let (width, height) = (gpu.width as usize, gpu.height as usize);
    let (gpu, cpu) = (&gpu.pixels, &cpu.pixels);
    let (mean, p90) = block_differences(
        width,
        height,
        |x, y, c| f64::from(gpu[y * width + x][c]) / 257.0,
        |x, y, c| f64::from(cpu[y * width + x][c]) / 257.0,
    );
    assert!(
        mean < 1.5 && p90 < 3.0,
        "{mean:.2} levels apart on average, {p90:.2} at the 90th percentile"
    );
}

#[test]
fn frames_that_may_be_kept_are_surfaces_of_their_own_on_the_gpu_or_not() {
    use crate::media::frame_cache::{FrameCache, Made};
    use crate::media::picture::Look;
    use crate::media::videotoolbox::tests::Watched;

    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    // Kept for a cache, taking them (paused) or not (playing).
    let ways = [(false, false), (true, false), (true, true)];
    // Made here, or apart as a player's are.
    for (hardware, apart) in [(true, false), (true, true), (false, false)] {
        for (kept_for, takes) in ways {
            let shared = Arc::new(Shared::new(None, 1.0));
            shared.set_info(MediaInfo::default());
            let session = Session {
                converts_apart: apart,
                ..session(&shared)
            };
            let mut decoder = VideoDecoder::new(&stream, None, hardware).unwrap();
            // With room for none: kept or not, they may be.
            let cache = Arc::new(FrameCache::new(0));
            if takes {
                cache.open(Made {
                    pick: 0,
                    look: Look::now(),
                });
            }
            decoder.keeping = kept_for.then(|| Keeping::decoder(cache));
            let keeping = kept_for && takes;
            for packet in &packets[..8] {
                decoder.decode(packet, &session);
            }
            decoder.converted();
            let surfaces: Vec<Watched> = shared
                .frames()
                .unwrap()
                .drain(..)
                .filter_map(|frame| match &frame.picture {
                    Picture::Frame(surface) => Some(Watched::of(surface)),
                    _ => None,
                })
                .collect();
            assert!(!surfaces.is_empty(), "on the GPU: {hardware}");
            // Let go of, the pool's are held by it for the next.
            let held: Vec<bool> = surfaces.iter().map(Watched::held).collect();
            assert_eq!(
                held,
                vec![!keeping; surfaces.len()],
                "on the GPU: {hardware}, apart: {apart}, keeping: {keeping}"
            );
        }
    }
}

/// HDR with alpha in memory is drawn converted on the CPU, which keeps its
/// alpha, where without it is a surface, which wouldn't.
#[test]
fn hdr_with_alpha_in_memory_is_drawn_with_it_not_as_a_surface() {
    use crate::media::tests::grey_hdr10_444;

    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut show = Show {
        max_short_side: None,
        scaler: None,
        frames: os::Frames::default(),
    };
    let opaque = show.in_memory(&grey_hdr10_444(610, false), &session);
    assert!(matches!(opaque, Some(Picture::Frame(_))), "a surface");
    let clear = show.in_memory(&grey_hdr10_444(610, true), &session);
    assert!(matches!(clear, Some(Picture::Image(_))), "converted");
}

/// SDR 4:2:0 in memory is drawn as a surface, copied into a pooled buffer
/// rather than made a picture of anew; SDR of more chroma, or RGB, is
/// converted on the CPU, which keeps the chroma a surface's 4:2:0 wouldn't,
/// as with alpha.
#[test]
fn sdr_420_in_memory_is_a_surface_and_more_chroma_a_picture() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut show = Show {
        max_short_side: None,
        scaler: None,
        frames: os::Frames::default(),
    };
    let mut shown = |format: Pixel| {
        let mut frame = frame::Video::new(format, 64, 36);
        for index in 0..4 {
            if let Some((plane, _)) = ffmpeg_safe::plane_mut(&mut frame, index) {
                plane.fill(0x80);
            }
        }
        show.in_memory(&frame, &session)
    };
    for format in [
        Pixel::YUV420P,
        Pixel::YUVJ420P,
        Pixel::YUV420P10LE,
        Pixel::NV12,
    ] {
        assert!(
            matches!(shown(format), Some(Picture::Frame(_))),
            "{format:?}: a surface"
        );
    }
    for format in [
        Pixel::YUV422P10LE,
        Pixel::YUV444P,
        Pixel::RGB24,
        Pixel::YUVA420P,
    ] {
        assert!(
            matches!(shown(format), Some(Picture::Image(_))),
            "{format:?}: converted"
        );
    }
}

/// On the GPU, a seek onto a keyframe that starts afresh, an IDR, keeps
/// the decoder as it was, flushed; one onto an open GOP's keyframe opens it
/// again, as the frames it refers to itself are those from before the
/// seek. It's told at the keyframe, not at the seek, nor at packets before
/// it. In software, it's kept either way.
#[test]
fn a_seek_onto_an_idr_keeps_the_decoder_and_onto_an_open_gops_keyframe_opens_another() {
    let (stream, packets) = video(&open_gops_media());
    let keys: Vec<usize> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .collect();
    let gop = |at: usize| &packets[keys[at]..keys[at + 1]];
    // SAFETY: only read, while the decoder's held.
    let context = |decoder: &VideoDecoder| unsafe { decoder.decoder.as_ptr() };
    for hardware in [true, false] {
        let mut decoder = VideoDecoder::new(&stream, None, hardware).unwrap();
        assert_eq!(decoder.hardware.is_some(), hardware);
        shown_after(&mut decoder, gop(1), None);
        let opened = context(&decoder);

        decoder.reset();
        assert_eq!(context(&decoder), opened, "not at the seek");
        shown_after(&mut decoder, gop(0), Some(0.0));
        assert_eq!(context(&decoder), opened, "onto an IDR");

        decoder.reset();
        let target = packet_time(&packets[keys[2]], f64::from(stream.time_base));
        shown_after(&mut decoder, &packets[keys[2] - 3..keys[3]], target);
        assert_eq!(
            context(&decoder) == opened,
            !hardware,
            "onto an open GOP's keyframe, from packets before it"
        );
        let opened = context(&decoder);

        decoder.reset();
        shown_after(&mut decoder, gop(0), Some(0.0));
        assert_eq!(context(&decoder), opened, "onto an IDR, opened again");

        // A seek that reads on from elsewhere, as one that failed does.
        decoder.reset();
        let elsewhere = &packets[keys[1] + 1..keys[1] + 4];
        let after: Vec<Packet> = elsewhere.iter().chain(gop(0)).cloned().collect();
        shown_after(&mut decoder, &after, Some(0.0));
        assert_eq!(
            context(&decoder),
            opened,
            "onto an IDR, from packets before it"
        );
    }
}

/// clip.mp4 decoding on the GPU, with a session making its pictures
/// apart; `None` without VideoToolbox.
fn decoding_apart(shared: &Arc<Shared>) -> Option<(VideoDecoder, Session<'_>, Vec<Packet>)> {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let decoder = VideoDecoder::new(&stream, None, true).unwrap();
    decoder.hardware?;
    shared.set_info(MediaInfo::default());
    let session = Session {
        converts_apart: true,
        ..session(shared)
    };
    Some((decoder, session, packets))
}

#[test]
fn frames_decoded_on_the_gpu_come_out_as_often_as_the_slower_of_decoding_and_converting_takes() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    // Its converter set up, and its pool.
    for packet in &packets[..4] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let each = Duration::from_millis(40);
    shared.slow_decoding(each);
    shared.slow_converting(each);
    let started = Instant::now();
    for packet in &packets[4..20] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let took = started.elapsed();
    let times: Vec<i64> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts * 25.0).round() as i64)
        .collect();
    // Some held back by the decoder, the rest in order, each once.
    assert!(times.len() >= 16, "{times:?}");
    assert_eq!(times, (0..times.len() as i64).collect::<Vec<_>>());
    // 16 packets' decoding and the last frame's converting, 17 steps, not
    // each frame's converting too, 34.
    assert!(took < each * 25, "{took:?} for {} frames", times.len());
}

#[test]
fn a_frame_on_the_gpu_that_fails_to_convert_apart_is_copied_from_it_and_so_are_the_rest() {
    use core_video::pixel_buffer::kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;

    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    let formats = |shared: &Shared| -> Vec<u32> {
        (shared.frames().unwrap().drain(..))
            .map(|frame| match &frame.picture {
                Picture::Frame(surface) => surface.buffer().get_pixel_format(),
                Picture::Image(_) => 0,
            })
            .collect()
    };
    for packet in &packets[..6] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let on_gpu = formats(&shared);
    assert!(!on_gpu.is_empty());
    assert!(
        (on_gpu.iter()).all(|&format| format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange),
        "converted on the GPU: {on_gpu:x?}"
    );

    shared.fail_converting();
    for packet in &packets[6..12] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    // Copied from the GPU, and drawn where they are as frames in memory
    // are, none lost.
    let copied = formats(&shared);
    assert_eq!(copied, [kCVPixelFormatType_420YpCbCr8BiPlanarFullRange; 6]);
}

#[test]
fn frames_made_apart_are_kept_as_those_made_here_are() {
    use crate::media::frame_cache::{FrameCache, Made};
    use crate::media::picture::Look;

    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    let cache = Arc::new(FrameCache::new(1 << 30));
    let made = Made {
        pick: 0,
        look: Look::now(),
    };
    cache.open(made);
    decoder.keeping = Some(Keeping::decoder(cache.clone()));
    for packet in &packets[..8] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    let times: Vec<f64> = (shared.frames().unwrap().iter())
        .map(|frame| frame.pts)
        .collect();
    assert!(!times.is_empty());
    for time in times {
        assert!(cache.has(made, time), "{time} kept");
    }
}

#[test]
fn its_thread_gone_its_frames_are_made_here_and_none_waits() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    shared.panic_converting();
    for packet in &packets[..8] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    assert!(shared.error().is_some(), "said why");
    // The first given before it went, the rest here.
    let queued = shared.frames().unwrap().len();
    assert!(queued >= 5, "{queued}");
}
