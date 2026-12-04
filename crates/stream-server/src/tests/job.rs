use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::CastRequest;
use crate::plan::plan;
use crate::profile::{AudioCodec, Profile};
use crate::testing::eventually;

/// The tone, re-encoded to AC-3, in segments a tenth of a second long:
/// ten of them.
fn tone() -> Arc<Vod> {
    let (media, timeline) = tone_in(None);
    Vod::new(Arc::new(media), Cuts::whole(timeline))
}

/// The tone as AC-3 in `hls` segments (the profile's own by default), and
/// its ten segments.
fn tone_in(hls: Option<Segments>) -> (Media, Timeline) {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/tone.m4a");
    let source = Source::File(path);
    let mut input = media::open(&source, Arc::default()).unwrap();
    let info = MediaInfo::read(&input, &source.location());
    let mut profile = Profile {
        files: Vec::new(),
        audio: vec![AudioCodec::Ac3],
        ..Profile::default()
    };
    profile.hls = hls.or(profile.hls);
    let plan = plan(&info, &CastRequest::new(source.clone(), profile)).unwrap();
    let timeline = crate::segments::timeline(&mut input, &info, &plan, 0.1).unwrap();
    assert_eq!(timeline.len(), 10);
    let media = Media {
        source,
        kind: plan.segments(),
        info,
        plan,
        segment: 0.1,
        subtitle_delay: 0.0,
        hvcc: None,
        text: None,
    };
    (media, timeline)
}

/// A job from the start and one from the last segment, which only ends:
/// each hands over MP4's init segment first, once, as it cuts or ends the
/// segment the init segment was written with.
#[test]
fn hands_over_mp4s_init_segment_before_its_first_segment() {
    let (media, timeline) = tone_in(Some(Segments::Fmp4));
    assert_eq!(media.kind, Segments::Fmp4);
    let cuts = Cuts::whole(timeline);
    for from in [0, 9] {
        let mut made = Vec::new();
        make_segments(&media, &cuts, from, &Arc::default(), &mut |product| {
            made.push(match product {
                Product::Init(_) => None,
                Product::Segment(segment, _) => Some(segment),
            });
            true
        })
        .unwrap();
        assert_eq!(made[..2], [None, Some(from)], "from {from}");
        assert_eq!(made.iter().filter(|made| made.is_none()).count(), 1);
    }
}

/// A live stream cut into segments, and one that ends before its first
/// cut: each hands over MP4's init segment first, once.
#[test]
fn a_live_stream_hands_over_mp4s_init_segment_before_its_first_segment() {
    let (mut media, _) = tone_in(Some(Segments::Fmp4));
    for segment in [0.1, 10.0] {
        media.segment = segment;
        let mut made = Vec::new();
        make_live(&media, &Arc::default(), &mut |product| {
            made.push(matches!(product, LiveProduct::Init(_)));
            true
        })
        .unwrap();
        assert!(made.len() >= 2, "{segment} s segments: {made:?}");
        assert!(made[0], "{segment} s segments start with the init segment");
        assert_eq!(made.iter().filter(|init| **init).count(), 1);
    }
}

/// When the sound in MPEG-TS `segment` starts, in seconds as it has them.
fn sound_starts(segment: &[u8]) -> Option<f64> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "stream-server-job-{}-{}.ts",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, segment).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let start = input
        .packets()
        .filter_map(|(stream, packet)| {
            let pts = packet.pts()?;
            Some(pts as f64 * f64::from(stream.time_base()))
        })
        .fold(f64::INFINITY, f64::min);
    std::fs::remove_file(&path).ok();
    start.is_finite().then_some(start)
}

/// Its sound heard a quarter of a second after the picture, a segment
/// made by a job starting there has the sound from that much earlier in
/// it, as one made by a job from the start does.
#[test]
fn a_job_from_a_segment_reads_the_sound_delayed_into_it() {
    let (mut media, timeline) = tone_in(None);
    media.plan.audio_delay = 0.25;
    let start = crate::mux::OFFSET + timeline.start(5);
    let cuts = Cuts::whole(timeline);
    let fifth = |from: usize| {
        let mut made = None;
        make_segments(&media, &cuts, from, &Arc::default(), &mut |product| {
            if let Product::Segment(5, bytes) = product {
                made = Some(bytes);
                return false;
            }
            true
        })
        .unwrap();
        sound_starts(&made.expect("the fifth segment"))
    };
    let (alone, after) = (fifth(5).unwrap(), fifth(0).unwrap());
    assert!((alone - start).abs() < 0.04, "{alone} for {start}");
    assert!((alone - after).abs() < 0.04, "{alone} and {after}");
}

/// clip-no-duration.mkv's video copied into MPEG-TS segments two
/// seconds long, taken to last 12 s, and its six segments.
fn unindexed() -> (Media, Timeline) {
    crate::init();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-no-duration.mkv");
    let source = Source::File(path);
    let mut input = media::open(&source, Arc::default()).unwrap();
    let mut info = MediaInfo::read(&input, &source.location());
    info.duration = Some(12.0);
    let plan = Plan {
        delivery: crate::plan::Delivery::Hls(Segments::Ts),
        video: Some(VideoPlan::Copy {
            stream: 0,
            codec: crate::VideoCodec::H264,
            dolby_vision: false,
        }),
        audio: None,
        subtitles: None,
        audio_delay: 0.0,
        adjustments: None,
        tone: ::hdr::ToneMapping::default(),
    };
    let cuts = crate::segments::cuts(&mut input, &info, &plan, 2.0, &source);
    let mut known = cuts.known();
    assert!(known.all(&AtomicBool::new(false)));
    assert_eq!(known.timeline.len(), 6);
    let media = Media {
        source,
        kind: Segments::Ts,
        info,
        plan,
        segment: 2.0,
        subtitle_delay: 0.0,
        hvcc: None,
        text: None,
    };
    (media, known.timeline)
}

/// The segments `cuts` makes from `from`, as they're made.
fn made_from(media: &Media, cuts: &Cuts, from: usize, made: &Mutex<Vec<(usize, Vec<u8>)>>) {
    make_segments(media, cuts, from, &Arc::default(), &mut |product| {
        if let Product::Segment(segment, bytes) = product {
            lock(made).push((segment, bytes));
        }
        true
    })
    .unwrap();
}

/// `whole`'s first `count` segments, as a scan finds them.
fn first_of(whole: &Timeline, count: usize) -> Timeline {
    Timeline {
        starts: whole.starts[..count].to_vec(),
        end: whole.starts[count - 1],
        keyframes: whole
            .keyframes
            .as_ref()
            .map(|(keys, domain)| (keys[..count].to_vec(), *domain)),
    }
}

/// A job cuts each segment once a scan has found where it ends, from the
/// start or from one, and they're those a job with all of them known at
/// once makes.
#[test]
fn a_job_cuts_segments_as_a_scan_finds_where_they_end() {
    let (media, whole) = unindexed();
    let first = |count| first_of(&whole, count);
    let numbers = |made: &Mutex<Vec<(usize, Vec<u8>)>>| -> Vec<usize> {
        lock(made).iter().map(|(segment, _)| *segment).collect()
    };
    for from in [0, 1] {
        let all = Mutex::default();
        made_from(&media, &Cuts::whole(whole.clone()), from, &all);
        let all = all.into_inner().unwrap();
        assert_eq!(all.len(), 6 - from);
        let cuts = Cuts::scanned_as(first(3), 2.0);
        let made = Mutex::default();
        thread::scope(|scope| {
            let job = scope.spawn(|| made_from(&media, &cuts, from, &made));
            // Those whose ends are found, however long they take, then no
            // more till the scan finds more.
            assert!(
                eventually(|| numbers(&made).len() >= 2 - from),
                "from {from}"
            );
            thread::sleep(Duration::from_millis(300));
            assert_eq!(numbers(&made), (from..2).collect::<Vec<_>>(), "from {from}");
            cuts.found_as(first(5), false);
            assert!(
                eventually(|| numbers(&made).len() >= 4 - from),
                "from {from}"
            );
            thread::sleep(Duration::from_millis(300));
            assert_eq!(numbers(&made), (from..4).collect::<Vec<_>>(), "from {from}");
            cuts.found_as(whole.clone(), true);
            job.join().unwrap();
        });
        assert!(made.into_inner().unwrap() == all, "from {from}");
    }
}

/// A job waiting for where its segment ends, or for where the one it's
/// to start at starts, lets go once stopped.
#[test]
fn a_job_waiting_on_a_scan_stops() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 2), 2.0);
    for from in [0, 2] {
        let stop = Arc::new(AtomicBool::new(false));
        let made = Mutex::new(Vec::new());
        thread::scope(|scope| {
            let job = scope.spawn(|| {
                make_segments(&media, &cuts, from, &stop, &mut |product| {
                    if let Product::Segment(segment, _) = product {
                        lock(&made).push(segment);
                    }
                    true
                })
            });
            // The first's end known, the third not found.
            let made_first: &[usize] = if from == 0 { &[0] } else { &[] };
            assert!(eventually(|| lock(&made).len() >= made_first.len()));
            thread::sleep(Duration::from_millis(300));
            assert!(!job.is_finished(), "from {from}: waits");
            assert_eq!(*lock(&made), made_first, "from {from}");
            stop.store(true, Ordering::Relaxed);
            let stopped = Instant::now();
            assert!(job.join().unwrap().is_ok());
            assert!(stopped.elapsed() < Duration::from_secs(1));
        });
    }
}

/// Closing a cast's segments stops the scan finding their keyframes.
#[test]
fn closing_stops_finding_keyframes() {
    let (media, _) = unindexed();
    // A host that takes the request and sends nothing back.
    let host = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    let source = Source::Stream { url, live: false };
    let cuts = Cuts::scan(&source, &media.info, 0, 2.0);
    let vod = Vod::new(Arc::new(media), cuts);
    let (mut held, _) = host.accept().unwrap();
    vod.close();
    held.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buffer = [0; 4096];
    let asked = Instant::now();
    while std::io::Read::read(&mut held, &mut buffer).is_ok_and(|read| read > 0) {}
    assert!(asked.elapsed() < Duration::from_secs(4), "read on");
}

#[test]
fn its_playlists_are_made_once() {
    let vod = tone();
    let (playlist, last) = vod.playlist();
    assert!(last && playlist.ends_with(b"9.ts\n#EXT-X-ENDLIST\n"));
    assert!(Arc::ptr_eq(&playlist, &vod.playlist().0), "made again");
    let (subtitles, last) = vod.subtitles_playlist();
    assert!(last && subtitles.ends_with(b"s9.vtt\n#EXT-X-ENDLIST\n"));
    assert!(
        Arc::ptr_eq(&subtitles, &vod.subtitles_playlist().0),
        "made again"
    );
}

/// The segments kept once the job has stopped for now, as far ahead of
/// the one asked for as it goes, or at the end, and where the job started.
fn settled(vod: &Vod) -> (Vec<usize>, Option<usize>) {
    let mut now = None;
    let stopped = eventually(|| {
        let state = lock(&vod.state);
        let waits = state
            .job
            .as_ref()
            .is_none_or(|job| job.next > state.wanted + AHEAD);
        if waits {
            now = Some((
                state.segments.keys().copied().collect(),
                state.job.as_ref().map(|job| job.from),
            ));
        }
        waits
    });
    assert!(stopped, "the job never settled");
    now.unwrap()
}

fn packet(output: usize, dts: i64, duration: i64) -> Out {
    let mut packet = Packet::empty();
    packet.set_dts(Some(dts));
    packet.set_pts(Some(dts));
    packet.set_duration(duration);
    Out {
        packet,
        output,
        time: 0.0,
        key: false,
        mark: None,
    }
}

#[test]
fn gives_packets_their_lengths_from_the_next() {
    let mut lengths = Lengths::new(2);
    let mut passed = Vec::new();
    for out in [
        packet(0, 0, 0),
        packet(1, 0, 1024),
        packet(0, 40, 0),
        packet(0, 80, 0),
        packet(1, 1024, 1024),
        packet(0, 120, 30),
    ] {
        passed.extend(lengths.pass(out));
    }
    passed.extend(lengths.rest());
    let lengths: Vec<(usize, i64, i64)> = passed
        .iter()
        .map(|out| (out.output, out.packet.dts().unwrap(), out.packet.duration()))
        .collect();
    assert_eq!(
        lengths,
        [
            (0, 0, 40),
            (0, 40, 40),
            (1, 0, 1024),
            (0, 80, 40),
            // Its own length, and the stream's last one.
            (0, 120, 30),
            (1, 1024, 1024),
        ]
    );
    // A last packet with none takes the one before's.
    let mut alone = Lengths::new(1);
    assert!(alone.pass(packet(0, 0, 0)).is_none());
    assert_eq!(alone.pass(packet(0, 50, 0)).unwrap().packet.duration(), 50);
    assert_eq!(alone.rest()[0].packet.duration(), 50);
}

#[test]
fn going_back_past_what_it_kept_while_it_runs_starts_a_job_there() {
    let vod = tone();
    vod.segment(0).unwrap();
    vod.segment(2).unwrap();
    vod.segment(5).unwrap();
    let (kept, from) = settled(&vod);
    assert_eq!(from, Some(0), "the job from the start still runs");
    assert!(!kept.contains(&0), "and has forgotten the first: {kept:?}");
    let asked = Instant::now();
    assert!(!vod.segment(0).unwrap().is_empty());
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "made again in {:?}",
        asked.elapsed()
    );
    vod.close();
}

#[test]
fn makes_a_few_segments_ahead_and_restarts_far_away() {
    let vod = tone();
    assert!(!vod.segment(0).unwrap().is_empty());
    // Three ahead of the one asked for, then it waits.
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3], Some(0)));
    // Asking for one it has lets it go on.
    vod.segment(2).unwrap();
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3, 4, 5], Some(0)));
    // One a little ahead is waited for, by the same job.
    vod.segment(7).unwrap();
    let (kept, from) = settled(&vod);
    assert_eq!(from, None, "it reached the end");
    assert_eq!(kept, [3, 4, 5, 6, 7, 8, 9]);
    // Going back starts a job there, and forgets what is far from it.
    vod.segment(1).unwrap();
    let (kept, from) = settled(&vod);
    assert_eq!(from, Some(1));
    assert_eq!(kept, [1, 2, 3, 4, 5, 6, 7]);
    vod.close();
    assert!(vod.segment(1).is_err());
    assert!(lock(&vod.state).job.is_none());
}

/// The video re-encoded is given the rate its frames come at as the probe
/// takes it: none where it isn't plausible.
#[test]
fn encodes_video_at_its_plausible_frame_rate() {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4");
    let mut input = crate::media::open(&Source::File(path), Arc::default()).unwrap();
    let index = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .unwrap()
        .index();
    let copied = VideoPlan::Copy {
        stream: index,
        codec: crate::VideoCodec::H264,
        dolby_vision: false,
    };
    let mut rate = |average: (i32, i32), guessed: (i32, i32)| {
        let ratio = |(num, den)| ffi::AVRational { num, den };
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open, and these plain numbers.
        unsafe {
            (*stream.as_mut_ptr()).avg_frame_rate = ratio(average);
            (*stream.as_mut_ptr()).r_frame_rate = ratio(guessed);
        }
        let (_, _, _, rate) = stream_details(&input, &copied).unwrap();
        rate.map(f64::from)
    };
    assert_eq!(rate((25, 1), (50, 1)), Some(25.0));
    assert_eq!(rate((0, 0), (30, 1)), Some(30.0));
    assert_eq!(rate((0, 0), (90_000, 1)), None);
}

#[test]
fn a_stream_waits_for_its_device_to_take_what_it_sent() {
    let (sender, receiver) = sync_channel(1);
    sender.send(vec![1]).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sending = thread::spawn({
        let stop = Arc::clone(&stop);
        move || send_chunk(&sender, vec![2], &stop)
    });
    thread::sleep(Duration::from_millis(100));
    assert!(!sending.is_finished(), "waits while there's no room");
    assert_eq!(receiver.recv().unwrap(), [1]);
    assert!(sending.join().unwrap(), "sent once there's room");
    assert_eq!(receiver.recv().unwrap(), [2]);
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_lets_go_at_once() {
    let (sender, receiver) = sync_channel(1);
    sender.send(vec![1]).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let sending = thread::spawn({
        let stop = Arc::clone(&stop);
        move || send_chunk(&sender, vec![2], &stop)
    });
    thread::sleep(Duration::from_millis(100));
    stop.store(true, Ordering::Relaxed);
    let stopped = Instant::now();
    while !sending.is_finished() {
        assert!(stopped.elapsed() < Duration::from_secs(2), "still waiting");
        thread::sleep(STREAM_WAIT);
    }
    assert!(!sending.join().unwrap());
    assert_eq!(receiver.try_iter().collect::<Vec<_>>(), [vec![1]]);
}

#[test]
fn a_stream_stopped_while_its_device_takes_nothing_closes_what_makes_it() {
    let (media, _) = tone_in(None);
    let media = Arc::new(media);
    // A device that takes nothing: no room for what's made.
    let (sender, receiver) = sync_channel(0);
    let stop = Arc::new(AtomicBool::new(false));
    let streaming = thread::spawn({
        let stop = Arc::clone(&stop);
        move || make_stream(&media, 0.0, &stop, &sender).is_ok()
    });
    // Stopped once it's made something, as slow as the machine is to
    // open what makes it, and then takes nothing more: stopped before, it
    // would have been stopped opening it, not sending.
    assert!(
        receiver.recv_timeout(Duration::from_secs(10)).is_ok(),
        "it makes something"
    );
    stop.store(true, Ordering::Relaxed);
    let stopped = Instant::now();
    while !streaming.is_finished() {
        assert!(
            stopped.elapsed() < Duration::from_secs(5),
            "still making it"
        );
        thread::sleep(STREAM_WAIT);
    }
    assert!(streaming.join().unwrap());
}

#[test]
fn a_stream_whose_device_hung_up_ends() {
    let (sender, receiver) = sync_channel(1);
    let stop = AtomicBool::new(false);
    assert!(send_chunk(&sender, vec![1], &stop));
    drop(receiver);
    assert!(!send_chunk(&sender, vec![2], &stop), "full, then gone");
}

/// A job that panics as it starts.
fn panics(
    _: &Media,
    _: &Cuts,
    _: usize,
    _: &Arc<AtomicBool>,
    _: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    panic!("made to panic");
}

#[test]
fn a_job_that_panics_fails_its_request_at_once_and_another_starts() {
    let (media, timeline) = tone_in(None);
    let vod = Vod::made_by(Arc::new(media), Cuts::whole(timeline), panics);
    let asked = Instant::now();
    let err = vod.segment(3).unwrap_err();
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(lock(&vod.state).job.is_none(), "let go of");
    assert!(vod.segment(5).is_err());
    assert_eq!(lock(&vod.state).jobs, 2, "another started");
    assert!(asked.elapsed() < WAIT / 4, "{:?}", asked.elapsed());
}

#[test]
fn a_live_job_that_panics_fails_what_waits_on_it_at_once() {
    let (media, _) = tone_in(None);
    let live = Live::made_by(Arc::new(media), |_, _, _| panic!("made to panic"));
    let asked = Instant::now();
    let Err(err) = live.window() else {
        panic!("a window of a job that panicked");
    };
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(live.init().is_err());
    assert!(!lock(&live.state).running, "let go of");
    assert!(asked.elapsed() < WAIT / 4, "{:?}", asked.elapsed());
}

/// A job that makes nothing till it's stopped.
fn idles(
    _: &Media,
    _: &Cuts,
    _: usize,
    stop: &Arc<AtomicBool>,
    _: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Once `vod` has started `jobs` jobs.
fn started(vod: &Vod, jobs: u64) {
    let asked = Instant::now();
    while lock(&vod.state).jobs < jobs {
        assert!(asked.elapsed() < Duration::from_secs(5), "never started");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_request_from_before_a_seek_starts_no_job_of_its_own_again() {
    let (media, timeline) = tone_in(None);
    let vod = Vod::made_by(Arc::new(media), Cuts::whole(timeline), idles);
    let before = thread::spawn({
        let vod = Arc::clone(&vod);
        move || vod.segment(1)
    });
    started(&vod, 1);
    // The device seeks, letting go of the first.
    let after = thread::spawn({
        let vod = Arc::clone(&vod);
        move || vod.segment(8)
    });
    started(&vod, 2);
    let err = before.join().unwrap().unwrap_err();
    assert!(err.to_string().contains("no longer wanted"), "{err}");
    let job = lock(&vod.state).job.as_ref().map(|job| job.from);
    assert_eq!(job, Some(8), "the job after the seek goes on");
    vod.close();
    assert!(after.join().unwrap().is_err());
    assert_eq!(lock(&vod.state).jobs, 2);
}
