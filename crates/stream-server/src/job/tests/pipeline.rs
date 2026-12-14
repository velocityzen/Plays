use super::*;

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
fn keyframe_read_from(path: &std::path::Path, start: Start) -> f64 {
    crate::init();
    let source = media::Source::File(path.to_path_buf());
    let mut input = media::open(&source, Arc::default()).unwrap();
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

/// Sought from a time, the picture of FFmpeg's MPEG-TS sample, which
/// FFmpeg seeks by its packets' times alone, is read from its keyframe at
/// or before the time: between keyframes, just before one, past the last;
/// before the first, from that.
#[test]
fn from_a_time_an_mpeg_ts_files_picture_is_read_from_its_keyframe_by_then() {
    let Some(path) = crate::tests::ignored("subtitles/scte20.ts") else {
        return;
    };
    // Its keyframes show at 1.72, 3.22, 4.72, 6.22 and 7.73 s.
    for (time, key) in [
        (2.72, 1.72),
        (3.2, 1.72),
        (3.5, 3.22),
        (5.5, 4.72),
        (7.72, 6.22),
        (8.2, 7.73),
        (1.72, 1.72),
        // As good as at one, for times rounded.
        (3.2215, 3.22),
        (1.0, 1.72),
        (0.0, 1.72),
    ] {
        let read = keyframe_read_from(&path, Start::Time(time));
        assert!((read - key).abs() < 0.01, "from {time} s: {read} s");
    }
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

/// Decoding the picture of the fixture `name` in software, as the job
/// decodes it on its own thread, with the packets of the picture.
fn decoding_of(name: &str) -> (Decoding, Arc<Stopped>, Vec<Packet>) {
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
    let pool = Box::leak(Box::new(decoders::pool::Pool::new(
        decoders::pool::Policy::NONE,
    )));
    let setup = decoders::Setup {
        time_base,
        frame_rate: 25.0,
        threads: decoders::Threads::of(&parameters, 1),
        set_up: |_| {},
    };
    let decoder = decoders::Decoder::open(pool, &parameters, false, setup).unwrap();
    let options = decoders::decoding::Options {
        most_ahead: 4,
        in_memory: true,
        gpu_only: false,
        playing: false,
    };
    let stopped = Arc::new(Stopped::default());
    let decoding =
        Decoding::spawn("test", move || Some(decoder), options, stopped.clone()).unwrap();
    (decoding, stopped, packets)
}

#[test]
fn a_track_decoded_on_its_own_thread_gives_each_frame_in_turn_and_holds_few_packets() {
    // With frames that show after others that follow them, and without.
    for name in ["clip.mp4", "clip-ip.mkv"] {
        let (decoding, stopped, packets) = decoding_of(name);
        let count = packets.len();
        let mut times = Vec::new();
        for packet in packets.into_iter().map(Some).chain([None]) {
            let frames = decoded(&decoding, &stopped, packet).unwrap();
            times.extend(frames.iter().map(|frame| frame.timestamp().unwrap()));
            assert!(decoding.waiting() < PACKETS_AHEAD, "{name}");
        }
        assert_eq!(times.len(), count, "{name}: every frame");
        assert!(times.is_sorted(), "{name}: in turn: {times:?}");
        assert!(decoding.idle(), "{name}");
    }
}

#[test]
fn a_track_whose_decoder_thread_is_gone_fails_its_job() {
    let (_, _, packets) = decoding_of("clip-ip.mkv");
    let options = decoders::decoding::Options {
        most_ahead: 4,
        in_memory: true,
        gpu_only: false,
        playing: false,
    };
    let stopped = Arc::new(Stopped::default());
    let gone = Decoding::spawn("test", || None, options, stopped.clone()).unwrap();
    assert!(!gone.opened(), "gone at once");
    for packet in [Some(packets[0].clone()), None] {
        let error = decoded(&gone, &stopped, packet)
            .err()
            .map(|err| err.to_string());
        let error = error.unwrap_or_default();
        assert!(error.contains("decoding the video stopped"), "{error}");
    }
}

#[test]
fn a_track_whose_decoder_panicked_says_why() {
    let stopped = Stopped::default();
    decoders::decoding::Watch::failed(&stopped, "out of frames");
    let error = stopped.error().to_string();
    assert!(
        error.contains("decoding the video stopped: out of frames"),
        "{error}"
    );
}
