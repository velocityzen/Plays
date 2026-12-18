use super::*;
use crate::testing::{Cast, ignored};

/// H.264 at 1280x710 and 23.976 fps, AAC in stereo, and text subtitles.
const FILE: &str = "embeddedmov_textexcerpt.mp4";

/// HEVC of open GOPs, its keyframes CRAs: copied, its third segment
/// starts at one with pictures after it that show before it.
const OPEN_GOPS: &str = "Neon Genesis Evangelion 01.mkv";

/// A frame of it, in seconds.
const FRAME: f64 = 1001.0 / 24000.0;

/// What's decoded, kept.
#[derive(Default)]
struct Kept {
    /// Each picture's time and size.
    pictures: Vec<(f64, u32, u32)>,
    /// Each picture's version.
    versions: Vec<Option<usize>>,
    sounds: Vec<Sound>,
    /// What it was told is decoded, each time.
    streams: Vec<Streams>,
}

impl Out for Kept {
    fn picture(&mut self, picture: Picture) -> bool {
        assert_eq!(
            picture.bgra.len(),
            (picture.width * picture.height * 4) as usize
        );
        self.pictures
            .push((picture.time, picture.width, picture.height));
        self.versions.push(picture.version);
        true
    }

    fn sound(&mut self, sound: Sound) -> bool {
        assert_eq!(sound.rate, 48_000);
        self.sounds.push(sound);
        true
    }

    fn streams(&mut self, streams: Streams) {
        self.streams.push(streams);
    }
}

/// Its versions, the smallest picture first.
fn by_size(cast: &Cast) -> Vec<usize> {
    let mut versions: Vec<usize> = (0..cast.master.versions.len()).collect();
    versions.sort_by_key(|&version| cast.master.versions[version].resolution);
    versions
}

impl Kept {
    fn times(&self) -> Vec<f64> {
        self.pictures.iter().map(|&(time, ..)| time).collect()
    }
}

/// Each picture a frame after the one before.
fn in_order(times: &[f64]) {
    for pair in times.windows(2) {
        let step = pair[1] - pair[0];
        assert!(step > 0.0 && step < 1.5 * FRAME, "{pair:?}");
    }
}

/// Each sound where the one before ends.
fn sound_in_order(sounds: &[Sound]) {
    for pair in sounds.windows(2) {
        let gap = pair[1].time - pair[0].end();
        assert!(
            gap.abs() < 0.005,
            "{} after {}",
            pair[1].time,
            pair[0].end()
        );
    }
}

/// Segments decode to pictures and sound in order, from the start to
/// their end, what the video holds back at one's end coming out with the
/// next.
#[test]
fn segments_decode_to_pictures_in_order() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    let original = *by_size(&cast).last().unwrap();
    let segments = cast.segments(original, 0..3);
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    for segment in &segments[..2] {
        assert!(decoding.segment(segment, None, &mut kept));
    }
    let held = kept.times().len();
    let end = segments[1].end();
    // Not the last, whose sound runs on past its video.
    let sound_end = kept.sounds.last().unwrap().end();
    assert!((sound_end - end).abs() < 0.1, "{sound_end} for {end}");
    assert!(decoding.segment(&segments[2], None, &mut kept));
    assert!(decoding.skipped().is_empty());
    let times = kept.times();
    assert!(times[0].abs() < FRAME / 2.0, "{}", times[0]);
    in_order(&times);
    let ended = times.iter().filter(|&&time| time < end).count();
    assert!(
        ended > held,
        "{ended} came by its end, {held} before the next"
    );
    assert!(end - times[ended - 1] < 1.5 * FRAME);
    assert!(
        kept.pictures
            .iter()
            .all(|&(_, width, height)| (width, height) == (1280, 710))
    );
    assert!(
        kept.versions
            .iter()
            .all(|&version| version == Some(original))
    );
    // Told once, as its decoders open.
    let [streams] = kept.streams.as_slice() else {
        panic!("{:?}", kept.streams);
    };
    let video = streams.video.as_ref().unwrap();
    assert_eq!(
        (video.codec.as_str(), video.size),
        ("h264", Some((1280, 710)))
    );
    assert!((video.frame_rate.unwrap() - 24_000.0 / 1001.0).abs() < 1e-3);
    let sound = streams.sound.as_ref().unwrap();
    assert_eq!((sound.codec.as_str(), sound.channels), ("aac", 2));
    assert_eq!(decoding.streams(), *streams);
    // Its sound starts 83 ms before its video.
    assert!(kept.sounds[0].time.abs() < 0.1, "{}", kept.sounds[0].time);
    sound_in_order(&kept.sounds);
}

/// Decoding from where a seek goes gives no picture before it.
#[test]
fn a_segment_decoded_from_within_starts_there() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    let segment = cast.segments(0, 1..2).remove(0);
    let from = segment.start + 2.0;
    let mut kept = Kept::default();
    assert!(Decoding::new(48_000).segment(&segment, Some(from), &mut kept));
    let times = kept.times();
    assert!((times[0] - from).abs() < FRAME, "{} for {from}", times[0]);
    in_order(&times);
    assert!(kept.sounds.iter().all(|sound| sound.end() > from));
}

/// A move between versions keeps time: no gap, no jump, though the
/// pictures change size.
#[test]
fn a_move_between_versions_keeps_time() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    if !stream_server::testing::encodes_here(stream_server::VideoCodec::H264, false) {
        return;
    }
    let cast = Cast::of(path, None);
    let sizes = by_size(&cast);
    assert!(sizes.len() > 1, "no lighter version");
    let light = cast.segments(sizes[0], 0..1);
    let heavy = cast.segments(*sizes.last().unwrap(), 1..2);
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    for segment in light.iter().chain(&heavy) {
        assert!(decoding.segment(segment, None, &mut kept));
    }
    assert!(decoding.skipped().is_empty());
    in_order(&kept.times());
    sound_in_order(&kept.sounds);
    let moved = heavy[0].start;
    let before = kept
        .pictures
        .iter()
        .rfind(|picture| picture.0 < moved)
        .unwrap();
    let after = kept
        .pictures
        .iter()
        .find(|picture| picture.0 >= moved)
        .unwrap();
    assert!(after.0 - moved < FRAME, "{} at {moved}", after.0);
    assert!(before.1 < after.1, "{before:?} then {after:?}");
}

/// Copied video of open GOPs, whose segments start at keyframes with
/// pictures after them that show before them, plays where its playlist
/// places it: started at such a keyframe, from there; played on into it,
/// those pictures too, with no gap and no jump.
#[test]
fn copied_open_gops_play_where_their_playlist_places_them() {
    let Some(path) = ignored(OPEN_GOPS) else {
        return;
    };
    let cast = Cast::of(path, None);
    let copied = *by_size(&cast).last().unwrap();
    // The second starts at such a keyframe.
    let segments = cast.segments(copied, 2..4);
    let start = segments[1].start;
    let mut kept = Kept::default();
    assert!(Decoding::new(48_000).segment(&segments[1], Some(start), &mut kept));
    let first = kept.times()[0];
    assert!((first - start).abs() < FRAME / 2.0, "{first} for {start}");
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    for segment in &segments {
        assert!(decoding.segment(segment, None, &mut kept));
    }
    assert!(decoding.skipped().is_empty());
    in_order(&kept.times());
}

/// The last segment of a stream gives all its pictures, as the file it's
/// of does: none is held back for a next.
#[test]
fn the_last_segment_gives_all_its_pictures() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path.clone(), None);
    let original = *by_size(&cast).last().unwrap();
    let segments = cast.segments(original, 0..usize::MAX);
    assert!(segments.last().unwrap().last);
    assert!(segments.iter().rev().skip(1).all(|segment| !segment.last));
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    for segment in &segments {
        assert!(decoding.segment(segment, None, &mut kept));
    }
    ffmpeg_safe::init().unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let mut file = Kept::default();
    assert_eq!(
        Decoding::new(48_000).file(&mut input, 0.0, &mut file),
        Ok(true)
    );
    let (times, whole) = (kept.times(), file.times());
    assert_eq!(times.len(), whole.len());
    let (last, whole_last) = (times.last().unwrap(), whole.last().unwrap());
    assert!((last - whole_last).abs() < 1e-3, "{last} for {whole_last}");
}

/// A segment whose times don't follow on from the one before, as from a
/// server that started its times again, starts afresh where its playlist
/// places it.
#[test]
fn a_segment_whose_times_do_not_follow_on_starts_afresh() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    let first = cast.segments(0, 0..1).remove(0);
    let again = Segment {
        name: "again.m4s".into(),
        start: first.end(),
        init: first.init.clone(),
        bytes: first.bytes.clone(),
        ..first
    };
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    assert!(decoding.segment(&first, None, &mut kept));
    assert!(decoding.segment(&again, None, &mut kept));
    let times = kept.times();
    in_order(&times);
    let after = times
        .iter()
        .find(|&&time| time >= again.start - FRAME)
        .unwrap();
    assert!(
        (after - again.start).abs() < FRAME / 2.0,
        "{after} for {}",
        again.start
    );
}

/// A segment that doesn't decode is skipped and listed, and the next
/// plays from its start.
#[test]
fn a_segment_that_does_not_decode_is_skipped_and_listed() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    let mut segments = cast.segments(0, 0..3);
    segments[1].bytes = b"not a segment ".repeat(1000);
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    for segment in &segments {
        assert!(decoding.segment(segment, None, &mut kept));
    }
    let skipped: Vec<&str> = decoding
        .skipped()
        .iter()
        .map(|skipped| skipped.name.as_str())
        .collect();
    assert_eq!(skipped, [segments[1].name.as_str()]);
    assert!(!decoding.skipped()[0].why.is_empty());
    let times = kept.times();
    let (start, end) = (segments[1].start, segments[1].end());
    assert!(times.iter().all(|&time| time < start || time >= end - 1e-3));
    let next = times.iter().find(|&&time| time >= end - 1e-3).unwrap();
    assert!((next - end).abs() < FRAME / 2.0, "{next} for {end}");
    assert!(times.iter().any(|&time| time < start));
}

/// A segment with neither video nor sound is skipped, as is one with no
/// bytes at all.
#[test]
fn what_is_not_media_is_skipped() {
    let segment = |name: &str, bytes: Vec<u8>| Segment {
        name: name.into(),
        version: 0,
        start: 0.0,
        duration: 6.0,
        init: None,
        bytes,
        last: false,
    };
    let mut decoding = Decoding::new(48_000);
    let mut kept = Kept::default();
    assert!(decoding.segment(&segment("0.m4s", Vec::new()), None, &mut kept));
    assert!(decoding.segment(&segment("1.ts", vec![0x47; 188 * 20]), None, &mut kept));
    let names: Vec<&str> = decoding
        .skipped()
        .iter()
        .map(|skipped| skipped.name.as_str())
        .collect();
    assert_eq!(names, ["1.ts", "0.m4s"]);
    assert!(kept.pictures.is_empty() && kept.sounds.is_empty());
}

/// The sound of what Plays casts, AC-3 and E-AC-3 in 5.1 or stereo, and
/// AAC at 44.1 kHz, is decoded to stereo at the speaker's rate, in time,
/// and not silent.
#[test]
fn sound_is_decoded_to_stereo_at_the_speakers_rate() {
    // Each file, and its sound's codec, channels and rate.
    let files = [
        ("Neon Genesis Evangelion 01.mkv", "ac3", 6, 48_000),
        ("Mystery Box Dolby Vision Profile 5.mp4", "eac3", 2, 48_000),
        ("DVprofile10.mkv", "eac3", 6, 48_000),
        ("4K60p.mov", "aac", 2, 44_100),
    ];
    for (name, codec, channels, rate) in files {
        let Some(path) = ignored(name) else {
            continue;
        };
        ffmpeg_safe::init().unwrap();
        let mut input = ffmpeg_safe::input_file(&path).unwrap();
        let (index, audio) = {
            let stream = input.streams().best(media::Type::Audio).unwrap();
            (stream.index(), open_audio(&stream).unwrap())
        };
        let said = &audio.said;
        assert_eq!(
            (said.codec.as_str(), said.channels, said.rate),
            (codec, channels, rate),
            "{name}"
        );
        let mut decoding = Decoding::new(48_000);
        decoding.audio = Some(audio);
        let mut kept = Kept::default();
        let mut gave = false;
        for (stream, packet) in input.packets() {
            if stream.index() != index {
                continue;
            }
            assert!(decoding.decode(&packet, 0.0, f64::NEG_INFINITY, &mut kept, &mut gave));
            if kept.sounds.last().is_some_and(|sound| sound.end() > 5.0) {
                break;
            }
        }
        assert!(gave, "{name}");
        sound_in_order(&kept.sounds);
        let first = kept.sounds[0].time;
        let last = kept.sounds.last().unwrap().end();
        let frames: usize = kept.sounds.iter().map(Sound::frames).sum();
        let timed = (last - first) * 48_000.0;
        assert!(
            (frames as f64 - timed).abs() < 48.0,
            "{name}: {frames} for {timed}"
        );
        let loudest = kept
            .sounds
            .iter()
            .flat_map(|sound| sound.samples.iter())
            .fold(0.0f32, |loudest, sample| loudest.max(sample.abs()));
        assert!(loudest > 0.01 && loudest <= 1.0, "{name}: {loudest}");
    }
}

/// Each picture's time as it's given, and how far the sound given before
/// it goes.
#[derive(Default)]
struct Order {
    pictures: Vec<(f64, f64)>,
    sound: f64,
}

impl Out for Order {
    fn picture(&mut self, picture: Picture) -> bool {
        self.pictures.push((picture.time, self.sound));
        true
    }

    fn sound(&mut self, sound: Sound) -> bool {
        self.sound = self.sound.max(sound.end());
        true
    }

    fn streams(&mut self, _: Streams) {}
}

#[test]
fn the_sound_of_each_picture_is_given_with_it() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    for version in by_size(&cast) {
        let mut decoding = Decoding::new(48_000);
        let mut order = Order::default();
        for segment in &cast.segments(version, 0..2) {
            assert!(decoding.segment(segment, None, &mut order));
        }
        with_its_sound(&order, &format!("version {version}"));
    }
}

/// Whether the sound of each picture in `order` was given with it: no
/// more than a few frames behind, as the video decoder holds some back.
fn with_its_sound(order: &Order, what: &str) {
    assert!(order.pictures.len() > 100, "{what}");
    for &(time, sound) in &order.pictures {
        assert!(sound >= time - 3.0 * FRAME, "{what}: {time} with {sound}");
    }
}

#[test]
fn the_sound_of_each_picture_of_a_file_is_given_with_it() {
    let Some(path) = ignored(FILE) else {
        return;
    };
    let cast = Cast::of(path, None);
    let original = *by_size(&cast).last().unwrap();
    // A segment of Plays', its video a second ahead of its sound.
    let segment = cast.segments(original, 0..1).remove(0);
    let io = StreamIo::from_read_seek(Cursor::new(segment.whole())).unwrap();
    let mut input = format::input_from_stream(io, None, None).unwrap();
    let mut order = Order::default();
    let read = Decoding::new(48_000).file(&mut input, 0.0, &mut order);
    assert_eq!(read, Ok(true));
    with_its_sound(&order, "the file");
}

/// A packet of stream `index`, decoded at `dts` in its time base.
fn packet(index: usize, dts: Option<i64>) -> Packet {
    let mut packet = Packet::new(1);
    packet.set_stream(index);
    packet.set_dts(dts);
    packet.set_pts(dts);
    packet
}

/// Held, in milliseconds: video as stream 0, sound as 1.
fn in_time() -> InTime {
    let held = |index| Held {
        index,
        time_base: 1e-3,
        last: f64::NEG_INFINITY,
        packets: VecDeque::new(),
    };
    InTime {
        streams: vec![held(0), held(1)],
    }
}

/// What `in_time` gives, each packet's stream and time, `all` read or not.
fn given(in_time: &mut InTime, all: bool) -> Vec<(usize, Option<i64>)> {
    std::iter::from_fn(|| in_time.next(all))
        .map(|packet| (packet.stream(), packet.dts()))
        .collect()
}

#[test]
fn packets_read_ahead_are_given_in_the_order_they_play() {
    let mut in_time = in_time();
    for dts in [1000, 1040, 1080] {
        in_time.put(packet(0, Some(dts)));
    }
    // Only video held: sound read next may play before it.
    assert_eq!(given(&mut in_time, false), []);
    for dts in [0, 1020, 1060, 2000] {
        in_time.put(packet(1, Some(dts)));
    }
    assert_eq!(
        given(&mut in_time, false),
        [
            (1, Some(0)),
            (0, Some(1000)),
            (1, Some(1020)),
            (0, Some(1040)),
            (1, Some(1060)),
            (0, Some(1080)),
        ]
    );
    // What's left once all is read.
    assert_eq!(given(&mut in_time, true), [(1, Some(2000))]);
    assert_eq!(given(&mut in_time, true), []);
}

#[test]
fn a_stream_that_pauses_holds_the_other_no_more_than_its_spread() {
    let mut in_time = in_time();
    in_time.put(packet(1, Some(0)));
    in_time.put(packet(0, Some(0)));
    assert_eq!(given(&mut in_time, false), [(0, Some(0))]);
    // No sound for a while: video is held till it's more than `SPREAD`
    // ahead.
    let spread = (SPREAD * 1000.0) as i64;
    in_time.put(packet(0, Some(1000)));
    assert_eq!(given(&mut in_time, false), [(1, Some(0))]);
    in_time.put(packet(0, Some(1000 + spread)));
    assert_eq!(given(&mut in_time, false), []);
    in_time.put(packet(0, Some(1000 + spread + 1)));
    assert_eq!(given(&mut in_time, false), [(0, Some(1000))]);
}

#[test]
fn a_packet_with_no_time_goes_where_the_one_before_it_went() {
    let mut in_time = in_time();
    in_time.put(packet(0, Some(500)));
    in_time.put(packet(0, None));
    in_time.put(packet(1, Some(400)));
    in_time.put(packet(1, Some(600)));
    // Of no stream decoded: never given.
    in_time.put(packet(2, Some(0)));
    assert_eq!(
        given(&mut in_time, true),
        [(1, Some(400)), (0, Some(500)), (0, None), (1, Some(600))]
    );
}
