use hegel::TestCase;
use hegel::generators as gs;

use super::hooks::MOST_KEYS;
use super::tests::{CAPACITY, of, recording};
use super::*;

/// A packet of a stream, the recording's or not, of any times, flags and
/// data up to `most` bytes, with side data of up to three kinds.
fn any_packet(tc: &TestCase, most: usize) -> Packet {
    let data = tc.draw(gs::vecs(gs::integers::<u8>()).max_size(most));
    let mut packet = Packet::copy(&data);
    packet.set_stream(tc.draw(gs::integers::<usize>().max_value(2)));
    for set in [Packet::set_pts, Packet::set_dts] {
        let time = tc
            .draw(gs::booleans())
            .then(|| tc.draw(gs::integers::<i64>()));
        set(&mut packet, time);
    }
    packet.set_duration(tc.draw(gs::integers::<i64>()));
    packet.set_flags(Flags::from_bits_truncate(tc.draw(gs::integers::<i32>())));
    let sides = tc.draw(gs::vecs(gs::vecs(gs::integers::<u8>()).max_size(16)).max_size(3));
    for (kind, bytes) in (1000..).zip(&sides) {
        assert!(ffmpeg_safe::add_packet_side_data(&mut packet, kind, bytes));
    }
    packet
}

/// How long `packet`'s record is.
fn length(packet: &Packet) -> u64 {
    let sides: usize = ffmpeg_safe::packet_side_data(packet)
        .map(|(_, bytes)| SIDE_HEADER + bytes.len())
        .sum();
    (HEADER + packet.size() + sides) as u64
}

#[hegel::test]
fn any_packet_kept_reads_back_as_it_was(tc: TestCase) {
    let capacity = tc.draw(
        gs::integers::<u64>()
            .min_value(HEADER as u64)
            .max_value(1024),
    );
    let mut recorder = recording("timeshift-any", capacity);
    let mut reader = recorder.reader(|| false);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        let packet = any_packet(&tc, capacity as usize);
        let kept = recorder.record(&packet).unwrap();
        assert_eq!(kept, length(&packet) <= capacity);
        if kept {
            assert_eq!(of(&reader.read().unwrap()), of(&packet));
        }
    }
}

/// What `reader` reads till the recording's end.
fn read_out(reader: &mut Reader) -> Vec<Packet> {
    let mut read = Vec::new();
    loop {
        match reader.read() {
            Ok(packet) => read.push(packet),
            Err(err) => {
                assert_eq!(err, ffmpeg::Error::Eof);
                return read;
            }
        }
    }
}

#[hegel::test]
fn what_is_kept_is_the_newest_and_no_more_than_fits(tc: TestCase) {
    let capacity = tc.draw(
        gs::integers::<u64>()
            .min_value(HEADER as u64)
            .max_value(1024),
    );
    let mut recorder = recording("timeshift-newest", capacity);
    let mut recorded = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        let packet = any_packet(&tc, capacity as usize / 2);
        if recorder.record(&packet).unwrap() {
            recorded.push(packet);
        }
    }
    let mut reader = recorder.reader(|| false);
    drop(recorder);
    let read: Vec<_> = read_out(&mut reader).iter().map(of).collect();
    assert_eq!(read.is_empty(), recorded.is_empty());
    let newest = &recorded[recorded.len() - read.len()..];
    assert_eq!(read, newest.iter().map(of).collect::<Vec<_>>());
    assert!(newest.iter().map(length).sum::<u64>() <= capacity);
}

#[hegel::test]
fn of_packets_alike_as_many_are_kept_as_a_lap_holds(tc: TestCase) {
    let capacity = tc.draw(
        gs::integers::<u64>()
            .min_value(HEADER as u64)
            .max_value(1024),
    );
    let size = tc.draw(gs::integers::<usize>().max_value(capacity as usize - HEADER));
    let count = tc.draw(gs::integers::<usize>().max_value(40));
    let mut recorder = recording("timeshift-alike", capacity);
    for millis in (0..).take(count) {
        let packet = tests::packet(1, millis, false, &vec![1; size]);
        assert!(recorder.record(&packet).unwrap());
    }
    let mut reader = recorder.reader(|| false);
    drop(recorder);
    let read: Vec<_> = read_out(&mut reader).iter().map(Packet::pts).collect();
    let held = (capacity / (HEADER + size) as u64) as i64;
    let first = (count as i64 - held).max(0);
    assert_eq!(read, (first..count as i64).map(Some).collect::<Vec<_>>());
}

#[hegel::test]
fn each_keyframe_kept_is_where_it_was_recorded(tc: TestCase) {
    let capacity = tc.draw(
        gs::integers::<u64>()
            .min_value(HEADER as u64)
            .max_value(1024),
    );
    let mut recorder = recording("timeshift-keys-kept", capacity);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        let mut packet = any_packet(&tc, 64);
        if tc.draw(gs::booleans()) {
            packet.set_flags(packet.flags() | Flags::KEY);
        }
        recorder.record(&packet).unwrap();
    }
    let keys: Vec<Key> = recorder.shift.kept.lock().keys.iter().copied().collect();
    let mut reader = recorder.reader(|| false);
    drop(recorder);
    let time = |packet: &Packet| packet_time(packet, 1.0 / 1000.0);
    assert!(keys.len() <= MOST_KEYS, "{} kept", keys.len());
    let of_stream = |stream| keys.iter().filter(move |key| key.stream == stream);
    for (stream, spacing) in [(0, PICTURE_KEY_SPACING), (1, KEY_SPACING)] {
        let times: Vec<_> = of_stream(stream).map(|key| key.time).collect();
        for pair in times.windows(2) {
            let apart = (pair[1] - pair[0]).abs();
            assert!(apart >= spacing - TIME_SLACK, "{stream}: {pair:?}");
        }
    }
    assert!(keys.is_sorted_by_key(|key| key.at));
    for key in &keys {
        reader.at = key.at;
        let packet = reader.read().unwrap();
        assert!(packet.is_key());
        assert_eq!(packet.stream(), key.stream);
        assert_eq!(time(&packet).map(f64::to_bits), Some(key.time.to_bits()));
    }
}

#[hegel::test]
fn a_seek_lands_on_the_last_keyframe_before_it(tc: TestCase) {
    let mut recorder = recording("timeshift-seek", CAPACITY);
    // The keyframes kept, by stream: the picture's a tenth of a second from
    // the last kept, the sound's a second, as many as are kept at most in
    // all.
    let mut kept = std::collections::VecDeque::new();
    let mut last: [Option<i64>; 2] = [None; 2];
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(30)) {
        let stream = tc.draw(gs::integers::<usize>().max_value(1));
        let millis = tc.draw(gs::integers::<i64>().min_value(-100_000).max_value(100_000));
        let key = tc.draw(gs::booleans());
        assert!(
            recorder
                .record(&tests::packet(stream, millis, key, b""))
                .unwrap()
        );
        let spacing = [100, 1000][stream];
        if key && last[stream].is_none_or(|last| (millis - last).abs() >= spacing) {
            last[stream] = Some(millis);
            if kept.len() == MOST_KEYS {
                kept.pop_front();
            }
            kept.push_back((stream, millis));
        }
    }
    let mut reader = recorder.reader(|| false);
    // Seeks go by the picture unless told otherwise.
    let by = tc.draw(gs::optional(gs::integers::<usize>().max_value(1)));
    let times: Vec<i64> = kept
        .iter()
        .filter(|&&(stream, _)| stream == by.unwrap_or(0))
        .map(|&(_, millis)| millis)
        .collect();
    let target = tc.draw(gs::integers::<i64>().min_value(-200_000).max_value(200_000));
    reader.seek_before(target * 1000, by).unwrap();
    let seconds = (target * 1000) as f64 / AV_TIME_BASE;
    let wanted = times
        .iter()
        .rev()
        .find(|&&millis| millis as f64 * (1.0 / 1000.0) <= seconds)
        .or(times.first());
    if let Some(&wanted) = wanted {
        let packet = reader.read().unwrap();
        assert_eq!(
            (packet.stream(), packet.pts()),
            (by.unwrap_or(0), Some(wanted))
        );
    } else {
        assert_eq!(reader.at, 0, "with none, from the start");
    }
}
