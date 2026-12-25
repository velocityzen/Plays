use hegel::generators as gs;
use hegel::{Generator, TestCase};

use super::tests::packet;
use super::*;

const VIDEO: usize = 0;
const SOUND: usize = 1;

/// Pictures in the order they're decoded, by the order they show in, and
/// whether each may be a keyframe: each shown after some decoded after it,
/// `reordered` at most, one of them the middle one where it's two.
#[hegel::composite]
fn pictures(tc: &TestCase, reordered: usize) -> Vec<(usize, bool)> {
    let groups = tc.draw(gs::integers::<usize>().min_value(1).max_value(20));
    let mut pictures = vec![(0, true)];
    let mut shown = 0;
    for _ in 0..groups {
        let long = tc.draw(gs::integers::<usize>().min_value(1).max_value(6));
        let (first, last) = (shown + 1, shown + long);
        pictures.push((last, tc.draw(gs::booleans())));
        let middle = (reordered == 2 && long > 2).then_some(first + (long - 1) / 2);
        pictures.extend(middle.map(|middle| (middle, false)));
        pictures.extend(
            (first..last)
                .filter(|n| Some(*n) != middle)
                .map(|n| (n, false)),
        );
        shown = last;
    }
    pictures
}

/// When FFmpeg has pictures shown at `shows` decoded, reading from the first:
/// each as the first of those it has is shown, `reordered` and it; none
/// before it has as many.
fn as_ffmpeg_has_them(shows: &[i64], reordered: usize) -> Vec<Option<i64>> {
    let mut latest: Vec<i64> = Vec::new();
    (shows.iter())
        .map(|shows| {
            latest.push(*shows);
            latest.sort_unstable();
            if latest.len() > reordered + 1 {
                latest.remove(0);
            }
            (latest.len() > reordered).then(|| latest[0])
        })
        .collect()
}

/// Wherever reading starts, at the first keyframe or another, each picture
/// is decoded when it is read from the start, after the one before it, and
/// no later than it shows; the sound between them stays where it was, as it
/// was.
#[hegel::test(test_cases = 300)]
fn pictures_are_decoded_at_the_same_times_wherever_reading_starts(tc: TestCase) {
    let reordered = tc.draw(gs::integers::<usize>().min_value(1).max_value(2));
    let frame = tc.draw(gs::integers::<i64>().min_value(1).max_value(5000));
    let origin = tc.draw(gs::integers::<i64>().min_value(0).max_value(1 << 32));
    let pictures = tc.draw(pictures(reordered));
    let shows: Vec<i64> = (pictures.iter())
        .map(|(shown, _)| origin + *shown as i64 * frame)
        .collect();
    // The order they show in, `reordered` pictures late.
    let decoded = |n: usize| origin + (n as i64 - reordered as i64) * frame;
    let keys: Vec<usize> = (0..pictures.len()).filter(|n| pictures[*n].1).collect();
    let from = tc.draw(gs::sampled_from(keys));
    let mut known = as_ffmpeg_has_them(&shows[from..], reordered);
    if reordered == 1 && tc.draw(gs::booleans()) {
        // As it has MPEG-2's.
        known[0] = Some(shows[from]);
    }
    let mut times = DecodeTimes::new(VIDEO, reordered, Some(frame));
    let (mut read, mut passed) = (Vec::new(), Vec::new());
    for (n, known) in (from..).zip(known) {
        for _ in 0..tc.draw(gs::integers::<usize>().max_value(3)) {
            let at = tc.draw(gs::integers::<i64>().min_value(0).max_value(1 << 32));
            read.push((SOUND, Some(at), Some(at)));
            passed.extend(times.pass(packet(SOUND, Some(at), Some(at))));
        }
        read.push((VIDEO, Some(shows[n]), Some(decoded(n))));
        passed.extend(times.pass(packet(VIDEO, Some(shows[n]), known)));
    }
    passed.extend(times.rest());
    let passed: Vec<_> = (passed.iter())
        .map(|packet| (packet.stream(), packet.pts(), packet.dts()))
        .collect();
    assert_eq!(passed, read);
    for (n, shows) in shows.iter().enumerate() {
        assert!(decoded(n) <= *shows);
    }
}

/// Whatever times packets have, or lack, each is passed on once, in the
/// order they were read, and those held are decoded each after the one
/// before it.
#[hegel::test(test_cases = 300)]
fn packets_with_any_times_are_each_passed_on_once(tc: TestCase) {
    let within = |most: i64| gs::integers::<i64>().min_value(-most).max_value(most);
    let at = || {
        hegel::one_of!(
            gs::just(None),
            within(1000).map(Some),
            within(1 << 48).map(Some)
        )
    };
    let reordered = tc.draw(gs::integers::<usize>().min_value(1).max_value(16));
    let frame = tc.draw(hegel::one_of!(
        gs::just(None),
        gs::integers::<i64>()
            .min_value(1)
            .max_value(1 << 32)
            .map(Some)
    ));
    let count = tc.draw(gs::integers::<usize>().max_value(60));
    let mut times = DecodeTimes::new(VIDEO, reordered, frame);
    let mut passed = Vec::new();
    for n in 0..count {
        let stream = tc.draw(gs::sampled_from(vec![VIDEO, SOUND]));
        let mut packet = packet(stream, tc.draw(at()), tc.draw(at()));
        packet.set_duration(n as i64);
        packet.set_position(n as isize);
        let ready = times.pass(packet);
        assert_each_decoded_after_the_one_before(&ready);
        passed.extend(ready);
    }
    let rest = times.rest();
    assert_each_decoded_after_the_one_before(&rest);
    passed.extend(rest);
    let order: Vec<isize> = passed.iter().map(Packet::position).collect();
    assert_eq!(order, (0..count as isize).collect::<Vec<_>>());
}

fn assert_each_decoded_after_the_one_before(packets: &[Packet]) {
    let decoded: Vec<i64> = (packets.iter())
        .filter(|packet| packet.stream() == VIDEO)
        .filter_map(Packet::dts)
        .collect();
    assert!(decoded.is_sorted_by(|a, b| a < b), "{decoded:?}");
}
