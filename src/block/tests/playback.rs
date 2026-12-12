//! A block's playback here, without a window: frame steps.

use std::thread::sleep;
use std::time::{Duration, Instant};

use super::Playback;
use crate::media::filtering::SharedFilters;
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
            filters: SharedFilters::default(),
            prefetch: false,
        },
    )
}

/// The frame `playback` shows, by number, once it has what it waits for
/// and no step is on its way, as a block draws it.
fn landed(playback: &mut Playback) -> i64 {
    let start = Instant::now();
    loop {
        playback.tick();
        let player = playback.local();
        if !player.is_buffering()
            && player.seeking_to().is_none()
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

/// The frames `playback` shows, by number, each once, from the one on
/// screen now, as it's ticked till it has what it waits for and no step
/// is on its way.
fn shown_till_landed(playback: &mut Playback) -> Vec<i64> {
    let start = Instant::now();
    let mut shown = Vec::new();
    loop {
        let player = playback.local();
        if let Some(pts) = player.frame_pts() {
            let frame = (pts * FPS).round() as i64;
            if shown.last() != Some(&frame) {
                shown.push(frame);
            }
            if !player.is_buffering() && player.seeking_to().is_none() {
                return shown;
            }
        }
        assert!(start.elapsed() < Duration::from_secs(10), "it lands");
        sleep(Duration::from_millis(5));
        playback.tick();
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
    step(&mut playback, 1.0, 1);
    assert_eq!(landed(&mut playback), 149, "on to the last");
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

#[test]
fn frame_steps_pressed_faster_than_seeks_land_show_a_frame_as_each_lands() {
    // Where seeks take longer than presses come, as on H.264 decoded far
    // from its keyframe, each waits for the one before to show its frame,
    // and goes on from where the steps waiting go.
    let mut playback = opened("clip-one-key.mp4");
    playback.seek(0.41);
    assert_eq!(landed(&mut playback), 10);
    step(&mut playback, -1.0, 3);
    assert_eq!(shown_till_landed(&mut playback), [10, 9, 7]);
    step(&mut playback, 1.0, 4);
    assert_eq!(shown_till_landed(&mut playback), [7, 8, 11]);
}

#[test]
fn frame_steps_go_a_frame_through_b_frames_and_across_a_gop_both_ways() {
    // Two GOPs, the second from 1 s, with B-frames.
    let mut playback = opened("clip.mp4");
    assert_eq!(landed(&mut playback), 0);
    for frame in 1..=30 {
        step(&mut playback, 1.0, 1);
        assert_eq!(landed(&mut playback), frame, "on");
    }
    for frame in (0..30).rev() {
        step(&mut playback, -1.0, 1);
        assert_eq!(landed(&mut playback), frame, "back");
    }
}

#[test]
fn a_frame_step_while_playing_pauses_a_frame_on() {
    let mut playback = opened("clip-one-key.mp4");
    assert_eq!(landed(&mut playback), 0);
    playback.play();
    let start = Instant::now();
    let shown = loop {
        playback.tick();
        if let Some(pts) = playback.local().frame_pts()
            && pts >= 0.4
        {
            break (pts * FPS).round() as i64;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "it plays");
        sleep(Duration::from_millis(5));
    };
    step(&mut playback, 1.0, 1);
    assert!(!playback.is_playing());
    assert_eq!(landed(&mut playback), shown + 1);
    let time = (shown as f64 + 1.5) / FPS;
    assert!((playback.local().position() - time).abs() < 1e-9);
}

#[test]
fn a_frame_step_on_a_sound_only_block_does_nothing() {
    let mut playback = opened("tone.m4a");
    let start = Instant::now();
    while playback.local().is_buffering() {
        assert!(start.elapsed() < Duration::from_secs(10), "it opens");
        playback.tick();
        sleep(Duration::from_millis(5));
    }
    let position = playback.local().position();
    assert!(!playback.step_frame(1.0));
    assert!(!playback.step_frame(-1.0));
    playback.tick();
    assert_eq!(playback.local().position(), position);
    assert_eq!(playback.local().seeking_to(), None);
}
