use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use ::subtitles::SubtitleStyle;

use super::*;
use crate::job::tests::{copied_in, tone_in, video_in};
use crate::media::{self, MediaInfo, Source};
use crate::plan::{Plan, VideoPlan};
use crate::profile::Segments;
use crate::testing::eventually;

/// The tone, re-encoded to AC-3, in segments a tenth of a second long:
/// ten of them.
fn tone() -> Arc<Vod> {
    let (media, timeline) = tone_in(None);
    Vod::new(Arc::new(media), Cuts::whole(timeline))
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
        filters: filters::Filters::default(),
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
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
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
        forced: whole
            .forced
            .iter()
            .copied()
            .filter(|n| *n < count)
            .collect(),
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

/// Keyframes a second apart: in segments two seconds long, cut at them,
/// and in segments a tenth of a second long, further apart than one may
/// be, also at the frames a scan found between them. A job from the start
/// or from one cut between them starts each segment with the frame it
/// starts at, a keyframe where it's at one, and none longer than it may
/// be.
#[test]
fn a_job_cuts_copied_video_where_a_scan_found_it_cut() {
    for (segment, count, forced) in [(2.0, 6, 0), (0.1, 24, 12)] {
        let media = copied_in("clip-no-duration.mkv", segment);
        let cuts = Cuts::scan(&media.source, &media.info, 0, segment);
        let mut known = cuts.known();
        assert!(known.all(&AtomicBool::new(false)));
        let timeline = known.timeline;
        assert_eq!((timeline.len(), timeline.forced.len()), (count, forced));
        let all = Mutex::default();
        made_from(&media, &cuts, 0, &all);
        let all: Vec<_> = all.into_inner().unwrap();
        assert_eq!(all.len(), count, "{segment} s segments");
        let longest = segment * crate::segments::LONGEST_COPIED;
        for (n, bytes) in &all {
            let video = video_in(bytes);
            let (first, key, _) = video[0];
            assert!((first - timeline.start(*n)).abs() < 1e-3, "{n}: {first}");
            assert_eq!(key, !timeline.forced(*n), "{n} starts with a keyframe");
            let spans = video[video.len() - 1].0 - first;
            assert!(spans <= longest + 1e-9, "{n}: {spans}");
        }
        let from = Mutex::default();
        made_from(&media, &cuts, 3, &from);
        let from: Vec<_> = from.into_inner().unwrap();
        assert_eq!(from.len(), count - 3);
        for ((n, bytes), (same, theirs)) in from.iter().zip(&all[3..]) {
            assert_eq!(n, same);
            assert_eq!(
                video_in(bytes),
                video_in(theirs),
                "{n} from {segment} s segments"
            );
        }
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

/// Bytes in each segment `sized` makes.
const SIZE: usize = 1000;

/// A job that makes each segment `SIZE` bytes, from where it starts.
fn sized(
    _: &Media,
    cuts: &Cuts,
    from: usize,
    _: &Arc<AtomicBool>,
    deliver: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    let count = cuts.known().timeline.len();
    for segment in from..count {
        if !deliver(Product::Segment(segment, vec![0; SIZE])) {
            break;
        }
    }
    Ok(())
}

/// The tone's ten segments, `SIZE` bytes each, kept within `budget`.
fn within(budget: usize) -> Arc<Vod> {
    let (media, timeline) = tone_in(None);
    Vod::made_within(Arc::new(media), Cuts::whole(timeline), sized, budget)
}

#[test]
fn segments_within_the_budget_are_kept_four_behind() {
    let vod = within(100 * SIZE);
    vod.segment(0).unwrap();
    vod.segment(2).unwrap();
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3, 4, 5], Some(0)));
    vod.segment(7).unwrap();
    assert_eq!(settled(&vod).0, [3, 4, 5, 6, 7, 8, 9]);
    vod.close();
}

#[test]
fn segments_behind_go_past_the_budget_but_the_one_just_behind() {
    let vod = within(3 * SIZE + SIZE / 2);
    vod.segment(0).unwrap();
    assert_eq!(
        settled(&vod),
        (vec![0, 1, 2, 3], Some(0)),
        "none behind, those ahead kept past it"
    );
    vod.segment(2).unwrap();
    assert_eq!(settled(&vod), (vec![1, 2, 3, 4, 5], Some(0)));
    vod.segment(7).unwrap();
    assert_eq!(settled(&vod).0, [6, 7, 8, 9]);
    // One let go of is made again.
    assert_eq!(vod.segment(3).unwrap().len(), SIZE);
    vod.close();
}

/// Asking what's made, as a HEAD does, makes nothing, starts no job, and
/// moves nothing to where it's asked for; what is made, it has.
#[test]
fn asking_whats_made_makes_nothing_and_moves_nothing() {
    let vod = within(100 * SIZE);
    assert!(vod.made(3).is_none());
    assert!(vod.made_init().is_none());
    assert_eq!(lock(&vod.state).jobs, 0, "none started");

    let first = vod.segment(0).unwrap();
    let settled_first = settled(&vod);
    assert!(Arc::ptr_eq(&vod.made(0).unwrap(), &first));
    assert!(vod.made(9).is_none());
    assert_eq!(
        lock(&vod.state).wanted,
        0,
        "where it's asked for, as it was"
    );
    assert_eq!(settled(&vod), settled_first);
    assert_eq!(lock(&vod.state).jobs, 1);
    vod.close();
}

/// The CPU time this process took so far, its threads' all together.
fn cpu_time() -> Duration {
    // SAFETY: zeroed is a valid `rusage`, filled in by the call.
    let usage = unsafe {
        let mut usage = std::mem::zeroed::<libc::rusage>();
        libc::getrusage(libc::RUSAGE_SELF, &raw mut usage);
        usage
    };
    let time = |time: libc::timeval| {
        Duration::from_secs(time.tv_sec.unsigned_abs())
            + Duration::from_micros(u64::try_from(time.tv_usec).unwrap_or(0))
    };
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// Re-encoding for a cast, end to end, as a job makes its first minute's
/// segments of a 4K clip in `ignore/`: how much faster than real time, and
/// the CPU each second of video takes in this process (VideoToolbox's own
/// processes aside). Run it with:
///
/// ```text
/// cargo test -p stream-server bench_reencoding -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a benchmark"]
fn bench_reencoding() {
    use crate::{CastRequest, Profile, VideoCodec};
    let clips = [
        (
            "hevc-4k60",
            "bench/Test Jellyfin 4K HEVC 8bit 40M.mp4",
            VideoCodec::H264,
        ),
        (
            "avc-4k60",
            "bench/Test Jellyfin 4K AVC 40M.mp4",
            VideoCodec::Hevc,
        ),
        (
            "avc-4k30",
            "bench/bbb_sunflower_2160p_30fps_normal.mp4",
            VideoCodec::Hevc,
        ),
        ("hevc10-4k60", "4K60p.mov", VideoCodec::H264),
    ];
    println!(
        "{:<12} {:>6} {:>4} {:>8} {:>9} {:>10}",
        "clip", "to", "on", "video s", "x real", "cpu s/s"
    );
    // On macOS, converted by the GPU's pass, then on the CPU as before it.
    let ways: &[bool] = if cfg!(target_os = "macos") {
        &[false, true]
    } else {
        &[true]
    };
    for ((name, path, to), &on_cpu) in clips
        .into_iter()
        .flat_map(|clip| ways.iter().map(move |way| (clip, way)))
    {
        crate::encode::ON_CPU.set(on_cpu);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../ignore")
            .join(path);
        if !path.exists() {
            eprintln!("skipped {name}: {} is absent", path.display());
            continue;
        }
        crate::init();
        let source = Source::File(path);
        let mut input = media::open(&source, Arc::default()).unwrap();
        let info = MediaInfo::read(&input, &source.location());
        let profile = Profile {
            video: vec![to],
            hls: Some(Segments::Ts),
            ..Profile::default()
        };
        let plan = crate::plan::plan(&info, &CastRequest::new(source.clone(), profile)).unwrap();
        assert!(
            matches!(plan.video, Some(VideoPlan::Encode { .. })),
            "{name}"
        );
        let cuts = crate::segments::cuts(&mut input, &info, &plan, 6.0, &source);
        drop(input);
        let media = Media {
            source,
            kind: plan.segments(),
            info,
            plan,
            segment: 6.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            hvcc: None,
            text: None,
            subtitle_style: SubtitleStyle::default(),
            decoders: decoders::pool::keeping_none(),
        };
        let mut made = 0;
        let (start, cpu) = (Instant::now(), cpu_time());
        make_segments(&media, &cuts, 0, &Arc::default(), &mut |product| {
            if let Product::Segment(..) = product {
                made += 1;
            }
            made < 10
        })
        .unwrap();
        let (wall, cpu) = (
            start.elapsed().as_secs_f64(),
            (cpu_time() - cpu).as_secs_f64(),
        );
        let timeline = cuts.known().timeline;
        let video = timeline.starts.get(made).copied().unwrap_or(timeline.end) - timeline.starts[0];
        println!(
            "{name:<12} {:>6} {:>4} {video:>8.1} {:>9.2} {:>10.2}",
            format!("{to:?}"),
            if on_cpu { "cpu" } else { "gpu" },
            video / wall,
            cpu / video
        );
    }
}
