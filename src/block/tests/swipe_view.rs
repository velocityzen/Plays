//! Two fingers, or a wheel, over a block: its volume and where it plays.

use gpui::{
    Entity, Modifiers, MouseExitEvent, Pixels, Point, ScrollDelta, ScrollWheelEvent,
    TestAppContext, TouchPhase, VisualTestContext, point, px,
};

use media::Source;
use serde_json::{Value, json};

use super::{LINE, QUIET, SLACK};
use crate::api;
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, find, fixture, painted, right_click, shows};
use crate::time::Seconds;

/// A window playing `files`, each block at half its volume, and its
/// blocks.
fn playing(
    files: &[&str],
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, VisualTestContext, Vec<Entity<Block>>) {
    let (window, mut cx) = testing::start(cx);
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        testing::tick_and_check_started(window, files.len(), cx)
    });
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks())
        .unwrap();
    for block in &blocks {
        block.update(&mut cx, |block, cx| block.set_volume_to(0.5, cx));
    }
    cx.run_until_parked();
    (window, cx, blocks)
}

/// A window with a paused film of 6 seconds, a second in.
fn paused(cx: &mut TestAppContext) -> (VisualTestContext, Entity<Block>) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    block.update(&mut cx, |block, cx| {
        block.pause();
        block.seek_to(Seconds(1.), cx);
    });
    cx.run_until_parked();
    (cx, block)
}

/// Fingers at `at`, `phase` of a touch, went `right` and `up`, in pixels,
/// where scrolling is natural: what they're over moves with them.
fn fingers(cx: &mut VisualTestContext, at: Point<Pixels>, phase: TouchPhase, went: (f32, f32)) {
    let (right, up) = went;
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(right), px(-up))),
        touch_phase: phase,
        inverted: true,
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// Fingers put on the middle of the first block, that each time went as
/// far right and up as `moves` say, and haven't lifted.
fn touch(cx: &mut VisualTestContext, moves: &[(f32, f32)]) -> Point<Pixels> {
    let at = find(cx, "block-0").center();
    fingers(cx, at, TouchPhase::Started, (0., 0.));
    for went in moves {
        fingers(cx, at, TouchPhase::Moved, *went);
    }
    at
}

/// As `touch`, the fingers lifted after.
fn swipe(cx: &mut VisualTestContext, moves: &[(f32, f32)]) {
    let at = touch(cx, moves);
    fingers(cx, at, TouchPhase::Ended, (0., 0.));
}

/// A wheel over the middle of the first block scrolled this many lines
/// down and right.
fn wheel(cx: &mut VisualTestContext, right: f32, down: f32) {
    let at = find(cx, "block-0").center();
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Lines(point(-right, -down)),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// The volume of `block`, in percent, as it shows it.
fn volume(cx: &VisualTestContext, block: &Entity<Block>) -> f32 {
    block.read_with(cx, |block, _| (block.player().volume() * 100.).round())
}

/// Where the seek bar of `block` is, to a hundredth of a second.
fn at(cx: &VisualTestContext, block: &Entity<Block>) -> f64 {
    block.read_with(cx, |block, _| (block.bar_position() * 100.).round() / 100.)
}

/// Where `block` plays, as exactly.
fn place(cx: &VisualTestContext, block: &Entity<Block>) -> f64 {
    block.read_with(cx, |block, _| (block.position() * 100.).round() / 100.)
}

fn says(cx: &mut VisualTestContext, note: &str) -> bool {
    painted(cx).iter().any(|(text, _)| text == note)
}

#[gpui::test]
fn fingers_going_up_turn_the_volume_up_and_down_turn_it_down(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    swipe(&mut cx, &[(0., 60.), (3., 40.)]);
    assert_eq!(volume(&cx, &block), 75.);
    assert!(says(&mut cx, "Volume 75%"));
    swipe(&mut cx, &[(0., -200.)]);
    assert_eq!(volume(&cx, &block), 25.);
    assert!(says(&mut cx, "Volume 25%"));
    // Each a little, that adds up.
    swipe(&mut cx, &[(0., 1.); 40]);
    assert_eq!(volume(&cx, &block), 35.);
    assert_eq!(at(&cx, &block), 1., "it seeks nowhere");
}

#[gpui::test]
fn the_volume_stops_at_all_and_none_and_turns_back_from_there_at_once(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    let mid = touch(&mut cx, &[(0., 1000.)]);
    assert_eq!(volume(&cx, &block), 100.);
    fingers(&mut cx, mid, TouchPhase::Moved, (0., -40.));
    assert_eq!(volume(&cx, &block), 90.);
    fingers(&mut cx, mid, TouchPhase::Moved, (0., -1000.));
    assert_eq!(volume(&cx, &block), 0.);
    fingers(&mut cx, mid, TouchPhase::Moved, (0., 40.));
    assert_eq!(volume(&cx, &block), 10.);
}

#[gpui::test]
fn a_swipe_stops_at_the_maximum_volume(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    for (max, stops) in [(2.0, 200.), (0.6, 60.), (1.5, 150.)] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.max_volume = max));
        cx.run_until_parked();
        swipe(&mut cx, &[(0., 1000.)]);
        assert_eq!(volume(&cx, &block), stops);
        assert!(says(&mut cx, &format!("Volume {stops}%")));
        // Turned back, it goes down from there at once.
        swipe(&mut cx, &[(0., 1000.), (0., -40.)]);
        assert_eq!(volume(&cx, &block), stops - 10.);
    }
}

#[gpui::test]
fn a_muted_block_plays_its_sound_again_turned_up_and_not_down(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    let muted = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.is_muted());
    block.update(&mut cx, |block, cx| block.turn_mute(|_| true, cx));
    swipe(&mut cx, &[(0., -40.), (0., -40.)]);
    assert_eq!(volume(&cx, &block), 30.);
    assert!(muted(&cx), "turned down");
    swipe(&mut cx, &[(0., 40.)]);
    assert_eq!(volume(&cx, &block), 40.);
    assert!(!muted(&cx), "turned up");
    block.update(&mut cx, |block, cx| block.turn_mute(|_| true, cx));
    swipe(&mut cx, &[(0., -40.), (0., 20.)]);
    assert_eq!(volume(&cx, &block), 35.);
    assert!(!muted(&cx), "down, and then up");
}

#[gpui::test]
fn what_a_swipe_did_is_run_as_one_command_as_the_fingers_lift(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    cx.update(|_, cx| api::hooks::intercept(cx));
    let ran = |cx: &mut VisualTestContext| -> Vec<(String, Value)> {
        let ran = cx.update(|_, cx| api::hooks::recorded(cx));
        ran.into_iter().map(|run| (run.command, run.args)).collect()
    };
    let mid = touch(&mut cx, &[(0., 20.), (0., 20.)]);
    assert_eq!(ran(&mut cx), [], "not yet");
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    let louder = ("block.audio.set_volume".to_string(), json!({"volume": 60.}));
    assert_eq!(ran(&mut cx), [louder]);

    let mid = touch(&mut cx, &[(10., 0.), (10., 0.)]);
    assert_eq!(ran(&mut cx), [], "not yet");
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    let [(command, args)] = &ran(&mut cx)[..] else {
        panic!("one command");
    };
    assert_eq!(command, "block.playback.seek");
    let time = args["time"].as_f64().unwrap();
    assert!((time - 3.).abs() < 0.01, "{time}");
    // Nothing, where they did nothing.
    swipe(&mut cx, &[(1., 1.)]);
    assert_eq!(ran(&mut cx), []);
    assert_eq!(volume(&cx, &block), 60.);
}

#[gpui::test]
fn fingers_going_right_seek_forward_and_left_back(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    let mid = touch(&mut cx, &[(20., 2.)]);
    assert_eq!(at(&cx, &block), 3., "as they go");
    assert!(says(&mut cx, "0:03"));
    fingers(&mut cx, mid, TouchPhase::Moved, (10., 0.));
    assert_eq!(at(&cx, &block), 4.);
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    assert_eq!(at(&cx, &block), 4., "once they lift");
    assert_eq!(place(&cx, &block), 4., "it's there");
    swipe(&mut cx, &[(-15., 0.), (-10., 0.)]);
    assert_eq!(at(&cx, &block), 1.5);
    assert_eq!(volume(&cx, &block), 50., "its volume stays");
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));

    // No farther than the file goes.
    swipe(&mut cx, &[(-1000., 0.)]);
    assert_eq!(at(&cx, &block), 0.);
    let length = block.read_with(&cx, |block, _| block.duration()).unwrap();
    let mid = touch(&mut cx, &[(1000., 0.)]);
    assert_eq!(at(&cx, &block), (length * 100.).round() / 100.);
    fingers(&mut cx, mid, TouchPhase::Moved, (-10., 0.));
    assert_eq!(at(&cx, &block), ((length - 1.) * 100.).round() / 100.);
}

#[gpui::test]
fn they_seek_by_the_step_that_its_shortcuts_do(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.seek_step_seconds = 10));
    swipe(&mut cx, &[(20., 0.)]);
    assert_eq!(at(&cx, &block), 5.);
}

#[gpui::test]
fn what_played_holds_while_fingers_seek_and_plays_on_from_there(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    let plays = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.is_playing());
    let mid = touch(&mut cx, &[(20., 0.)]);
    assert!(!plays(&cx), "held");
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    assert!(plays(&cx), "and on");
    assert!(at(&cx, &block) >= 2.);
}

#[gpui::test]
fn a_swipe_goes_the_way_it_first_did_until_the_fingers_lift(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    swipe(&mut cx, &[(20., 0.), (0., 100.), (0., 100.)]);
    assert_eq!((at(&cx, &block), volume(&cx, &block)), (3., 50.));
    swipe(&mut cx, &[(0., 40.), (100., 0.), (100., 0.)]);
    assert_eq!((at(&cx, &block), volume(&cx, &block)), (3., 60.));
}

#[gpui::test]
fn fingers_that_barely_move_do_nothing(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    let slack = f32::from(SLACK);
    swipe(&mut cx, &[]);
    swipe(&mut cx, &[(slack, 0.)]);
    swipe(&mut cx, &[(0., -slack)]);
    // Nor do they add up from one touch to the next.
    swipe(&mut cx, &[(slack, 0.)]);
    assert_eq!((at(&cx, &block), volume(&cx, &block)), (1., 50.));
    assert!(!says(&mut cx, "Volume 50%"));
    swipe(&mut cx, &[(0., slack), (0., slack)]);
    assert_eq!(volume(&cx, &block), 54.);
}

#[gpui::test]
fn what_scrolls_on_after_the_fingers_lift_does_nothing(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    swipe(&mut cx, &[(0., 40.)]);
    let mid = find(&mut cx, "block-0").center();
    for _ in 0..5 {
        cx.simulate_event(ScrollWheelEvent {
            position: mid,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            inverted: true,
            coasting: true,
            ..ScrollWheelEvent::default()
        });
    }
    // Nor what says that they lifted, with none over it before.
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 40.));
    cx.run_until_parked();
    assert_eq!(volume(&cx, &block), 60.);
}

#[gpui::test]
fn a_wheel_turned_up_turns_the_volume_up_however_it_scrolls(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    wheel(&mut cx, 0., -3.);
    assert_eq!(volume(&cx, &block), 55., "a notch up");
    wheel(&mut cx, 0., 3.);
    wheel(&mut cx, 0., 3.);
    assert_eq!(volume(&cx, &block), 45., "two down");
    // Natural, up scrolls down.
    let mid = find(&mut cx, "block-0").center();
    cx.simulate_event(ScrollWheelEvent {
        position: mid,
        delta: ScrollDelta::Lines(point(0., -3.)),
        inverted: true,
        ..ScrollWheelEvent::default()
    });
    assert_eq!(volume(&cx, &block), 50.);
    // By a line, though it's less than fingers have to go.
    cx.executor().advance_clock(QUIET);
    wheel(&mut cx, 0., -1.);
    assert_eq!(volume(&cx, &block), 52.);
}

#[gpui::test]
fn a_wheel_seeks_once_its_been_still_a_moment(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    let lines = 20. / f32::from(LINE);
    wheel(&mut cx, lines, 0.);
    assert_eq!(at(&cx, &block), 3.);
    cx.executor().advance_clock(QUIET / 2);
    wheel(&mut cx, lines / 2., 0.);
    cx.executor().advance_clock(QUIET / 2);
    cx.run_until_parked();
    // It goes on: up and down does nothing.
    wheel(&mut cx, 0., 3.);
    assert_eq!((at(&cx, &block), volume(&cx, &block)), (4., 50.));
    cx.executor().advance_clock(QUIET);
    cx.run_until_parked();
    assert_eq!(place(&cx, &block), 4., "it's there");
    wheel(&mut cx, 0., 3.);
    assert_eq!(volume(&cx, &block), 45., "another swipe");
}

#[gpui::test]
fn fingers_at_rest_hold_the_seek_bar(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    let mid = touch(&mut cx, &[(20., 0.)]);
    let held = at(&cx, &block);
    cx.executor().advance_clock(QUIET * 4);
    cx.run_until_parked();
    assert_eq!(at(&cx, &block), held);
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
}

#[gpui::test]
fn a_swipe_is_of_the_block_it_starts_over(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip.mp4", "clip-ip.mkv"], cx);
    let volumes = |cx: &VisualTestContext| [volume(cx, &blocks[0]), volume(cx, &blocks[1])];
    let mid = touch(&mut cx, &[(0., 40.)]);
    assert_eq!(volumes(&cx), [60., 50.]);
    let other = find(&mut cx, "block-1").center();
    fingers(&mut cx, other, TouchPhase::Moved, (0., 40.));
    assert_eq!(volumes(&cx), [70., 50.], "though the mouse left it");
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    // A touch over the other, though nothing said that the last one ended.
    touch(&mut cx, &[(0., 40.)]);
    fingers(&mut cx, other, TouchPhase::Started, (0., 0.));
    fingers(&mut cx, other, TouchPhase::Moved, (0., -40.));
    assert_eq!(volumes(&cx), [80., 40.]);
}

#[gpui::test]
fn the_mouse_leaving_the_window_lets_go_of_the_seek_bar(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    touch(&mut cx, &[(20., 0.)]);
    assert!(!block.read_with(&cx, |block, _| block.is_playing()));
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
    assert!(at(&cx, &block) >= 2.);
}

#[gpui::test]
fn what_scrolls_on_by_itself_ends_a_swipe_not_said_to_end(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    let mid = touch(&mut cx, &[(20., 0.)]);
    let held = at(&cx, &block);
    cx.simulate_event(ScrollWheelEvent {
        position: mid,
        delta: ScrollDelta::Pixels(point(px(-20.), px(0.))),
        coasting: true,
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
    assert!(block.read_with(&cx, |block, _| block.is_playing()));
    assert!((at(&cx, &block) - held).abs() < 0.5, "from where it was");
}

#[gpui::test]
fn another_file_isnt_sought_by_a_swipe_over_the_last(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-one-key.mp4"], cx);
    let block = blocks[0].clone();
    let mid = touch(&mut cx, &[(100., 0.)]);
    block.update(&mut cx, |block, cx| {
        block.open_in_place(
            Source::File(fixture("clip-one-key.mp4")),
            Default::default(),
            cx,
        )
    });
    cx.run_until_parked();
    fingers(&mut cx, mid, TouchPhase::Ended, (0., 0.));
    assert!(at(&cx, &block) < 1., "from its start");
}

#[gpui::test]
fn a_menu_or_a_console_over_it_keeps_what_scrolls(cx: &mut TestAppContext) {
    let (mut cx, block) = paused(cx);
    testing::hover(&mut cx, "block-0");
    right_click(&mut cx, "time");
    assert!(shows(&mut cx, "time-seconds"));
    swipe(&mut cx, &[(0., 40.), (0., 40.)]);
    assert_eq!(volume(&cx, &block), 50., "a menu");
    right_click(&mut cx, "time");

    block.update(&mut cx, |block, cx| block.turn_console(|_| true, cx));
    let console = find(&mut cx, "console").center();
    fingers(&mut cx, console, TouchPhase::Started, (0., 0.));
    fingers(&mut cx, console, TouchPhase::Moved, (0., 40.));
    fingers(&mut cx, console, TouchPhase::Ended, (0., 0.));
    assert_eq!(volume(&cx, &block), 50., "a console");
}

#[gpui::test]
fn a_file_with_no_length_isnt_sought_in(cx: &mut TestAppContext) {
    let (_, mut cx, blocks) = playing(&["clip-no-duration.mkv"], cx);
    let block = blocks[0].clone();
    block.update(&mut cx, |block, _| block.pause());
    let was = at(&cx, &block);
    assert_eq!(block.read_with(&cx, |block, _| block.duration()), None);
    swipe(&mut cx, &[(100., 0.), (0., -100.)]);
    assert_eq!((at(&cx, &block), volume(&cx, &block)), (was, 50.));
    swipe(&mut cx, &[(0., -100.)]);
    assert_eq!(volume(&cx, &block), 25.);
}
