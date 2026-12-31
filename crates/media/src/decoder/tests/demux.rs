use super::hooks::{ReadHeld, SEEKS_FAIL, SeekHeld, Seeks};
use super::*;
use crate::player::Player;
use crate::source::Source;
use crate::testing::made::media;
use crate::testing::{changes, until, wait_for_change};
use crate::tests::{play_until, stepped_options};
use crate::time::Seconds;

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

/// Nothing queued yet of these queues, nor sought.
fn packets_of(video: Option<PacketQueue>, audio: Option<PacketQueue>) -> Packets {
    Packets {
        video,
        audio,
        ..Packets::new(0)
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

/// Wait for the demux thread of `demuxer` to wait for something to do,
/// having read all it may.
fn read_all(demuxer: &Demuxer) {
    until(|| demuxer.packets.lock().waiting.get() > 0);
}

/// How many packets the demux thread queues of sound that reads as
/// `reads`, by the time it's found the end.
fn queued_of(reads: Vec<Result<Packet, ffmpeg::Error>>) -> usize {
    let demuxer = demuxer_of(None, Some(PacketQueue::new(0, 1.0 / 1000.0)));
    thread::scope(|scope| {
        scope.spawn(|| demux(Reads(reads.into()), &demuxer, "test"));
        read_all(&demuxer);
        let mut packets = demuxer.packets.lock();
        assert_eq!(packets.reading, Reading::AtEnd, "it finds the end");
        packets.reading = Reading::Stopped;
        demuxer.wake.notify_all();
        packets
            .audio
            .as_ref()
            .map_or(0, |queue| queue.packets.len())
    })
}

/// A feed each read of which waits at a gate the test opens first.
struct Gated<'a>(Reads, &'a crate::testing::Gate);

impl Feed for Gated<'_> {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        self.1.pass();
        self.0.read()
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.0.seek_before(target, by)
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.0.seek_after(target)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        self.0.ends_before(index, seconds)
    }

    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing {
        self.0.go_live(first, name)
    }
}

#[test]
fn the_demux_thread_is_seen_waiting_once_it_has_read_what_it_may_not_as_it_reads_nor_once_woken() {
    let demuxer = demuxer_of(None, Some(PacketQueue::new(0, 1.0 / 1000.0)));
    let gate = crate::testing::Gate::default();
    let reads = Reads([Ok(packet(0, 0, 1)), Ok(packet(0, 1, 1))].into());
    thread::scope(|scope| {
        scope.spawn(|| demux(Gated(reads, &gate), &demuxer, "test"));
        gate.wait_reached(1);
        assert_eq!(demuxer.packets.lock().waiting.get(), 0, "reading");
        gate.open();
        read_all(&demuxer);
        let mut packets = demuxer.packets.lock();
        assert_eq!(packets.reading, Reading::AtEnd);
        assert_eq!(packets.audio.as_ref().unwrap().packets.len(), 2);
        packets.reading = Reading::Stopped;
        demuxer.wake.notify_all();
    });
    // Woken to stop.
    assert_eq!(demuxer.packets.lock().waiting.get(), 0, "stopped");
}

/// Having read as far ahead as it may, the demux thread rings the decode
/// thread, whose next packet of the stream none of which is queued comes
/// later: paused, it sleeps till rung to see that.
#[test]
fn having_read_as_far_ahead_as_it_may_the_demux_thread_rings_the_decode_thread() {
    let queue = |index| Some(PacketQueue::new(index, 1.0 / 1000.0));
    let demuxer = demuxer_of(queue(0), queue(1));
    demuxer.packets.lock().bytes = MAX_QUEUED_BYTES;
    let reads = (0..10).map(|frame| Ok(packet(1, frame * 40, 40)));
    let (rang, next) = thread::scope(|scope| {
        scope.spawn(|| demux(Reads(reads.collect()), &demuxer, "test"));
        read_all(&demuxer);
        let seen = (demuxer.shared.rang(), demuxer.pop(TrackKind::Video, 0));
        let mut packets = demuxer.packets.lock();
        packets.reading = Reading::Stopped;
        demuxer.wake.notify_all();
        seen
    });
    assert!(rang, "rung");
    assert!(matches!(next, Next::Later));
}

#[test]
fn what_cant_be_read_is_read_past_a_few_times_in_a_row_then_taken_as_the_end() {
    let read = |time| Ok(packet(0, time, 1));
    let damaged = |reads: u32| (0..reads).map(|_| Err(ffmpeg::Error::InvalidData));
    // Here and there, and as many in a row as it reads past.
    let reads = [read(0), Err(ffmpeg::Error::InvalidData), read(1)]
        .into_iter()
        .chain(damaged(MAX_DAMAGED))
        .chain([read(2)])
        .collect();
    assert_eq!(queued_of(reads), 3);
    // One more is the end.
    let reads = [read(0)]
        .into_iter()
        .chain(damaged(MAX_DAMAGED + 1))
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
    read(3, MAX_DELAYED_BYTES - 1);
    assert!(waits(-5.0));
    read(3, MAX_DELAYED_BYTES);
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
            read_all(&demuxer);
            let mut packets = demuxer.packets.lock();
            assert_eq!(packets.reading, Reading::On, "waits with more to read");
            packets.reading = Reading::Stopped;
            demuxer.wake.notify_all();
            packets.video.as_ref().unwrap().packets.len()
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
    let input = ffmpeg_safe::input_file(&crate::testing::stream_media().join("stream.ts")).unwrap();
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
    let start = read_to(|| ffmpeg_safe::read_packet(&mut fresh), picture, true)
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
        then: false,
        held: SeekHeld::default(),
        read_held: ReadHeld::default(),
        reads_left: None,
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
    // Gone back, it reads from there again, to the picture's keyframe:
    // here, to the end, for none.
    assert_eq!(
        landed_in(reads(), &[true, false, true], 10.0, forward, true),
        (None, vec![(1, 2000), (0, 2040)], Some(ffmpeg::Error::Eof))
    );
}

/// A file of `packets`, in their order, with times in milliseconds, that
/// seeks as FFmpeg seeks MPEG-TS, `keyed` false: to the picture's (stream
/// 0) last packet at or before the time asked for, a keyframe or not; or,
/// `keyed`, as it seeks MP4, to its last keyframe by then. Either way, to
/// the file's first packet for a time before them all. Its targets, in
/// milliseconds, are noted in `seeks`.
struct File {
    packets: Vec<Packet>,
    keyed: bool,
    at: usize,
    seeks: Vec<i64>,
}

impl Feed for File {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        let packet = self.packets.get(self.at).cloned();
        self.at += 1;
        packet.ok_or(ffmpeg::Error::Eof)
    }

    fn seek_before(&mut self, target: i64, _: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.seeks.push(target / 1000);
        let keyed = self.keyed;
        self.at = (self.packets.iter())
            .rposition(|packet| {
                packet.stream() == 0
                    && packet.dts().unwrap() * 1000 <= target
                    && (!keyed || packet.is_key())
            })
            .unwrap_or(0);
        Ok(())
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.seeks.push(target / 1000);
        let at = (self.packets.iter())
            .position(|packet| packet.stream() == 0 && packet.dts().unwrap() * 1000 >= target);
        self.at = at.ok_or(ffmpeg::Error::Eof)?;
        Ok(())
    }

    fn ends_before(&self, _: usize, _: f64) -> bool {
        false
    }

    fn go_live(&mut self, _: Option<(usize, f64)>, _: &str) -> Landing {
        Landing::default()
    }
}

/// A picture of 40 ms frames from `from` to before `to` ms, a keyframe
/// every `apart` ms from `from` on, with sound after each keyframe.
fn picture(from: i64, to: i64, apart: i64) -> Vec<Packet> {
    (from..to)
        .step_by(40)
        .flat_map(|time| match (time - from) % apart {
            0 => vec![key(packet(0, time, 40)), key(packet(1, time, 40))],
            _ => vec![packet(0, time, 40)],
        })
        .collect()
}

/// What's read of a `picture` from `start` with keyframes `apart`, as
/// (stream, time), from its frame at `from` ms to its frame at `to`.
fn read_from(from: i64, to: i64, start: i64, apart: i64) -> Vec<(usize, i64)> {
    let mut read: Vec<_> = (from..=to)
        .step_by(40)
        .flat_map(|time| match (time - start) % apart {
            0 => vec![(0, time), (1, time)],
            _ => vec![(0, time)],
        })
        .collect();
    read.pop_if(|&mut (stream, _)| stream == 1);
    read
}

/// Where a seek to `seconds`, as `mode` asks, lands in a `File` of
/// `packets`, `keyed` or not, its seeks going as `ok` says: the keyframe it
/// says, the packets read, as (stream, time), and the targets of the seeks
/// that went, in milliseconds.
fn landed_on(
    packets: Vec<Packet>,
    keyed: bool,
    ok: &[bool],
    seconds: f64,
    mode: SeekMode,
) -> (Option<f64>, Vec<(usize, i64)>, Vec<i64>) {
    let mut feed = Seeks {
        feed: File {
            packets,
            keyed,
            at: 0,
            seeks: Vec::new(),
        },
        ok: ok.iter().copied().collect(),
        then: false,
        held: SeekHeld::default(),
        read_held: ReadHeld::default(),
        reads_left: None,
    };
    let seek = Seek {
        target: (seconds * AV_TIME_BASE) as i64,
        serial: 1,
        mode,
    };
    let landing = land(&mut feed, seek, Some((0, 0.001)), Some((1, 0.001)), "test");
    let packets = (landing.packets.iter())
        .map(|packet| (packet.stream(), packet.pts().unwrap()))
        .collect();
    (landing.keyframe, packets, feed.feed.seeks)
}

/// Seeks that go, as many as it might make.
const GO: [bool; 16] = [true; 16];

/// A seek that lands where the picture has no keyframe, as in MPEG-TS,
/// goes back a second, then two, and so on, until the keyframe after
/// where it lands isn't past its target, to decode from there; one that
/// lands on a keyframe, as in MP4, reads just that.
#[test]
fn a_seek_landing_between_keyframes_goes_back_till_the_one_after_isnt_past_its_target() {
    let exact = SeekMode::Exact;
    let file = || picture(0, 6000, 1000);
    assert_eq!(
        landed_on(file(), true, &GO, 2.5, exact),
        (None, vec![(0, 2000)], vec![2500])
    );
    assert_eq!(
        landed_on(file(), false, &GO, 2.5, exact),
        (None, read_from(1480, 2000, 0, 1000), vec![2500, 1500])
    );
    // A scrub too.
    assert_eq!(
        landed_on(file(), false, &GO, 2.5, SeekMode::Scrub),
        (None, read_from(1480, 2000, 0, 1000), vec![2500, 1500])
    );
    // A keyframe as good as at the target, for times rounded, is at it.
    assert_eq!(landed_on(file(), false, &GO, 1.9995, exact).2, [1999]);
    // Keyframes two seconds apart, just before one, it goes back further.
    let (keyframe, read, seeks) = landed_on(picture(0, 8000, 2000), false, &GO, 3.99, exact);
    assert_eq!(keyframe, None);
    assert_eq!(read, read_from(1960, 2000, 0, 2000));
    assert_eq!(seeks, [3990, 2990, 1990]);
}

/// Near the end, past the last keyframe, the reading finds none before
/// the end, sound or not after the picture: it goes back to the one
/// before its target. Past where the picture ends, reading only sound to
/// the end, it doesn't go back for it.
#[test]
fn a_seek_past_the_last_keyframe_goes_back_to_it() {
    let mut file = picture(0, 4960, 1000);
    file.push(key(packet(1, 4920, 40)));
    assert_eq!(
        landed_on(file, false, &GO, 4.9, SeekMode::Exact),
        (None, read_from(3880, 4000, 0, 1000), vec![4900, 3900])
    );
    let sound = vec![key(packet(1, 4000, 40)), key(packet(1, 4040, 40))];
    assert_eq!(
        landed_in(sound, &[true; 9], 4.0, SeekMode::Exact, true),
        (None, vec![(1, 4000), (1, 4040)], Some(ffmpeg::Error::Eof))
    );
}

/// Skips find their keyframes so too: going back far, the one before the
/// target is said; going forward, the one after it, not the frame the
/// seek after it lands on.
#[test]
fn a_skip_lands_on_a_keyframe_either_way_where_seeks_land_between_them() {
    let file = || picture(0, 8000, 2000);
    let back = SeekMode::Skip { forward: false };
    let (keyframe, read, seeks) = landed_on(file(), false, &GO, 3.5, back);
    assert_eq!(keyframe, Some(2.0));
    assert_eq!(read, read_from(1480, 2000, 0, 2000));
    assert_eq!(seeks, [3500, 2500, 1500]);
    let forward = SeekMode::Skip { forward: true };
    assert_eq!(
        landed_on(file(), false, &GO, 3.5, forward),
        (
            Some(4.0),
            read_from(3520, 4000, 0, 2000),
            vec![3500, 2500, 1500, 3500]
        )
    );
}

/// A target before the picture's first keyframe goes back until it lands
/// on the same packet, the file's first, and decodes from there; one that
/// can't go back decodes on from what it read; and a picture with no
/// keyframes said goes back only so far, its reading ending each time.
#[test]
fn a_seek_goes_back_only_as_far_as_it_can() {
    let exact = SeekMode::Exact;
    let mut file = vec![packet(0, 0, 40), packet(0, 40, 40)];
    file.extend(picture(200, 4000, 1000));
    assert_eq!(
        landed_on(file.clone(), false, &GO, 0.1, exact),
        (
            None,
            vec![(0, 0), (0, 40), (0, 200)],
            vec![100, -900, -1900]
        )
    );
    assert_eq!(
        landed_on(file, false, &[true, false], 2.5, exact),
        (None, read_from(2480, 3200, 200, 1000), vec![2500])
    );
    let unkeyed: Vec<Packet> = (0..600)
        .map(|second| packet(0, second * 1000, 40))
        .collect();
    let (_, read, seeks) = landed_on(unkeyed, false, &GO, 599.5, exact);
    let back = [1, 2, 4, 8, 16, 32, 64, 128].map(|back| 599_500 - back * 1000);
    assert_eq!(seeks, [&[599_500][..], &back].concat());
    assert_eq!((read[0], read.last()), ((0, 471_000), Some(&(0, 599_000))));
}

/// What `player` shows once its picture is where its clock says and
/// `near` would have it: (picture, clock).
pub(super) fn showing(player: &mut Player, near: impl Fn(f64) -> bool) -> (f64, f64) {
    until(|| {
        player.tick();
        player.error().is_some()
            || (player.frame_pts())
                .is_some_and(|pts| near(pts) && (pts - player.position()).abs() < 0.05)
    });
    assert!(player.error().is_none(), "{:?}", player.error());
    (player.frame_pts().unwrap(), player.position())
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
    let (options, time) = stepped_options(false, false);
    let mut player = Player::open(Source::File(path), None, options);
    assert_eq!(showing(&mut player, |pts| pts == 0.0), (0.0, 0.0));

    player.seek(Seconds(5.0));
    let (picture, clock) = showing(&mut player, |pts| (pts - 5.0).abs() < 0.02);
    assert!(
        (picture - 5.0).abs() < 0.02 && (clock - 5.0).abs() < 0.02,
        "decoded on to 5 s: {picture} s shown at {clock} s"
    );

    player.seek(Seconds(1.0));
    let (picture, clock) = showing(&mut player, |pts| pts > 5.0);
    assert!(
        picture > 5.0 && (clock - picture).abs() < 0.05,
        "landed past where it was: {picture} s shown at {clock} s"
    );

    player.play();
    let by = Duration::from_millis(40);
    assert!(
        play_until(&mut player, &time, by, |player| player.has_played_out()),
        "played on to the end, at {} s",
        player.position()
    );
    assert!(player.position() > clock);
}

/// Three seconds of a picture (stream 0), 25 frames a second with a
/// keyframe each second, and its sound (stream 1) in packets of 20 ms, in
/// milliseconds, in the order of their times.
fn three_seconds() -> Vec<Packet> {
    let picture = (0..75).map(|frame| {
        let packet = packet(0, frame * 40, 40);
        if frame % 25 == 0 { key(packet) } else { packet }
    });
    let sound = (0..150).map(|n| packet(1, n * 20, 20));
    let mut packets: Vec<Packet> = picture.chain(sound).collect();
    packets.sort_by_key(|packet| (packet.pts(), packet.stream()));
    packets
}

/// The times of the packets queued for `kind`.
fn queued(demuxer: &Demuxer, kind: TrackKind) -> Vec<i64> {
    let mut packets = demuxer.packets.lock();
    (packets.queue(kind).as_ref()).map_or(Vec::new(), |q| {
        q.packets.iter().filter_map(Packet::pts).collect()
    })
}

/// Take `kind`'s packets to one at `to`, as its decoder would, waiting
/// for the demux thread to read them.
fn decode_to(demuxer: &Demuxer, kind: TrackKind, to: i64) {
    loop {
        let seen = changes();
        match demuxer.pop(kind, 0) {
            Next::Packet(packet) if packet.pts() >= Some(to) => return,
            Next::Packet(_) => {}
            Next::End => panic!("never read to {to}"),
            _ => wait_for_change(seen),
        }
    }
}

/// Stops a demux thread once dropped, as its test ends or fails.
struct Stops<'a>(&'a Demuxer);

impl Drop for Stops<'_> {
    fn drop(&mut self) {
        self.0.packets.lock().reading = Reading::Stopped;
        self.0.wake.notify_all();
    }
}

#[test]
fn a_rewind_reads_the_pictures_packets_again_from_its_keyframe_the_sound_read_on() {
    let ms = 1.0 / 1000.0;
    let demuxer = demuxer_of(Some(PacketQueue::new(0, ms)), Some(PacketQueue::new(1, ms)));
    thread::scope(|scope| {
        let file = File {
            packets: three_seconds(),
            keyed: true,
            at: 0,
            seeks: Vec::new(),
        };
        scope.spawn(|| demux(file, &demuxer, "test"));
        let _stops = Stops(&demuxer);
        // Played to 1.4 s, then resting: the picture's packets let go of,
        // the sound's read ahead.
        decode_to(&demuxer, TrackKind::Video, 1400);
        decode_to(&demuxer, TrackKind::Audio, 1400);
        demuxer.select(TrackKind::Video, None);
        // Its sound read ahead.
        until(|| queued(&demuxer, TrackKind::Audio).last() >= Some(&2400));
        let sound = queued(&demuxer, TrackKind::Audio);

        // Woken on from 1.6 s: back to the keyframe at 1 s for its picture.
        demuxer.rewind(PacketQueue::new(0, ms), 1_600_000);
        // Its packets read again.
        until(|| queued(&demuxer, TrackKind::Video).len() >= 25);
        let picture = queued(&demuxer, TrackKind::Video);
        let second: Vec<i64> = (25..50).map(|frame| frame * 40).collect();
        assert_eq!(picture[..25], second[..]);
        // The sound as it was, read on from where it was, none twice.
        let now = queued(&demuxer, TrackKind::Audio);
        assert_eq!(now[..sound.len()], sound[..]);
        assert!(now.windows(2).all(|two| two[1] == two[0] + 20), "{now:?}");
        assert_eq!(demuxer.packets.lock().serial, 0, "no seek");
    });
}

#[test]
fn a_rewind_asked_for_while_a_seek_is_on_its_way_is_left_to_it() {
    let demuxer = demuxer_of(None, Some(PacketQueue::new(1, 0.001)));
    demuxer.seek(Seek {
        target: 0,
        serial: 1,
        mode: SeekMode::Exact,
    });
    demuxer.rewind(PacketQueue::new(0, 0.001), 1_000_000);
    let packets = demuxer.packets.lock();
    assert_eq!(packets.rewind, None);
    assert!(packets.video.is_some(), "its packets read from the seek's");
}

#[test]
fn after_a_rewind_what_was_read_is_passed_over_till_a_seek() {
    let ms = 1.0 / 1000.0;
    let mut packets = packets_of(Some(PacketQueue::new(0, ms)), Some(PacketQueue::new(1, ms)));
    let sound = |packets: &Packets| packets.audio.as_ref().unwrap().packets.len();
    for time in [0, 20, 40] {
        packets.push(packet(1, time, 20));
    }
    packets.push(key(packet(0, 0, 40)));
    packets.rewound();
    // Read again: the sound's passed over, the picture's not.
    packets.push(packet(1, 20, 20));
    packets.push(packet(1, 40, 20));
    packets.push(key(packet(0, 0, 40)));
    assert_eq!(sound(&packets), 3);
    assert_eq!(packets.video.as_ref().unwrap().packets.len(), 2);
    packets.push(packet(1, 60, 20));
    packets.push(packet(1, 40, 20));
    assert_eq!(sound(&packets), 5, "past it, all");

    // Sought, nothing's been read.
    packets.rewound();
    packets.clear();
    packets.push(packet(1, 0, 20));
    assert_eq!(sound(&packets), 1);
}

/// The subtitles playing are kept as those that aren't: picked again, they
/// start with those from a little before the next packet to decode, however
/// often. Sought, none are left.
#[test]
fn the_subtitles_playing_are_kept_for_when_they_are_picked_again() {
    let queue = |index| PacketQueue::new(index, 1.0 / 1000.0);
    let demuxer = demuxer_of(Some(queue(0)), None);
    {
        let mut packets = demuxer.packets.lock();
        packets.subtitle = Some(queue(2));
        packets.spare = vec![queue(2), queue(3)];
        // Read on to 20 s, a line of each every 4 s.
        for time in (0..20_000).step_by(4_000) {
            for (stream, lasts) in [(0, 4_000), (2, 2_000), (3, 2_000)] {
                packets.push(packet(stream, time, lasts));
            }
        }
    }
    // The picture is decoded up to 16 s, and the lines playing all are.
    decode_to(&demuxer, TrackKind::Video, 12_000);
    decode_to(&demuxer, TrackKind::Subtitle, 16_000);
    for (stream, time) in [(0, 20_000), (2, 20_000), (3, 20_000)] {
        demuxer.packets.lock().push(packet(stream, time, 2_000));
    }
    let picked = |index| {
        demuxer.select(TrackKind::Subtitle, Some(queue(index)));
        queued(&demuxer, TrackKind::Subtitle)
    };
    // Those over 10 s before are gone: the one at 0, over at 2 s.
    let kept = [4_000, 8_000, 12_000, 16_000, 20_000];
    for _ in 0..2 {
        assert_eq!(picked(3), kept);
        assert_eq!(picked(2), kept, "though they were decoded");
    }
    demuxer.select(TrackKind::Subtitle, None);
    assert_eq!(picked(2), kept, "with none in between");

    demuxer.packets.lock().clear();
    assert_eq!(picked(3), Vec::<i64>::new());
    assert_eq!(picked(2), Vec::<i64>::new());
}

/// Packets kept don't count as read ahead: what's queued of the track
/// playing does, till it's decoded or another is picked.
#[test]
fn only_the_subtitles_queued_count_as_read_ahead() {
    let queue = |index| PacketQueue::new(index, 1.0 / 1000.0);
    let sized = |stream, time| {
        let mut packet = Packet::copy(&[0; 100]);
        packet.set_stream(stream);
        packet.set_pts(Some(time));
        packet
    };
    let demuxer = demuxer_of(None, None);
    let bytes = || demuxer.packets.lock().bytes;
    {
        let mut packets = demuxer.packets.lock();
        packets.subtitle = Some(queue(2));
        packets.spare = vec![queue(2), queue(3)];
        for stream in [2, 2, 3] {
            packets.push(sized(stream, 0));
        }
    }
    assert_eq!(bytes(), 200);
    decode_to(&demuxer, TrackKind::Subtitle, 0);
    decode_to(&demuxer, TrackKind::Subtitle, 0);
    assert_eq!(bytes(), 0);
    demuxer.select(TrackKind::Subtitle, Some(queue(3)));
    assert_eq!(bytes(), 100);
    demuxer.select(TrackKind::Subtitle, Some(queue(2)));
    assert_eq!(bytes(), 200);
    demuxer.select(TrackKind::Subtitle, None);
    assert_eq!(bytes(), 0);
}

/// A Matroska file of `packets`, in their order, with times in
/// milliseconds, its picture (stream 0) tagged as ending at `ends` s: it
/// seeks by the picture's cues, to the cluster of its keyframe, a sound
/// packet right before that in it, unless asked to by the sound's (stream 1),
/// noting each target in milliseconds and the stream it went by.
struct Tagged {
    packets: Vec<Packet>,
    ends: f64,
    at: usize,
    seeks: Vec<(i64, Option<usize>)>,
}

impl Feed for Tagged {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        let packet = self.packets.get(self.at).cloned();
        self.at += 1;
        packet.ok_or(ffmpeg::Error::Eof)
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.seeks.push((target / 1000, by));
        let stream = by.unwrap_or(0);
        self.at = (self.packets.iter())
            .rposition(|packet| {
                packet.stream() == stream
                    && packet.dts().unwrap() * 1000 <= target
                    && (stream != 0 || packet.is_key())
            })
            .unwrap_or(0);
        if stream == 0 && self.at > 0 && self.packets[self.at - 1].stream() == 1 {
            self.at -= 1;
        }
        Ok(())
    }

    fn seek_after(&mut self, _: i64) -> Result<(), ffmpeg::Error> {
        Err(ffmpeg::Error::Eof)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        index == 0 && self.ends < seconds
    }

    fn go_live(&mut self, _: Option<(usize, f64)>, _: &str) -> Landing {
        Landing::default()
    }
}

/// Seeks made, as (target in milliseconds, the stream gone by).
type Gone = Vec<(i64, Option<usize>)>;

/// Where an exact seek to `seconds` lands in a `Tagged` file of `packets`,
/// its picture ending at `ends` s: the packets read, as (stream, time), and
/// the seeks made.
fn landed_past(packets: Vec<Packet>, ends: f64, seconds: f64) -> (Vec<(usize, i64)>, Gone) {
    let mut feed = Tagged {
        packets,
        ends,
        at: 0,
        seeks: Vec::new(),
    };
    let seek = Seek {
        target: (seconds * AV_TIME_BASE) as i64,
        serial: 1,
        mode: SeekMode::Exact,
    };
    let landing = land(&mut feed, seek, Some((0, 0.001)), Some((1, 0.001)), "test");
    let packets = (landing.packets.iter())
        .map(|packet| (packet.stream(), packet.pts().unwrap()))
        .collect();
    (packets, feed.seeks)
}

/// A seek past where a Matroska file's picture ends goes by the picture's
/// cues, to its last keyframe, where the sound there comes after it, so
/// its last frame shows; by the sound's where the picture's packets come
/// after most of the sound, as ffmpeg lays a much shorter picture out.
#[test]
fn a_seek_past_where_the_picture_ends_goes_by_it_where_the_sound_follows_else_by_the_sound() {
    // A picture of 2 s, keyframes a second apart, the sound beside it and
    // on a second after.
    let mut beside = picture(0, 2000, 1000);
    beside.extend(
        (2000..3000)
            .step_by(40)
            .map(|time| key(packet(1, time, 40))),
    );
    let (read, seeks) = landed_past(beside, 2.0, 2.5);
    assert_eq!(seeks, [(2500, Some(0)), (2500, None)]);
    assert_eq!(read.first(), Some(&(0, 1000)), "{read:?}");

    // Sound to 2.8 s, then the picture of 1 s with the last of it.
    let mut after: Vec<Packet> = (0..2800)
        .step_by(40)
        .map(|time| key(packet(1, time, 40)))
        .collect();
    after.extend(
        picture(0, 1000, 1000)
            .into_iter()
            .filter(|p| p.stream() == 0),
    );
    after.extend(
        (2800..3000)
            .step_by(40)
            .map(|time| key(packet(1, time, 40))),
    );
    let (read, seeks) = landed_past(after, 1.0, 2.5);
    assert_eq!(seeks, [(2500, Some(0)), (2500, Some(1))]);
    assert_eq!(read.first(), Some(&(1, 2480)), "{read:?}");

    // The sound ended before the picture's last keyframe: by the picture.
    let mut short: Vec<Packet> = picture(0, 2000, 1000);
    short.retain(|packet| packet.stream() == 0 || packet.dts() == Some(0));
    let (read, seeks) = landed_past(short, 2.0, 2.5);
    assert_eq!(seeks, [(2500, Some(0)), (2500, None)]);
    assert_eq!(read.first(), Some(&(0, 1000)), "{read:?}");

    // Its cluster starting with the sound there, the sound after its
    // keyframe further on: by the picture.
    let mut cluster: Vec<Packet> = picture(0, 2000, 1000);
    cluster.retain(|packet| packet.stream() == 0);
    let at = (cluster.iter())
        .position(|p| p.dts() == Some(1000))
        .unwrap();
    cluster.insert(at, key(packet(1, 2480, 40)));
    cluster.extend(
        (2520..3000)
            .step_by(40)
            .map(|time| key(packet(1, time, 40))),
    );
    let (read, seeks) = landed_past(cluster, 2.0, 2.5);
    assert_eq!(seeks, [(2500, Some(0)), (2500, None)]);
    assert_eq!(read.first(), Some(&(1, 2480)), "{read:?}");

    // No sound among as many packets as are looked at after its last
    // keyframe, the file going on: by the sound.
    let mut long: Vec<Packet> = (0..24_000)
        .step_by(40)
        .map(|time| packet(0, time, 40))
        .collect();
    long[0] = key(packet(0, 0, 40));
    long.extend((0..26_000).step_by(40).map(|time| key(packet(1, time, 40))));
    let (_, seeks) = landed_past(long, 24.0, 25.0);
    assert_eq!(seeks, [(25_000, Some(0)), (25_000, Some(1))]);

    // No keyframe of the picture to seek to: by the sound, going back
    // from there for one as by any.
    let mut unkeyed: Vec<Packet> = picture(0, 2000, 1000);
    for packet in &mut unkeyed {
        packet.set_flags(ffmpeg::packet::Flags::empty());
    }
    let (_, seeks) = landed_past(unkeyed, 2.0, 2.5);
    assert_eq!(seeks[..2], [(2500, Some(0)), (2500, Some(1))]);

    // Before where the picture ends, by it alone, as always.
    let (_, seeks) = landed_past(picture(0, 2000, 1000), 2.0, 1.5);
    assert_eq!(seeks, [(1500, None)]);
}

/// The picture's queue of a packet each 40 ms to 600 ms, of 100 bytes,
/// keyframes at 0, 200 and 400 ms.
fn keyed_queue() -> PacketQueue {
    let mut queue = PacketQueue::new(0, 1.0 / 1000.0);
    for time in (0..600).step_by(40) {
        let mut packet = Packet::copy(&[0; 100]);
        packet.set_stream(0);
        packet.set_pts(Some(time));
        packet.set_dts(Some(time));
        packet.set_duration(40);
        queue
            .packets
            .push_back(if time % 200 == 0 { key(packet) } else { packet });
    }
    queue
}

/// A demuxer of `video`, its bytes counted, and the times of what it
/// queues, in milliseconds, with the bytes queued.
fn keyed_demuxer(video: PacketQueue) -> Demuxer {
    let demuxer = demuxer_of(Some(video), None);
    let mut packets = demuxer.packets.lock();
    packets.bytes = (packets.video.iter())
        .flat_map(|q| &q.packets)
        .map(Packet::size)
        .sum();
    drop(packets);
    demuxer
}

fn queued_times(demuxer: &Demuxer) -> (Vec<i64>, usize) {
    let packets = demuxer.packets.lock();
    let times = (packets.video.iter())
        .flat_map(|q| &q.packets)
        .map(|p| p.pts().unwrap());
    (times.collect(), packets.bytes)
}

#[test]
fn the_pictures_packets_before_the_last_keyframe_due_are_passed_over() {
    let all: Vec<i64> = (0..600).step_by(40).collect();
    let demuxer = keyed_demuxer(keyed_queue());
    // None due past the first.
    assert!(!demuxer.pass_to_keyframe(0, 0.199));
    assert_eq!(queued_times(&demuxer), (all.clone(), 1500));
    // Two due past the first: from the later one on.
    assert!(demuxer.pass_to_keyframe(0, 0.45));
    let from_400: Vec<i64> = (400..600).step_by(40).collect();
    assert_eq!(queued_times(&demuxer), (from_400.clone(), 500));
    // At it already, nothing more.
    assert!(!demuxer.pass_to_keyframe(0, 10.0));
    assert_eq!(queued_times(&demuxer), (from_400, 500));
    // Another seek's packets, the demux thread not there yet: nothing.
    let demuxer = keyed_demuxer(keyed_queue());
    assert!(!demuxer.pass_to_keyframe(1, 10.0));
    assert_eq!(queued_times(&demuxer), (all.clone(), 1500));
    // Another stream's packets in its queue, an enhancement layer's,
    // which can come before the keyframe's: nothing.
    let layered = keyed_queue().with_layer(1, Rational(1, 1000), Rational(1, 1000));
    let demuxer = keyed_demuxer(layered);
    assert!(!demuxer.pass_to_keyframe(0, 10.0));
    assert_eq!(queued_times(&demuxer), (all, 1500));
    // No picture: nothing.
    assert!(!demuxer_of(None, None).pass_to_keyframe(0, 10.0));
}

/// A track read to where its file says it ends makes the demuxer read on
/// for it no more, its queue empty: the picture's read no further ahead
/// than for sound that plays on, till a seek, after which it plays again.
/// Sound that plays on, its queue empty, has the picture read on for it.
/// Both read to their ends, the file's read on to its end.
#[test]
fn a_track_read_to_its_end_has_nothing_read_ahead_for_it() {
    let picture = || Some(PacketQueue::new(0, 1.0 / 1000.0));
    let ending = |end| Some(PacketQueue::new(0, 1.0 / 1000.0).ending_at(Some(end)));
    let sound = |end| Some(PacketQueue::new(1, 1.0 / 1000.0).ending_at(Some(end)));
    // Two seconds of sound, decoded, and the picture read two seconds on.
    let read = |packets: &mut Packets| {
        for frame in 0..50 {
            packets.push(packet(1, frame * 40, 40));
        }
        for frame in 0..100 {
            packets.push(packet(0, frame * 40, 40));
        }
        packets.audio.as_mut().unwrap().packets.clear();
    };
    let mut ended = packets_of(picture(), sound(2.0));
    read(&mut ended);
    assert!(!ended.wants_more(FILE_READ_AHEAD, 0.0), "the sound ended");
    let mut playing = packets_of(picture(), sound(60.0));
    read(&mut playing);
    assert!(
        playing.wants_more(FILE_READ_AHEAD, 0.0),
        "the sound starves"
    );
    // Its last packet a little short of the end, it's still to come.
    let mut short = packets_of(picture(), sound(2.1));
    read(&mut short);
    assert!(
        short.wants_more(FILE_READ_AHEAD, 0.0),
        "more of the sound to come"
    );
    let mut both = packets_of(ending(4.0), sound(2.0));
    read(&mut both);
    assert!(both.wants_more(FILE_READ_AHEAD, 0.0), "to the file's end");
    // Sought back, the sound's read again.
    ended.clear();
    ended.push(packet(0, 0, 40));
    ended.push(packet(0, 1000, 40));
    assert!(
        ended.wants_more(FILE_READ_AHEAD, 0.0),
        "the sound sought back"
    );
}

/// Where a track ends is read from its file: an MP4's from its track's
/// length, a Matroska file's from its `DURATION` tag.
#[test]
fn where_a_track_ends_is_read_from_its_file() {
    let args = |format: &'static str| {
        vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=1",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-f",
            format,
        ]
    };
    for (name, format) in [
        ("sound-ends-early.mp4", "mp4"),
        ("sound-ends-early.mkv", "matroska"),
    ] {
        let input = ffmpeg_safe::input_file(&media(name, &args(format))).unwrap();
        let ends: Vec<f64> = input.streams().map(|s| stream_end(&s).unwrap()).collect();
        assert!(
            (ends[0] - 4.0).abs() < 0.05,
            "{name}: the picture ends at {}",
            ends[0]
        );
        assert!(
            (ends[1] - 1.0).abs() < 0.05,
            "{name}: the sound ends at {}",
            ends[1]
        );
    }
}

/// A seek is on its way from when the demuxer is asked it, asked again
/// meanwhile or not, till its demux thread lands it, or fails to and lands
/// it as the end. Once the demuxer stops, none is, landed or not, and one
/// asked then is none.
#[test]
fn a_seek_is_on_its_way_till_it_lands_or_its_demuxer_stops() {
    let seek = |serial| Seek {
        target: 0,
        serial,
        mode: SeekMode::Exact,
    };
    for name in [String::from("test"), format!("{SEEKS_FAIL} test")] {
        let demuxer = demuxer_of(Some(PacketQueue::new(0, 1.0 / 1000.0)), None);
        let shared = Arc::clone(&demuxer.shared);
        thread::scope(|scope| {
            scope.spawn(|| demux(Reads(VecDeque::new()), &demuxer, &name));
            read_all(&demuxer);
            assert!(!demuxer.seeking(), "{name}: none asked");
            let held = Arc::new(crate::testing::Gate::default());
            shared.hold_seeking(Arc::clone(&held));
            demuxer.seek(seek(1));
            assert!(demuxer.seeking(), "{name}: asked");
            held.wait_reached(1);
            demuxer.seek(seek(2));
            held.open();
            until(|| !demuxer.seeking());
            assert_eq!(
                demuxer.packets.lock().serial,
                2,
                "{name}: the last one landed"
            );
            // Stopped with one held on its way, and asked one after.
            let held = Arc::new(crate::testing::Gate::default());
            shared.hold_seeking(Arc::clone(&held));
            demuxer.seek(seek(3));
            held.wait_reached(1);
            demuxer.stop();
            assert!(!demuxer.seeking(), "{name}: stopped");
            held.open();
        });
        assert!(!demuxer.seeking(), "{name}: landed once stopped");
        demuxer.seek(seek(4));
        assert!(!demuxer.seeking(), "{name}: asked once stopped");
    }
}

/// Its demux thread has work while a seek or a rewind is to be carried
/// out, or, reading a file, while there's room to read more: none once
/// it has read as far ahead as it may, or to the end, or once it stops.
/// A network stream's reading isn't work, as it can wait on the network
/// without end, but its seeks are.
#[test]
fn a_demux_thread_has_work_while_it_has_a_seek_or_room_to_read_a_file_on() {
    let seek = Seek {
        target: 0,
        serial: 1,
        mode: SeekMode::Exact,
    };
    let file = demuxer_of(Some(PacketQueue::new(0, 1.0 / 1000.0)), None);
    assert!(file.has_work(), "nothing read");
    // Two seconds of a picture: twice what a file is read ahead.
    for frame in 0..50 {
        file.packets.lock().read(packet(0, frame * 40, 40));
    }
    assert!(!file.has_work(), "read as far ahead as it may");
    for _ in 0..30 {
        assert!(matches!(file.pop(TrackKind::Video, 0), Next::Packet(_)));
    }
    assert!(file.has_work(), "room to read more");
    file.packets.lock().at_end();
    assert!(!file.has_work(), "read to its end");
    file.packets.lock().rewind = Some(0);
    assert!(file.has_work(), "a rewind");
    file.packets.lock().rewind = None;
    file.packets.lock().seek = Some(seek);
    assert!(file.has_work(), "a seek");
    file.packets.lock().reading = Reading::Stopped;
    assert!(!file.has_work(), "stopped");

    let stream = Demuxer {
        limits: STREAM_READ_AHEAD,
        ..demuxer_of(Some(PacketQueue::new(0, 1.0 / 1000.0)), None)
    };
    assert!(!stream.has_work(), "a network stream read on");
    stream.packets.lock().seek = Some(seek);
    assert!(stream.has_work(), "a network stream's seek");
}
