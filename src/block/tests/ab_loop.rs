//! The part of a file between two points that repeats: how its points are
//! set, and how a block plays it, here and on a device.

use std::sync::Arc;
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::{AbLoop, LoopPoint, MIN_PART, Refused};
use crate::api::{self, Error, Invocation, Target};
use crate::block::Block;
use crate::cast::Casting;
use crate::cast::fake::{Call, FakeTarget};
use crate::cast::target::{Shows, State};
use crate::hotkeys::{self, Hotkeys};
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};
use crate::time::Seconds;
use media::Source;

const OFF: AbLoop = AbLoop::Off { a: 1.0, b: 2.0 };
const PART: AbLoop = AbLoop::Repeats { a: 1.0, b: 2.0 };
const PASSED: AbLoop = AbLoop::Passed { a: 1.0, b: 2.0 };

/// A block playing `files`, a playlist where there are more than one, in a
/// window of the test's own.
fn playing(
    files: &[&str],
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = SeveralFiles::Playlist
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    (window, block, cx)
}

fn run(command: &str, args: Value, cx: &mut VisualTestContext) -> Result<Value, Error> {
    let command = Invocation::new(command).with_args(args);
    TestAppContext::update(cx, |cx| api::run(command, cx))
}

/// Set the part from `a` to `b`, with nothing to repeat yet.
fn mark(a: f64, b: f64, cx: &mut VisualTestContext) {
    run("block.playback.ab_loop.clear", Value::Null, cx).unwrap();
    run("block.playback.ab_loop.set_a", json!({"time": a}), cx).unwrap();
    run("block.playback.ab_loop.set_b", json!({"time": b}), cx).unwrap();
}

/// Set the part from `a` to `b` to repeat.
fn repeat(a: f64, b: f64, cx: &mut VisualTestContext) {
    mark(a, b, cx);
    run("block.playback.ab_loop.on", Value::Null, cx).unwrap();
}

/// Whether the loop is on, as a menu or a script asks.
fn is_on(cx: &mut VisualTestContext) -> Value {
    TestAppContext::update(cx, |cx| {
        api::state("block.playback.ab_loop.toggle", &Target::default(), cx)
    })
    .unwrap()
}

fn position(block: &Entity<Block>, cx: &VisualTestContext) -> f64 {
    block.read_with(cx, |block, _| block.position())
}

fn ab_loop(block: &Entity<Block>, cx: &VisualTestContext) -> AbLoop {
    block.read_with(cx, |block, _| block.ab_loop())
}

fn noted(block: &Entity<Block>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |block, _| block.noted())
}

/// How often `block` goes back over `steps` steps of play, and the least and
/// the most of where it is in them.
fn played(block: &Entity<Block>, steps: usize, cx: &mut VisualTestContext) -> (usize, f64, f64) {
    let mut at = position(block, cx);
    let (mut back, mut least, mut most) = (0, f64::INFINITY, 0.0_f64);
    for _ in 0..steps {
        testing::step_clock(cx, testing::STEP);
        let now = position(block, cx);
        back += usize::from(now < at);
        (least, most) = (least.min(now), most.max(now));
        at = now;
    }
    (back, least, most)
}

/// Two steps past B, at the most, is where a block can be as a test looks.
const LATE: f64 = 0.2 + 1e-6;

#[test]
fn points_are_set_in_any_order_and_change_places_when_a_is_after_b() {
    let (a, b) = (LoopPoint::A, LoopPoint::B);
    let set = |points: &[(LoopPoint, f64)]| {
        points.iter().fold(AbLoop::Unset, |ab_loop, &(point, at)| {
            ab_loop.with_point(point, at).expect("far enough apart")
        })
    };
    assert_eq!(set(&[(a, 1.0)]), AbLoop::One(a, 1.0));
    assert_eq!(set(&[(b, 2.0)]), AbLoop::One(b, 2.0), "with no A yet");
    assert_eq!(set(&[(a, 5.0), (a, 1.0)]), AbLoop::One(a, 1.0));
    for points in [
        [(a, 1.0), (b, 2.0)],
        [(b, 2.0), (a, 1.0)],
        // A after B, and B before A.
        [(b, 1.0), (a, 2.0)],
        [(a, 2.0), (b, 1.0)],
    ] {
        assert_eq!(set(&points), OFF, "{points:?}, not repeating by itself");
    }
}

#[test]
fn a_point_set_again_keeps_the_other_and_whether_the_loop_is_on() {
    let (a, b) = (LoopPoint::A, LoopPoint::B);
    let part = |from: f64, to: f64| (Some(from), Some(to));
    for (point, at, points) in [
        (a, 1.5, part(1.5, 2.0)),
        (a, 0.0, part(0.0, 2.0)),
        (a, 5.0, part(2.0, 5.0)),
        (b, 1.5, part(1.0, 1.5)),
        (b, 5.0, part(1.0, 5.0)),
        (b, 0.0, part(0.0, 1.0)),
    ] {
        for before in [OFF, PART, PASSED] {
            let now = before.with_point(point, at).unwrap();
            assert_eq!(now.points(), points, "{point:?} of {before:?} at {at}");
            assert_eq!(now.is_on(), before.is_on());
            assert_eq!(now.repeats(), before.is_on(), "past B, it goes back to A");
        }
    }
    // Too near the other, on either side of it or on it.
    for near in [2.0, 2.0 - MIN_PART / 2.0, 2.0 + MIN_PART / 2.0] {
        assert_eq!(PART.with_point(a, near), None, "{near}");
        assert_eq!(AbLoop::One(b, 2.0).with_point(a, near), None, "{near}");
    }
    assert_eq!(PART.with_point(b, 1.0), None);
}

#[test]
fn the_loop_is_turned_on_and_off_with_its_points_kept() {
    assert_eq!(OFF.turned(true), Some(PART));
    assert_eq!(PART.turned(false), Some(OFF));
    assert_eq!(PASSED.turned(false), Some(OFF));
    // As it is already.
    assert_eq!(PART.turned(true), Some(PART));
    assert_eq!(PASSED.turned(true), Some(PASSED), "left to play on");
    assert_eq!(OFF.turned(false), Some(OFF));
    // Without both points, it's off, and can't be on.
    for unset in [
        AbLoop::Unset,
        AbLoop::One(LoopPoint::A, 1.0),
        AbLoop::One(LoopPoint::B, 1.0),
    ] {
        assert_eq!(unset.turned(true), None, "{unset:?}");
        assert_eq!(unset.turned(false), Some(unset));
        assert!(!unset.is_set() && !unset.is_on());
    }
    assert!([OFF, PART, PASSED].into_iter().all(AbLoop::is_set));
}

#[test]
fn a_part_repeats_at_b_till_its_sought_past() {
    assert_eq!(PART.played(1.9, false), (PART, None));
    assert_eq!(PART.played(2.0, false), (PART, Some(1.0)));
    assert_eq!(PART.played(1.9, true), (PART, Some(1.0)), "the end is B");
    assert_eq!(PART.sought(1.9), PART);
    assert_eq!(PART.sought(0.0), PART, "before A, it plays up to B");
    assert_eq!(PART.sought(2.0), PART, "B is a part of it");
    assert_eq!(PART.sought(2.1), PASSED);
    assert_eq!(PASSED.played(5.0, false), (PASSED, None));
    assert_eq!(PASSED.played(5.0, true), (PASSED, None));
    assert_eq!(PASSED.sought(3.0), PASSED);
    assert_eq!(PASSED.sought(1.5), PART);
    assert_eq!(PASSED.sought(2.0), PART);
    assert_eq!(PASSED.played(0.0, false), (PART, None), "round again");
    for never in [AbLoop::Unset, AbLoop::One(LoopPoint::A, 1.0), OFF] {
        assert_eq!(never.played(5.0, true), (never, None));
        assert_eq!(never.sought(5.0), never);
        assert_eq!(never.sought(0.0), never);
    }
}

#[test]
fn a_point_dragged_past_the_other_becomes_it() {
    let (a, b) = (LoopPoint::A, LoopPoint::B);
    let repeats = |a: f64, b: f64| AbLoop::Repeats { a, b };
    assert_eq!(PART.moved(a, 0.5), (repeats(0.5, 2.0), a));
    assert_eq!(PART.moved(b, 3.0), (repeats(1.0, 3.0), b));
    assert_eq!(PART.moved(a, 3.0), (repeats(2.0, 3.0), b), "A past B");
    assert_eq!(PART.moved(b, 0.0), (repeats(0.0, 1.0), a), "B before A");
    assert_eq!(OFF.moved(a, 3.0), (AbLoop::Off { a: 2.0, b: 3.0 }, b));
    assert_eq!(
        PASSED.moved(b, 3.0),
        (AbLoop::Passed { a: 1.0, b: 3.0 }, b),
        "past B till it's played"
    );
    // Near the other, it stays a shortest part from it, on its side.
    for (point, to) in [(a, 1.95), (a, 2.05), (b, 1.05), (b, 0.95)] {
        for before in [OFF, PART, PASSED] {
            let (moved, held) = before.moved(point, to);
            let (Some(a), Some(b)) = moved.points() else {
                panic!("both stay")
            };
            assert_eq!(held, point, "not past it yet");
            assert!((MIN_PART..MIN_PART + 1e-9).contains(&(b - a)), "{a} to {b}");
        }
    }
    // One alone goes anywhere, and what isn't set isn't there to move.
    assert_eq!(AbLoop::One(b, 1.0).moved(b, 3.0), (AbLoop::One(b, 3.0), b));
    assert_eq!(AbLoop::One(a, 1.0).moved(b, 3.0), (AbLoop::One(a, 1.0), b));
    assert_eq!(AbLoop::Unset.moved(a, 3.0), (AbLoop::Unset, a));
}

#[gpui::test]
fn a_seek_to_b_itself_goes_back_to_a(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    run("block.playback.seek", json!({ "time": 2.0 }), &mut cx).unwrap();
    let (_, least, most) = played(&block, 10, &mut cx);
    assert_eq!(ab_loop(&block, &cx), PART);
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
}

#[gpui::test]
fn a_point_dragged_is_noted_once_let_go(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    let before = noted(&block, &cx);
    block.update(&mut cx, |block, cx| {
        block.drag_point(LoopPoint::B, Seconds(3.0), cx);
        block.drag_point(LoopPoint::B, Seconds(4.0), cx);
    });
    assert_eq!(noted(&block, &cx), before);
    assert_eq!(ab_loop(&block, &cx).points(), (Some(1.0), Some(4.0)));
    block.update(&mut cx, |block, cx| {
        // Past the end is the end, before the start the start.
        block.drag_point(LoopPoint::B, Seconds(1e6), cx);
        block.drag_point(LoopPoint::A, Seconds(-1.0), cx);
        block.let_go_of_point(cx);
        let end = block.duration();
        assert_eq!(block.ab_loop().points(), (Some(0.0), end));
    });
    let note = noted(&block, &cx).expect("a note");
    assert!(note.starts_with("A at 0:00, B at "), "{note}");
}

#[gpui::test]
fn a_block_repeats_the_part_between_its_points(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    let seeks = block.read_with(&cx, |block, _| block.seen().seeks);
    mark(1.0, 2.0, &mut cx);
    assert_eq!(noted(&block, &cx).as_deref(), Some("A at 0:01, B at 0:02"));
    run("block.playback.ab_loop.on", Value::Null, &mut cx).unwrap();
    assert_eq!(noted(&block, &cx).as_deref(), Some("A-B loop on"));

    // Up to B, then from A to B over and over.
    let reached = testing::play_until(&mut cx, |cx| position(&block, cx) >= 1.5);
    assert!(reached);
    let (back, least, most) = played(&block, 40, &mut cx);
    assert!((3..=4).contains(&back), "{back} times in 4 s");
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
    let told = block.read_with(&cx, |block, _| block.seen().seeks);
    assert_eq!(told, seeks, "going back is no seek of the user's");

    // Turned off, it plays on past B, and its points stay.
    run("block.playback.ab_loop.off", Value::Null, &mut cx).unwrap();
    assert_eq!(noted(&block, &cx).as_deref(), Some("A-B loop off"));
    assert!(testing::play_until(&mut cx, |cx| position(&block, cx) > 3.0));
    assert_eq!(ab_loop(&block, &cx), OFF);

    // Turned on again past B, it goes back to A at once.
    let repeats = |cx: &VisualTestContext| block.read_with(cx, |block, _| block.loop_repeats());
    let before = repeats(&cx);
    run("block.playback.ab_loop.on", Value::Null, &mut cx).unwrap();
    let (_, least, most) = played(&block, 5, &mut cx);
    assert_eq!(repeats(&cx), before + 1);
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
    run("block.playback.ab_loop.clear", Value::Null, &mut cx).unwrap();
    assert_eq!(noted(&block, &cx).as_deref(), Some("A and B cleared"));
    assert_eq!(ab_loop(&block, &cx), AbLoop::Unset);
}

#[gpui::test]
fn a_seek_past_b_plays_on_and_one_before_it_repeats_again(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    let seek = |time: f64, cx: &mut VisualTestContext| {
        run("block.playback.seek", json!({ "time": time }), cx).unwrap();
    };
    seek(3.0, &mut cx);
    let (back, ..) = played(&block, 10, &mut cx);
    assert_eq!(back, 0, "it plays on");
    assert_eq!(ab_loop(&block, &cx), PASSED, "its points stay");
    seek(1.5, &mut cx);
    let (back, least, most) = played(&block, 15, &mut cx);
    assert!(back >= 1);
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
}

#[gpui::test]
fn a_part_up_to_the_end_repeats_whether_the_file_loops_or_not(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4"], cx);
    for loops in [false, true] {
        block.update(&mut cx, |block, cx| {
            block.set_looping(loops);
            block.seek(Seconds(1.2));
            cx.notify();
        });
        // A time past the end is the end.
        repeat(1.0, 60.0, &mut cx);
        assert_eq!(ab_loop(&block, &cx).points(), (Some(1.0), Some(2.0)));
        let (back, least, _) = played(&block, 30, &mut cx);
        assert!(back >= 2, "{back} times, loops: {loops}");
        assert!(
            least >= 1.0,
            "from A, not the start: {least}, loops: {loops}"
        );
        let as_set = block.read_with(&cx, |block, _| (block.is_looping(), block.is_playing()));
        assert_eq!(as_set, (loops, true));
    }
    // With no part to repeat, the whole file does.
    run("block.playback.ab_loop.clear", Value::Null, &mut cx).unwrap();
    let (back, least, _) = played(&block, 30, &mut cx);
    assert!(back >= 1 && least < 1.0, "{back} times, from {least}");
}

#[gpui::test]
fn points_set_once_a_file_ended_wait_till_its_played(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4"], cx);
    let ended = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |block, _| block.player().has_played_out())
    };
    assert!(testing::play_until(&mut cx, |cx| ended(&block, cx)));
    repeat(1.0, 1.5, &mut cx);
    testing::play_on(&mut cx, 5);
    assert!(ended(&block, &cx), "it stays at its end");

    run("block.playback.play", Value::Null, &mut cx).unwrap();
    let (back, least, most) = played(&block, 15, &mut cx);
    assert!(back >= 2, "{back} times");
    assert!(least >= 1.0 && most <= 1.5 + LATE, "{least} to {most}");

    // Off, it's played again from its start, not from A.
    run("block.playback.ab_loop.off", Value::Null, &mut cx).unwrap();
    assert!(testing::play_until(&mut cx, |cx| ended(&block, cx)));
    run("block.playback.play", Value::Null, &mut cx).unwrap();
    let (_, least, _) = played(&block, 3, &mut cx);
    assert!(least < 1.0, "from {least}");
}

/// `block` paused at `time`, then `key` pressed: the note it shows.
fn pressed_at(
    block: &Entity<Block>,
    time: f64,
    key: &str,
    cx: &mut VisualTestContext,
) -> Option<String> {
    block.update(cx, |block, _| {
        block.pause();
        block.seek(Seconds(time));
    });
    testing::press(cx, key);
    noted(block, cx)
}

#[gpui::test]
fn its_keys_set_each_point_turn_it_on_and_off_and_clear_it(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    let press =
        |time, key, cx: &mut VisualTestContext| pressed_at(&block, time, key, cx).expect("a note");
    let inspected = |cx: &mut VisualTestContext| {
        run("block.inspect", Value::Null, cx).unwrap()["ab_loop"].clone()
    };
    assert_eq!(press(2.0, ";", &mut cx), "A at 0:02");
    assert_eq!(press(4.0, "'", &mut cx), "A at 0:02, B at 0:04");
    assert_eq!(is_on(&mut cx), json!(false), "not by itself");
    assert_eq!(inspected(&mut cx), json!({"a": 2.0, "b": 4.0, "on": false}));

    assert_eq!(press(3.0, "shift-l", &mut cx), "A-B loop on");
    assert_eq!(is_on(&mut cx), json!(true));
    assert_eq!(inspected(&mut cx), json!({"a": 2.0, "b": 4.0, "on": true}));
    assert_eq!(press(3.0, "shift-l", &mut cx), "A-B loop off");
    assert_eq!(is_on(&mut cx), json!(false));
    assert_eq!(inspected(&mut cx), json!({"a": 2.0, "b": 4.0, "on": false}));

    // A after B, then B before A: they change places.
    assert_eq!(press(5.0, ";", &mut cx), "A at 0:04, B at 0:05");
    assert_eq!(press(1.0, "'", &mut cx), "A at 0:01, B at 0:04");

    assert_eq!(press(3.0, "alt-shift-l", &mut cx), "A and B cleared");
    assert_eq!(inspected(&mut cx), Value::Null);
}

#[gpui::test]
fn without_both_points_a_note_says_how_to_set_them(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    let toggled = |cx: &mut VisualTestContext| {
        let note = pressed_at(&block, 2.0, "shift-l", cx);
        assert!(!ab_loop(&block, cx).is_on());
        note.expect("a note")
    };
    assert_eq!(toggled(&mut cx), "Set A with ; and B with '");
    run("block.playback.ab_loop.set_b", Value::Null, &mut cx).unwrap();
    assert_eq!(toggled(&mut cx), "Set A with ;");
    run("block.playback.ab_loop.clear", Value::Null, &mut cx).unwrap();
    run("block.playback.ab_loop.set_a", Value::Null, &mut cx).unwrap();
    assert_eq!(toggled(&mut cx), "Set B with '");

    // By the keys Settings have for them, if any.
    let set_b = "block.playback.ab_loop.set_b";
    let change = |how: fn(&mut Hotkeys, &str), cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                hotkeys::change(s, |keys| how(keys, set_b));
            });
        });
    };
    change(
        |keys, set_b| {
            keys.remove(set_b, "'");
            keys.add(set_b, "alt-b");
        },
        &mut cx,
    );
    let key = hotkeys::display("alt-b");
    assert_eq!(toggled(&mut cx), format!("Set B with {key}"));
    change(|keys, set_b| keys.remove(set_b, "alt-b"), &mut cx);
    assert_eq!(toggled(&mut cx), "Set B first");

    // A script hears why, and turning it off is fine.
    let on = run("block.playback.ab_loop.on", Value::Null, &mut cx);
    assert_eq!(on, Err(Error::failed("Set A and B first")));
    assert!(run("block.playback.ab_loop.off", Value::Null, &mut cx).is_ok());
}

#[gpui::test]
fn a_point_too_near_the_other_is_refused_and_the_points_stay(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(2.0, 3.0, &mut cx);
    let refused = Err(Error::failed("A and B are too close"));
    for time in [1.95, 2.0, 2.05] {
        let set = run(
            "block.playback.ab_loop.set_b",
            json!({ "time": time }),
            &mut cx,
        );
        assert_eq!(set, refused, "{time}");
        assert_eq!(noted(&block, &cx).as_deref(), Some("A and B are too close"));
    }
    assert_eq!(ab_loop(&block, &cx), AbLoop::Repeats { a: 2.0, b: 3.0 });
    let before_the_start = run("block.playback.ab_loop.set_a", json!({"time": -1}), &mut cx);
    assert!(matches!(before_the_start, Err(Error::BadArgs { .. })));
    // In every block at once, one that refuses says so, and holds up none.
    let everywhere = run("app.playback.ab_loop.set_b", json!({"time": 2}), &mut cx);
    assert!(everywhere.is_ok(), "{everywhere:?}");
    assert_eq!(ab_loop(&block, &cx), AbLoop::Repeats { a: 2.0, b: 3.0 });
}

/// While it's on, a point set past B makes that B, so it goes back to A,
/// which was B.
#[gpui::test]
fn a_point_set_past_the_part_while_it_repeats_repeats_up_to_there(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    run("block.playback.seek", json!({"time": 3.0}), &mut cx).unwrap();
    testing::play_on(&mut cx, 3);
    run("block.playback.ab_loop.set_a", Value::Null, &mut cx).unwrap();
    let (a, b) = ab_loop(&block, &cx).points();
    let b = b.expect("where it was");
    assert_eq!(a, Some(2.0), "what was B");
    let (back, least, most) = played(&block, 20, &mut cx);
    assert!(back >= 1);
    assert!(least >= 2.0 && most <= b + LATE, "{least} to {most}");
}

#[gpui::test]
fn a_live_stream_repeats_no_part(cx: &mut TestAppContext) {
    use media::testing::{http, stream_media};

    let (window, mut cx) = testing::start(cx);
    let addr = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let live = Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![live], cx)
        })
        .unwrap();
    let block = crate::block::block::tests::opened(window, &mut cx);
    block.update(&mut cx, |block, cx| {
        assert!(block.player().is_live());
        assert_eq!(block.turn_ab_loop(|on| !on, cx), Err(Refused::Live));
        // They only mark a part, which can be from before it was opened.
        for (point, at) in [(LoopPoint::A, -2.0), (LoopPoint::B, 1.5)] {
            let set = block.set_loop_point(point, Some(Seconds(at)), cx);
            assert_eq!(set, Ok(()));
        }
        let note = block.noted();
        assert_eq!(note.as_deref(), Some("A and B set, 3.5 seconds apart"));
        assert_eq!(block.turn_ab_loop(|on| !on, cx), Err(Refused::Live));
        assert_eq!(block.ab_loop(), AbLoop::Off { a: -2.0, b: 1.5 });
        assert_eq!(block.noted().as_deref(), Some("A live stream can't loop"));
    });

    // A device counts the time of its own playback.
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv), cx));
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| block.casting().is_some())
    });
    block.update(&mut cx, |block, cx| {
        let set = block.set_loop_point(LoopPoint::B, None, cx);
        assert_eq!(set, Err(Refused::LiveElsewhere));
        assert_eq!(block.ab_loop(), AbLoop::Off { a: -2.0, b: 1.5 });
    });
}

/// While a part repeats, its file doesn't end, so nothing plays after it.
/// Another file in its place starts with no points.
#[gpui::test]
fn nothing_plays_next_while_a_part_repeats(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4", "clip-one-key.mp4"], cx);
    let goes_on =
        |cx: &VisualTestContext| block.read_with(cx, |block, cx| block.skip_state(cx).goes_on());
    let file = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| block.file().map(ToOwned::to_owned))
    };
    mark(1.0, 2.0, &mut cx);
    assert!(goes_on(&cx), "only marked");
    run("block.playback.ab_loop.on", Value::Null, &mut cx).unwrap();
    assert!(!goes_on(&cx));
    testing::play_on(&mut cx, 40);
    assert_eq!(file(&cx), Some(fixture("clip.mp4")));

    run("block.playback.next_file", Value::Null, &mut cx).unwrap();
    assert_eq!(file(&cx), Some(fixture("clip-one-key.mp4")));
    assert_eq!(ab_loop(&block, &cx), AbLoop::Unset);
}

/// The TV's calls to seek and to play, in turn.
fn told(fake: &FakeTarget, tv: &crate::cast::Device) -> Vec<Call> {
    let screen = fake.screen(tv);
    let calls = &screen.lock().calls;
    (calls.iter())
        .filter(|call| matches!(call, Call::Seek(_) | Call::Play))
        .cloned()
        .collect()
}

#[gpui::test]
fn a_part_repeats_on_a_tv_too(cx: &mut TestAppContext) {
    let (window, mut cx, block, fake, tv) = testing::casting_a_clip(cx);
    // The TV says where it is, and the block hears so, and does what comes
    // of it.
    let at = |state: State, position: f64, cx: &mut VisualTestContext| {
        {
            let screen = fake.screen(&tv);
            let mut screen = screen.lock();
            screen.status.state = state;
            screen.status.position = Seconds(position);
            screen.status.duration = Some(Seconds(100.0));
        }
        for _ in 0..2 {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            testing::tick(window, cx);
            cx.run_until_parked();
        }
    };
    at(State::Playing, 1.0, &mut cx);
    let before = told(&fake, &tv).len();
    let since = |fake: &FakeTarget| told(fake, &tv).split_off(before);
    repeat(20.0, 50.0, &mut cx);
    at(State::Playing, 40.0, &mut cx);
    assert_eq!(since(&fake), [], "not at B yet");
    at(State::Playing, 50.5, &mut cx);
    assert_eq!(since(&fake), [Call::Seek(20.0)]);

    // It ends, asked where it is too seldom to be seen past B before.
    at(State::Playing, 30.0, &mut cx);
    at(State::Ended, 100.0, &mut cx);
    assert_eq!(
        since(&fake),
        [Call::Seek(20.0), Call::Seek(20.0), Call::Play],
        "it plays again from A"
    );
    // Sought past B, it's left to play on.
    block.update(&mut cx, |block, cx| block.seek_to(Seconds(60.0), cx));
    at(State::Playing, 70.0, &mut cx);
    assert_eq!(since(&fake).last(), Some(&Call::Seek(60.0)));
}
