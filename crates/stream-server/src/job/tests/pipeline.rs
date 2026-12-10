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
