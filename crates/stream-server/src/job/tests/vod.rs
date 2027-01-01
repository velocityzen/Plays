use std::iter;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use ::subtitles::SubtitleStyle;

use super::*;
use crate::job::pipeline::tests::streaming;
use crate::job::tests::{copied_in, sound_in, tone_in, video_in};
use crate::media::{MediaInfo, Source};
use crate::plan::{AudioPlan, Plan, VideoPlan};
use crate::profile::{AudioCodec, Segments};

/// The tone, re-encoded to AC-3, in segments a tenth of a second long:
/// ten of them.
fn tone() -> Vod {
    let (media, timeline) = tone_in(None);
    Vod::new(Arc::new(media), &Cuts::whole(timeline))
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
                Product::Failed(err) => panic!("{err}"),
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
    let mut input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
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
        effects: None,
        adjustments: None,
        tone: ::hdr::ToneMapping::default(),
        filters: filters::Filters::default(),
    };
    let cuts = crate::segments::cuts(
        &mut input,
        &info,
        &plan,
        2.0,
        (&source, &Default::default()),
    );
    let mut known = cuts.known();
    assert!(known.all(&AtomicBool::new(false)));
    assert_eq!(known.timeline.len(), 6);
    let media = Media {
        source,
        opener: Default::default(),
        kind: Segments::Ts,
        info,
        plan,
        segment: 2.0,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: None,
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
        let cuts = Cuts::scan(
            (&media.source, &Default::default()),
            &media.info,
            (0, false),
            segment,
        );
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

/// clip-no-duration.mkv, twelve seconds with a keyframe each second, less
/// the frames that `less` says, with the tone over and over as its sound,
/// both copied into MPEG-TS segments a second long; as `name`.
fn standing(name: &str, less: &str) -> Media {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let path =
        std::env::temp_dir().join(format!("stream-server-job-{}-{name}", std::process::id()));
    let made = crate::testing::ffmpeg()
        .args(["-loglevel", "error", "-y", "-i"])
        .arg(fixtures.join("clip-no-duration.mkv"))
        .args(["-stream_loop", "11", "-i"])
        .arg(fixtures.join("tone.m4a"))
        .args(["-map", "0:v", "-map", "1:a", "-c", "copy", "-t", "12"])
        .arg("-bsf:v")
        .arg(format!("noise=drop='{less}'"))
        .arg(&path)
        .status()
        .expect("ffmpeg makes the test's clip");
    assert!(made.success());
    let mut media = copied_in("clip-no-duration.mkv", 1.0);
    media.source = Source::File(path);
    let input = (media.opener.open(&media.source, Arc::default())).unwrap();
    media.info = MediaInfo::read(&input, &media.source.location());
    media.info.duration = Some(12.0);
    media.plan.audio = Some(AudioPlan::Copy {
        stream: 1,
        codec: AudioCodec::Aac,
    });
    media
}

/// Its picture standing still from the first second to the ninth.
const STILL: &str = "gte(pts*tb,1)*lt(pts*tb,9)";
/// Its picture ending after the first second.
const ENDED: &str = "gte(pts*tb,1)";

/// Segments every second, as where the picture is re-encoded.
fn every_second() -> Timeline {
    Timeline {
        starts: (0..12).map(f64::from).collect(),
        end: 12.0,
        keyframes: None,
        forced: Vec::new(),
    }
}

/// While the picture stands still, and once it has ended, each segment has
/// the sound of its own time, cut every second or where a scan of a copied
/// picture says; whether the job starts there or at the start. The frames
/// there are stay in their own too.
#[test]
fn sound_is_in_its_own_segment_while_the_picture_stands_still_or_after_it_ends() {
    for (name, less) in [("still.mkv", STILL), ("ended.mkv", ENDED)] {
        let media = standing(name, less);
        let scanned = {
            let source = (&media.source, &Default::default());
            let cuts = Cuts::scan(source, &media.info, (0, true), 1.0);
            let mut known = cuts.known();
            assert!(known.all(&AtomicBool::new(false)));
            known.timeline
        };
        assert!(scanned.longest() < 2.0, "{name}: {:?}", scanned.starts);
        for timeline in [every_second(), scanned] {
            let starts = &timeline.starts;
            let cuts = Cuts::whole(timeline.clone());
            let all = Mutex::default();
            made_from(&media, &cuts, 0, &all);
            let all = all.into_inner().unwrap();
            assert_eq!(all.len(), timeline.len());
            for (n, bytes) in &all {
                let sound = sound_in(bytes);
                let (first, last) = (sound[0].0, sound[sound.len() - 1].0);
                // A packet's 21 ms either way.
                let (start, end) = (timeline.start(*n), timeline.end_of(*n));
                assert!((first - start).abs() < 0.03, "{name}: {n} from {first}");
                assert!((last - end).abs() < 0.05, "{name}: {n} to {last}");
                for (shows, ..) in video_in(bytes) {
                    let its = start - 1e-3..end;
                    assert!(its.contains(&shows), "{name}: {shows} in {n}, {starts:?}");
                }
            }
            let frames: usize = all.iter().map(|(_, bytes)| video_in(bytes).len()).sum();
            assert_eq!(frames, if less == STILL { 100 } else { 25 }, "{name}");

            let later = Mutex::default();
            made_from(&media, &cuts, 4, &later);
            let later = later.into_inner().unwrap();
            assert_eq!(later.len(), timeline.len() - 4);
            for ((n, bytes), (same, theirs)) in later.iter().zip(&all[4..]) {
                assert_eq!(n, same);
                assert_eq!(sound_in(bytes), sound_in(theirs), "{name}: {n} alone");
            }
        }
    }
}

/// Once the picture has ended, sound isn't held till the media ends: a
/// segment is handed over as the sound is five past it, here as the source
/// breaks between its seventh second and its eighth.
#[test]
fn sound_after_the_picture_isnt_held_till_the_end() {
    let media = standing("held.mkv", ENDED);
    let location = media.source.location();
    // A second of the picture, and the rest of the sound.
    let packets = 25 + (7.5 * 48_000.0 / 1024.0) as usize;
    lock(&crate::job::BREAKS).push((location, packets));
    let made = Mutex::new(Vec::new());
    let cuts = Cuts::whole(every_second());
    let failed = make_segments(&media, &cuts, 0, &Arc::default(), &mut |product| {
        if let Product::Segment(segment, _) = product {
            lock(&made).push(segment);
        }
        true
    });
    assert!(failed.is_err(), "it breaks");
    assert_eq!(made.into_inner().unwrap(), [0, 1]);
}

/// A stream cut where its playlist lists its segments, or where a scan found
/// its keyframes: each segment is the same made by a job that starts there,
/// having opened the stream there, once, as by one from the start.
#[test]
fn a_job_makes_a_streams_segments_alike_wherever_it_starts() {
    let (media, scanned) = unindexed();
    let mut input = (media.opener.open(&media.source, Arc::default())).unwrap();
    let said = crate::media::Listed {
        starts: vec![0.0, 2.03, 3.98, 6.0, 8.05, 9.96],
        independent: true,
    };
    let listed = crate::segments::listed(&mut input, &said, &media.info, &media.plan, 1.9);
    for cuts in [listed.unwrap(), Cuts::whole(scanned)] {
        let all = Mutex::default();
        made_from(&media, &cuts, 0, &all);
        let all = all.into_inner().unwrap();
        assert_eq!(all.len(), 6);
        for (n, bytes) in &all {
            let (first, key, _) = video_in(bytes)[0];
            assert!(
                key && (first - 2.0 * *n as f64).abs() < 1e-3,
                "{n}: {first}"
            );
        }
        // Opened a segment later than asked, it's sought.
        for (off, opens) in [(0.0, 1), (1.0, 2)] {
            for from in 1..6 {
                let (mut media, _) = unindexed();
                let (opener, places) = streaming("clip-no-duration.mkv", off);
                media.opener = opener;
                let made = Mutex::default();
                made_from(&media, &cuts, from, &made);
                let made = made.into_inner().unwrap();
                assert_eq!(made.len(), 6 - from);
                for ((n, bytes), (same, theirs)) in made.iter().zip(&all[from..]) {
                    assert_eq!(n, same);
                    assert_eq!(video_in(bytes), video_in(theirs), "{n} from {from}");
                }
                assert_eq!(lock(&places).len(), opens, "from {from}, {off} off");
            }
        }
    }
}

/// A job as far ahead of the device as it goes reads nothing, so a scan
/// over a network goes on.
#[test]
fn a_job_that_waits_for_its_device_leaves_the_network_to_the_scan() {
    let (mut media, _) = unindexed();
    let (opener, _) = streaming("clip-no-duration.mkv", 0.0);
    let url = "http://example.test/recording.ts".to_owned();
    media.source = Source::Stream {
        url,
        certificate: None,
        live: false,
    };
    media.opener = opener;
    let scanned = (&media.source, &media.opener);
    // Segments of a second, so that it waits long before the end.
    let cuts = Cuts::scan(scanned, &media.info, (0, false), 1.0);
    let vod = Vod::new(Arc::new(media), &cuts);
    vod.segment(0).unwrap();
    assert!(cuts.known().all(&AtomicBool::new(false)));
    let (kept, from) = settled(&vod);
    assert_eq!((kept, from), ((0..=AHEAD).collect(), Some(0)));
    vod.close();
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
    let source = Source::Stream {
        url,
        certificate: None,
        live: false,
    };
    let cuts = Cuts::scan((&source, &Default::default()), &media.info, (0, false), 2.0);
    let vod = Vod::new(Arc::new(media), &cuts);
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
    let mut states = vod.lock();
    let ahead = |states: &States| {
        let state = &states.versions[vod.number];
        (state.job.as_ref()).is_some_and(|job| job.next <= state.wanted + AHEAD)
    };
    while ahead(&states) {
        states = sync::wait(&vod.cast.changed, states);
    }
    let state = &states.versions[vod.number];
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
    assert_eq!(vod.lock().versions[vod.number].jobs, 1);
    assert!(!vod.segment(0).unwrap().is_empty());
    assert_eq!(
        vod.lock().versions[vod.number].jobs,
        2,
        "made again by a job there"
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
    assert!(vod.lock().versions[vod.number].job.is_none());
}

/// A job that panics as it starts.
fn panics(_: &Cuts, _: &Arc<AtomicBool>, _: &mut [Making<'_>]) -> Result<(), Error> {
    panic!("made to panic");
}

/// Made by `make`, timed by a clock the test steps, never stepped.
fn timed(make: MakeVersions) -> (Vod, Clock) {
    let (media, timeline) = tone_in(None);
    let clock = Clock::stepped(Instant::now());
    let cuts = Cuts::whole(timeline);
    let within = (BUDGET, clock.clone());
    let vod = Vod::versions_by([Arc::new(media)], &cuts, make, within).remove(0);
    (vod, clock)
}

/// Its time never passing, a request fails only as the job does.
#[test]
fn a_job_that_panics_fails_its_request_at_once_and_another_starts() {
    let (vod, _) = timed(panics);
    let err = vod.segment(3).unwrap_err();
    assert!(err.to_string().ends_with("made to panic"), "{err}");
    assert!(vod.lock().versions[vod.number].job.is_none(), "let go of");
    assert!(vod.segment(5).is_err());
    assert_eq!(vod.lock().versions[vod.number].jobs, 2, "another started");
}

/// A job that makes nothing till it's stopped.
fn idles(cuts: &Cuts, stop: &Arc<AtomicBool>, _: &mut [Making<'_>]) -> Result<(), Error> {
    cuts.wait_stopped(stop);
    Ok(())
}

/// However a job is over, its version is left alike: with no job, the
/// code that makes it told so, the job stopped, as it makes no other, and
/// what it still makes not kept. Why is said only where it failed by
/// itself, and the next request starts a job.
#[test]
fn however_a_job_is_over_its_version_is_left_alike() {
    type Over = fn(&Vod, u64);
    let failed = || Error::Mux("out of frames".into());
    let last = || Product::Segment(OVERLAP - 1, vec![0]);
    let ways: [(&str, bool, Over); 5] = [
        ("failed", true, |vod, id| {
            vod.end(&mut vod.lock(), id, Some("out of frames".into()));
        }),
        ("not made with another", true, |vod, id| {
            let err = Error::Mux("out of frames".into());
            assert!(!vod.store(id, Product::Failed(err)));
        }),
        ("told to stop", false, |vod, _| vod.rest(&mut vod.lock())),
        ("came to the media's end", false, |vod, id| {
            vod.end(&mut vod.lock(), id, None);
        }),
        ("came to where it's made till", false, |vod, id| {
            vod.moved_from(&mut vod.lock(), 0, true);
            let last = Product::Segment(OVERLAP - 1, vec![0]);
            assert!(!vod.store(id, last));
        }),
    ];
    for (way, fails, over) in ways {
        let (vod, _) = timed(idles);
        let id = vod.start(&mut vod.lock(), 0);
        let stops = stops(&vod);
        assert_eq!(stops.each_ref().map(stopped), [false; 2]);
        over(&vod, id);
        assert!(!vod.running(), "{way}");
        assert_eq!(stops.each_ref().map(stopped), [true; 2], "{way}");
        let why = vod.lock().versions[vod.number].failure.clone();
        assert_eq!(why.is_some_and(|(of, _)| of == id), fails, "{way}");
        // Word of it that comes late changes nothing.
        vod.end(&mut vod.lock(), id, Some("stopped".into()));
        assert!(!vod.store(id, last()) && !vod.store(id, Product::Failed(failed())));
        assert_eq!(
            vod.lock().versions[vod.number].failure.is_some(),
            fails,
            "{way}"
        );
        let next = vod.start(&mut vod.lock(), 0);
        vod.end(&mut vod.lock(), id, Some("stopped".into()));
        assert!(vod.running(), "{way}: the next one's");
        assert_ne!(next, id);
        vod.close();
    }
}

/// What tells the job making `vod` to stop making it, and to stop at all.
fn stops(vod: &Vod) -> [Arc<AtomicBool>; 2] {
    let states = vod.lock();
    let job = states.versions[vod.number].job.as_ref().unwrap();
    [Arc::clone(&job.stop), Arc::clone(&job.stop_job)]
}

fn stopped(stop: &Arc<AtomicBool>) -> bool {
    stop.load(Ordering::Relaxed)
}

/// Once `vod` has started `jobs` jobs.
fn started(vod: &Vod, jobs: u64) {
    let mut states = vod.lock();
    while states.versions[vod.number].jobs < jobs {
        states = sync::wait(&vod.cast.changed, states);
    }
}

/// Once a request to `vod` has waited `waits` times in all.
fn waited(vod: &Vod, waits: usize) {
    let mut states = vod.lock();
    while states.versions[vod.number].waits < waits {
        states = sync::wait(&vod.cast.waiting, states);
    }
}

/// Once `asking` requests wait on `vod` at once.
fn asking(vod: &Vod, asking: usize) {
    let mut states = vod.lock();
    while states.versions[vod.number].asking < asking {
        states = sync::wait(&vod.cast.waiting, states);
    }
}

/// Step `clock` on `by`, waking what waits on `vod`.
fn step(vod: &Vod, clock: &Clock, by: Duration) {
    let _states = vod.lock();
    clock.step(by);
    vod.cast.changed.notify_all();
}

/// A segment not made is waited for till `WAIT` is over by the clock,
/// and no longer: then the request fails.
#[test]
fn a_segment_not_made_is_waited_for_a_while() {
    let (vod, clock) = timed(idles);
    let asking = thread::spawn({
        let vod = vod.clone();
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
    let (cuts, within) = (Cuts::whole(timeline), (BUDGET, Clock::system()));
    let vod = Vod::versions_by([Arc::new(media)], &cuts, idles, within).remove(0);
    let before = thread::spawn({
        let vod = vod.clone();
        move || vod.segment(1)
    });
    started(&vod, 1);
    // The device seeks, letting go of the first.
    let after = thread::spawn({
        let vod = vod.clone();
        move || vod.segment(8)
    });
    started(&vod, 2);
    let err = before.join().unwrap().unwrap_err();
    assert!(err.to_string().contains("no longer wanted"), "{err}");
    let job = vod.lock().versions[vod.number]
        .job
        .as_ref()
        .map(|job| job.from);
    assert_eq!(job, Some(8), "the job after the seek goes on");
    vod.close();
    assert!(after.join().unwrap().is_err());
    assert_eq!(vod.lock().versions[vod.number].jobs, 2);
}

/// Bytes in each segment `sized` makes.
const SIZE: usize = 1000;

/// A job that makes each segment `SIZE` bytes, of each version from
/// where it starts, a segment of each in turn, as a job's read of the
/// source has them, till each says to stop, or it's stopped.
fn sized(cuts: &Cuts, stop: &Arc<AtomicBool>, makings: &mut [Making<'_>]) -> Result<(), Error> {
    let count = cuts.known().timeline.len();
    let mut made = vec![true; makings.len()];
    let first = makings.iter().map(|making| making.from).min();
    for segment in first.unwrap_or(count)..count {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        for (making, made) in makings.iter_mut().zip(&mut made) {
            if *made && segment >= making.from {
                *made = (making.deliver)(Product::Segment(segment, vec![0; SIZE]));
            }
        }
        if !made.contains(&true) {
            break;
        }
    }
    Ok(())
}

/// The tone's ten segments, `SIZE` bytes each, kept within `budget`.
fn within(budget: usize) -> Vod {
    let (media, timeline) = tone_in(None);
    let (cuts, within) = (Cuts::whole(timeline), (budget, Clock::system()));
    Vod::versions_by([Arc::new(media)], &cuts, sized, within).remove(0)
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
    assert_eq!(vod.lock().versions[vod.number].jobs, 0, "none started");

    let first = vod.segment(0).unwrap();
    let settled_first = settled(&vod);
    assert!(Arc::ptr_eq(&vod.made(0).unwrap(), &first));
    assert!(vod.made(9).is_none());
    assert_eq!(
        vod.lock().versions[vod.number].wanted,
        0,
        "where it's asked for, as it was"
    );
    assert_eq!(settled(&vod), settled_first);
    assert_eq!(vod.lock().versions[vod.number].jobs, 1);
    vod.close();
}

/// Resting tells its job to stop and keeps what it made, and a request
/// after starts another; with no job, it does nothing.
#[test]
fn resting_stops_its_job_and_keeps_what_it_made() {
    let vod = tone();
    vod.rest(&mut vod.lock());
    assert_eq!(vod.lock().versions[vod.number].jobs, 0);
    vod.segment(0).unwrap();
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3], Some(0)));
    assert!(vod.running());
    let [stop, _] = stops(&vod);
    vod.rest(&mut vod.lock());
    assert!(!vod.running());
    assert!(stopped(&stop), "its job is told to stop");
    for segment in 0..4 {
        assert!(vod.made(segment).is_some(), "{segment}");
    }
    assert!(!vod.segment(5).unwrap().is_empty());
    assert_eq!(vod.lock().versions[vod.number].jobs, 2, "another started");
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
        let vod = Vod::new(Arc::new(media), &cuts);
        let asking = thread::spawn({
            let vod = vod.clone();
            move || match kind {
                Segments::Ts => vod.segment(0),
                Segments::Fmp4 => vod.init(),
            }
        });
        // Its job waits to know where the first segment ends.
        cuts.waiting_knowing(1);
        vod.rest(&mut vod.lock());
        vod.rest(&mut vod.lock());
        assert!(vod.running(), "{kind:?}: kept for the request");
        let [stop, _] = stops(&vod);
        assert!(!stopped(&stop), "{kind:?}");
        cuts.found_as(whole, true);
        let answer = asking.join().unwrap();
        assert!(
            answer.as_ref().is_ok_and(|bytes| !bytes.is_empty()),
            "{kind:?}: {answer:?}"
        );
        assert!(!vod.running(), "{kind:?}: stopped once it's answered");
        assert!(stopped(&stop), "{kind:?}");
        assert_eq!(
            vod.lock().versions[vod.number].jobs,
            1,
            "{kind:?}: none other started"
        );
        vod.close();
    }
}

/// A version the device moved from keeps its job till each request
/// waiting on it is answered, not the first alone.
#[test]
fn a_rested_version_keeps_its_job_till_each_request_waiting_is_answered() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
    let vod = Vod::new(Arc::new(media), &cuts);
    let ask = |segment| {
        let vod = vod.clone();
        thread::spawn(move || vod.segment(segment))
    };
    let first = ask(0);
    cuts.waiting_knowing(1);
    let second = ask(1);
    asking(&vod, 2);
    vod.rest(&mut vod.lock());
    // Where the first ends found, the second's end not.
    cuts.found_as(first_of(&whole, 2), false);
    assert!(first.join().unwrap().is_ok());
    assert!(vod.running(), "kept for the second");
    cuts.found_as(whole, true);
    assert!(second.join().unwrap().is_ok());
    assert!(!vod.running());
    assert_eq!(vod.lock().versions[vod.number].jobs, 1);
    vod.close();
}

/// A request to a version the device moved from, then back to, keeps
/// its job: the device plays it again.
#[test]
fn a_request_to_a_version_moved_back_to_keeps_its_job() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
    let vod = Vod::new(Arc::new(media), &cuts);
    let first = thread::spawn({
        let vod = vod.clone();
        move || vod.segment(0)
    });
    cuts.waiting_knowing(1);
    vod.rest(&mut vod.lock());
    let again = thread::spawn({
        let vod = vod.clone();
        move || vod.segment(0)
    });
    asking(&vod, 2);
    cuts.found_as(whole, true);
    assert!(first.join().unwrap().is_ok());
    assert!(again.join().unwrap().is_ok());
    assert!(vod.running(), "the device plays it");
    assert_eq!(vod.lock().versions[vod.number].jobs, 1);
    vod.close();
}

/// A version the device moves to has its first job start where the device
/// plays the one before, its init segment made there; once a job has
/// started, the device playing elsewhere changes nothing.
#[test]
fn a_version_moved_to_starts_where_the_device_plays() {
    let (media, timeline) = tone_in(Some(Segments::Fmp4));
    let versions = Vod::versions(iter::repeat_n(Arc::new(media), 2), &Cuts::whole(timeline));
    let [first, second] = &versions[..] else {
        unreachable!()
    };
    assert_eq!(first.played(), None);
    assert!(first.plays(6), "none before");
    first.segment(6).unwrap();
    assert!(!first.plays(6), "still");
    assert!(!second.init().unwrap().is_empty());
    assert_eq!(second.wanted(), 6);
    assert_eq!(settled(second).0, [6, 7, 8, 9], "none made before it");
    first.plays(1);
    first.segment(1).unwrap();
    assert!(!second.init().unwrap().is_empty());
    assert_eq!(second.wanted(), 6);
    for vod in versions {
        vod.close();
    }
}

/// A cast's `N` versions of the tone's ten segments, `SIZE` bytes each,
/// made as `sized` makes them.
fn cast_of<const N: usize>() -> [Vod; N] {
    let (media, timeline) = tone_in(None);
    let media = iter::repeat_n(Arc::new(media), N);
    let cuts = Cuts::whole(timeline);
    let within = (100 * SIZE, Clock::system());
    let versions = Vod::versions_by(media, &cuts, sized, within);
    versions.try_into().ok().unwrap()
}

/// The device moves from `left` to `played`, at `segment`.
fn moved(left: &Vod, played: &Vod, segment: usize) {
    left.left_for(played, &mut left.lock(), segment);
}

/// The segments `vod` keeps.
fn kept(vod: &Vod) -> Vec<usize> {
    vod.lock().versions[vod.number]
        .segments
        .keys()
        .copied()
        .collect()
}

/// Where the job making `vod`'s segments started, if one does, and how
/// many have made them.
fn jobs(vod: &Vod) -> (Option<usize>, u64) {
    let state = &vod.lock().versions[vod.number];
    (state.job.as_ref().map(|job| job.from), state.jobs)
}

/// The device plays the first of `versions` from the start, then moves
/// to the second at segment 2: the first's job, which made 3 too, stops,
/// and the second's job makes the first's segments from 4 with its own,
/// as far as it goes.
fn moved_at_2(versions: &[Vod]) {
    let [first, second, ..] = versions else {
        unreachable!()
    };
    first.segment(0).unwrap();
    assert_eq!(settled(first), (vec![0, 1, 2, 3], Some(0)));
    moved(first, second, 2);
    assert!(!first.running(), "its own job stops");
    second.segment(2).unwrap();
    assert_eq!(settled(second), (vec![2, 3, 4, 5], Some(2)));
    assert_eq!(jobs(first), (Some(4), 2));
    assert_eq!(kept(first), [0, 1, 2, 3, 4]);
}

/// The device moved from one version to another at a segment: the other's
/// job makes the one it moved from too, from the first segment past where
/// it moved that it hasn't, as far as the other's goes, and lets go of it
/// at `OVERLAP` segments past where it moved. The other's job goes on.
#[test]
fn the_version_moved_from_is_made_with_the_one_moved_to_a_little_past_where_it_moved() {
    let versions: [_; 2] = cast_of();
    moved_at_2(&versions);
    let [first, second] = &versions;
    second.segment(4).unwrap();
    settled(second);
    first.idle();
    assert_eq!(kept(first), (0..2 + OVERLAP).collect::<Vec<_>>());
    assert_eq!(jobs(first), (None, 2));
    assert_eq!(jobs(second), (Some(2), 1), "the other's goes on");
    for vod in versions {
        vod.close();
    }
}

/// The device coming back to the version it moved from while the other's
/// job makes it has what it asks for from that job, which keeps it ahead
/// of the device as it plays it, and starts no job. The other's is made
/// on as far, past where the device came back, till `OVERLAP` past it.
#[test]
fn coming_back_to_the_version_moved_from_while_its_made_starts_no_job() {
    let versions: [_; 2] = cast_of();
    moved_at_2(&versions);
    let [first, second] = &versions;
    // Back at 5, which the job makes next for it, and is kept ahead of
    // the device before its request comes.
    moved(second, first, 5);
    assert_eq!(settled(first), ((1..=8).collect::<Vec<_>>(), Some(4)));
    assert!(!first.segment(5).unwrap().is_empty());
    assert_eq!(jobs(first), (Some(4), 2), "none started");
    assert_eq!(kept(second), (2..=8).collect::<Vec<_>>(), "as far");
    assert!(second.makes_past(4 + OVERLAP) && !second.makes_past(5 + OVERLAP));
    first.segment(6).unwrap();
    second.idle();
    assert_eq!(kept(second), (2..5 + OVERLAP).collect::<Vec<_>>());
    assert_eq!(jobs(second), (None, 1));
    assert!(first.running(), "ahead of the device");
    for vod in versions {
        vod.close();
    }
}

/// The device coming back to the version it moved from past what's made
/// of it has a job of its own make it, which makes the other too, past
/// where the device moved from that, to the media's last segment.
#[test]
fn coming_back_past_what_was_made_of_the_version_moved_from_starts_a_job() {
    let versions: [_; 2] = cast_of();
    moved_at_2(&versions);
    let [first, second] = &versions;
    second.segment(4).unwrap();
    settled(second);
    first.idle();
    assert!(!first.moved_to(&mut first.lock(), 8));
    assert_eq!(first.wanted(), 0, "as it was");
    second.moved_from(&mut second.lock(), 8, false);
    assert!(!first.segment(8).unwrap().is_empty());
    assert_eq!(jobs(first).1, 3, "one of its own");
    second.idle();
    assert_eq!(jobs(second), (None, 2));
    assert!(second.made(9).is_some(), "past where it moved, to the end");
    for vod in versions {
        vod.close();
    }
}

/// The version moved from is made from past where the device moved, not
/// there, even where it isn't made: the one moved to has that first. What
/// it makes is kept, however far past where the device last played it.
#[test]
fn the_version_moved_from_is_made_from_past_where_the_device_moved() {
    let versions: [_; 2] = cast_of();
    let [first, second] = &versions;
    first.segment(0).unwrap();
    settled(first);
    // The device seeks there as it moves.
    moved(first, second, 5);
    second.segment(5).unwrap();
    assert_eq!(settled(second).0, [5, 6, 7, 8]);
    assert_eq!(jobs(first), (Some(6), 2));
    assert_eq!(kept(first), [0, 1, 2, 3, 6, 7]);
    // Kept, though further ahead of where the device last played it.
    second.segment(7).unwrap();
    first.idle();
    assert_eq!(kept(first), [0, 1, 2, 3, 6, 7, 8, 9]);
    for vod in versions {
        vod.close();
    }
}

/// A job let go of as it waits for the scan to find where its segment
/// ends stops waiting.
#[test]
fn a_job_let_go_of_as_it_waits_for_the_scan_stops_waiting() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 2), 2.0);
    let vod = Vod::new(Arc::new(media), &cuts);
    assert!(!vod.segment(0).unwrap().is_empty());
    // It waits to know where the second segment ends.
    cuts.waiting_knowing(2);
    vod.moved_from(&mut vod.lock(), 0, false);
    cuts.none_waiting();
    assert!(!vod.running());
    vod.close();
}

/// A job waiting far enough ahead of the device goes on as the device
/// moves further on, before its request comes.
#[test]
fn a_waiting_job_goes_on_as_the_device_moves_further_on() {
    let vod = within(100 * SIZE);
    vod.segment(0).unwrap();
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3], Some(0)));
    assert!(vod.moved_to(&mut vod.lock(), 2));
    assert_eq!(settled(&vod), (vec![0, 1, 2, 3, 4, 5], Some(0)));
    vod.close();
}

/// What's made of the version moved from, further ahead of where the
/// device last played it than is kept, is still there as the device comes
/// back to it and the job goes on before the device's request comes.
#[test]
fn coming_back_further_on_has_what_was_made_there() {
    let versions: [_; 2] = cast_of();
    let [first, second] = &versions;
    first.segment(0).unwrap();
    settled(first);
    moved(first, second, 5);
    second.segment(5).unwrap();
    settled(second);
    assert_eq!(kept(first), [0, 1, 2, 3, 6, 7]);
    moved(second, first, 7);
    assert_eq!(settled(first), (vec![3, 6, 7, 8, 9], None), "to the end");
    assert!(!first.segment(7).unwrap().is_empty());
    assert_eq!(jobs(first), (None, 2), "none started");
    for vod in versions {
        vod.close();
    }
}

/// The version moved from, let go of as the device moves on, is no longer
/// made, and the job goes on making the one the device plays.
#[test]
fn letting_go_of_the_version_moved_from_leaves_the_job_of_the_one_played() {
    let versions: [_; 2] = cast_of();
    moved_at_2(&versions);
    let [first, second] = &versions;
    first.rest(&mut first.lock());
    assert!(!first.running());
    assert!(!second.segment(6).unwrap().is_empty());
    assert_eq!(jobs(second), (Some(2), 1), "the same job");
    assert_eq!(kept(first), [0, 1, 2, 3, 4], "no further");

    // Let go of before a job makes it, none does.
    moved(second, first, 7);
    second.rest(&mut second.lock());
    assert!(!first.segment(7).unwrap().is_empty());
    assert_eq!(jobs(second).1, 1);
    for vod in versions {
        vod.close();
    }
}

/// A job that makes two versions is told to stop once it makes neither,
/// whichever is let go of first.
#[test]
fn a_job_of_two_versions_stops_once_neither_is_wanted() {
    for last in [0, 1] {
        let versions: [_; 2] = cast_of();
        moved_at_2(&versions);
        let [_, job] = stops(&versions[0]);
        assert!(Arc::ptr_eq(&job, &stops(&versions[1])[1]), "one job");
        let (first, last) = (&versions[1 - last], &versions[last]);
        let [stop, _] = stops(first);
        // Under one lock, which the job waits for: the version moved from is
        // made a little further alone, and the job then ends by itself.
        let mut states = first.lock();
        let made = |states: &States, vod: &Vod| states.versions[vod.number].job.is_some();
        first.rest(&mut states);
        assert!(stopped(&stop) && !stopped(&job), "makes the other");
        assert!(!made(&states, first) && made(&states, last));
        last.rest(&mut states);
        assert!(stopped(&job));
        drop(states);
        for vod in versions {
            vod.close();
        }
    }
}

/// A version that can't be made with the one a job makes first, as where
/// it's to start isn't known yet, is told so at once, and is free for a
/// job of its own.
#[test]
fn a_version_not_made_with_another_is_free_for_a_job_of_its_own() {
    let (media, whole) = unindexed();
    let cuts = Cuts::scanned_as(first_of(&whole, 2), 2.0);
    let media = Arc::new(media);
    let versions = Vod::versions([Arc::clone(&media), media], &cuts);
    let [first, second] = &versions[..] else {
        unreachable!()
    };
    second.moved_from(&mut second.lock(), 0, false);
    // Where segment 1 ends isn't known.
    assert!(!first.segment(0).unwrap().is_empty());
    assert_eq!(jobs(second), (None, 1), "told at once");
    let asking = thread::spawn({
        let second = second.clone();
        move || second.segment(1)
    });
    started(second, 2);
    cuts.found_as(whole, true);
    assert!(asking.join().unwrap().is_ok_and(|bytes| !bytes.is_empty()));
    for vod in versions {
        vod.close();
    }
}

/// A version is made with another the device plays only where the device
/// moved from it to that one last: not one it never played, nor one it
/// moved on from, nor one whose segments past where it moved are all made
/// already.
#[test]
fn only_the_version_moved_from_with_segments_to_make_is_made_with_another() {
    let versions: [_; 3] = cast_of();
    let [first, second, third] = &versions;
    first.segment(0).unwrap();
    first.segment(1).unwrap();
    assert_eq!(settled(first).0, [0, 1, 2, 3, 4]);
    // Its segments past 0, till 0 + OVERLAP, are made.
    moved(first, second, 0);
    third.rest(&mut third.lock());
    second.segment(0).unwrap();
    assert_eq!(jobs(first), (None, 1));
    assert_eq!(jobs(third), (None, 0), "never played");

    moved(second, third, 1);
    first.rest(&mut first.lock());
    third.segment(1).unwrap();
    assert_eq!(jobs(first), (None, 1));
    assert_eq!(jobs(second).1, 2, "the one moved from last");
    for vod in versions {
        vod.close();
    }
}

/// A request still waiting on the version the device moves from has its
/// own job answer it, which goes on making that version till `OVERLAP`
/// past where the device moved, no further, the device or not.
#[test]
fn a_request_waiting_as_its_version_is_moved_from_has_its_job_make_it_a_little_further() {
    let (media, whole) = unindexed();
    let count = whole.len();
    let cuts = Cuts::scanned_as(first_of(&whole, 1), 2.0);
    let vod = Vod::new(Arc::new(media), &cuts);
    let asking = thread::spawn({
        let vod = vod.clone();
        move || vod.segment(0)
    });
    // Its job waits to know where the first segment ends.
    cuts.waiting_knowing(1);
    vod.moved_from(&mut vod.lock(), 0, false);
    assert!(vod.running(), "kept for the request");
    cuts.found_as(whole, true);
    assert!(asking.join().unwrap().is_ok_and(|bytes| !bytes.is_empty()));
    vod.idle();
    assert!(OVERLAP < count);
    assert_eq!(kept(&vod), (0..OVERLAP).collect::<Vec<_>>());
    assert_eq!(jobs(&vod), (None, 1));
    vod.close();
}

/// One job makes two versions of the tone, the second from a later
/// segment, each segment of the second with its sound where a job of its
/// own has it. One from the last segment is made, as where it ends is
/// known; one from past it isn't, and is told so, the first made all the
/// same.
#[test]
fn a_job_makes_another_version_from_a_later_segment() {
    let (media, timeline) = tone_in(None);
    let count = timeline.len();
    let cuts = Cuts::whole(timeline);
    let alone = |from: usize| {
        let made = Mutex::default();
        made_from(&media, &cuts, from, &made);
        made.into_inner().unwrap()
    };
    let starts = |made: &[(usize, Vec<u8>)]| -> Vec<(usize, i64)> {
        (made.iter())
            .map(|(segment, bytes)| {
                let start = sound_starts(bytes).expect("sound in it");
                (*segment, (start * 1000.0).round() as i64)
            })
            .collect()
    };
    for from in [5, count - 1, count] {
        let (mut first, mut second, mut failed) = (Vec::new(), Vec::new(), None);
        {
            let mut to_first = |product| {
                if let Product::Segment(segment, bytes) = product {
                    first.push((segment, bytes));
                }
                true
            };
            let mut to_second = |product| match product {
                Product::Segment(segment, bytes) => {
                    second.push((segment, bytes));
                    true
                }
                Product::Failed(err) => {
                    failed = Some(err);
                    false
                }
                Product::Init(_) => true,
            };
            let (stops, stop) = (
                [AtomicBool::new(false), AtomicBool::new(false)],
                Arc::default(),
            );
            let mut makings = [
                Making {
                    media: &media,
                    from: 0,
                    stop: &stops[0],
                    deliver: &mut to_first,
                },
                Making {
                    media: &media,
                    from,
                    stop: &stops[1],
                    deliver: &mut to_second,
                },
            ];
            make_versions(&cuts, &stop, &mut makings).unwrap();
        }
        assert_eq!(starts(&first), starts(&alone(0)), "from {from}");
        if from < count {
            assert!(failed.is_none(), "from {from}: {failed:?}");
            assert_eq!(starts(&second), starts(&alone(from)), "from {from}");
        } else {
            assert!(second.is_empty());
            assert!(failed.is_some_and(|err| err.to_string().contains("isn't known")));
        }
    }
}
