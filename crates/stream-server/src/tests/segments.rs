use std::io::{ErrorKind, Read};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::media::{Listed, Opened, Opener, Source};
use crate::plan::Delivery;
use crate::profile::{Segments, VideoCodec};

fn source(name: &str) -> Source {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    Source::File(path)
}

fn opened(name: &str) -> (Input, MediaInfo) {
    crate::init();
    let source = source(name);
    let input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .expect("the fixture");
    let info = MediaInfo::read(&input, &source.location());
    (input, info)
}

fn sound() -> Plan {
    Plan {
        delivery: Delivery::Hls(Segments::Ts),
        video: None,
        audio: None,
        subtitles: None,
        audio_delay: 0.0,
        effects: None,
        adjustments: None,
        tone: ::hdr::ToneMapping::default(),
        filters: filters::Filters::default(),
    }
}

/// Video stream `stream` copied, H.264.
fn copied(stream: usize) -> Plan {
    Plan {
        video: Some(VideoPlan::Copy {
            stream,
            codec: VideoCodec::H264,
            dolby_vision: false,
        }),
        ..sound()
    }
}

/// All of `cuts`, once found.
fn whole(cuts: &Cuts) -> Timeline {
    let mut known = cuts.known();
    assert!(known.all(&AtomicBool::new(false)));
    known.timeline
}

/// 12 s of video with a keyframe every second and no index, as written
/// through a pipe, taken to say how long it is.
fn unindexed() -> (Input, MediaInfo) {
    let (input, mut info) = opened("clip-no-duration.mkv");
    info.duration = Some(12.0);
    (input, info)
}

#[test]
fn a_file_claiming_to_last_for_ever_has_no_more_than_the_most_segments() {
    let target = 6.0;
    let most = MAX_SEGMENTS as f64 * target;
    // Cut every target length, and at the video's keyframes.
    for (name, plan) in [("clip.mp4", copied(0)), ("tone.m4a", sound())] {
        let (mut input, mut info) = opened(name);
        info.duration = Some(10.0 * most);
        let cuts = cuts(
            &mut input,
            &info,
            &plan,
            target,
            (&source(name), &Default::default()),
        );
        let cut = whole(&cuts);
        assert!(cut.len() <= MAX_SEGMENTS, "{name}: {} segments", cut.len());
        assert!(cut.end - info.start <= most, "{name}: ends at {}", cut.end);
    }
}

#[test]
fn a_stream_the_file_hasnt_has_no_keyframes() {
    let (mut input, info) = opened("clip.mp4");
    assert!(!indexed_keyframes(&mut input, 0).is_empty(), "its video's");
    assert_eq!(indexed_keyframes(&mut input, 99), Vec::<i64>::new());
    let cut = timeline(&mut input, &info, &copied(99), 0.5).expect("cut");
    assert!(cut.keyframes.is_none(), "cut every target length");
    assert!(cut.len() > 1, "{} segments", cut.len());
}

/// An index ending further from the end than a copied segment may be
/// long lists too few: those read as the file was opened.
#[test]
fn an_index_ending_far_from_the_end_lists_too_few_keyframes() {
    let (mut input, info) = opened("clip.mp4");
    let cut = timeline(&mut input, &info, &copied(0), 0.5).expect("its index");
    assert_eq!(cut.keyframes.map(|(keys, _)| keys.len()), Some(2));

    let (mut input, info) = unindexed();
    let read = indexed_keyframes(&mut input, 0);
    let last = read.last().copied().unwrap_or(0) as f64 / 1000.0;
    assert!(
        last < 12.0 - 5.0 * 1.0,
        "read as it was opened up to {last}"
    );
    assert_eq!(timeline(&mut input, &info, &copied(0), 1.0).err(), Some(0));
    assert!(
        timeline(&mut input, &info, &copied(0), 3.0).is_ok(),
        "near enough"
    );
}

#[test]
fn a_scan_finds_the_keyframes_starting_segments() {
    let (mut input, info) = unindexed();
    let cuts = cuts(
        &mut input,
        &info,
        &copied(0),
        2.0,
        (&source("clip-no-duration.mkv"), &Default::default()),
    );
    let cut = whole(&cuts);
    assert_eq!(cut.starts, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    assert_eq!(
        cut.keyframes,
        Some((vec![0, 2000, 4000, 6000, 8000, 10000], Domain::Pts))
    );
    assert_eq!(cut.end, 12.0);
    assert!(cut.forced.is_empty(), "keyframes close enough");
    assert_eq!(cuts.listed(), 6);
    let extent = cuts.read(|_, extent| extent);
    assert_eq!(
        extent,
        Extent::Found {
            listed: 6,
            ended: true,
            target: 10
        }
    );
    // At keyframes alone, the first a second and a half after the last.
    let cuts = Cuts::scan(
        (&source("clip-no-duration.mkv"), &Default::default()),
        &info,
        (0, false),
        1.5,
    );
    assert_eq!(whole(&cuts).starts, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    // Its keyframes found by reading it as the cast's media is opened.
    let (opener, opened) = crate::tests::noting(None);
    let cuts = Cuts::scan(
        (&source("clip-no-duration.mkv"), &opener),
        &info,
        (0, false),
        1.5,
    );
    assert_eq!(whole(&cuts).starts, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    let path = source("clip-no-duration.mkv").location();
    assert_eq!(*network::lock(&opened), [(path, false)]);
}

/// Keyframes a second apart, further than segments a tenth of a second
/// long may be: a scan cuts at each, and at the frame past the longest a
/// segment may be after it, none longer by more than a frame, as long as
/// its playlist says.
#[test]
fn a_scan_cuts_between_keyframes_further_apart_than_a_segment_may_be() {
    let (_, info) = unindexed();
    let cuts = Cuts::scan(
        (&source("clip-no-duration.mkv"), &Default::default()),
        &info,
        (0, false),
        0.1,
    );
    let cut = whole(&cuts);
    let keys = (0..12).flat_map(|second| [second * 1000, second * 1000 + 520]);
    assert_eq!(cut.keyframes, Some((keys.collect(), Domain::Pts)));
    assert_eq!(cut.forced, (0..12).map(|n| 2 * n + 1).collect::<Vec<_>>());
    assert!(cut.forced(1) && !cut.forced(2));
    let (longest, frame) = (0.1 * LONGEST_COPIED, 0.04);
    for segment in 0..cut.len() {
        let duration = cut.duration(segment);
        assert!(duration <= longest + frame + 1e-9, "{segment}: {duration}");
    }
    let listed = cuts.read(|timeline, extent| crate::playlist::vod(timeline, extent, Segments::Ts));
    let said = |tag: &str| {
        listed
            .lines()
            .filter_map(|line| line.strip_prefix(tag))
            .map(|value| value.trim_end_matches(',').parse::<f64>().unwrap())
            .collect::<Vec<_>>()
    };
    let target = said("#EXT-X-TARGETDURATION:")[0];
    let extinfs = said("#EXTINF:");
    assert_eq!(extinfs.len(), 24, "{listed}");
    assert!(
        extinfs.iter().all(|extinf| extinf.round() <= target),
        "{listed}"
    );

    // Found as far as the first: too long to copy.
    let (mut input, info) = opened("clip-one-key.mp4");
    let one = cuts_of(&mut input, &info, "clip-one-key.mp4", 1.0);
    let cut = whole(&one);
    assert_eq!(cut.forced, [1]);
    assert!(cut.duration(0) > 5.0 && cut.duration(0) <= 5.0 + frame + 1e-9);
    assert!(one.longest_at_first(&AtomicBool::new(false)) > 5.0);
}

/// Where the picture stands still for longer than copied video's segments
/// may be, segments start at each target meanwhile, past the frames there
/// are, none shorter than it; else none do.
#[test]
fn segments_start_while_the_picture_stands_still_for_too_long() {
    let started = |last: f64, still: (f64, f64)| {
        let mut timeline = Timeline {
            starts: vec![0.0, last],
            end: 0.0,
            keyframes: Some((vec![0, 0], Domain::Pts)),
            forced: Vec::new(),
        };
        let any = timeline.still(still, 0.001, 2.0);
        assert_eq!(any, timeline.len() > 2);
        assert_eq!(timeline.forced, (2..timeline.len()).collect::<Vec<_>>());
        let keys = timeline.keyframes.unwrap().0;
        for (key, start) in keys.iter().zip(&timeline.starts).skip(2) {
            assert!(
                (*key as f64 * 0.001 - start).abs() < 0.0011,
                "{key} {start}"
            );
        }
        timeline.starts.split_off(2)
    };
    assert_eq!(
        started(4.0, (4.5, 14.0)),
        [0.0; 0],
        "no longer than it may be"
    );
    assert_eq!(started(4.0, (4.5, 14.5)), [6.0, 8.0, 10.0, 12.0]);
    assert_eq!(started(4.0, (11.0, 15.0)), [11.0 + NEAR], "past its frames");
    assert_eq!(started(4.0, (14.0, 14.04)), [0.0; 0], "frames all along");
    let mut none = Timeline {
        starts: Vec::new(),
        end: 0.0,
        keyframes: Some((Vec::new(), Domain::Pts)),
        forced: Vec::new(),
    };
    assert!(
        !none.still((0.0, 60.0), 0.001, 2.0),
        "before the first frame"
    );
}

/// Cuts of `name`'s video, copied, in segments `target` long.
fn cuts_of(input: &mut Input, info: &MediaInfo, name: &str, target: f64) -> Arc<Cuts> {
    cuts(
        input,
        info,
        &copied(0),
        target,
        (&source(name), &Default::default()),
    )
}

#[test]
fn a_scan_finding_no_keyframes_cuts_every_target_length() {
    let (_, info) = unindexed();
    // The file has no second video stream.
    let cuts = Cuts::scan(
        (&source("clip-no-duration.mkv"), &Default::default()),
        &info,
        (1, false),
        5.0,
    );
    let cut = whole(&cuts);
    assert_eq!(cut.starts, [0.0, 5.0, 10.0]);
    assert!(cut.keyframes.is_none());
    assert_eq!(cut.end, 12.0);
}

/// Cuts found as far as `starts`, five seconds after one another, by a
/// scan going on: the first at 0 and keyed by its time in milliseconds.
fn growing(starts: &[f64]) -> Cuts {
    let timeline = Timeline {
        starts: Vec::new(),
        end: 0.0,
        keyframes: Some((Vec::new(), Domain::Pts)),
        forced: Vec::new(),
    };
    let cuts = Cuts::new(timeline, false, true, 0.0, 5.0);
    find(&cuts, starts);
    cuts
}

/// As a scan finds keyframes at `starts`.
fn find(cuts: &Cuts, starts: &[f64]) {
    let mut found = lock(&cuts.found);
    for start in starts {
        assert!(found.timeline.cut_at((start * 1000.0) as i64, *start, 5.0));
        found.timeline.end = *start;
    }
    cuts.changed.notify_all();
}

#[test]
fn lists_those_found_but_the_last_till_all_are() {
    let cuts = growing(&[0.0, 5.0, 11.0]);
    assert_eq!(cuts.listed(), 2, "the last's end isn't known");
    assert_eq!(cuts.span(1), Some((5.0, 11.0)));
    assert_eq!(cuts.span(2), None);
    let listing = cuts.read(|timeline, extent| (timeline.len(), extent));
    let found = Extent::Found {
        listed: 2,
        ended: false,
        target: 25,
    };
    assert_eq!(listing, (3, found));

    cuts.finish(14.0);
    assert_eq!(cuts.listed(), 3);
    assert_eq!(cuts.span(2), Some((11.0, 14.0)));
    assert_eq!(cuts.span(3), None);
    let ended = cuts.read(|_, extent| extent);
    assert_eq!(
        ended,
        Extent::Found {
            listed: 3,
            ended: true,
            target: 25
        }
    );
    // Found once, for good.
    cuts.finish(20.0);
    assert_eq!(whole(&cuts).end, 14.0);
    // Ending no earlier than the last starts, whatever the file says.
    let cuts = growing(&[0.0, 5.0, 11.0]);
    cuts.finish(8.0);
    assert_eq!(whole(&cuts).end, 11.0);
}

#[test]
fn those_known_at_once_are_listed_whole() {
    let timeline = Timeline {
        starts: vec![0.0, 6.0],
        end: 10.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = Cuts::whole(timeline);
    assert_eq!(cuts.listed(), 2);
    assert_eq!(cuts.span(1), Some((6.0, 10.0)));
    assert_eq!(cuts.read(|_, extent| extent), Extent::Whole);
    assert_eq!(cuts.longest_at_first(&AtomicBool::new(false)), 6.0);
}

#[test]
fn a_job_waits_for_where_its_segment_ends() {
    let cuts = growing(&[0.0, 5.0]);
    let stop = AtomicBool::new(false);
    let mut known = cuts.known();
    assert!(known.reach(0, &stop), "known already");
    thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let mut known = cuts.known();
            let reached = known.reach(2, &stop);
            (reached, known.timeline.starts)
        });
        // Waits for the scan, knowing two.
        cuts.waiting_knowing(2);
        find(&cuts, &[10.0]);
        // The third's end isn't known: it waits on, knowing three.
        cuts.waiting_knowing(3);
        assert!(!waiting.is_finished());
        find(&cuts, &[15.0]);
        assert_eq!(waiting.join().unwrap(), (true, vec![0.0, 5.0, 10.0, 15.0]));
    });

    // Stopped while it waits, woken by it; and once all are found.
    let other = AtomicBool::new(false);
    thread::scope(|scope| {
        let waiting = scope.spawn(|| cuts.known().all(&stop));
        let others = scope.spawn(|| cuts.known().all(&other));
        cuts.waiting_knowing(4);
        cuts.stop(&stop);
        assert!(!waiting.join().unwrap());
        // Another job's stop leaves it waiting.
        assert!(!others.is_finished(), "stopped by another's stop");
        assert!(!other.load(Ordering::Relaxed));
        cuts.stop(&other);
        assert!(!others.join().unwrap());
    });
    assert!(!known.reach(5, &stop), "stopped");
    cuts.finish(17.0);
    let go_on = AtomicBool::new(false);
    assert!(known.all(&go_on) && known.reach(9, &go_on));
    assert_eq!(known.timeline.starts, [0.0, 5.0, 10.0, 15.0]);
    assert_eq!(known.timeline.end, 17.0);
}

#[test]
fn the_longest_at_first_is_found_as_far_as_a_scan_reads_or_too_long() {
    let not = AtomicBool::new(false);
    // Short enough, and longer than a copied segment may be.
    let (mut input, info) = unindexed();
    let found = cuts(
        &mut input,
        &info,
        &copied(0),
        2.0,
        (&source("clip-no-duration.mkv"), &Default::default()),
    );
    assert_eq!(found.longest_at_first(&not), 2.0);
    let (mut input, info) = opened("clip-one-key.mp4");
    let found = cuts(
        &mut input,
        &info,
        &copied(0),
        1.0,
        (&source("clip-one-key.mp4"), &Default::default()),
    );
    let longest = found.longest_at_first(&not);
    assert!(longest > 5.0, "{longest}");

    // A scan still reading, its segments five seconds long: as far as
    // it's read, the one it's in, and one too long. What's known once it's
    // read to `read`; none while it's to read on, unless called off.
    let at_first = |cuts: &Cuts, read: f64, called_off: bool| {
        let mut found = lock(&cuts.found);
        found.read = read;
        cuts.longest_known(&found, called_off)
    };
    let starts: Vec<f64> = (0..10).map(|n| f64::from(n) * 5.0).collect();
    let cuts = growing(&starts);
    assert_eq!(
        at_first(&cuts, 49.0, false),
        None,
        "read too little of the file"
    );
    assert_eq!(at_first(&cuts, 49.0, true), Some(5.0), "called off");
    assert_eq!(at_first(&cuts, 50.0, false), Some(5.0), "read far enough");
    let cuts = growing(&[0.0, 5.0]);
    assert_eq!(
        at_first(&cuts, 30.0, false),
        None,
        "the one it's in long enough"
    );
    assert_eq!(at_first(&cuts, 31.0, false), Some(26.0), "then too long");
    let cuts = growing(&[0.0, 30.0]);
    assert_eq!(
        at_first(&cuts, 31.0, false),
        Some(30.0),
        "one found too long"
    );

    let cancel = AtomicBool::new(true);
    let cuts = growing(&[0.0]);
    assert_eq!(cuts.longest_at_first(&cancel), 0.0, "called off");
}

/// One asked for the longest at first waits while the scan is to read
/// on, and is woken once it's read far enough.
#[test]
fn the_longest_at_first_is_waited_for_till_its_read() {
    let starts: Vec<f64> = (0..10).map(|n| f64::from(n) * 5.0).collect();
    let cuts = growing(&starts);
    lock(&cuts.found).read = 49.0;
    let not = AtomicBool::new(false);
    thread::scope(|scope| {
        let looking = scope.spawn(|| cuts.longest_at_first(&not));
        let mut found = lock(&cuts.found);
        while found.looked == 0 {
            found = crate::sync::wait(&cuts.changed, found);
        }
        assert!(!looking.is_finished(), "read too little of the file");
        found.read = 50.0;
        cuts.changed.notify_all();
        drop(found);
        assert_eq!(looking.join().unwrap(), 5.0);
    });
}

/// A host that takes requests and sends nothing back, and a source on
/// it.
fn hung() -> (TcpListener, Source) {
    let host = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    (
        host,
        Source::Stream {
            url,
            certificate: None,
            live: false,
        },
    )
}

/// What's asked on `held`, read to the end of its head: what asked waits
/// for the answer.
fn asked(held: &mut TcpStream) -> Vec<u8> {
    let mut asked = Vec::new();
    let mut buffer = [0; 1024];
    while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = held.read(&mut buffer).unwrap();
        assert!(read > 0, "asked for nothing");
        asked.extend_from_slice(&buffer[..read]);
    }
    asked
}

/// Once the connection `held` is let go of, what's sent on it read past,
/// however long that takes.
fn until_let_go(held: &mut TcpStream) {
    let mut buffer = [0; 1024];
    loop {
        match held.read(&mut buffer) {
            Ok(0) => return,
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::ConnectionReset => return,
            Err(err) => panic!("{err}"),
        }
    }
}

/// Closed, or let go of, a scan still waiting on its host is told to
/// stop, and lets go of the connection.
#[test]
fn a_scan_ends_once_closed_or_nothing_holds_its_cuts() {
    crate::init();
    let (_, info) = unindexed();
    for close in [true, false] {
        let (host, source) = hung();
        let cuts = Cuts::scan((&source, &Default::default()), &info, (0, false), 2.0);
        let stop = Arc::clone(&cuts.stop);
        let (mut held, _) = host.accept().unwrap();
        assert!(asked(&mut held).starts_with(b"GET /recording.ts "));
        assert!(!lock(&cuts.found).done, "reads on");
        if close {
            cuts.close();
        } else {
            drop(cuts);
        }
        crate::media::told::until(&stop);
        until_let_go(&mut held);
    }
}

/// Takes `host`'s request, and sends back the first `sent` bytes of
/// `name`, saying it's all of them, then nothing more: the connection,
/// to hold.
fn send_part(host: &TcpListener, name: &str, sent: usize) -> TcpStream {
    use std::io::Write;
    let Source::File(path) = source(name) else {
        unreachable!()
    };
    let bytes = std::fs::read(path).unwrap();
    let (mut held, _) = host.accept().unwrap();
    asked(&mut held);
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\n\r\n",
        bytes.len()
    );
    held.write_all(head.as_bytes()).unwrap();
    held.write_all(&bytes[..sent]).unwrap();
    held
}

#[test]
fn the_longest_at_first_is_known_once_a_scan_has_read_far_enough_of_a_file_still_coming() {
    crate::init();
    let (_, info) = unindexed();
    let (host, source) = hung();
    // Segments half a second long, cut at its keyframes, a second
    // apart: the first 9,000 bytes hold two of them and the third's first
    // frames, all it waits for over a network.
    let cuts = Cuts::scan((&source, &Default::default()), &info, (0, false), 0.5);
    let mut held = send_part(&host, "clip-no-duration.mkv", 9_000);
    // Never called off: waiting for the rest, it waits on.
    let longest = cuts.longest_at_first(&AtomicBool::new(false));
    assert_eq!(longest, 1.0);
    let read = lock(&cuts.found).read;
    assert!((2.0..=3.0).contains(&read), "read to {read}");
    assert_eq!(cuts.listed(), 2);
    assert!(!lock(&cuts.found).done, "the rest is still to come");
    cuts.close();
    crate::media::told::until(&cuts.stop);
    until_let_go(&mut held);
}

/// clip-no-duration.mkv, taken to last 12 s, with a keyframe each second,
/// as opened of a stream whose playlist lists segments that start at
/// `starts`, and says that each starts with a keyframe if `independent`:
/// where it's cut into segments `target` long.
fn listed_as(starts: &[f64], independent: bool, target: f64) -> Option<Timeline> {
    let (mut input, info) = unindexed();
    let said = Listed {
        starts: starts.to_vec(),
        independent,
    };
    let cuts = listed(&mut input, &said, &info, &copied(0), target)?;
    let extent = cuts.read(|_, extent| extent);
    assert_eq!(extent, Extent::Whole, "known at once");
    Some(whole(&cuts))
}

/// Segments of an HLS stream's copied video start where its playlist lists
/// its own, those shorter than a segment is to be put together: half a frame
/// before, each known by the first keyframe from a quarter of a second
/// before.
#[test]
fn a_streams_video_is_cut_where_its_playlist_lists_segments() {
    let starts = [0.0, 2.02, 4.01, 6.0, 7.99, 10.0];
    let cut = listed_as(&starts, false, 3.0).expect("trusted");
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let expected = [0.0, 4.01, 7.99].map(|start| start - 0.02);
    assert_eq!(cut.len(), 3);
    assert!((cut.starts.iter().zip(expected)).all(|(a, b)| near(*a, b)));
    assert_eq!(cut.end, 12.0);
    assert!(cut.forced.is_empty());
    // In milliseconds, its time base.
    let keys = vec![-250, 3760, 7740];
    assert_eq!(cut.keyframes, Some((keys, Domain::Listed)));
    // One segment is all there is to check.
    assert_eq!(listed_as(&[0.0], false, 12.0).unwrap().len(), 1);
}

/// The second segment is looked at for where its keyframe is, unless the
/// playlist says that there is one; and also where it lists whole seconds,
/// as they may be rounded.
#[test]
fn a_playlist_is_trusted_where_it_says_so_or_its_second_segment_starts_with_a_keyframe() {
    let off = [0.0, 2.5, 5.0, 7.5];
    assert!(listed_as(&off, false, 2.0).is_none(), "no keyframe there");
    assert!(listed_as(&off, true, 2.0).is_some(), "it says there is");
    // As far off as a tenth of a second.
    assert!(listed_as(&[0.0, 2.09, 4.0], false, 2.0).is_some());
    assert!(listed_as(&[0.0, 2.11, 4.0], false, 2.0).is_none());
    assert!(listed_as(&[0.0, 1.91, 4.0], false, 2.0).is_some());
    assert!(listed_as(&[0.0, 1.89, 4.0], false, 2.0).is_none());
    let whole = [0.0, 3.0, 6.0, 9.0];
    for independent in [true, false] {
        assert!(listed_as(&whole, independent, 3.0).is_some());
        // Past the last of its keyframes.
        assert!(listed_as(&[0.0, 12.0], independent, 3.0).is_none());
    }
}

/// Where the second segment has no keyframe at its start, no more of the
/// stream is read to find one.
#[test]
fn a_streams_start_is_read_no_further_than_its_second_segment() {
    let (mut input, _) = unindexed();
    let said = Listed {
        starts: vec![0.0, 2.5, 5.0],
        independent: false,
    };
    assert_eq!(origin(&mut input, (0, 1e-3), &said, 0.0), None);
    // Of 300 frames, 25 a second.
    let left = input.packets().count();
    assert!((230..=235).contains(&left), "{left} left");
}

/// Only the picture is read to see how a stream starts; its sound is read
/// as before, whether it's cut as its playlist lists it or not.
#[test]
fn a_streams_sound_is_read_past_the_look_at_its_start() {
    for (next, trusted) in [(1.0, true), (0.7, false)] {
        let (mut input, info) = opened("clip-chapters.mkv");
        let said = Listed {
            starts: vec![0.0, next],
            independent: false,
        };
        let cut = listed(&mut input, &said, &info, &copied(0), 1.0);
        assert_eq!(cut.is_some(), trusted);
        assert!((input.packets()).any(|(stream, _)| stream.index() != 0));
    }
}

/// Whole seconds are rounded, and drift from where segments start, where
/// the second isn't exactly where it's listed: its keyframe, two seconds in,
/// is a frame late here.
#[test]
fn whole_seconds_that_are_rounded_are_not_trusted() {
    let (mut input, info) = unindexed();
    // 2.0 s and a frame, as a time base in which a tick is longer has it.
    let said = Listed {
        starts: vec![0.0, 2.0],
        independent: true,
    };
    let from = |input: &mut Input, time_base: f64| origin(input, (0, time_base), &said, 0.0);
    assert_eq!(from(&mut input, 1e-3), Some(0.0));
    let (mut input, _) = opened("clip-no-duration.mkv");
    assert_eq!(info.start, 0.0);
    assert_eq!(from(&mut input, 1.001e-3), None);
    let (mut input, _) = opened("clip-no-duration.mkv");
    let said = Listed {
        starts: vec![0.0, 2.0, 4.5],
        independent: true,
    };
    let trusted = origin(&mut input, (0, 1.001e-3), &said, 0.0);
    assert_eq!(trusted, Some(0.0), "not all are whole");
}

/// Not where the first frame isn't a keyframe at the start of the media, as
/// of a stream read on already; nor for video whose keyframes are closer
/// than its playlist can tell apart.
#[test]
fn a_playlist_is_not_trusted_where_its_start_is_not_known() {
    let said = Listed {
        starts: vec![0.0, 2.02, 4.0],
        independent: true,
    };
    let trusted = |input: &mut Input, start: f64, time_base: f64| {
        origin(input, (0, time_base), &said, start).is_some()
    };
    let (mut input, _) = unindexed();
    ffmpeg::Packet::empty().read(&mut input).unwrap();
    assert!(!trusted(&mut input, 0.0, 1e-3), "from its second frame");
    for (start, is) in [(-0.6, false), (-0.4, true), (0.4, true), (0.6, false)] {
        let (mut input, _) = unindexed();
        assert_eq!(trusted(&mut input, start, 1e-3), is, "{start}");
    }
    // Keyframes 0.4 s apart, played faster, and 0.6 s.
    for (time_base, is) in [(0.4e-3, false), (0.6e-3, true)] {
        let (mut input, _) = unindexed();
        assert_eq!(trusted(&mut input, 0.0, time_base), is, "{time_base}");
    }
}

/// Segments longer than copied video's may be are left to a scan, which
/// can cut within them; so is anything but copied video.
#[test]
fn long_segments_and_other_video_are_not_cut_as_a_playlist_lists_them() {
    assert!(listed_as(&[0.0, 5.0, 10.0], false, 1.0).is_some());
    assert!(listed_as(&[0.0, 6.0], false, 1.0).is_none());
    assert!(listed_as(&[0.0, 5.0, 11.0], true, 1.0).is_none());
    let (mut input, info) = unindexed();
    let said = Listed {
        starts: vec![0.0, 2.0, 4.0],
        independent: true,
    };
    assert!(listed(&mut input, &said, &info, &sound(), 2.0).is_none());
    assert!(listed(&mut input, &said, &info, &copied(9), 2.0).is_none());
    // Nor is the first read to see how it starts.
    let long = Listed {
        starts: vec![0.0, 6.0],
        ..said
    };
    assert!(listed(&mut input, &long, &info, &copied(0), 1.0).is_none());
    // Its frames are all still there to read.
    assert_eq!(input.packets().count(), 300);
}

/// One listed so soon after the one before that their keyframes couldn't be
/// told apart isn't cut at.
#[test]
fn a_segment_listed_too_soon_after_another_is_not_cut_at() {
    let lists = [0.0, 1.4, 2.9, 3.3, 4.3, 5.2, 6.6, 8.0, 9.4, 10.8];
    let cut = listed_as(&lists, true, 0.3).expect("trusted");
    let starts: Vec<f64> = cut.starts.iter().map(|start| start + 0.02).collect();
    let expected = [0.0, 1.4, 2.9, 4.3, 5.2, 6.6, 8.0, 9.4, 10.8];
    assert_eq!(starts.len(), expected.len(), "{starts:?}");
    assert!((starts.iter().zip(expected)).all(|(a, b)| (a - b).abs() < 1e-9));
}

/// What opens a stream as clip-no-duration.mkv.
fn as_a_stream() -> (Source, Opener) {
    crate::init();
    let opener = Opener::new(|_, _, stopped| {
        let Source::File(path) = source("clip-no-duration.mkv") else {
            unreachable!()
        };
        let options = ffmpeg::Dictionary::new();
        ffmpeg_safe::input_file_with(&path, move || stopped(), options)
            .map(Opened::from)
            .map_err(|err| err.to_string())
    });
    let url = "http://example.test/recording.ts".to_owned();
    (
        Source::Stream {
            url,
            certificate: None,
            live: false,
        },
        opener,
    )
}

/// Segments of two seconds, none found yet by a scan over a network.
fn far() -> Arc<Cuts> {
    let timeline = Timeline {
        starts: Vec::new(),
        end: 0.0,
        keyframes: Some((Vec::new(), Domain::Pts)),
        forced: Vec::new(),
    };
    let mut cuts = Cuts::new(timeline, false, true, 0.0, 2.0);
    cuts.far = true;
    Arc::new(cuts)
}

/// Once the scan has waited for the jobs `times` times, however long that
/// takes: how far it's read then, and whether it's done.
fn yielded(cuts: &Cuts, times: usize) -> (f64, bool) {
    let mut found = lock(&cuts.found);
    while found.yielded < times {
        found = crate::sync::wait(&cuts.changed, found);
    }
    (found.read, found.done)
}

/// Over a network a scan reads nothing while a job does. It reads on while
/// the job waits for what it finds, or for what it made to be asked for,
/// and once the job has ended.
#[test]
fn a_scan_over_a_network_leaves_it_to_the_jobs() {
    let (_, info) = unindexed();
    let (stream, opener) = as_a_stream();
    let started = |held: &mut dyn FnMut(&Arc<Cuts>)| {
        let cuts = far();
        thread::scope(|scope| {
            // A job reads before the scan does.
            let known = cuts.known();
            let scanning = scope.spawn(|| {
                let weak = Arc::downgrade(&cuts);
                let read = scan(&weak, (&stream, &opener), (0, None), 2.0, &cuts.stop);
                cuts.finish(12.0);
                read
            });
            assert_eq!(yielded(&cuts, 1), (0.0, false), "after its first frame");
            held(&cuts);
            drop(known);
            scanning.join().unwrap().unwrap();
        });
        assert_eq!(lock(&cuts.found).reading, 0);
    };
    // The job ends.
    started(&mut |_| {});
    // It waits for all of them.
    started(&mut |cuts| {
        let mut waits = cuts.known();
        // Two read; the first to wait leaves the other reading.
        assert_eq!(lock(&cuts.found).reading, 2);
        let first = cuts.resting();
        assert_eq!(lock(&cuts.found).reading, 1);
        assert!(waits.all(&AtomicBool::new(false)));
        assert_eq!(waits.timeline.starts, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        assert_eq!(lock(&cuts.found).reading, 1);
        drop(first);
        assert_eq!(lock(&cuts.found).reading, 2);
    });
    assert_eq!(info.duration, Some(12.0));
}

/// A scan waiting for a job to end is closed all the same.
#[test]
fn a_scan_waiting_for_a_job_ends_once_closed() {
    let (_, info) = unindexed();
    let (stream, opener) = as_a_stream();
    assert!(Cuts::scan((&stream, &opener), &info, (0, false), 2.0).far);
    let cuts = far();
    thread::scope(|scope| {
        let _reads = cuts.known();
        let scanning = scope.spawn(|| {
            let weak = Arc::downgrade(&cuts);
            scan(&weak, (&stream, &opener), (0, None), 2.0, &cuts.stop)
        });
        assert_eq!(yielded(&cuts, 1), (0.0, false));
        cuts.close();
        // The job still reads.
        assert!(scanning.join().unwrap().is_ok());
        assert_eq!(lock(&cuts.found).reading, 1);
    });
    // A file is read on, whatever the jobs do.
    let (file, opener) = (source("clip-no-duration.mkv"), Opener::default());
    let cuts = Cuts::scan((&file, &opener), &info, (0, false), 2.0);
    assert!(!cuts.far);
    let _reads = [cuts.known(), cuts.known()];
    assert_eq!(whole(&cuts).len(), 6);
    assert_eq!(lock(&cuts.found).yielded, 0);
}
