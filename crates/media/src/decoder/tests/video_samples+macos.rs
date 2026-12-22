//! Files put in `ignore/`.

use super::*;

#[test]
fn two_decoders_queue_frames_about_twice_as_often_as_one() {
    // The Jellyfin 4K clip, a keyframe every 12 frames.
    let Some(path) = crate::testing::ignored("bench/Test Jellyfin 4K AVC 40M.mp4") else {
        return;
    };
    let (stream, packets) = video(&path);
    let packets = &packets[..96];
    let each = Duration::from_millis(20);
    // How many steps of the time each frame takes to decode it takes.
    let steps = |speed: f64| {
        let (shared, time) = stepped_shared();
        shared.slow_decoding(each);
        let giving = Giving::default();
        let at_work = || giving.at_work(&shared);
        let (twinned, steps) = stepping(&shared, &time, each, at_work, || {
            twinned_from(&stream, packets, speed, -100.0, &shared, &giving)
        });
        let (queued, twinned) = twinned?;
        assert_eq!(queued, (0..96).collect::<Vec<_>>());
        Some((steps, twinned))
    };
    let Some((alone, none)) = steps(1.0) else {
        return;
    };
    let Some((two, twinned)) = steps(4.0) else {
        return;
    };
    assert_eq!((none, twinned), (0, 48));
    assert_eq!((alone, two), (96, 48), "steps on one, then on two");
}
