use super::*;
use crate::media::player::Player;
use crate::media::source::Source;
use crate::media::tests::made::media;
use crate::media::tests::{options, wait_until};

fn packet(stream: usize, time: i64, duration: i64) -> Packet {
    let mut packet = Packet::empty();
    packet.set_stream(stream);
    packet.set_pts(Some(time));
    packet.set_dts(Some(time));
    packet.set_duration(duration);
    packet
}

/// A feed that reads `0`, in turn, then the end.
struct Reads(VecDeque<Result<Packet, ffmpeg::Error>>);

impl Feed for Reads {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        self.0.pop_front().unwrap_or(Err(ffmpeg::Error::Eof))
    }

    fn seek_before(&mut self, _: i64, _: Option<usize>) -> Result<(), ffmpeg::Error> {
        Ok(())
    }

    fn seek_after(&mut self, _: i64) -> Result<(), ffmpeg::Error> {
        Ok(())
    }

    fn ends_before(&self, _: usize, _: f64) -> bool {
        false
    }

    fn go_live(&mut self, _: Option<(usize, f64)>, _: &str) -> Landing {
        Landing::default()
    }
}

/// `feed`, its seeks going as `ok` says, each in turn, then failing, as
/// FFmpeg's do in a file it can't seek in.
pub(super) struct Seeks<F> {
    pub(super) feed: F,
    pub(super) ok: VecDeque<bool>,
}

impl<F: Feed> Feed for Seeks<F> {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        self.feed.read()
    }

    fn seek_before(&mut self, _: i64, _: Option<usize>) -> Result<(), ffmpeg::Error> {
        if self.ok.pop_front().unwrap_or(false) {
            Ok(())
        } else {
            Err(ffmpeg::Error::Other {
                errno: ffmpeg::util::error::ENOSYS,
            })
        }
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.seek_before(target, None)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        self.feed.ends_before(index, seconds)
    }

    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing {
        self.feed.go_live(first, name)
    }
}

/// Nothing queued yet of these queues, nor sought.
fn packets_of(video: Option<PacketQueue>, audio: Option<PacketQueue>) -> Packets {
    Packets {
        video,
        audio,
        subtitle: None,
        spare: Vec::new(),
        cover_index: None,
        cover: None,
        cover_seen: false,
        bytes: 0,
        serial: 0,
        eof: false,
        seek: None,
        scrubbing: false,
        landed: None,
        stopped: false,
    }
}

/// A demuxer of these queues, reading ahead as for a file.
fn demuxer_of(video: Option<PacketQueue>, audio: Option<PacketQueue>) -> Demuxer {
    Demuxer {
        packets: Mutex::new(packets_of(video, audio)),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: Arc::new(Shared::new(None, 1.0)),
        publishes: true,
    }
}

/// How many packets the demux thread queues of sound that reads as
/// `reads`, by the time it's found the end.
fn queued_of(reads: Vec<Result<Packet, ffmpeg::Error>>) -> usize {
    let demuxer = demuxer_of(None, Some(PacketQueue::new(0, 1.0 / 1000.0)));
    thread::scope(|scope| {
        scope.spawn(|| demux(Reads(reads.into()), &demuxer, "test"));
        let ended = (0..500).any(|_| {
            thread::sleep(Duration::from_millis(10));
            demuxer.packets.lock().eof
        });
        let mut packets = demuxer.packets.lock();
        packets.stopped = true;
        demuxer.wake.notify_all();
        assert!(ended, "it finds the end");
        packets
            .audio
            .as_ref()
            .map_or(0, |queue| queue.packets.len())
    })
}

#[test]
fn what_cant_be_read_is_read_past_a_few_times_in_a_row_then_taken_as_the_end() {
    let read = |time| Ok(packet(0, time, 1));
    let damaged = |reads: u32| (0..reads).map(|_| Err(ffmpeg::Error::InvalidData));
    // Here and there, and as many in a row as it reads past.
    let reads = [read(0), Err(ffmpeg::Error::InvalidData), read(1)]
        .into_iter()
        .chain(damaged(MOST_DAMAGED))
        .chain([read(2)])
        .collect();
    assert_eq!(queued_of(reads), 3);
    // One more is the end.
    let reads = [read(0)]
        .into_iter()
        .chain(damaged(MOST_DAMAGED + 1))
        .chain([read(1)])
        .collect();
    assert_eq!(queued_of(reads), 1);
    // As is any other error.
    let failed = Err(ffmpeg::Error::Other { errno: libc::EIO });
    assert_eq!(queued_of(vec![read(0), failed, read(1)]), 1);
}

/// While the sound starves, the picture is read as far ahead of it as
/// the sound's moved from it, either way, and a second more, past the
/// most a badly interleaved file's read ahead, up to the most for that;
/// the sound waits for it, not ended. Not moved, or the picture as far
/// ahead as that, the sound's next is later.
#[test]
fn the_picture_is_read_ahead_as_far_as_the_sound_is_moved_from_it() {
    let queue = |index| Some(PacketQueue::new(index, 1.0 / 1000.0));
    let mut demuxer = demuxer_of(queue(0), queue(1));
    demuxer.shared = Arc::new(Shared::new(Some(48_000), 1.0));
    // The picture read three seconds ahead, as many bytes as a badly
    // interleaved file's read ahead at most.
    let read = |seconds: i64, bytes| {
        let mut packets = demuxer.packets.lock();
        packets.clear();
        for frame in 0..=seconds * 25 {
            packets.push(packet(0, frame * 40, 40));
        }
        packets.bytes = bytes;
    };
    let waits = |delay: f32| {
        demuxer.shared.audio().unwrap().delay.store(delay);
        let reads_on = demuxer
            .packets
            .lock()
            .wants_more(FILE_READ_AHEAD, delay.into());
        let waits = matches!(demuxer.pop(TrackKind::Audio, 0), Next::Wait);
        assert_eq!(reads_on, waits, "{delay}");
        waits
    };
    read(3, MAX_QUEUED_BYTES);
    assert!(!waits(0.0), "not moved");
    assert!(waits(-5.0), "the sound ahead");
    assert!(waits(5.0), "the sound behind");
    assert!(waits(-2.1));
    assert!(!waits(-1.9), "as far ahead as it's moved, and a second");
    assert!(!waits(1.9));

    read(6, MAX_QUEUED_BYTES);
    assert!(!waits(-5.0), "as far ahead as the furthest");
    read(3, MOST_DELAYED_BYTES - 1);
    assert!(waits(-5.0));
    read(3, MOST_DELAYED_BYTES);
    assert!(!waits(-5.0), "the most bytes for it");
    read(3, 0);
    assert!(waits(0.0), "fewer bytes than a badly interleaved file's");
    read(0, MAX_QUEUED_BYTES);
    assert!(!waits(0.0), "not moved, however little's read");

    // The sound not starving, nothing more's read for it.
    read(3, MAX_QUEUED_BYTES);
    let mut packets = demuxer.packets.lock();
    packets.push(packet(1, 0, 40));
    assert!(!packets.wants_more(FILE_READ_AHEAD, -5.0));
}

/// The demux thread reads the picture as far ahead as the sound's moved
/// from it while the sound starves, and no further; not moved, it reads
/// no further than a badly interleaved file's read ahead.
#[test]
fn the_demux_thread_reads_as_far_ahead_as_the_sound_is_moved() {
    let read = |delay: f32| {
        let queue = |index| Some(PacketQueue::new(index, 1.0 / 1000.0));
        let mut demuxer = demuxer_of(queue(0), queue(1));
        demuxer.shared = Arc::new(Shared::new(Some(48_000), 1.0));
        demuxer.shared.audio().unwrap().delay.store(delay);
        demuxer.packets.lock().bytes = MAX_QUEUED_BYTES;
        let reads = (0..500).map(|frame| Ok(packet(0, frame * 40, 40)));
        thread::scope(|scope| {
            scope.spawn(|| demux(Reads(reads.collect()), &demuxer, "test"));
            let mut queued = 0;
            for _ in 0..50 {
                thread::sleep(Duration::from_millis(10));
                queued = demuxer.packets.lock().video.as_ref().unwrap().packets.len();
            }
            let mut packets = demuxer.packets.lock();
            packets.stopped = true;
            demuxer.wake.notify_all();
            queued
        })
    };
    assert_eq!(read(0.0), 0, "not moved");
    assert_eq!(read(-2.0), 76, "three seconds of it, and a frame");
}

#[test]
fn a_scrub_reads_ahead_for_its_picture_alone() {
    let queue = |index| Some(PacketQueue::new(index, 1.0 / 1000.0));
    let demuxer = demuxer_of(queue(0), queue(1));
    // Sought, a second of the picture read, and no sound.
    let read = |mode| {
        demuxer.seek(Seek {
            target: 0,
            serial: 1,
            mode,
        });
        let mut packets = demuxer.packets.lock();
        packets.seek = None;
        assert!(packets.wants_more(FILE_READ_AHEAD, 0.0), "the picture");
        packets.push(packet(0, 0, 40));
        packets.push(packet(0, 1000, 40));
        packets.wants_more(FILE_READ_AHEAD, 0.0)
    };
    assert!(!read(SeekMode::Scrub), "the sound, dropped as it comes");
    assert!(read(SeekMode::Exact), "the sound, played");
    assert!(read(SeekMode::Skip { forward: true }));
    assert!(!read(SeekMode::Scrub));
}

#[test]
fn timestamps_at_the_ends_of_what_they_can_be_are_no_trouble() {
    let mut queue = PacketQueue::new(0, 1.0 / 1000.0);
    queue.packets.push_back(packet(0, i64::MIN + 1, 0));
    queue.packets.push_back(packet(0, i64::MAX - 1, 100));
    assert!(queue.span() > 0.0, "the first to the last");
    queue.keep_from(0.0, 10);
    assert_eq!(queue.packets.len(), 1, "the one ending before is gone");
    queue.keep_from(f64::MAX, 10);
    assert!(queue.packets.is_empty(), "and the last, ending before then");
}

#[test]
fn an_enhancement_layers_packets_come_with_the_videos_in_its_time_base() {
    let video = PacketQueue::new(0, 1.0 / 90_000.0).with_layer(
        2,
        Rational::new(1, 1000),
        Rational::new(1, 90_000),
    );
    let mut packets = packets_of(Some(video), None);
    assert!(packets.push(packet(0, 9000, 3750)), "the first, waited for");
    assert!(!packets.push(packet(2, 100, 42)));
    assert!(!packets.push(packet(1, 100, 42)), "nobody's");
    let queue = packets.video.as_ref().unwrap();
    assert_eq!(queue.packets.len(), 2);
    let layer = &queue.packets[1];
    assert_eq!(layer.stream(), 2, "still its own, to be told apart");
    assert_eq!((layer.pts(), layer.dts()), (Some(9000), Some(9000)));
    assert_eq!(layer.duration(), 3780);
    assert_eq!(queue.packets[0].pts(), Some(9000), "the video's as it was");
}

#[test]
fn reads_a_length_as_matroska_tags_it() {
    assert_eq!(length_in_seconds("00:00:01.000000000"), Some(1.0));
    assert_eq!(length_in_seconds("01:02:03.500000000"), Some(3723.5));
    assert_eq!(length_in_seconds(" 00:05:00.021 "), Some(300.021));
    for wrong in [
        "",
        "1.5",
        "00:01",
        "00:00:01:00",
        "00:00:-1",
        "00:00:inf",
        "a:00:01",
        "00:b:01",
    ] {
        assert_eq!(length_in_seconds(wrong), None, "{wrong}");
    }
}

/// The stream made for the engine's tests, as a demuxer opens it, and its
/// picture: (index, time base).
fn stream() -> (Input, (usize, f64)) {
    ffmpeg::init().unwrap();
    let input =
        ffmpeg_safe::input_file(&crate::media::tests::stream_media().join("stream.ts")).unwrap();
    let video = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let picture = (video.index(), f64::from(video.time_base()));
    (input, picture)
}

/// Read `count` packets of `input`; the time of the last of `stream`'s.
fn read_on(input: &mut Input, stream: (usize, f64), count: usize) -> f64 {
    let mut last = None;
    for _ in 0..count {
        let mut packet = Packet::empty();
        packet.read(input).unwrap();
        if packet.stream() == stream.0 {
            last = packet_time(&packet, stream.1);
        }
    }
    last.unwrap()
}

#[test]
fn a_live_stream_goes_on_from_its_first_keyframe_opened_again() {
    let (mut input, picture) = stream();
    let read = read_on(&mut input, picture, 200);
    let mut fresh = stream().0;
    let start = read_to(|| next_packet(&mut fresh), picture, true)
        .keyframe
        .unwrap();
    assert!(read > start + 1.0, "read on from {start} to {read}");
    let landing = go_live(&mut input, || Ok(stream().0), Some(picture), "test");
    assert_eq!(
        landing.keyframe,
        Some(start),
        "where the input opened again is"
    );
    let last = landing.packets.last().unwrap();
    assert!(last.stream() == picture.0 && last.is_key());
    assert!(
        read_on(&mut input, picture, 20) < read,
        "and it reads on from there"
    );
}

#[test]
fn a_live_stream_that_wont_open_again_as_it_was_reads_on_where_it_was() {
    let audio_only = || {
        ffmpeg_safe::input_file(&crate::testing::fixture("tone.m4a")).map_err(anyhow::Error::from)
    };
    for reopen in [&audio_only as &dyn Fn() -> anyhow::Result<Input>, &|| {
        Err(anyhow::anyhow!("gone"))
    }] {
        let (mut input, picture) = stream();
        let read = read_on(&mut input, picture, 200);
        let landing = go_live(&mut input, reopen, Some(picture), "test");
        let keyframe = landing.keyframe.unwrap();
        assert!(
            keyframe > read,
            "its next keyframe, {keyframe}, after {read}"
        );
    }
}

/// `packet`, a keyframe.
fn key(mut packet: Packet) -> Packet {
    packet.set_flags(ffmpeg::packet::Flags::KEY);
    packet
}

/// Where a seek to `seconds`, as `mode` asks, lands in a feed of `reads`,
/// its seeks going as `ok` says, with a picture (stream 0) or not and
/// sound (stream 1), each in milliseconds: the keyframe it says, the
/// packets read, as (stream, time), and what stopped the reading.
fn landed_in(
    reads: Vec<Packet>,
    ok: &[bool],
    seconds: f64,
    mode: SeekMode,
    picture: bool,
) -> (Option<f64>, Vec<(usize, i64)>, Option<ffmpeg::Error>) {
    let mut feed = Seeks {
        feed: Reads(reads.into_iter().map(Ok).collect()),
        ok: ok.iter().copied().collect(),
    };
    let seek = Seek {
        target: (seconds * AV_TIME_BASE) as i64,
        serial: 1,
        mode,
    };
    let video = picture.then_some((0, 0.001));
    let landing = land(&mut feed, seek, video, Some((1, 0.001)), "test");
    let packets = landing
        .packets
        .iter()
        .map(|packet| (packet.stream(), packet.pts().unwrap()))
        .collect();
    (landing.keyframe, packets, landing.error)
}

/// A seek that fails leaves the reading where it was, a second ahead of
/// what's shown; it goes on from there, to its first keyframe: a target
/// before that lands on it, saying so, so that the clock says what the
/// picture shows; one past it, or on it, is decoded on to.
#[test]
fn a_seek_that_fails_goes_on_from_where_the_reading_is() {
    let reads = || {
        vec![
            key(packet(1, 2980, 20)),
            packet(0, 3000, 40),
            key(packet(0, 4000, 40)),
            key(packet(1, 4000, 20)),
        ]
    };
    let read = vec![(1, 2980), (0, 3000), (0, 4000)];
    for mode in [
        SeekMode::Exact,
        SeekMode::Scrub,
        SeekMode::Skip { forward: false },
    ] {
        assert_eq!(
            landed_in(reads(), &[], 1.0, mode, true),
            (Some(4.0), read.clone(), None),
            "{mode:?}"
        );
    }
    for (seconds, mode) in [
        (4.0, SeekMode::Exact),
        (6.0, SeekMode::Exact),
        (6.0, SeekMode::Skip { forward: true }),
    ] {
        assert_eq!(
            landed_in(reads(), &[], seconds, mode, true),
            (None, read.clone(), None),
            "{seconds} s, {mode:?}"
        );
    }
    // Sound alone goes by the sound.
    assert_eq!(
        landed_in(reads(), &[], 1.0, SeekMode::Exact, false),
        (Some(2.98), vec![(1, 2980)], None)
    );
    // Read to the end already, it finds the end.
    assert_eq!(
        landed_in(Vec::new(), &[], 1.0, SeekMode::Exact, true),
        (None, Vec::new(), Some(ffmpeg::Error::Eof))
    );
}

/// A skip forward far past the keyframe before its target, with no
/// keyframe after it, goes back to the one before, to decode up to the
/// target; going back failing, it decodes on from the keyframe it read,
/// the reading just past it.
#[test]
fn a_skip_that_cant_go_back_after_looking_past_its_target_decodes_on_from_the_keyframe_read() {
    let reads = || {
        vec![
            key(packet(0, 2000, 40)),
            key(packet(1, 2000, 20)),
            packet(0, 2040, 40),
        ]
    };
    let forward = SeekMode::Skip { forward: true };
    assert_eq!(
        landed_in(reads(), &[true, false, false], 10.0, forward, true),
        (None, vec![(0, 2000)], None)
    );
    // Gone back, it reads from there again.
    assert_eq!(
        landed_in(reads(), &[true, false, true], 10.0, forward, true),
        (None, Vec::new(), None)
    );
}

/// What `player` shows once its picture is where its clock says and
/// `near` would have it: (picture, clock).
fn showing(player: &mut Player, near: impl Fn(f64) -> bool) -> (f64, f64) {
    wait_until(Duration::from_secs(5), || {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| near(pts) && (pts - player.position()).abs() < 0.05)
    });
    (player.frame_pts().unwrap_or(f64::NAN), player.position())
}

/// A player whose seeks fail, as in a file FFmpeg can't seek in: one
/// forward is decoded on to; one back lands where the reading is, its
/// clock saying what its picture shows, and it plays on from there to the
/// end.
#[test]
fn a_player_whose_seeks_fail_shows_where_it_is_and_plays_on() {
    let path = media(
        &format!("{SEEKS_FAIL}/{SEEKS_FAIL}.mkv"),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=25:duration=8",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=8",
            "-c:v",
            "libx264",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
    );
    let mut player = Player::open(Source::File(path), None, options(false, false));
    assert_eq!(showing(&mut player, |pts| pts == 0.0), (0.0, 0.0));

    player.seek(5.0);
    let (picture, clock) = showing(&mut player, |pts| (pts - 5.0).abs() < 0.02);
    assert!(
        (picture - 5.0).abs() < 0.02 && (clock - 5.0).abs() < 0.02,
        "decoded on to 5 s: {picture} s shown at {clock} s"
    );

    player.seek(1.0);
    let (picture, clock) = showing(&mut player, |pts| pts > 5.0);
    assert!(
        picture > 5.0 && (clock - picture).abs() < 0.05,
        "landed past where it was: {picture} s shown at {clock} s"
    );

    player.play();
    assert!(
        wait_until(Duration::from_secs(5), || {
            player.tick();
            player.has_played_out()
        }),
        "played on to the end, at {} s",
        player.position()
    );
    assert!(player.position() > clock);
}
