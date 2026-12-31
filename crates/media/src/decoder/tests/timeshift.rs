use std::sync::atomic::AtomicBool;

use super::hooks::MAX_KEYS;
use super::*;
use crate::testing::test_folder;

/// As much as Plays records by default.
pub(super) const CAPACITY: u64 = 2 * 1024 * 1024 * 1024;

/// A picture's stream and a sound's, in milliseconds.
pub(super) fn streams() -> Vec<Stream> {
    let stream = |picture| Stream {
        time_base: 1.0 / 1000.0,
        picture,
    };
    vec![stream(true), stream(false)]
}

/// A recording of `capacity` bytes of `streams`, seeking by the picture.
pub(super) fn recording(name: &str, capacity: u64) -> Recorder {
    record_in(&test_folder(name), capacity, streams(), 0).unwrap()
}

pub(super) fn packet(stream: usize, millis: i64, key: bool, data: &[u8]) -> Packet {
    let mut packet = Packet::copy(data);
    packet.set_stream(stream);
    packet.set_pts(Some(millis));
    packet.set_dts(Some(millis));
    packet.set_duration(40);
    if key {
        packet.set_flags(Flags::KEY);
    }
    packet
}

/// What a packet is, as read back.
pub(super) fn of(packet: &Packet) -> impl PartialEq + std::fmt::Debug + use<> {
    let sides: Vec<_> = ffmpeg_safe::packet_side_data(packet)
        .map(|(kind, bytes)| (kind, bytes.to_vec()))
        .collect();
    (
        packet.stream(),
        packet.pts(),
        packet.dts(),
        packet.duration(),
        packet.flags().bits(),
        packet.data().unwrap_or_default().to_vec(),
        sides,
    )
}

fn never() -> bool {
    false
}

/// `millis` in seconds, as a packet's time is.
fn ms(millis: i64) -> f64 {
    millis as f64 * (1.0 / 1000.0)
}

/// The keyframes kept: stream and time.
fn keys(recorder: &Recorder) -> Vec<(usize, f64)> {
    let kept = recorder.shift.kept.lock();
    kept.keys.iter().map(|key| (key.stream, key.time)).collect()
}

/// The time of the next packet `reader` reads, in milliseconds.
fn next_time(reader: &mut Reader) -> Option<i64> {
    reader.read().unwrap().pts()
}

#[test]
fn a_packet_reads_back_as_it_was_recorded() {
    let mut recorder = recording("timeshift-round-trip", CAPACITY);
    let mut reader = recorder.reader(never);
    let mut sided = packet(1, 120, true, b"sound");
    sided.set_dts(None);
    sided.set_flags(Flags::KEY | Flags::CORRUPT);
    assert!(ffmpeg_safe::add_packet_side_data(
        &mut sided,
        ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_SKIP_SAMPLES as u32,
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    ));
    assert!(ffmpeg_safe::add_packet_side_data(&mut sided, 1000, &[]));
    let mut timeless = packet(0, 0, false, b"");
    timeless.set_pts(None);
    timeless.set_dts(None);
    let packets = [packet(0, 40, true, b"picture"), sided, timeless];
    for packet in &packets {
        assert!(recorder.record(packet).unwrap());
    }
    for packet in &packets {
        assert_eq!(of(&reader.read().unwrap()), of(packet));
    }
    assert_eq!(recorder.waits(), 0, "each kept already");
}

#[test]
fn a_recording_bigger_than_four_gigabytes_keeps_what_it_records() {
    let mut recorder = recording("timeshift-big", 8 << 30);
    let mut reader = recorder.reader(never);
    let packet = packet(0, 40, true, b"picture");
    assert!(recorder.record(&packet).unwrap());
    assert_eq!(of(&reader.read().unwrap()), of(&packet));
}

#[test]
fn its_file_is_never_left_behind() {
    let folder = test_folder("timeshift-left");
    let _recorder = record_in(&folder, CAPACITY, streams(), 0).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[test]
fn a_packet_bigger_than_the_recording_is_left_out() {
    let mut recorder = recording("timeshift-bigger", 1000);
    let mut reader = recorder.reader(never);
    assert!(!recorder.record(&packet(0, 0, true, &[7; 957])).unwrap());
    let whole = packet(0, 40, true, &[7; 956]);
    assert!(recorder.record(&whole).unwrap(), "as big as it");
    assert_eq!(of(&reader.read().unwrap()), of(&whole));
}

#[test]
fn records_go_on_to_the_next_lap_where_they_dont_fit() {
    // Records of 94 bytes; 12 bytes left at the end of the first lap, then
    // 2, too few for a length.
    for capacity in [200, 190] {
        let mut recorder = recording("timeshift-laps", capacity);
        let mut reader = recorder.reader(never);
        for millis in (0..400).step_by(40) {
            assert!(recorder.record(&packet(0, millis, true, &[1; 50])).unwrap());
            assert_eq!(next_time(&mut reader), Some(millis), "of {capacity}");
        }
    }
}

#[test]
fn the_oldest_records_are_given_up_for_the_newest() {
    // Five records of 100 bytes.
    let mut recorder = recording("timeshift-given-up", 500);
    let mut reader = recorder.reader(never);
    for millis in (0..400).step_by(40) {
        let key = millis % 120 == 0;
        assert!(recorder.record(&packet(0, millis, key, &[1; 56])).unwrap());
    }
    assert_eq!(
        keys(&recorder),
        [(0, ms(240)), (0, ms(360))],
        "of those kept, 200 to 360"
    );
    assert_eq!(
        next_time(&mut reader),
        Some(240),
        "a read fallen behind goes on from the oldest keyframe"
    );
    assert_eq!(next_time(&mut reader), Some(280));
}

#[test]
fn a_reader_made_once_the_start_is_given_up_reads_from_the_oldest_keyframe() {
    let mut recorder = recording("timeshift-late-reader", 500);
    for millis in (0..400).step_by(40) {
        let key = millis % 120 == 0;
        assert!(recorder.record(&packet(0, millis, key, &[1; 56])).unwrap());
    }
    let mut reader = recorder.reader(never);
    assert_eq!(
        next_time(&mut reader),
        Some(240),
        "not the oldest record, at 200"
    );
}

#[test]
fn a_read_fallen_behind_goes_on_from_the_oldest_keyframe_of_the_stream_seeks_go_by() {
    // Five records of 100 bytes, the oldest kept keyframe a sound's.
    let mut recorder = recording("timeshift-behind-by", 500);
    let mut reader = recorder.reader(never);
    for millis in (0..400).step_by(40) {
        let (stream, key) = match millis {
            240 => (1, true),
            320 => (0, true),
            _ => (0, false),
        };
        assert!(
            recorder
                .record(&packet(stream, millis, key, &[1; 56]))
                .unwrap()
        );
    }
    assert_eq!(keys(&recorder), [(1, ms(240)), (0, ms(320))]);
    assert_eq!(next_time(&mut reader), Some(320));
}

#[test]
fn a_read_fallen_behind_with_no_keyframe_goes_on_from_the_oldest() {
    let mut recorder = recording("timeshift-behind", 300);
    let mut reader = recorder.reader(never);
    for millis in (0..400).step_by(40) {
        assert!(
            recorder
                .record(&packet(1, millis, false, &[1; 50]))
                .unwrap()
        );
    }
    assert_eq!(next_time(&mut reader), Some(280));
}

/// A picture's keyframes are kept a tenth of a second apart, a sound's a
/// second, either way in time; those nearer are passed over.
#[test]
fn a_pictures_keyframes_are_kept_a_tenth_of_a_second_apart_and_a_sounds_a_second() {
    let mut recorder = recording("timeshift-keys", CAPACITY);
    for (stream, millis, key) in [
        (0, 0, true),
        (0, 40, false),
        (0, 80, true),
        (0, 100, true),
        (0, 1, true),
        (0, 0, true),
        (1, 0, true),
        (1, 400, true),
        (1, 999, true),
        (1, 1000, true),
        (1, 1500, false),
        (1, 2100, true),
        (1, 1000, true),
        (1, 1, true),
        (1, 0, true),
        (2, 3000, true),
    ] {
        assert!(recorder.record(&packet(stream, millis, key, b"")).unwrap());
    }
    let mut timeless = packet(0, 0, true, b"");
    timeless.set_pts(None);
    timeless.set_dts(None);
    assert!(recorder.record(&timeless).unwrap());
    assert_eq!(
        keys(&recorder),
        [
            (0, ms(0)),
            (0, ms(100)),
            (0, ms(0)),
            (1, ms(0)),
            (1, ms(1000)),
            (1, ms(2100)),
            (1, ms(1000)),
            (1, ms(0))
        ]
    );
}

/// However many keyframes come, as many as are kept at most are, the
/// oldest given up for the newest: a seek before them all goes to the
/// oldest kept, one after to the one after.
#[test]
fn no_more_keyframes_are_kept_than_the_most_the_newest_first() {
    let mut recorder = recording("timeshift-most-keys", CAPACITY);
    let mut reader = recorder.reader(never);
    let count = MAX_KEYS as i64 * 3;
    for n in 0..count {
        assert!(recorder.record(&packet(0, n * 100, true, b"")).unwrap());
    }
    let kept = keys(&recorder);
    assert_eq!(kept.len(), MAX_KEYS);
    let newest: Vec<_> = (count - MAX_KEYS as i64..count)
        .map(|n| (0, ms(n * 100)))
        .collect();
    assert_eq!(kept, newest);
    reader.seek_before(0, None).unwrap();
    assert_eq!(
        next_time(&mut reader),
        Some((count - MAX_KEYS as i64) * 100)
    );
    reader.seek_after(SECOND * count / 10 - SECOND).unwrap();
    assert_eq!(next_time(&mut reader), Some(count * 100 - 1000));
}

/// A recording of a picture's keyframes at 0, 2 and 4 seconds, with
/// others between, and a sound's every half second.
fn keyframes(name: &str) -> (Recorder, Reader) {
    let mut recorder = recording(name, CAPACITY);
    let reader = recorder.reader(never);
    for millis in (0..=4000).step_by(500) {
        let picture = packet(0, millis, millis % 2000 == 0, b"picture");
        assert!(recorder.record(&picture).unwrap());
        assert!(recorder.record(&packet(1, millis, true, b"sound")).unwrap());
    }
    (recorder, reader)
}

const SECOND: i64 = AV_TIME_BASE as i64;

#[test]
fn a_seek_goes_to_the_keyframe_before_its_target() {
    let (_recorder, mut reader) = keyframes("timeshift-before");
    let mut landed = |target: i64, by: Option<usize>| {
        reader.seek_before(target, by).unwrap();
        let packet = reader.read().unwrap();
        (packet.stream(), packet.pts())
    };
    assert_eq!(landed(3 * SECOND, None), (0, Some(2000)));
    assert_eq!(landed(2 * SECOND, None), (0, Some(2000)), "on it");
    assert_eq!(landed(9 * SECOND, None), (0, Some(4000)));
    assert_eq!(
        landed(-SECOND, None),
        (0, Some(0)),
        "before all, the oldest"
    );
    assert_eq!(landed(3 * SECOND, Some(1)), (1, Some(3000)), "by the sound");
    assert_eq!(landed(3 * SECOND, Some(5)), (0, Some(0)), "by no stream");
}

#[test]
fn a_seek_goes_to_the_keyframe_after_its_target() {
    let (_recorder, mut reader) = keyframes("timeshift-after");
    reader.seek_after(SECOND).unwrap();
    assert_eq!(next_time(&mut reader), Some(2000));
    reader.seek_after(2 * SECOND).unwrap();
    assert_eq!(next_time(&mut reader), Some(2000), "on it");
    assert_eq!(reader.seek_after(5 * SECOND), Err(ffmpeg::Error::Eof));
    assert_eq!(next_time(&mut reader), Some(2000), "where it was");
}

#[test]
fn it_never_says_a_stream_ends() {
    let (_recorder, reader) = keyframes("timeshift-ends");
    assert!(!reader.ends_before(0, 0.0));
}

#[test]
fn going_live_goes_to_the_newest_keyframe() {
    let (mut recorder, mut reader) = keyframes("timeshift-live");
    let landing = reader.go_live(Some((0, 1.0 / 1000.0)), "test");
    assert_eq!(landing.keyframe, Some(4.0));
    let times: Vec<_> = landing
        .packets
        .iter()
        .map(|p| (p.stream(), p.pts()))
        .collect();
    assert_eq!(times, [(0, Some(4000))]);
    assert_eq!(next_time(&mut reader), Some(4000), "the sound's after it");

    let landing = reader.go_live(Some((1, 1.0 / 1000.0)), "test");
    assert_eq!(landing.keyframe, Some(4.0), "of the stream asked for");
    assert_eq!(landing.packets.len(), 1);

    let landing = reader.go_live(None, "test");
    assert!(landing.packets.is_empty() && landing.keyframe.is_none());
    assert!(recorder.record(&packet(1, 4500, true, b"")).unwrap());
    assert_eq!(next_time(&mut reader), Some(4500), "from its end");
}

/// Wait for a read of `recorder`'s recording to wait for more, after
/// `seen` waits.
fn waits_past(recorder: &Recorder, seen: u64) {
    crate::testing::until(|| recorder.waits() > seen);
}

#[test]
fn going_live_with_no_keyframe_of_the_stream_waits_for_its_next() {
    let mut recorder = recording("timeshift-live-later", CAPACITY);
    let mut reader = recorder.reader(never);
    assert!(recorder.record(&packet(1, 0, true, b"")).unwrap());
    let recording = thread::spawn(move || {
        waits_past(&recorder, 0);
        assert!(recorder.record(&packet(0, 40, false, b"")).unwrap());
        assert!(recorder.record(&packet(0, 80, true, b"")).unwrap());
        recorder
    });
    let landing = reader.go_live(Some((0, 1.0 / 1000.0)), "test");
    assert_eq!(landing.keyframe, Some(ms(80)));
    assert_eq!(landing.packets.len(), 2, "from where it was recording");
    drop(recording.join().unwrap());
}

#[test]
fn a_read_at_the_end_waits_for_more_till_it_ends() {
    let mut recorder = recording("timeshift-wait", CAPACITY);
    let mut reader = recorder.reader(never);
    let recording = thread::spawn(move || {
        waits_past(&recorder, 0);
        assert!(recorder.record(&packet(0, 0, true, b"")).unwrap());
        // Read, the next read waits.
        let seen = recorder.waits();
        waits_past(&recorder, seen);
        recorder.end(ffmpeg::Error::Bug);
    });
    assert_eq!(next_time(&mut reader), Some(0));
    assert_eq!(reader.read().err(), Some(ffmpeg::Error::Bug));
    recording.join().unwrap();
}

#[test]
fn a_recording_given_up_ends() {
    let recorder = recording("timeshift-dropped", CAPACITY);
    let mut reader = recorder.reader(never);
    drop(recorder);
    assert_eq!(reader.read().err(), Some(ffmpeg::Error::Eof));
}

#[test]
fn a_read_gives_up_as_it_is_told_to() {
    let mut recorder = recording("timeshift-stop", CAPACITY);
    let stop = Arc::new(AtomicBool::new(false));
    let mut reader = {
        let stop = stop.clone();
        recorder.reader(move || stop.load(Ordering::Relaxed))
    };
    assert!(recorder.record(&packet(0, 0, true, b"")).unwrap());
    stop.store(true, Ordering::Relaxed);
    assert_eq!(reader.read().err(), Some(ffmpeg::Error::Exit));
    stop.store(false, Ordering::Relaxed);
    assert_eq!(next_time(&mut reader), Some(0), "it was kept");
    let stop = Arc::new(AtomicBool::new(false));
    let mut waiting = {
        let stop = stop.clone();
        recorder.reader(move || stop.load(Ordering::Relaxed))
    };
    waiting.read().unwrap();
    let seen = recorder.waits();
    thread::scope(|scope| {
        scope.spawn(|| {
            waits_past(&recorder, seen);
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(waiting.read().err(), Some(ffmpeg::Error::Exit), "waiting");
    });
}

/// The stream made for the engine's tests, as a demuxer opens it, and its
/// streams as the recording keeps them.
fn stream() -> (Input, Vec<Stream>) {
    ffmpeg::init().unwrap();
    let input = ffmpeg_safe::input_file(&crate::testing::stream_media().join("stream.ts")).unwrap();
    let streams = input
        .streams()
        .map(|stream| Stream {
            time_base: f64::from(stream.time_base()),
            picture: stream.parameters().medium() == ffmpeg::media::Type::Video,
        })
        .collect();
    (input, streams)
}

#[test]
fn a_stream_is_recorded_whole_as_it_is_read() {
    let (input, streams) = stream();
    let mut recorder = record_in(&test_folder("timeshift-keep"), CAPACITY, streams, 0).unwrap();
    let mut reader = recorder.reader(never);
    keep(input, &mut recorder, never, "test");
    let (mut input, _) = stream();
    let mut count = 0;
    loop {
        let mut packet = Packet::empty();
        match packet.read(&mut input) {
            Ok(()) => assert_eq!(of(&reader.read().unwrap()), of(&packet)),
            Err(err) => {
                assert_eq!(err, ffmpeg::Error::Eof);
                break;
            }
        }
        count += 1;
    }
    assert!(count > 100, "{count} packets");
    assert_eq!(reader.read().err(), Some(ffmpeg::Error::Eof), "and its end");
}

#[test]
fn a_stream_nothing_reads_is_recorded_no_more() {
    let (input, streams) = stream();
    let mut recorder = record_in(&test_folder("timeshift-unread"), CAPACITY, streams, 0).unwrap();
    drop(recorder.reader(never));
    keep(input, &mut recorder, never, "test");
    let kept = recorder.shift.kept.lock();
    assert_eq!((kept.end, kept.ended), (0, None));
}

/// The first error reading a recording of a packet whose record has the
/// 4 bytes at `place` spoiled to `value`.
fn spoiled(place: u64, value: u32) -> Option<ffmpeg::Error> {
    let mut recorder = recording("timeshift-spoiled", CAPACITY);
    let mut reader = recorder.reader(never);
    let mut sided = packet(0, 0, true, b"abc");
    assert!(ffmpeg_safe::add_packet_side_data(&mut sided, 1000, &[1; 4]));
    assert!(recorder.record(&sided).unwrap());
    let shift = &recorder.shift;
    shift
        .file
        .write_all_at(&value.to_le_bytes(), place)
        .unwrap();
    reader.read().err()
}

#[test]
fn a_record_spoiled_is_no_packet() {
    let invalid = Some(ffmpeg::Error::InvalidData);
    // 44 bytes of header, 3 of data, 8 of a side data's header and 4 of it.
    assert_eq!(spoiled(0, 59), None, "as it was");
    assert_eq!(spoiled(0, 60), invalid, "longer than what's kept");
    assert_eq!(spoiled(0, 43), invalid, "shorter than a header");
    assert_eq!(spoiled(0, 50), invalid, "with part of a side data's header");
    assert_eq!(spoiled(36, 16), invalid, "more data than it is long");
    assert_eq!(spoiled(40, 2), invalid, "more side data than it has");
    assert_eq!(spoiled(51, 5), invalid, "a side data longer than it");

    // Records of 59 bytes, two to a lap, the 32 bytes after them too few
    // for the next, and for a header.
    let mut recorder = recording("timeshift-spoiled-lap", 150);
    let mut reader = recorder.reader(never);
    for millis in [0, 40] {
        assert!(
            recorder
                .record(&packet(0, millis, false, &[1; 15]))
                .unwrap()
        );
        assert_eq!(next_time(&mut reader), Some(millis));
    }
    assert!(recorder.record(&packet(0, 80, false, &[1; 15])).unwrap());
    let shift = &recorder.shift;
    shift.file.write_all_at(&7u32.to_le_bytes(), 118).unwrap();
    assert_eq!(reader.read().err(), invalid, "shorter than a header");
    shift.file.write_all_at(&60u32.to_le_bytes(), 118).unwrap();
    assert_eq!(reader.read().err(), invalid, "past the lap's end");
}

#[test]
fn a_record_overwritten_before_it_is_read_is_no_packet() {
    let mut recorder = recording("timeshift-overwritten", 200);
    let mut reader = recorder.reader(never);
    for millis in (0..400).step_by(40) {
        assert!(
            recorder
                .record(&packet(0, millis, false, &[1; 56]))
                .unwrap()
        );
    }
    let end = recorder.shift.kept.lock().end;
    assert!(matches!(reader.packet(0, end), Ok(None)));
    assert_eq!(reader.at, 0, "it reads on as it would");
}

/// Without a test's hooks, a recording keeps as many keyframes as the
/// app's does. A test's keeps its own few.
#[test]
fn without_a_tests_hooks_a_recording_keeps_as_many_keys_as_the_apps() {
    use super::Hooks;
    use super::hooks::Hooked;

    assert_eq!(<Unhooked as Hooks>::most_keys(), super::MAX_KEYS);
    assert_eq!(super::MAX_KEYS, 1 << 20);
    assert_eq!(Hooked::most_keys(), MAX_KEYS);
}

/// The times of the packets of `past`, in milliseconds.
fn times(past: &mut Past) -> Vec<i64> {
    std::iter::from_fn(|| past.read().unwrap())
        .map(|packet| packet.pts().unwrap())
        .collect()
}

#[test]
fn a_part_is_read_from_its_keyframe_to_where_the_recording_was() {
    let mut recorder = recording("timeshift-part", CAPACITY);
    let recording = recorder.recording(Vec::new());
    for millis in (0..1000).step_by(100) {
        let key = millis % 400 == 0;
        (recorder.record(&packet(0, millis, key, b"picture"))).unwrap();
    }
    let mut past = recording.past(0.5, 0.6).unwrap();
    // What comes later isn't waited for, nor read.
    recorder
        .record(&packet(0, 1000, false, b"picture"))
        .unwrap();
    assert_eq!(times(&mut past), [400, 500, 600, 700, 800, 900]);
    let mut whole = recording.past(-5.0, 0.6).unwrap();
    assert_eq!(times(&mut whole)[0], 0, "from its start");
}

#[test]
fn a_part_the_recording_gave_up_is_not_read() {
    // Five records of 100 bytes.
    let mut recorder = recording("timeshift-part-gone", 500);
    let recording = recorder.recording(Vec::new());
    let mut record = |millis| {
        let picture = packet(0, millis, true, &[1; 56]);
        assert!(recorder.record(&picture).unwrap());
    };
    (0..500).step_by(100).for_each(&mut record);
    let mut past = recording.past(0.0, 0.0).unwrap();
    assert_eq!(past.read().unwrap().unwrap().pts(), Some(0));
    (500..800).step_by(100).for_each(&mut record);
    assert_eq!(past.read().err(), Some(Unread::Overwritten), "as it's read");
    assert_eq!(recording.past(0.1, 0.2).err(), Some(Unread::Overwritten));
    // Its oldest is later than the keyframe asked for, but not than the part.
    let mut past = recording.past(0.1, 0.35).unwrap();
    assert_eq!(times(&mut past), [300, 400, 500, 600, 700]);
}

#[test]
fn a_part_ends_no_recording_and_keeps_none_going() {
    let mut recorder = recording("timeshift-part-over", CAPACITY);
    let recording = recorder.recording(Vec::new());
    recorder.record(&packet(0, 0, true, b"picture")).unwrap();
    assert!(recorder.unread(), "the recording alone");
    let mut past = recording.past(0.0, 0.0).unwrap();
    drop(recorder);
    assert_eq!(times(&mut past), [0], "what it began to read, it reads");
    drop(past);
    assert_eq!(recording.past(0.0, 0.0).err(), Some(Unread::Over));
}
