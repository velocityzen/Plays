use super::*;
use crate::media::{Opened, Opener};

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
        version: 0,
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
    // One that says it lasts past the next, as times rounded do, lasts till
    // it; one with nothing till the next for a while, as long as it says.
    let mut rounded = Lengths::new(1);
    let passed: Vec<i64> = [(0, 42), (42, 42), (83, 42), (200, 42), (200, 42), (190, 42)]
        .into_iter()
        .filter_map(|(dts, duration)| rounded.pass(packet(0, dts, duration)))
        .map(|out| out.packet.duration())
        .collect();
    // Those not after the one before say nothing of it.
    assert_eq!(passed, [42, 41, 42, 42, 42]);
    // A last packet with none takes the one before's.
    let mut alone = Lengths::new(1);
    assert!(alone.pass(packet(0, 0, 0)).is_none());
    assert_eq!(alone.pass(packet(0, 50, 0)).unwrap().packet.duration(), 50);
    assert_eq!(alone.rest()[0].packet.duration(), 50);
}

/// A frame held for its subtitles is drawn once a packet is read that
/// decodes after its cue, not at it, as a subtitle due then may come
/// after; and the oldest past the most held are drawn all the same.
#[test]
fn frames_held_for_subtitles_are_drawn_once_the_source_is_read_past_them() {
    let cues = [0.1, 0.2, 0.3];
    assert_eq!(drawable(&[], 1.0), 0);
    assert_eq!(drawable(&cues, f64::NEG_INFINITY), 0);
    assert_eq!(drawable(&cues, 0.1), 0);
    assert_eq!(drawable(&cues, 0.2), 1);
    assert_eq!(drawable(&cues, 0.21), 2);
    assert_eq!(drawable(&cues, 9.0), 3);
    let many: Vec<f64> = (0..20).map(f64::from).collect();
    assert_eq!(drawable(&many, -1.0), 20 - HELD_MAX);
    assert_eq!(drawable(&many, 10.5), 11);
}

/// When the first keyframe of `name`'s picture read after it's sought to
/// `start` shows, in seconds: a fixture's, or a file's in `ignore/`.
pub(super) fn keyframe_read_from(path: &std::path::Path, start: Start) -> f64 {
    crate::init();
    let source = crate::media::Source::File(path.to_path_buf());
    let mut input = crate::media::Opener::default()
        .open(&source, Arc::default())
        .unwrap();
    let video = (input.streams().best(ffmpeg::media::Type::Video))
        .unwrap()
        .index();
    seek(&mut input, &start, Some(video), 0.0).unwrap();
    let time_base = f64::from(input.stream(video).unwrap().time_base());
    let (_, key) = (input.packets())
        .find(|(stream, packet)| stream.index() == video && packet.is_key())
        .expect("a keyframe");
    key.pts().unwrap() as f64 * time_base
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// A file FFmpeg seeks to keyframes is read from the one before the time
/// as before; from a keyframe a scan found, from that.
#[test]
fn from_a_time_a_file_sought_to_keyframes_is_read_from_the_one_before() {
    // Keyframes a second apart.
    let path = fixture("clip-no-duration.mkv");
    for (time, key) in [(2.5, 2.0), (3.0, 3.0), (0.2, 0.0)] {
        let read = keyframe_read_from(&path, Start::Time(time));
        assert!((read - key).abs() < 0.01, "from {time} s: {read} s");
    }
    let read = keyframe_read_from(
        &path,
        Start::Key {
            key: 4000,
            time: 4.0,
        },
    );
    assert!((read - 4.0).abs() < 0.01, "{read}");
}

/// Each place a stream was opened at, none for its start.
pub(in crate::job) type Places = Arc<Mutex<Vec<Option<Place>>>>;

/// What opens the file `name` as an HLS stream with segments two seconds
/// long, at the start of the one `off` after the one that plays at the place
/// it's given, noting each place.
pub(in crate::job) fn streaming(name: &'static str, off: f64) -> (Opener, Places) {
    let places = Places::default();
    let noted = Arc::clone(&places);
    let opener = Opener::new(move |_, place, stopped| {
        lock(&noted).push(place);
        let options = ffmpeg::Dictionary::new();
        let mut input = ffmpeg_safe::input_file_with(&fixture(name), move || stopped(), options)
            .map_err(|err| err.to_string())?;
        if let Some(place) = place {
            // As its playlist lists them, a little early or late.
            let starts = (((place.picture + 0.06) / 2.0).floor() + off).max(0.0) * 2.0;
            let ts = (starts * f64::from(ffi::AV_TIME_BASE)) as i64;
            seek_to(&mut input, -1, ts).map_err(|err| err.to_string())?;
        }
        Ok(Opened {
            input,
            listed: None,
            placed: place.is_some(),
        })
    });
    (opener, places)
}

/// When the packets of `media` read by a job from `start` show, in
/// milliseconds: its picture's, or its sound's where it has none.
fn read_from(media: &Media, start: &Start) -> Vec<i64> {
    let video = media.plan.video_stream();
    let leader = video.or(media.plan.audio_stream()).unwrap();
    let (mut input, ahead) = open_at(media, start, (video, &[leader]), &Arc::default()).unwrap();
    let time_base = f64::from(input.stream(leader).unwrap().time_base());
    let rest: Vec<Packet> = input.packets().map(|(_, packet)| packet).collect();
    (ahead.iter().chain(&rest))
        .map(|packet| (packet.pts().unwrap() as f64 * time_base * 1000.0).round() as i64)
        .collect()
}

/// clip-no-duration.mkv's video, copied, opened as `streaming` does.
fn streamed(off: f64) -> (Media, Places) {
    let (opener, places) = streaming("clip-no-duration.mkv", off);
    let mut media = crate::job::tests::copied_in("clip-no-duration.mkv", 2.0);
    media.opener = opener;
    (media, places)
}

/// Where a job opens its source: at a segment of its own, or where the job
/// starts, as far before as its sound is sent later, and its sound a little
/// before.
#[test]
fn a_job_opens_its_source_where_it_starts() {
    let near = |place: Option<Place>, picture: f64, sound: f64| {
        let place = place.unwrap();
        (place.picture - picture).abs() <= EPSILON + 1e-9 && (place.sound - sound).abs() < 1e-9
    };
    assert_eq!(place(&Start::Beginning, 10.0, 0.5), None);
    let segment = Start::Segment {
        key: 0,
        time: 16.01,
        at: 6.0,
    };
    let opened = place(&segment, 10.0, 0.0);
    assert!(near(opened, 6.0, 5.76) && opened.unwrap().picture > 6.0);
    assert!(near(place(&segment, 10.0, 0.5), 5.5, 5.26));
    for start in [
        Start::Key { key: 0, time: 16.0 },
        Start::Cut { key: 0, time: 16.0 },
        Start::Time(16.0),
    ] {
        assert!(near(place(&start, 10.0, 0.0), 6.0, 5.75));
        assert!(near(place(&start, 10.0, 0.5), 5.5, 5.25));
    }
}

/// Opened at the segment it starts in, a stream is read from there, each
/// packet once, and not opened at its start.
#[test]
fn a_stream_is_read_from_the_segment_a_job_starts_in() {
    let (media, places) = streamed(0.0);
    let all = read_from(&media, &Start::Beginning);
    assert_eq!((all.len(), all[0]), (300, 0));
    assert_eq!(*lock(&places), [None]);
    let starts = [
        // A little before its keyframe, as a playlist lists it.
        Start::Segment {
            key: 5750,
            time: 5.98,
            at: 6.0,
        },
        Start::Key {
            key: 7000,
            time: 7.0,
        },
        Start::Cut {
            key: 7520,
            time: 7.52,
        },
        Start::Time(6.0),
        Start::Time(7.9),
    ];
    for start in starts {
        lock(&places).clear();
        let read = read_from(&media, &start);
        assert_eq!(read[0], 6000);
        assert!(read == all[150..], "each packet from there, once");
        let places = lock(&places).clone();
        assert!(matches!(places[..], [Some(_)]), "{places:?}");
    }
}

/// Opened past where the job starts, as its playlist's times are off, or
/// where its times are not those that it has read from its start, a stream
/// is opened again at its start, and sought.
#[test]
fn a_stream_opened_past_where_a_job_starts_is_sought_instead() {
    let key = |key: i64| Start::Key {
        key,
        time: key as f64 / 1000.0,
    };
    let segment = |time: f64| Start::Segment {
        key: ((time - NEAR) * 1000.0) as i64,
        time,
        at: 6.0,
    };
    let (past, places) = streamed(1.0);
    for start in [key(6000), Start::Time(6.0), segment(6.0)] {
        lock(&places).clear();
        let read = read_from(&past, &start);
        assert!((5000..=6000).contains(&read[0]), "{}", read[0]);
        let places = lock(&places).clone();
        assert!(matches!(places[..], [Some(_), None]), "{places:?}");
    }
    // At its times' start over: hours before.
    let (media, places) = streamed(0.0);
    read_from(&media, &segment(6.0 + BEFORE + 1.0));
    assert!(matches!(lock(&places)[..], [Some(_), None]));
    lock(&places).clear();
    read_from(&media, &segment(6.0 + BEFORE - 1.0));
    assert!(matches!(lock(&places)[..], [Some(_)]));
    // Past its last keyframe there's none to read.
    lock(&places).clear();
    let (one, places) = streaming("clip-one-key.mp4", 1.0);
    let mut media = crate::job::tests::copied_in("clip-one-key.mp4", 2.0);
    media.opener = one;
    assert_eq!(read_from(&media, &Start::Time(1.0))[0], 0);
    assert_eq!(lock(&places).len(), 1, "sought to its only one");
}

/// A file that ends, or stops being read, while its first pictures wait for
/// one whose decoding time is known gives them all the same, each with one.
#[test]
fn pictures_that_wait_as_reading_ends_are_passed_on() {
    let mut media = crate::job::tests::copied_in("clip-chapters.mkv", 2.0);
    // One of its own, whose reads alone fail.
    let copy = std::env::temp_dir().join(format!("stream-server-ends-{}.mkv", std::process::id()));
    std::fs::copy(fixture("clip-chapters.mkv"), &copy).unwrap();
    media.source = crate::media::Source::File(copy.clone());
    lock(&BREAKS).push((media.source.location(), 1));
    let keys = Keys::At(Vec::new(), 0);
    let stop = Arc::default();
    let mut pipeline = Pipeline::open(&media, Start::Beginning, keys, Domain::Pts, stop).unwrap();
    let mut outs = Vec::new();
    while pipeline.step(&mut outs, Broken::Ends).unwrap() {
        assert!(outs.is_empty(), "it waits");
    }
    std::fs::remove_file(&copy).ok();
    let times: Vec<_> = (outs.iter())
        .map(|out| (out.packet.pts(), out.packet.dts()))
        .collect();
    assert_eq!(times, [(Some(0), Some(-80))]);
}

/// The URL of `file` on a server that says it sends byte ranges, but sends all
/// of it to its one client, without its length.
fn unsized_at(file: &std::path::Path) -> String {
    use std::io::{BufRead as _, Write as _};
    let host = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/film.mkv", host.local_addr().unwrap());
    let body = std::fs::read(file).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = host.accept().unwrap();
        let mut lines = std::io::BufReader::new(stream.try_clone().unwrap()).lines();
        while lines
            .next()
            .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
        {}
        let head = "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n";
        // Its client may go before it's all sent.
        stream.write_all(head.as_bytes()).ok();
        stream.write_all(&body).ok();
    });
    url
}

/// Where a file whose server says no length ends is its end, not a read that
/// failed.
#[test]
fn a_file_of_no_length_is_read_through() {
    let mut media = crate::job::tests::copied_in("clip-chapters.mkv", 2.0);
    let read = |media: &Media| {
        let (keys, stop) = (Keys::At(Vec::new(), 0), Arc::default());
        let start = Start::Beginning;
        let mut pipeline = Pipeline::open(media, start, keys, Domain::Pts, stop).unwrap();
        let mut outs = Vec::new();
        while pipeline.step(&mut outs, Broken::Fails).unwrap() {}
        outs.len()
    };
    let whole = read(&media);
    assert!(whole > 0);
    media.source = crate::media::Source::Stream {
        url: unsized_at(&fixture("clip-chapters.mkv")),
        certificate: None,
        live: false,
    };
    assert_eq!(read(&media), whole);
}

/// Opened between two keyframes, a stream isn't read from there, though the
/// sound beside its picture could be.
#[test]
fn a_stream_opened_between_keyframes_is_sought_instead() {
    let places = Places::default();
    let noted = Arc::clone(&places);
    let mut media = crate::job::tests::copied_in("clip-chapters.mkv", 2.0);
    media.opener = Opener::new(move |_, place, stopped| {
        lock(&noted).push(place);
        let options = ffmpeg::Dictionary::new();
        let path = fixture("clip-chapters.mkv");
        let mut input = ffmpeg_safe::input_file_with(&path, move || stopped(), options)
            .map_err(|err| err.to_string())?;
        if place.is_some() {
            // Its frame at half a second is read already.
            input.packets().find(|(stream, packet)| {
                let time_base = f64::from(stream.time_base());
                stream.index() == 0 && packet.pts().unwrap() as f64 * time_base > 0.49
            });
        }
        Ok(Opened {
            input,
            listed: None,
            placed: place.is_some(),
        })
    });
    let sound = 1;
    let read = |time: f64| {
        lock(&places).clear();
        let streams = (Some(0), &[0, sound][..]);
        let start = Start::Time(time);
        let (mut input, ahead) = open_at(&media, &start, streams, &Arc::default()).unwrap();
        let rest: Vec<Packet> = input.packets().map(|(_, packet)| packet).collect();
        let packets: Vec<Packet> = ahead.into_iter().chain(rest).collect();
        assert!(packets.iter().any(|packet| packet.stream() == sound));
        let key = (packets.iter()).find(|packet| packet.stream() == 0 && packet.is_key());
        (key.unwrap().pts(), lock(&places).len())
    };
    assert_eq!(read(0.7), (Some(0), 2), "its next is past there");
    assert_eq!(read(1.2), (Some(1000), 1));
}

/// Where its sound is sent later, a stream is read from as much earlier, by
/// opening it there or by seeking.
#[test]
fn a_stream_whose_sound_is_sent_later_is_read_from_earlier() {
    let segment = Start::Segment {
        key: 5750,
        time: 6.0,
        at: 6.0,
    };
    let starts = [
        (segment, 1.5),
        (
            Start::Key {
                key: 6000,
                time: 6.0,
            },
            1.5,
        ),
        (Start::Time(6.2), 0.5),
    ];
    for (start, delay) in starts {
        let earlier = ((6.0 - delay) * 1000.0) as i64;
        for (off, opens) in [(0.0, 1), (1.0, 2)] {
            let (mut media, places) = streamed(off);
            media.plan.audio_delay = delay;
            let read = read_from(&media, &start);
            assert!(read[0] <= earlier + 200, "{} by {earlier}", read[0]);
            assert_eq!(lock(&places).len(), opens, "{off} off");
        }
    }
}

/// A stream whose tracks are others where it's opened, as they may be found
/// in another order there, is opened at its start.
#[test]
fn a_stream_opened_with_other_tracks_is_sought_instead() {
    let (as_video, places) = streamed(0.0);
    let (sound, _) = streaming("tone.m4a", 0.0);
    let (video, _) = streaming("clip-no-duration.mkv", 0.0);
    let mut media = as_video;
    media.opener = Opener::new(move |source, place, stopped| {
        lock(&places).push(place);
        let opener = if place.is_some() { &sound } else { &video };
        let stop = Arc::new(AtomicBool::new(stopped()));
        opener
            .open_at(source, place, stop)
            .map_err(|err| err.to_string())
    });
    let start = Start::Key {
        key: 1000,
        time: 1.0,
    };
    assert_eq!(read_from(&media, &start)[0], 1000);
}

/// What can't be opened at a place, as a file, is sought in as it is.
#[test]
fn what_isnt_opened_where_a_job_starts_is_sought() {
    let media = crate::job::tests::copied_in("clip-no-duration.mkv", 2.0);
    let start = Start::Key {
        key: 6000,
        time: 6.0,
    };
    let read = read_from(&media, &start);
    assert!((5000..=6000).contains(&read[0]), "{}", read[0]);
}

/// Sound alone is read from the segment that a job starts in too.
#[test]
fn a_streams_sound_alone_is_read_from_the_segment_a_job_starts_in() {
    let (mut media, _) = crate::job::tests::tone_in(None);
    let (opener, places) = streaming("tone.m4a", 0.0);
    media.opener = opener;
    let read = read_from(&media, &Start::Time(0.5));
    assert_eq!(read[0], 0);
    assert!(matches!(lock(&places)[..], [Some(_)]));
    let (opener, places) = streaming("tone.m4a", 0.25);
    media.opener = opener;
    let read = read_from(&media, &Start::Time(0.4));
    assert!((300..=400).contains(&read[0]), "{}", read[0]);
    assert!(matches!(lock(&places)[..], [Some(_), None]));
}

/// Decoding the picture of the fixture `name` in software, as the job
/// decodes it on its own thread, with the packets of the picture.
fn decoding_of(name: &str) -> (Decoding, Vec<Packet>) {
    let mut input = ffmpeg_safe::input_file(&fixture(name)).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let (index, parameters, time_base) = (
        stream.index(),
        stream.parameters().clone(),
        stream.time_base(),
    );
    let packets: Vec<Packet> = (input.packets())
        .filter(|(stream, _)| stream.index() == index)
        .map(|(_, packet)| packet)
        .collect();
    let pool = decoders::pool::Pool::new(decoders::pool::Policy::NONE);
    let setup = decoders::Setup {
        time_base,
        frame_rate: 25.0,
        threads: decoders::Threads::of(&parameters, 1),
        set_up: |_| {},
    };
    let decoder = decoders::Decoder::open(&pool, &parameters, false, setup).unwrap();
    let options = decoders::decoding::Options {
        max_ahead: 4,
        in_memory: true,
        gpu_only: false,
        playing: false,
    };
    let decoding = Decoding::spawn("test", move || Some(decoder), options, Arc::new(())).unwrap();
    (decoding, packets)
}

#[test]
fn a_track_decoded_on_its_own_thread_gives_each_frame_in_turn_and_holds_few_packets() {
    // With frames that show after others that follow them, and without.
    for name in ["clip.mp4", "clip-ip.mkv"] {
        let (decoding, packets) = decoding_of(name);
        let count = packets.len();
        let mut times = Vec::new();
        for packet in packets.into_iter().map(Some).chain([None]) {
            let frames = decoded(&decoding, packet).unwrap();
            times.extend(frames.iter().map(|frame| frame.timestamp().unwrap()));
            assert!(decoding.waiting() < PACKETS_AHEAD, "{name}");
        }
        assert_eq!(times.len(), count, "{name}: every frame");
        assert!(times.is_sorted(), "{name}: in turn: {times:?}");
        assert!(decoding.is_idle(), "{name}");
    }
}

#[test]
fn a_track_whose_decoder_thread_is_gone_fails_its_job() {
    let (_, packets) = decoding_of("clip-ip.mkv");
    let options = decoders::decoding::Options {
        max_ahead: 4,
        in_memory: true,
        gpu_only: false,
        playing: false,
    };
    let gone = Decoding::spawn("test", || None, options, Arc::new(())).unwrap();
    assert!(!gone.wait_until_open(), "gone at once");
    for packet in [Some(packets[0].clone()), None] {
        let error = decoded(&gone, packet).err().map(|err| err.to_string());
        let error = error.unwrap_or_default();
        assert!(
            error.contains("decoding the video stopped: its thread ended"),
            "{error}"
        );
    }
}

#[test]
fn a_track_whose_decoder_panicked_says_why() {
    let options = decoders::decoding::Options {
        max_ahead: 4,
        in_memory: true,
        gpu_only: false,
        playing: false,
    };
    let open = || panic!("out of frames");
    let decoding = Decoding::spawn("test", open, options, Arc::new(())).unwrap();
    let error = decoded(&decoding, None).err().map(|err| err.to_string());
    let error = error.unwrap_or_default();
    assert!(
        error.contains("decoding the video stopped: out of frames"),
        "{error}"
    );
}

/// The packet of a frame is found by when the frame shows, and a field's
/// by its frame's, shown before it; those of frames before, which never
/// came out, are let go of. A frame before any sent has none.
#[test]
fn a_frames_packet_is_found_by_when_it_shows() {
    let mut sent = BTreeMap::from([(10, 4), (30, 6), (20, 8), (40, 9)]);
    assert_eq!(decoded_at(&mut sent, 5.0), None);
    assert_eq!(decoded_at(&mut sent, 20.0), Some(8));
    assert_eq!(
        sent.keys().copied().collect::<Vec<_>>(),
        [20, 30, 40],
        "10 never came"
    );
    assert_eq!(decoded_at(&mut sent, 25.0), Some(8), "its second field");
    assert_eq!(decoded_at(&mut sent, 30.0), Some(6));
    assert_eq!(decoded_at(&mut sent, 30.5), Some(6));
    assert_eq!(sent.keys().copied().collect::<Vec<_>>(), [30, 40]);
}
