use super::*;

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

/// How many packets the demux thread queues of sound that reads as
/// `reads`, by the time it's found the end.
fn queued_of(reads: Vec<Result<Packet, ffmpeg::Error>>) -> usize {
    let demuxer = Demuxer {
        packets: Mutex::new(Packets {
            video: None,
            audio: Some(PacketQueue::new(0, 1.0 / 1000.0)),
            subtitle: None,
            spare: Vec::new(),
            cover_index: None,
            cover: None,
            cover_seen: false,
            bytes: 0,
            serial: 0,
            eof: false,
            seek: None,
            landed: None,
            stopped: false,
        }),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: Arc::new(Shared::new(None, 1.0)),
    };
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
    let mut packets = Packets {
        video: Some(video),
        audio: None,
        subtitle: None,
        spare: Vec::new(),
        cover_index: None,
        cover: None,
        cover_seen: false,
        bytes: 0,
        serial: 0,
        eof: false,
        seek: None,
        landed: None,
        stopped: false,
    };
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
        ffmpeg_safe::input_file(&crate::ui::testing::fixture("tone.m4a"))
            .map_err(anyhow::Error::from)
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
