use decoders::decoding::Seen;
use parking_lot::Mutex;

use super::twin::{PACKETS_AHEAD, Twin};
use super::*;

use crate::contents::Contents;
use crate::decoder::MediaInfo;
use crate::decoder::tests::{giving_apart, stepped_shared, stepping};
use crate::testing::{gpu_decodes, until};

/// Ten frames of HEVC with alpha, as VideoToolbox makes it: a second
/// layer, its parameter sets in the `hvcC` and its slices in every packet.
fn two_layer_media() -> std::path::PathBuf {
    media(
        "ten-frames-hevc-alpha.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=1,format=bgra",
            "-c:v",
            "hevc_videotoolbox",
            "-alpha_quality",
            "0.75",
            "-tag:v",
            "hvc1",
        ],
    )
}

#[test]
fn hevc_of_two_layers_decodes_its_base_layer_on_the_gpu() {
    use crate::still;
    use crate::tests::{block_differences, first_frame};

    let path = two_layer_media();
    let (stream, packets) = video(&path);
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    let gpu = decoder.decoder.hardware().is_some();
    assert_eq!(
        decoder.decoder.base_layer_only(),
        gpu,
        "packets go as they are to the CPU"
    );
    let on_gpu = shown(&mut decoder, &packets);
    if test_skipped::gpu_refused(decoder.decoder.refused()) {
        return;
    }
    assert_eq!(on_gpu, (tenths(10), gpu.then_some("VideoToolbox")));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    assert!(!decoder.decoder.base_layer_only());
    assert_eq!(shown(&mut decoder, &packets), (tenths(10), None));

    // The same picture either way, as `surfaces_match_software_colors`
    // compares them.
    let [gpu, cpu] = [true, false].map(|hardware| {
        still::shown(
            &first_frame(&path, hardware),
            crate::picture::Look::default(),
            false,
        )
        .unwrap()
    });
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
    use crate::frame_cache::{FrameCache, Made, Place};
    use crate::picture::Look;
    use crate::videotoolbox::tests::Watched;

    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    // Kept for a cache, taking them (paused) or not (playing).
    let ways = [(false, false), (true, false), (true, true)];
    // Made here, or apart as a player's are.
    for (hardware, apart) in [(true, false), (true, true), (false, false)] {
        for (kept_for, takes) in ways {
            let shared = Arc::new(Shared::new(None, 1.0));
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
                    look: Look::default(),
                });
            }
            decoder.keeping = kept_for.then(|| Keeping::decoder(Place { cache, taker: 0 }));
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
    use crate::tests::grey_hdr10_444;

    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut show = Pictures::new(None).show;
    let opaque = show.in_memory(&grey_hdr10_444(610, false), Look::default(), &session);
    assert!(matches!(opaque, Some(Picture::Frame(_))), "a surface");
    let clear = show.in_memory(&grey_hdr10_444(610, true), Look::default(), &session);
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
    let mut show = Pictures::new(None).show;
    let mut shown = |format: Pixel| {
        let mut frame = frame::Video::new(format, 64, 36);
        for index in 0..4 {
            if let Some((plane, _)) = ffmpeg_safe::plane_mut(&mut frame, index) {
                plane.fill(0x80);
            }
        }
        show.in_memory(&frame, Look::default(), &session)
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
        if hardware && !gpu_decodes() {
            continue;
        }
        let mut decoder = VideoDecoder::new(&stream, None, hardware).unwrap();
        assert_eq!(decoder.decoder.hardware().is_some(), hardware);
        shown_after(&mut decoder, gop(1), None);
        let opened = context(&decoder);

        decoder.reset();
        assert_eq!(context(&decoder), opened, "not at the seek");
        shown_after(&mut decoder, gop(0), Some(0.0));
        let onto_idr = context(&decoder);

        decoder.reset();
        let target = packet_time(&packets[keys[2]], f64::from(stream.time_base));
        shown_after(&mut decoder, &packets[keys[2] - 3..keys[3]], target);
        let onto_open_gop = context(&decoder);

        decoder.reset();
        shown_after(&mut decoder, gop(0), Some(0.0));
        let onto_idr_again = context(&decoder);

        // A seek that reads on from elsewhere, as one that failed does.
        decoder.reset();
        let elsewhere = &packets[keys[1] + 1..keys[1] + 4];
        let after: Vec<Packet> = elsewhere.iter().chain(gop(0)).cloned().collect();
        shown_after(&mut decoder, &after, Some(0.0));
        let from_elsewhere = context(&decoder);

        // Refused, it's opened again in software.
        if test_skipped::gpu_refused(hardware && decoder.decoder.hardware().is_none()) {
            continue;
        }
        assert_eq!(onto_idr, opened, "onto an IDR");
        assert_eq!(
            onto_open_gop == opened,
            !hardware,
            "onto an open GOP's keyframe, from packets before it"
        );
        assert_eq!(onto_idr_again, onto_open_gop, "onto an IDR, opened again");
        assert_eq!(
            from_elsewhere, onto_open_gop,
            "onto an IDR, from packets before it"
        );
    }
}

/// clip.mp4 decoding on the GPU, with a session making its pictures
/// apart; `None` without VideoToolbox.
fn decoding_apart(shared: &Arc<Shared>) -> Option<(VideoDecoder, Session<'_>, Vec<Packet>)> {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let decoder = VideoDecoder::new(&stream, None, true).unwrap();
    decoder.decoder.hardware()?;
    let session = Session {
        converts_apart: true,
        ..session(shared)
    };
    Some((decoder, session, packets))
}

#[test]
fn a_frame_on_the_gpu_that_fails_to_convert_apart_is_copied_from_it_and_so_are_the_rest() {
    use core_video::pixel_buffer::kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;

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
        (on_gpu.iter()).all(|&format| format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        "the decoder's own: {on_gpu:x?}"
    );

    shared.fail_converting();
    for packet in &packets[6..12] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    // Copied from the GPU, and drawn where they are as frames in memory
    // are, none lost.
    let copied = formats(&shared);
    assert_eq!(copied, [kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange; 6]);
}

#[test]
fn frames_made_apart_are_kept_as_those_made_here_are() {
    use crate::frame_cache::{FrameCache, Made, Place};
    use crate::picture::Look;

    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    let cache = Arc::new(FrameCache::new(1 << 30));
    let made = Made {
        pick: 0,
        look: Look::default(),
    };
    cache.open(made);
    decoder.keeping = Some(Keeping::decoder(Place {
        cache: cache.clone(),
        taker: 0,
    }));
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
fn frames_decoded_on_the_gpu_come_out_as_often_as_the_slower_of_decoding_and_converting_takes() {
    let (shared, time) = stepped_shared();
    let Some((mut decoder, session, packets)) = decoding_apart(&shared) else {
        return;
    };
    // Its converter set up, and its pool.
    for packet in &packets[..4] {
        decoder.decode(packet, &session);
    }
    decoder.converted();
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    let each = Duration::from_millis(40);
    shared.slow_decoding(each);
    shared.slow_converting(each);
    let before = shared.made_apart();
    let watch = decoder.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, each, at_work, || {
        for packet in &packets[4..20] {
            decoder.decode(packet, &session);
        }
        decoder.converted();
    });
    let apart = shared.made_apart() - before;
    let times: Vec<i64> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts * 25.0).round() as i64)
        .collect();
    // Some held back by the decoder, the rest in order, each once.
    assert!(times.len() >= 16, "{times:?}");
    assert_eq!(times, (0..times.len() as i64).collect::<Vec<_>>());
    // 16 packets' decoding and the last frame's converting, 17 steps, not
    // each frame's converting too, 34.
    assert_eq!((steps, apart), (17, 16));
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
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert!(shared.error().is_some(), "said why");
    // The first given before it went, the rest here.
    let queued = shared.frames().unwrap().len();
    assert!(queued >= 5, "{queued}");
}

/// The frames of `clip` a decoder on the GPU queues, by number, with how
/// many came out of its second decoder, its clock running at `speed` from
/// `at` s; given packets as the decode thread gives them, and each frame
/// taken off the queue as it comes. `None` where there's no GPU, or, said
/// so, it refused either.
fn twinned(clip: &str, speed: f64, at: f64, shared: &Arc<Shared>) -> Option<(Vec<i64>, usize)> {
    let (stream, packets) = video(&crate::testing::fixture(clip));
    twinned_from(&stream, &packets, speed, at, shared, &Giving::default())
}

fn twinned_from(
    stream: &StreamInfo,
    packets: &[Packet],
    speed: f64,
    at: f64,
    shared: &Arc<Shared>,
    giving: &Giving,
) -> Option<(Vec<i64>, usize)> {
    let mut decoder = VideoDecoder::new(stream, None, true).unwrap();
    decoder.decoder.hardware()?;
    running(shared, speed, at);
    let session = session(shared);
    let mut queued = Vec::new();
    giving.give(&mut decoder, &session, packets, &mut queued);
    giving.finish(&mut decoder, &session, &mut queued);
    (!test_skipped::gpu_refused(shared.refused())).then(|| (queued, shared.decoded_twinned()))
}

/// Its clock running at `speed` from `at` s.
fn running(shared: &Shared, speed: f64, at: f64) {
    shared.clock().set(at);
    shared.clock().set_rate(speed);
    shared.clock().start();
}

/// Each frame queued, by number, taken off the queue into `queued`: how
/// many.
fn take_queued(decoder: &VideoDecoder, shared: &Shared, queued: &mut Vec<i64>) -> usize {
    let fps = 1.0 / decoder.frame_duration;
    let frames = shared.frames().unwrap().drain(..).collect::<Vec<_>>();
    queued.extend(frames.iter().map(|frame| (frame.pts * fps).round() as i64));
    frames.len()
}

/// Gives a decoder packets as the decode thread does, and says, to a test
/// that steps the time, while it waits for the decoder's second.
#[derive(Default)]
struct Giving {
    /// The second decoder, once there's one.
    twin: Mutex<Option<Seen>>,
    /// While it waits for the second decoder, how many changes that had
    /// made as it looked last.
    waiting: Mutex<Option<u64>>,
}

impl Giving {
    /// Give `decoder` `packets` as the decode thread does, as it takes
    /// them, what it queues taken into `queued`.
    fn give(
        &self,
        decoder: &mut VideoDecoder,
        session: &Session,
        packets: &[Packet],
        queued: &mut Vec<i64>,
    ) {
        for packet in packets {
            loop {
                let seen = self.seen(decoder);
                if decoder.takes(session.shared) {
                    break;
                }
                decoder.pump(session);
                let took = take_queued(decoder, session.shared, queued);
                if took == 0 && !decoder.takes(session.shared) {
                    self.wait(seen);
                }
            }
            decoder.decode(packet, session);
            decoder.pump(session);
            take_queued(decoder, session.shared, queued);
        }
    }

    /// End `decoder`'s frames, what it queues taken into `queued`.
    fn finish(&self, decoder: &mut VideoDecoder, session: &Session, queued: &mut Vec<i64>) {
        loop {
            let seen = self.seen(decoder);
            decoder.finish(session);
            let took = take_queued(decoder, session.shared, queued);
            if decoder.finished {
                return;
            }
            if took == 0 {
                self.wait(seen);
            }
        }
    }

    /// Take what `decoder` queues till the second decoder's runs are all
    /// out, as the decode thread does, waiting for the second meanwhile.
    fn until_twins_out(
        &self,
        decoder: &mut VideoDecoder,
        session: &Session,
        queued: &mut Vec<i64>,
    ) {
        while decoder.runs.given.iter().any(|run| run.twin) {
            let seen = self.seen(decoder);
            let moved = decoder.pump(session);
            if take_queued(decoder, session.shared, queued) == 0 && !moved {
                self.wait(seen);
            }
        }
    }

    /// How many changes the second decoder of `decoder` has made, if it
    /// has one, as the decode thread looks at what it has to do.
    fn seen(&self, decoder: &VideoDecoder) -> Option<u64> {
        let twin = decoder.twin_watch();
        let seen = twin.as_ref().map(Seen::changes);
        *self.twin.lock() = twin;
        seen
    }

    /// Wait for the second decoder to change from `seen`, as the decode
    /// thread waits for it to take a packet or let a frame out.
    fn wait(&self, seen: Option<u64>) {
        let twin = self.twin.lock().clone();
        let (Some(twin), Some(seen)) = (twin, seen) else {
            panic!("waits with no second decoder");
        };
        *self.waiting.lock() = Some(seen);
        crate::testing::changed();
        crate::testing::until(|| twin.changes() != seen);
        *self.waiting.lock() = None;
    }

    /// How many threads are at work, of the decode thread and the second
    /// decoder's of `shared`: the one but while it waits for the other,
    /// which is while it has work. The second is seen from when it
    /// starts: given its first packet, it can take the time it's slowed
    /// by before the decode thread looks at it again.
    fn at_work(&self, shared: &Shared) -> usize {
        let twin = self.twin.lock().clone();
        let waiting = *self.waiting.lock();
        let parked = match (&twin, waiting) {
            (Some(twin), Some(seen)) => twin.changes() == seen,
            _ => false,
        };
        let twin_at_work = shared.twin_seen().is_some_and(|twin| twin.is_working());
        usize::from(!parked) + usize::from(twin_at_work)
    }
}

#[test]
fn played_faster_than_real_time_every_other_run_decodes_on_a_second_decoder_its_frames_in_turn() {
    // With frames that show after others that follow them, and without.
    for clip in ["clip.mp4", "clip-ip.mkv"] {
        let shared = Arc::new(Shared::new(None, 1.0));
        let Some((queued, twinned)) = twinned(clip, 4.0, -10.0, &shared) else {
            return;
        };
        assert_eq!(queued, (0..50).collect::<Vec<_>>(), "{clip}");
        assert_eq!(twinned, 25, "{clip}: one of its two runs");
    }
}

/// A test that steps the time once each thread at work waits out the
/// delay it's slowed by sees a second decoder at work from when it's
/// given its first packet. It can take its delay before the decode thread
/// looks at it again, and the time would step on with the decode thread
/// at work, past none of the decode thread's delay.
#[test]
fn a_second_decoder_is_at_work_from_its_first_packet() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    let (shared, time) = stepped_shared();
    let each = Duration::from_millis(20);
    shared.slow_decoding(each);
    running(&shared, 4.0, -10.0);
    let session = session(&shared);
    let giving = Giving::default();
    let counted = || giving.at_work(&shared);
    let (at_work, _) = stepping(&shared, &time, each, counted, || {
        let mut queued = Vec::new();
        for packet in &packets {
            decoder.decode(packet, &session);
            // The packet given to the second, before the decode thread
            // looks at it.
            if decoder.runs.at_twin() {
                return Some(giving.at_work(&shared));
            }
            decoder.pump(&session);
            take_queued(&decoder, &shared, &mut queued);
        }
        None
    });
    assert_eq!(at_work, Some(2), "the decode thread and the second");
}

/// H.264 wider than VideoToolbox decodes, as it declines a stream at its
/// first frame: whether that's in its own decoder or the second, a test
/// sees that it was refused; and not where none is.
#[test]
fn a_stream_the_gpu_declines_is_seen_refused_in_its_own_decoder_and_in_its_second() {
    if !gpu_decodes() {
        return;
    }
    let wide = media(
        "wide-h264.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=8192x128:rate=25:duration=0.2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let (stream, packets) = video(&wide);
    // At real time its own decoder decodes them all; faster, the second
    // decodes its one run.
    for speed in [1.0, 4.0] {
        let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
        let shared = Arc::new(shared);
        shared.opened(MediaInfo::default(), None);
        let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
        running(&shared, speed, -10.0);
        let session = session(&shared);
        assert!(!shared.refused(), "nothing decoded");
        let mut queued = Vec::new();
        let giving = Giving::default();
        giving.give(&mut decoder, &session, &packets, &mut queued);
        giving.finish(&mut decoder, &session, &mut queued);
        let on_gpu = contents.info_now().hardware.is_some();
        if on_gpu {
            test_skipped::skip(
                test_skipped::Need::Fallback,
                "this GPU decodes H.264 8192 pixels wide, declining none of it",
            );
            return;
        }
        assert!(shared.refused(), "at {speed}x");
        assert_eq!(decoder.decoder.refused(), speed == 1.0, "at {speed}x");
    }
    let shared = Arc::new(Shared::new(None, 1.0));
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let session = session(&shared);
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    assert!(!shared.refused(), "in software, as asked");
}

#[test]
fn at_real_time_it_decodes_every_run_alone() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((queued, twinned)) = twinned("clip.mp4", 1.0, -10.0, &shared) else {
        return;
    };
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
    assert_eq!(twinned, 0);
}

#[test]
fn back_at_real_time_its_second_decoder_is_let_go_of_once_it_decodes_alone() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let shared = Arc::new(Shared::new(None, 1.0));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    running(&shared, 4.0, -10.0);
    let session = session(&shared);
    let mut queued = Vec::new();
    let giving = Giving::default();
    giving.give(&mut decoder, &session, &packets[..25], &mut queued);
    assert!(
        matches!(decoder.runs.twin, Some(Ok(_))) || shared.refused(),
        "its first run"
    );
    shared.clock().set_rate(1.0);
    // The next keyframe ends the second's run and starts its own; the
    // second's all out before the rest is given, its own decodes alone,
    // however long the second takes.
    giving.give(&mut decoder, &session, &packets[25..26], &mut queued);
    giving.until_twins_out(&mut decoder, &session, &mut queued);
    giving.give(&mut decoder, &session, &packets[26..], &mut queued);
    giving.finish(&mut decoder, &session, &mut queued);
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
    assert!(decoder.runs.is_empty());
    assert!(decoder.runs.twin.is_none());
    assert_eq!(shared.decoded_twinned(), 25);
}

#[test]
fn played_faster_than_real_time_still_its_second_decoder_is_kept_between_its_runs() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let (stream, packets) = video(&crate::testing::fixture("clip-ip.mkv"));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    running(&shared, 4.0, -10.0);
    let session = session(&shared);
    let mut queued = Vec::new();
    let giving = Giving::default();
    giving.give(&mut decoder, &session, &packets, &mut queued);
    giving.finish(&mut decoder, &session, &mut queued);
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert!(decoder.runs.is_empty());
    assert!(matches!(decoder.runs.twin, Some(Ok(_))));
}

#[test]
fn a_seek_lets_go_of_the_runs_given_out() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let shared = Arc::new(Shared::new(None, 1.0));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    running(&shared, 4.0, -10.0);
    let before = session(&shared);
    // Its first run given out, decoding apart; the seek before it's queued.
    for packet in &packets[..12] {
        decoder.decode(packet, &before);
    }
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(decoder.runs.given.len(), 1);
    // Taken up by the second decoder.
    let twin = decoder.twin_watch().unwrap();
    crate::testing::until(|| twin.changes() > 0);
    decoder.reset();
    assert!(decoder.runs.is_empty() && decoder.runs.held.is_empty());
    shared.reset_queues(shared.serial());
    let after = session(&shared);
    let mut queued = Vec::new();
    let giving = Giving::default();
    giving.give(&mut decoder, &after, &packets[25..], &mut queued);
    giving.finish(&mut decoder, &after, &mut queued);
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(queued, (25..50).collect::<Vec<_>>());
}

#[test]
fn its_second_decoder_gone_its_own_decodes_every_run_from_the_next_on() {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.panic_twin();
    let Some((queued, twinned)) = twinned("clip.mp4", 4.0, -10.0, &shared) else {
        return;
    };
    assert!(shared.error().is_some(), "said why");
    assert_eq!(twinned, 0);
    // The run given it before it went is passed over.
    assert_eq!(queued, (25..50).collect::<Vec<_>>());
}

#[test]
fn a_scrub_decodes_alone_however_fast_its_clock_runs() {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let shared = Arc::new(Shared::new(None, 1.0));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    running(&shared, 4.0, -10.0);
    let mut session = session(&shared);
    session.scrub = true;
    session.seek_target = Some(1.5);
    for packet in &packets {
        decoder.decode(packet, &session);
        assert!(decoder.runs.is_empty());
    }
    assert!(decoder.runs.twin.is_none());
    assert_eq!(shared.decoded_twinned(), 0);
}

#[test]
fn what_showing_a_frame_again_takes_isnt_known_of_the_second_decoders_runs() {
    let (stream, packets) = video(&crate::testing::fixture("clip-ip.mkv"));
    let shared = Arc::new(Shared::new(None, 1.0));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    if decoder.decoder.hardware().is_none() {
        return;
    }
    running(&shared, 4.0, -10.0);
    let session = session(&shared);
    let mut queued = Vec::new();
    let giving = Giving::default();
    giving.give(&mut decoder, &session, &packets, &mut queued);
    giving.finish(&mut decoder, &session, &mut queued);
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(shared.decoded_twinned(), 25);
    assert_eq!(decoder.wake_cost(0.4), None, "the second's");
    assert!(decoder.wake_cost(1.4).is_some(), "its own");
}

/// A decoder of `clip.mp4` on the GPU, with a second that decodes no more
/// than `most_ahead` frames ahead, and a packet of it; `None` where
/// there's no GPU.
fn with_twin(most_ahead: usize, shared: &Arc<Shared>) -> Option<(VideoDecoder, Packet)> {
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::new(&stream, None, true).unwrap();
    decoder.decoder.hardware()?;
    let twin = twin::spawn(
        crate::testing::resources().decoders,
        stream.parameters.clone(),
        setup_of(&stream, Threading::Playback),
        shared.clone(),
        "test",
        most_ahead,
    )?;
    // Where the GPU has no second decoder now, its thread is gone.
    if !twin.wait_until_open() {
        return None;
    }
    decoder.runs.twin = Some(Ok(twin));
    Some((decoder, packets[1].clone()))
}

/// How long a second decoder of the tests takes over a packet, of a time
/// the test steps.
const TAKES: Duration = Duration::from_millis(10);

/// A player on a stepped time whose second decoder takes `TAKES` over
/// each packet, and the time.
fn slowed_twin() -> (Arc<Shared>, Time) {
    let (shared, time) = stepped_shared();
    shared.slow_decoding(TAKES);
    (shared, time)
}

/// Lets a second decoder slowed on `shared`'s time go on once dropped, so
/// that it can be let go of however the test ends: nothing's slowed any
/// more, and the time steps past the delay it waits out. Made after the
/// decoder, so dropped before it.
struct LetsOn<'a>(&'a Shared, &'a Time);

impl Drop for LetsOn<'_> {
    fn drop(&mut self) {
        self.0.slow_decoding(Duration::ZERO);
        self.1.step(TAKES);
    }
}

fn twin_of(decoder: &VideoDecoder) -> &Twin {
    match &decoder.runs.twin {
        Some(Ok(twin)) => twin,
        _ => unreachable!(),
    }
}

#[test]
fn its_second_decoder_is_given_so_many_packets_it_hasnt_started_on() {
    let (shared, time) = slowed_twin();
    let Some((mut decoder, packet)) = with_twin(1, &shared) else {
        return;
    };
    let _lets_on = LetsOn(&shared, &time);
    decoder.runs.given.push_back(Run {
        twin: true,
        open: true,
    });
    let give = |decoder: &VideoDecoder| {
        assert!(twin_of(decoder).give(twin::Job::Packet {
            packet: packet.clone(),
            left_out: false,
        }));
    };
    // It starts on the first, taking its time over it.
    give(&decoder);
    until(|| shared.taking());
    for _ in 0..PACKETS_AHEAD - 1 {
        give(&decoder);
    }
    assert!(decoder.takes(&shared));
    give(&decoder);
    assert!(!decoder.takes(&shared));
}

#[test]
fn behind_its_second_decoders_run_its_own_holds_as_many_frames_as_that_decodes_ahead() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let Some((mut decoder, _)) = with_twin(2, &shared) else {
        return;
    };
    decoder.runs.given.extend([
        Run {
            twin: true,
            open: false,
        },
        Run {
            twin: false,
            open: true,
        },
    ]);
    // Of what it holds, frames count, not runs' ends.
    decoder.runs.held.push_back(Out::Ended);
    decoder
        .runs
        .held
        .push_back(Out::Frame(frame::Video::empty()));
    assert!(decoder.takes(&shared));
    decoder
        .runs
        .held
        .push_back(Out::Frame(frame::Video::empty()));
    assert!(!decoder.takes(&shared));
}

#[test]
fn every_frame_is_out_once_none_is_held_and_the_second_decoder_has_none_of_the_runs_left() {
    // What it's given is decoding or not started on.
    let (shared, time) = slowed_twin();
    let Some((mut decoder, packet)) = with_twin(1, &shared) else {
        return;
    };
    let _lets_on = LetsOn(&shared, &time);
    assert!(decoder.all_out(), "none given out");
    assert!(twin_of(&decoder).give(twin::Job::Packet {
        packet,
        left_out: false,
    }));
    assert!(decoder.all_out(), "no run of the second's");
    decoder.runs.given.push_back(Run {
        twin: true,
        open: false,
    });
    assert!(!decoder.all_out(), "its run's packet waiting");
    decoder.runs.clear();
    decoder.runs.held.push_back(Out::Ended);
    assert!(!decoder.all_out(), "one held");
}

#[path = "video_samples+macos.rs"]
mod samples;

/// On the GPU, a surface is tagged as the colors its video is read as by its
/// time, and with nothing left of those before.
#[test]
fn surfaces_are_tagged_as_the_colors_picked_by_their_time() {
    use crate::hdr::ColorFormat;
    use crate::picture::Offered;
    use crate::videotoolbox::tests::attachments;

    if !crate::testing::gpu_decodes() {
        return;
    }
    let block = SharedTone::default();
    let options = DecodeOptions {
        tone: block.clone(),
        ..decoding(None, true)
    };
    let (stream, packets) = video(&crate::testing::fixture("clip.mp4"));
    let mut decoder = VideoDecoder::timed(&stream, &options, &Time::System).unwrap();
    let shared = Arc::new(Shared::new(None, 1.0));
    let session = session(&shared);
    let mut packets = packets.iter();
    let mut shown = |colors| {
        block.set_colors(colors);
        loop {
            decoder.decode(packets.next().expect("another frame"), &session);
            // The latest, with none from before left.
            let mut frames = shared.frames().unwrap();
            let latest = frames.pop_back();
            frames.clear();
            drop(frames);
            let Some(frame) = latest else {
                continue;
            };
            let Picture::Frame(surface) = &frame.picture else {
                panic!("not on the GPU");
            };
            return (shared.offered(), attachments(surface.buffer()));
        }
    };
    let says = |tags: &Vec<(String, String)>, what: &str| {
        (tags.iter()).any(|(_, value)| value.contains(what))
    };
    let (offered, label) = shown(None);
    assert_eq!(offered, Offered::Sdr);
    assert!(!says(&label, "2084"), "{label:?}");
    let (offered, p3) = shown(Some(ColorFormat::HdrP3));
    assert_eq!(offered, Offered::Hdr);
    assert!(says(&p3, "2084") && says(&p3, "P3_D65"), "{p3:?}");
    let (offered, hlg) = shown(Some(ColorFormat::Hlg));
    assert_eq!(offered, Offered::Hdr);
    assert!(says(&hlg, "HLG") && says(&hlg, "2020"), "{hlg:?}");
    assert!(!says(&hlg, "P3_D65"), "{hlg:?}");
    assert_eq!(shown(None), (Offered::Sdr, label));
}
