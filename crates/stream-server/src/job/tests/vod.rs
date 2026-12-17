use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use ::subtitles::SubtitleStyle;

use super::*;
use crate::job::tests::{copied_in, tone_in, video_in};
use crate::media::{self, MediaInfo, Source};
use crate::plan::{Plan, VideoPlan};
use crate::profile::Segments;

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
            // Those whose ends are found, then none till the scan finds
            // more, waiting for it knowing three.
            cuts.waiting_knowing(3);
            assert_eq!(numbers(&made), (from..2).collect::<Vec<_>>(), "from {from}");
            cuts.found_as(first(5), false);
            cuts.waiting_knowing(5);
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
/// to start at starts, is woken and lets go once stopped.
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
            // The first's end known, the third not found: it waits,
            // knowing two.
            let made_first: &[usize] = if from == 0 { &[0] } else { &[] };
            cuts.waiting_knowing(2);
            assert!(!job.is_finished(), "from {from}: waits");
            assert_eq!(*lock(&made), made_first, "from {from}");
            cuts.stop(&stop);
            assert!(job.join().unwrap().is_ok());
            assert_eq!(*lock(&made), made_first, "from {from}: made no more");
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
    // Read till the scan lets go of it, or on, if it never does.
    let mut buffer = [0; 4096];
    while std::io::Read::read(&mut held, &mut buffer).is_ok_and(|read| read > 0) {}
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
/// the one asked for as it goes, or at the end, and where the job started:
/// waiting for that as long as it takes.
fn settled(vod: &Vod) -> (Vec<usize>, Option<usize>) {
    let mut state = lock(&vod.state);
    while state
        .job
        .as_ref()
        .is_some_and(|job| job.next <= state.wanted + AHEAD)
    {
        state = sync::wait(&vod.changed, state);
    }
    (
        state.segments.keys().copied().collect(),
        state.job.as_ref().map(|job| job.from),
    )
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
    assert_eq!(lock(&vod.state).jobs, 1);
    assert!(!vod.segment(0).unwrap().is_empty());
    assert_eq!(lock(&vod.state).jobs, 2, "made again by a job there");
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

/// Made by `make`, timed by a clock the test steps, never stepped.
fn timed(make: MakeSegments) -> (Arc<Vod>, Clock) {
    let (media, timeline) = tone_in(None);
    let clock = Clock::stepped(Instant::now());
    let vod = Vod::timed_within(
        Arc::new(media),
        Cuts::whole(timeline),
        make,
        BUDGET,
        clock.clone(),
    );
    (vod, clock)
}

/// Its time never passing, a request fails only as the job does.
#[test]
fn a_job_that_panics_fails_its_request_at_once_and_another_starts() {
    let (vod, _) = timed(panics);
    let err = vod.segment(3).unwrap_err();
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(lock(&vod.state).job.is_none(), "let go of");
    assert!(vod.segment(5).is_err());
    assert_eq!(lock(&vod.state).jobs, 2, "another started");
}

/// A job that makes nothing till it's stopped.
fn idles(
    _: &Media,
    cuts: &Cuts,
    _: usize,
    stop: &Arc<AtomicBool>,
    _: &mut dyn FnMut(Product) -> bool,
) -> Result<(), Error> {
    cuts.wait_stopped(stop);
    Ok(())
}

/// Once `vod` has started `jobs` jobs.
fn started(vod: &Vod, jobs: u64) {
    let mut state = lock(&vod.state);
    while state.jobs < jobs {
        state = sync::wait(&vod.changed, state);
    }
}

/// Once a request to `vod` has waited `waits` times in all.
fn waited(vod: &Vod, waits: usize) {
    let mut state = lock(&vod.state);
    while state.waits < waits {
        state = sync::wait(&vod.waiting, state);
    }
}

/// Once `asking` requests wait on `vod` at once.
fn asking(vod: &Vod, asking: usize) {
    let mut state = lock(&vod.state);
    while state.asking < asking {
        state = sync::wait(&vod.waiting, state);
    }
}

/// Step `clock` on `by`, waking what waits on `vod`.
fn step(vod: &Vod, clock: &Clock, by: Duration) {
    let _state = lock(&vod.state);
    clock.step(by);
    vod.changed.notify_all();
}

/// A segment not made is waited for till `WAIT` is over by the clock,
/// and no longer: then the request fails.
#[test]
fn a_segment_not_made_is_waited_for_a_while() {
    let (vod, clock) = timed(idles);
    let asking = thread::spawn({
        let vod = Arc::clone(&vod);
        move || vod.segment(1)
    });
    waited(&vod, 1);
    step(&vod, &clock, WAIT / 2);
    // Woken with time left, it waits on.
    waited(&vod, 2);
    assert!(!asking.is_finished());
    step(&vod, &clock, WAIT / 2);
    let err = asking.join().unwrap().unwrap_err();
    assert_eq!(err.to_string(), "making the segment took too long");
    vod.close();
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

/// Resting tells its job to stop and keeps what it made, and a request
/// after starts another; with no job, it does nothing.
#[test]
fn resting_stops_its_job_and_keeps_what_it_made() {
    let vod = tone();
    vod.rest();
    assert_eq!(lock(&vod.state).jobs, 0);
    vod.segment(0).unwrap();
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3], Some(0)));
    assert!(vod.running());
    let stop = Arc::clone(&lock(&vod.state).job.as_ref().unwrap().stop);
    vod.rest();
    assert!(!vod.running());
    assert!(stop.load(Ordering::Relaxed), "its job is told to stop");
    for segment in 0..4 {
        assert!(vod.made(segment).is_some(), "{segment}");
    }
    assert!(!vod.segment(5).unwrap().is_empty());
    assert_eq!(lock(&vod.state).jobs, 2, "another started");
    vod.close();
}

/// A request still waiting as the device moves to another version, and
/// on again, is answered by the job it waits on, which then stops: a
/// segment, and MP4's init segment, which comes with the first.
#[test]
fn a_request_waiting_as_its_version_rests_is_answered_and_then_its_job_stops() {
    for kind in [Segments::Ts, Segments::Fmp4] {
        let (mut media, whole) = unindexed();
        media.kind = kind;
        media.plan.delivery = crate::plan::Delivery::Hls(kind);
        let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
        let vod = Vod::new(Arc::new(media), Arc::clone(&cuts));
        let asking = thread::spawn({
            let vod = Arc::clone(&vod);
            move || match kind {
                Segments::Ts => vod.segment(0),
                Segments::Fmp4 => vod.init(),
            }
        });
        // Its job waits to know where the first segment ends.
        cuts.waiting_knowing(1);
        vod.rest();
        vod.rest();
        assert!(vod.running(), "{kind:?}: kept for the request");
        let stop = Arc::clone(&lock(&vod.state).job.as_ref().unwrap().stop);
        assert!(!stop.load(Ordering::Relaxed), "{kind:?}");
        cuts.found_as(whole, true);
        let answer = asking.join().unwrap();
        assert!(
            answer.as_ref().is_ok_and(|bytes| !bytes.is_empty()),
            "{kind:?}: {answer:?}"
        );
        assert!(!vod.running(), "{kind:?}: stopped once it's answered");
        assert!(stop.load(Ordering::Relaxed), "{kind:?}");
        assert_eq!(lock(&vod.state).jobs, 1, "{kind:?}: none other started");
        vod.close();
    }
}

/// A version the device moved from keeps its job till each request
/// waiting on it is answered, not the first alone.
#[test]
fn a_rested_version_keeps_its_job_till_each_request_waiting_is_answered() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
    let vod = Vod::new(Arc::new(media), Arc::clone(&cuts));
    let ask = |segment| {
        let vod = Arc::clone(&vod);
        thread::spawn(move || vod.segment(segment))
    };
    let first = ask(0);
    cuts.waiting_knowing(1);
    let second = ask(1);
    asking(&vod, 2);
    vod.rest();
    // Where the first ends found, the second's end not.
    cuts.found_as(first_of(&whole, 2), false);
    assert!(first.join().unwrap().is_ok());
    assert!(vod.running(), "kept for the second");
    cuts.found_as(whole, true);
    assert!(second.join().unwrap().is_ok());
    assert!(!vod.running());
    assert_eq!(lock(&vod.state).jobs, 1);
    vod.close();
}

/// A request to a version the device moved from, then back to, keeps
/// its job: the device plays it again.
#[test]
fn a_request_to_a_version_moved_back_to_keeps_its_job() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
    let vod = Vod::new(Arc::new(media), Arc::clone(&cuts));
    let first = thread::spawn({
        let vod = Arc::clone(&vod);
        move || vod.segment(0)
    });
    cuts.waiting_knowing(1);
    vod.rest();
    let again = thread::spawn({
        let vod = Arc::clone(&vod);
        move || vod.segment(0)
    });
    asking(&vod, 2);
    cuts.found_as(whole, true);
    assert!(first.join().unwrap().is_ok());
    assert!(again.join().unwrap().is_ok());
    assert!(vod.running(), "the device plays it");
    assert_eq!(lock(&vod.state).jobs, 1);
    vod.close();
}

/// A version the device moves to has its first job start where it's
/// told the device plays, its init segment made there; once a job has
/// started, being told changes nothing.
#[test]
fn a_version_moved_to_starts_where_the_device_plays() {
    let (media, timeline) = tone_in(Some(Segments::Fmp4));
    let vod = Vod::new(Arc::new(media), Cuts::whole(timeline));
    vod.start_near(6);
    assert_eq!(vod.wanted(), 6);
    assert!(!vod.init().unwrap().is_empty());
    let (kept, _) = settled(&vod);
    assert_eq!(kept, [6, 7, 8, 9], "none made before it");
    vod.start_near(0);
    assert_eq!(vod.wanted(), 6);
    vod.close();
}
