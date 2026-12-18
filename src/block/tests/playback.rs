//! A block's playback here, without a window: frame steps.

use std::time::{Duration, Instant};

use std::sync::Arc;

use gpui::TestAppContext;

use super::{Direction, Playback};
use crate::cast::fake::Call;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::media::clock::Time;
use crate::media::filtering::SharedFilters;
use crate::media::picking::Wanted;
use crate::media::picture::SharedTone;
use crate::media::{Mixer, PlayerOptions, Source};
use crate::settings::Settings;
use crate::testing;
use crate::testing::fixture;
use crate::time::Seconds;

/// The fixture's frames a second.
const FPS: f64 = 25.0;

/// Playback of the fixture `name`, paused, as a block opens it, on a
/// time that stands still till the test steps it.
fn opened(name: &str) -> Playback {
    opened_on(name, Time::stepped(Instant::now()))
}

/// As `opened`, on `time`.
fn opened_on(name: &str, time: Time) -> Playback {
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
            previews: true,
            time,
            nudge: Default::default(),
        },
    )
}

/// The frame `playback` shows, by number, once it has what it waits for
/// and no step is on its way, as a block draws it.
fn landed(playback: &mut Playback) -> i64 {
    let mut landed = None;
    testing::until(|| {
        playback.tick();
        let player = playback.local();
        if !player.is_buffering() && player.seeking_to().is_none() {
            landed = player.frame_pts().map(|pts| (pts * FPS).round() as i64);
        }
        landed.is_some()
    });
    landed.unwrap()
}

/// As `landed`, its decoding slowed by `slowed`: `time` stepped on that
/// much each time its decoder waits for it to.
fn landed_slowed(playback: &mut Playback, time: &Time, slowed: Duration) -> i64 {
    let mut landed = None;
    testing::until(|| {
        playback.tick();
        let player = playback.local();
        if player.taking() {
            time.step(slowed);
            return false;
        }
        if !player.is_buffering() && player.seeking_to().is_none() {
            landed = player.frame_pts().map(|pts| (pts * FPS).round() as i64);
        }
        landed.is_some()
    });
    landed.unwrap()
}

/// Step `playback` `times` in `direction`, each pressed before the one
/// before it shows.
fn step(playback: &mut Playback, direction: Direction, times: usize) {
    for _ in 0..times {
        assert!(playback.step_frame(direction));
    }
}

/// The frames `playback` shows, by number, each once, from the one on
/// screen now, as it's ticked till it has what it waits for and no step
/// is on its way.
fn shown_till_landed(playback: &mut Playback) -> Vec<i64> {
    let mut shown = Vec::new();
    let mut look = |playback: &Playback| {
        let player = playback.local();
        let Some(pts) = player.frame_pts() else {
            return false;
        };
        let frame = (pts * FPS).round() as i64;
        if shown.last() != Some(&frame) {
            shown.push(frame);
        }
        !player.is_buffering() && player.seeking_to().is_none()
    };
    if !look(playback) {
        testing::until(|| {
            playback.tick();
            look(playback)
        });
    }
    shown
}

#[test]
fn frame_steps_pressed_faster_than_they_show_each_go_a_frame() {
    // A keyframe at its start alone, as H.264 can have: each step decodes
    // its way from there.
    let mut playback = opened("clip-one-key.mp4");
    assert_eq!(landed(&mut playback), 0);
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed(&mut playback), 1, "one, shown before the next");
    step(&mut playback, Direction::Forward, 3);
    assert_eq!(landed(&mut playback), 4, "three before any shows");
    step(&mut playback, Direction::Backward, 2);
    assert_eq!(landed(&mut playback), 2, "and back");
    step(&mut playback, Direction::Backward, 5);
    assert_eq!(landed(&mut playback), 0, "no further back than the first");
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed(&mut playback), 1, "and on from there");

    // A step before a seek shows goes on from where that goes.
    playback.seek(Seconds(2.01));
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed(&mut playback), 51);
    playback.seek(Seconds(2.01));
    step(&mut playback, Direction::Backward, 2);
    assert_eq!(landed(&mut playback), 48);

    // The last frame, then steps on past it: one back shows the one
    // before, however many went on.
    playback.seek(Seconds(5.99));
    assert_eq!(landed(&mut playback), 149);
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed(&mut playback), 149, "nothing after the last");
    step(&mut playback, Direction::Backward, 1);
    assert_eq!(landed(&mut playback), 148);
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed(&mut playback), 149, "on to the last");
    step(&mut playback, Direction::Backward, 1);
    assert_eq!(landed(&mut playback), 148);
    step(&mut playback, Direction::Forward, 4);
    step(&mut playback, Direction::Backward, 1);
    assert_eq!(landed(&mut playback), 148);

    // Sought to its very end, where no frame starts: one back from the
    // frame it shows.
    playback.seek(Seconds(10.0));
    let end = landed(&mut playback);
    step(&mut playback, Direction::Backward, 1);
    assert_eq!(landed(&mut playback), end - 1, "from {end}");
}

#[test]
fn frame_steps_pressed_faster_than_seeks_land_show_a_frame_as_each_lands() {
    // Where seeks take longer than presses come, as on H.264 decoded far
    // from its keyframe, each waits for the one before to show its frame,
    // and goes on from where the steps waiting go.
    let mut playback = opened("clip-one-key.mp4");
    playback.seek(Seconds(0.41));
    assert_eq!(landed(&mut playback), 10);
    step(&mut playback, Direction::Backward, 3);
    assert_eq!(shown_till_landed(&mut playback), [10, 9, 7]);
    step(&mut playback, Direction::Forward, 4);
    assert_eq!(shown_till_landed(&mut playback), [7, 8, 11]);
}

#[test]
fn skips_pressed_faster_than_they_land_are_each_sought_where_they_add_up_to() {
    let time = Time::stepped(Instant::now());
    let mut playback = opened_on("clip.mp4", time.clone());
    assert_eq!(landed(&mut playback), 0);
    // Each packet's decoding held till the test steps its time.
    let slowed = Duration::from_millis(5);
    playback.local().slow_decoding(slowed);
    for times in 1..=3 {
        playback.seek_by(Seconds(0.25));
        let (_, sought) = playback.seeks();
        assert!((sought - 0.25 * f64::from(times)).abs() < 1e-9, "{sought}");
    }
    assert_eq!(landed_slowed(&mut playback, &time, slowed), 18);

    // A frame step after skips waiting goes on from where they go.
    playback.seek_by(Seconds(0.25));
    playback.seek_by(Seconds(0.25));
    step(&mut playback, Direction::Forward, 1);
    assert_eq!(landed_slowed(&mut playback, &time, slowed), 32);
}

#[test]
fn frame_steps_go_a_frame_through_b_frames_and_across_a_gop_both_ways() {
    // Two GOPs, the second from 1 s, with B-frames.
    let mut playback = opened("clip.mp4");
    assert_eq!(landed(&mut playback), 0);
    for frame in 1..=30 {
        step(&mut playback, Direction::Forward, 1);
        assert_eq!(landed(&mut playback), frame, "on");
    }
    for frame in (0..30).rev() {
        step(&mut playback, Direction::Backward, 1);
        assert_eq!(landed(&mut playback), frame, "back");
    }
}

#[test]
fn a_frame_step_while_playing_pauses_a_frame_on() {
    let time = Time::stepped(Instant::now());
    let mut playback = opened_on("clip-one-key.mp4", time.clone());
    assert_eq!(landed(&mut playback), 0);
    playback.play();
    // Its time stepped a frame on at a time, once it has the frame due.
    let frame = Duration::from_secs_f64(1.0 / FPS);
    let shown = loop {
        testing::until(|| playback.local().has_what_is_due(frame));
        time.step(frame);
        playback.tick();
        if let Some(pts) = playback.local().frame_pts()
            && pts >= 0.4
        {
            break (pts * FPS).round() as i64;
        }
    };
    step(&mut playback, Direction::Forward, 1);
    assert!(!playback.is_playing());
    assert_eq!(landed(&mut playback), shown + 1);
    let time = (shown as f64 + 1.5) / FPS;
    assert!((playback.local().position() - time).abs() < 1e-9);
}

#[test]
fn a_frame_step_on_a_sound_only_block_does_nothing() {
    let mut playback = opened("tone.m4a");
    testing::until(|| {
        playback.tick();
        !playback.local().is_buffering()
    });
    let position = playback.local().position();
    assert!(!playback.step_frame(Direction::Forward));
    assert!(!playback.step_frame(Direction::Backward));
    playback.tick();
    assert_eq!(playback.local().position(), position);
    assert_eq!(playback.local().seeking_to(), None);
}

#[gpui::test]
fn casting_keeps_the_player_here_awake_and_it_rests_again_once_the_cast_ends(
    cx: &mut TestAppContext,
) {
    let rest = Duration::from_millis(200);
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.read_with(&cx, |block, _| {
        block.player().rest_after(rest, Duration::from_secs(60))
    });
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    let resting = |cx: &mut TestAppContext| {
        testing::tick(window, cx);
        block.read_with(cx, |block, _| block.player().is_resting())
    };

    // Paused here, for longer than it rests after, its decoder looking at
    // the time each step.
    let looked_again = |cx: &mut TestAppContext| {
        block.read_with(cx, |block, _| block.player().decoder_looked_again());
    };
    for _ in 0..5 {
        testing::step_clock(&mut cx, rest);
        looked_again(&mut cx);
        assert!(!resting(&mut cx), "rested while it casts");
    }
    block.update(&mut cx, |block, cx| block.cast_to(None, cx));
    let rested = (0..5).any(|_| {
        block.update(&mut cx, |block, _| block.pause());
        testing::step_clock(&mut cx, rest);
        looked_again(&mut cx);
        resting(&mut cx)
    });
    assert!(rested, "never rested once the cast ended");
}

#[gpui::test]
fn while_it_casts_a_drag_moves_nothing_till_its_let_go_then_the_device_seeks(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    let seeks = |fake: &FakeTarget| -> Vec<f64> {
        let screen = fake.screen(&tv);
        let calls = &screen.lock().calls;
        (calls.iter())
            .filter_map(|call| match call {
                Call::Seek(time) => Some(*time),
                _ => None,
            })
            .collect()
    };
    let sought = seeks(&fake);
    let from = block.read_with(&cx, |block, _| block.position());

    block.update(&mut cx, |block, cx| {
        block.scrub(Seconds(0.5), true, cx);
        block.scrub(Seconds(1.2), false, cx);
        block.scrub(Seconds(0.8), false, cx);
    });
    testing::tick(window, &mut cx);
    // Sent nothing: the device is where it was, as the block shows it, not
    // where the drag went.
    let at = block.read_with(&cx, |block, _| block.position());
    assert!(
        (at - from).abs() < 0.1,
        "the device waits: at {at}, not {from}"
    );
    assert_eq!(seeks(&fake), sought, "the device waits");
    block.read_with(&cx, |block, _| {
        let player = block.player();
        assert_eq!(player.seeking_to(), None, "nothing scrubbed here");
        assert!(player.frame_pts().is_none_or(|pts| pts < 0.4));
    });

    // Let go, it seeks there.
    block.update(&mut cx, |block, _| block.seek(Seconds(0.8)));
    testing::wait_until(&mut cx, |_| seeks(&fake).last() == Some(&0.8));
}

#[gpui::test]
fn while_it_casts_each_skip_seeks_the_device_and_nothing_here(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    let last_seek = |fake: &FakeTarget| {
        let screen = fake.screen(&tv);
        let calls = &screen.lock().calls;
        (calls.iter()).rev().find_map(|call| match call {
            Call::Seek(time) => Some(*time),
            _ => None,
        })
    };
    let from = block.read_with(&cx, |block, _| block.position());

    block.update(&mut cx, |block, cx| {
        for _ in 0..3 {
            block.seek_by(Seconds(0.2), cx);
        }
    });
    let there = |fake: &FakeTarget| last_seek(fake).is_some_and(|t| (t - from - 0.6).abs() < 1e-6);
    testing::wait_until(&mut cx, |_| there(&fake));
    block.read_with(&cx, |block, _| {
        assert_eq!(block.player().seeking_to(), None, "nothing here");
    });
}

#[test]
fn a_frame_step_on_from_the_last_frame_stays_on_it() {
    // The second's picture ends at 2 s, its sound at 2.021 s.
    for name in ["clip.mp4", "clip-languages.mkv"] {
        let mut playback = opened(name);
        assert_eq!(landed(&mut playback), 0, "{name}");
        let end = playback.local().duration().unwrap();
        playback.seek(Seconds(end));
        assert_eq!(landed(&mut playback), 49, "{name} at its end");
        for _ in 0..3 {
            step(&mut playback, Direction::Forward, 1);
            assert_eq!(landed(&mut playback), 49, "{name} stepped on");
        }
        step(&mut playback, Direction::Backward, 1);
        assert_eq!(landed(&mut playback), 48, "{name} stepped back");
    }
}
