use super::*;

/// A packet shown at `pts` and decoded at `dts`.
pub(super) fn packet(pts: i64, dts: i64, length: i64, key: bool) -> Packet {
    let mut packet = Packet::copy(&[0; 4]);
    packet.set_pts(Some(pts));
    packet.set_dts(Some(dts));
    packet.set_duration(length);
    if key {
        packet.set_flags(ffmpeg::packet::Flags::KEY);
    }
    packet
}

/// When each packet that `cut` returns shows.
fn taken(cut: &mut VideoCut, packets: &[(i64, i64, bool)]) -> Vec<i64> {
    (packets.iter())
        .flat_map(|(pts, dts, key)| cut.take(packet(*pts, *dts, 10, *key)))
        .map(|packet| packet.pts().unwrap())
        .collect()
}

#[test]
fn video_starts_at_its_keyframe() {
    let mut cut = VideoCut::new(100, 200.0, 10);
    assert!(!cut.has_started());
    // A keyframe before it, one of its frames, and the frames after its own
    // keyframe that show before it.
    let packets = [
        (50, 30, true),
        (90, 70, false),
        (100, 80, true),
        (80, 90, false),
        (110, 100, false),
    ];
    assert_eq!(taken(&mut cut, &packets), [100, 110]);
    assert!(cut.has_started());
}

#[test]
fn video_ends_after_the_frames_that_the_last_one_needs() {
    let mut cut = VideoCut::new(0, 45.0, 10);
    // Of the frames 0, 60, 30, 10, 20, 40, 50: 30 needs 60, which shows
    // after the end.
    let packets = [
        (0, -20, true),
        (60, -10, false),
        (30, 0, false),
        (10, 10, false),
        (20, 20, false),
        (40, 30, false),
        (50, 40, false),
        (100, 50, false),
        (80, 60, false),
        (70, 70, false),
    ];
    assert_eq!(taken(&mut cut, &packets), [0, 60, 30, 10, 20, 40, 50]);
    assert!(cut.has_ended());
    assert_eq!(cut.ends(), 70);
}

#[test]
fn video_with_no_frame_that_needs_a_later_one_ends_where_it_was_asked_to() {
    let mut cut = VideoCut::new(0, 20.0, 10);
    let packets: Vec<_> = (0..9).map(|n| (n * 10, n * 10, n == 0)).collect();
    assert_eq!(taken(&mut cut, &packets), [0, 10]);
    assert_eq!(cut.ends(), 20);
}

#[test]
fn a_frame_that_does_not_say_its_length_has_that_of_a_frame() {
    let mut cut = VideoCut::new(0, 5.0, 40);
    cut.take(packet(0, 0, 0, true));
    cut.end();
    assert_eq!(cut.ends(), 40);
}

#[test]
fn a_frame_that_shows_for_long_ends_where_the_clip_does() {
    let mut cut = VideoCut::new(0, 50.0, 10);
    let first = cut.take(packet(0, 0, 10, true));
    let long = cut.take(packet(10, 10, 500, false));
    assert_eq!((first[0].duration(), long[0].duration()), (10, 40));
    assert!(cut.take(packet(510, 510, 10, false)).is_empty());
    assert!(cut.has_ended());
    assert_eq!(cut.ends(), 50);
}

const PLAIN: Moved = Moved {
    time_base: 0.001,
    origin: 0.0,
    speed: 1.0,
    delay: 0.0,
};

/// The times of what `heard` puts in the clip.
fn inside(heard: Heard) -> Option<(i64, i64)> {
    match heard {
        Heard::Inside(packet) => Some((packet.pts()?, packet.dts()?)),
        Heard::Before | Heard::After(_) => None,
    }
}

#[test]
fn sound_that_plays_in_a_part_of_the_clip_is_in_it() {
    let part = (1.0, 2.0);
    let of = |pts: i64| sound(packet(pts, pts, 20, true), &PLAIN, part);
    assert!(matches!(of(980), Heard::Before));
    // It starts before the clip does, and ends in it.
    assert_eq!(inside(of(990)), Some((-10, -10)));
    assert_eq!(inside(of(1000)), Some((0, 0)));
    assert_eq!(inside(of(1995)), Some((995, 995)));
    assert!(matches!(of(2000), Heard::After(_)));
    let mut timeless = packet(0, 0, 20, true);
    timeless.set_pts(None);
    timeless.set_dts(None);
    assert!(matches!(sound(timeless, &PLAIN, part), Heard::Before));
}

#[test]
fn sound_plays_its_delay_later() {
    let moved = Moved {
        delay: 0.3,
        ..PLAIN
    };
    let of = |pts: i64| inside(sound(packet(pts, pts, 20, true), &moved, (1.0, 2.0)));
    assert_eq!(of(700), Some((0, 0)));
    assert_eq!(of(1690), Some((990, 990)));
    assert_eq!(of(1700), None);
    assert!((moved.stored(1.0) - 0.7).abs() < 1e-9);
}

/// When the subtitles show in a clip from 1 to 2 s, and for how long.
fn shown(moved: &Moved, packets: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut cues = Cues::default();
    let mut shown = Vec::new();
    for (pts, length) in packets {
        shown.extend(cues.take(packet(*pts, *pts, *length, true), moved, (1.0, 2.0)));
    }
    shown.extend(cues.start(moved));
    (shown.iter())
        .map(|packet| (packet.pts().unwrap(), packet.duration()))
        .collect()
}

#[test]
fn text_subtitles_show_only_in_the_clip() {
    let cues = [(0, 500), (800, 400), (1300, 200), (1900, 700), (2000, 100)];
    assert_eq!(shown(&PLAIN, &cues), [(0, 200), (300, 200), (900, 100)]);
}

#[test]
fn text_subtitles_have_their_delay_and_their_speed() {
    let moved = Moved {
        origin: 0.5,
        speed: 2.0,
        delay: -0.5,
        ..PLAIN
    };
    // It shows at (1.1 − 0.5) × 2 + 0.5 − 0.5 s, twice as long.
    assert_eq!(shown(&moved, &[(1100, 200)]), [(200, 400)]);
    assert!((moved.stored(1.2) - 1.1).abs() < 1e-9);
}

/// Each bitmap shows till the next one, which can have nothing in it.
#[test]
fn the_bitmap_that_shows_as_the_clip_starts_is_in_it() {
    let cues = [(200, 0), (700, 0), (1500, 0), (2500, 0)];
    assert_eq!(shown(&PLAIN, &cues), [(0, 0), (500, 0)]);
    assert_eq!(shown(&PLAIN, &[(200, 0), (700, 0)]), [(0, 0)]);
    assert_eq!(shown(&PLAIN, &[(700, 0), (3000, 0)]), [(0, 0)]);
    // One that starts with it takes its place.
    assert_eq!(shown(&PLAIN, &[(1000, 0), (3000, 0)]), [(0, 0)]);
}

mod properties {
    use hegel::TestCase;
    use hegel::generators as gs;

    use super::*;

    /// How long a frame shows here.
    const FRAME: i64 = 40;

    /// Frames in the order they're decoded, by the order they show in, with
    /// whether each is a keyframe: groups of up to 7, whose last comes first,
    /// as the others need it.
    fn frames(tc: &TestCase) -> Vec<(i64, bool)> {
        let groups = tc.draw(gs::integers::<usize>().min_value(1).max_value(20));
        let mut frames = vec![(0, true)];
        let mut shown = 0;
        for _ in 0..groups {
            let long = tc.draw(gs::integers::<i64>().min_value(1).max_value(7));
            frames.push((shown + long, tc.draw(gs::booleans())));
            frames.extend((shown + 1..shown + long).map(|n| (n, false)));
            shown += long;
        }
        frames
    }

    /// Whatever the groups are, and whichever part is asked for, the clip has
    /// every frame from its keyframe to its end, none twice, in the order
    /// they're decoded; each group whole, as its frames need its last one.
    #[hegel::test(test_cases = 500)]
    fn a_cut_has_whole_groups_with_no_frame_missing(tc: TestCase) {
        let frames = frames(&tc);
        let count = frames.len() as i64;
        let keys: Vec<i64> = (frames.iter().filter(|(_, key)| *key))
            .map(|(shown, _)| *shown)
            .collect();
        let from = tc.draw(gs::sampled_from(keys));
        let to = tc.draw(
            gs::integers::<i64>()
                .min_value(1)
                .max_value(count * FRAME * 2),
        );
        let to = from * FRAME + to;
        let mut cut = VideoCut::new(from * FRAME, to as f64, FRAME);
        let mut taken = Vec::new();
        for (n, (shown, key)) in frames.iter().enumerate() {
            // As late as the longest wait for a frame that shows before it.
            let decoded = (n as i64 - 1) * FRAME;
            taken.extend(cut.take(packet(shown * FRAME, decoded, FRAME, *key)));
        }
        cut.end();
        let taken: Vec<i64> = (taken.iter())
            .map(|packet| packet.pts().unwrap() / FRAME)
            .collect();
        let decoded: Vec<i64> = (frames.iter().map(|(shown, _)| *shown))
            .filter(|shown| taken.contains(shown))
            .collect();
        assert_eq!(taken, decoded, "in the order they're decoded");
        let mut shown = taken.clone();
        shown.sort_unstable();
        let last = *shown.last().unwrap();
        assert_eq!(shown, (from..=last).collect::<Vec<_>>());
        assert_eq!(cut.ends(), (last + 1) * FRAME);
        // As far as was asked, and no more than the rest of a group further.
        let asked = ((to + FRAME - 1) / FRAME).min(count);
        assert!(last + 1 >= asked, "{last} of {asked}");
        assert!(last < asked + 7, "{last} of {asked}");
    }
}
