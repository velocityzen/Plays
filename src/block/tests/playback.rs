//! A block's playback here, without a window: frame steps.

use std::thread::sleep;
use std::time::{Duration, Instant};

use super::Playback;
use crate::media::picking::Wanted;
use crate::media::picture::SharedTone;
use crate::media::{Mixer, PlayerOptions, Source};
use crate::settings::Settings;
use crate::testing::fixture;

/// The fixture's frames a second.
const FPS: f64 = 25.0;

/// Playback of the fixture `name`, paused, as a block opens it.
fn opened(name: &str) -> Playback {
    Playback::open(
        Source::File(fixture(name)),
        Some(Mixer::detached(48_000)),
        PlayerOptions {
            autoplay: false,
            looping: false,
            volume: 1.0,
            max_short_side: None,
            hardware_decoding: false,
            live_recording: Settings::default().live_recording(),
            wanted: Wanted::default(),
            tone: SharedTone::default(),
        },
    )
}

/// The frame `playback` shows, by number, once it has what it waits for,
/// as a block draws it.
fn landed(playback: &mut Playback) -> i64 {
    let start = Instant::now();
    loop {
        playback.tick();
        let player = playback.local();
        if !player.is_buffering()
            && let Some(pts) = player.frame_pts()
        {
            return (pts * FPS).round() as i64;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "it lands");
        sleep(Duration::from_millis(5));
    }
}

/// Step `playback` `times` in `direction`, each pressed before the one
/// before it shows.
fn step(playback: &mut Playback, direction: f64, times: usize) {
    for _ in 0..times {
        assert!(playback.step_frame(direction));
    }
}

#[test]
fn frame_steps_pressed_faster_than_they_show_each_go_a_frame() {
    // A keyframe at its start alone, as H.264 can have: each step decodes
    // its way from there.
    let mut playback = opened("clip-one-key.mp4");
    assert_eq!(landed(&mut playback), 0);
    step(&mut playback, 1.0, 1);
    assert_eq!(landed(&mut playback), 1, "one, shown before the next");
    step(&mut playback, 1.0, 3);
    assert_eq!(landed(&mut playback), 4, "three before any shows");
    step(&mut playback, -1.0, 2);
    assert_eq!(landed(&mut playback), 2, "and back");
    step(&mut playback, -1.0, 5);
    assert_eq!(landed(&mut playback), 0, "no further back than the first");
    step(&mut playback, 1.0, 1);
    assert_eq!(landed(&mut playback), 1, "and on from there");

    // A step before a seek shows goes on from where that goes.
    playback.seek(2.01);
    step(&mut playback, 1.0, 1);
    assert_eq!(landed(&mut playback), 51);
    playback.seek(2.01);
    step(&mut playback, -1.0, 2);
    assert_eq!(landed(&mut playback), 48);

    // The last frame, then steps on past it: one back shows the one
    // before, however many went on.
    playback.seek(5.99);
    assert_eq!(landed(&mut playback), 149);
    step(&mut playback, 1.0, 1);
    assert_eq!(landed(&mut playback), 149, "nothing after the last");
    step(&mut playback, -1.0, 1);
    assert_eq!(landed(&mut playback), 148);
    step(&mut playback, 1.0, 4);
    step(&mut playback, -1.0, 1);
    assert_eq!(landed(&mut playback), 148);

    // Sought to its very end, where no frame starts: one back from the
    // frame it shows.
    playback.seek(10.0);
    let end = landed(&mut playback);
    step(&mut playback, -1.0, 1);
    assert_eq!(landed(&mut playback), end - 1, "from {end}");
}
